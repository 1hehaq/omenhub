// SPDX-License-Identifier: GPL-2.0-only
/*
 * omenhub - firmware controls of HP OMEN and Victus laptops that hp-wmi does
 * not offer: fan speeds that expire, keyboard lighting, power limits, the
 * battery's charge switch and two chassis sensors.
 *
 * All of it goes through the BIOS method HP's own Windows software calls. The
 * protocol is described in docs/protocol.md. Nothing here touches the embedded
 * controller, I/O ports or model-specific registers directly.
 *
 * Copyright (C) 2026 haq (@1hehaq)
 */

#include <linux/acpi.h>
#include <linux/device.h>
#include <linux/dmi.h>
#include <linux/kernel.h>
#include <linux/leds.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/platform_device.h>
#include <linux/pm.h>
#include <linux/slab.h>
#include <linux/string.h>
#include <linux/sysfs.h>

/* guard() came with Linux 6.5. This is as much of it as is needed here. */
#ifndef guard
static inline struct mutex *guard_mutex(struct mutex *lock)
{
	mutex_lock(lock);
	return lock;
}

static inline void guard_mutex_end(struct mutex **lock)
{
	mutex_unlock(*lock);
}

#define guard(kind) \
	struct mutex *guarded __attribute__((cleanup(guard_##kind##_end), unused)) = guard_##kind
#endif

#define BIOS_GUID		"5FB7F034-2C63-45E9-BE91-3D44E2C707E4"
#define BIOS_SIGNATURE		0x55434553	/* "SECU" */

/* Command groups */
#define BIOS_READ		0x00001
#define BIOS_WRITE		0x00002
#define BIOS_GAMING		0x20008
#define BIOS_LIGHTING		0x20009

/* With BIOS_READ and BIOS_WRITE */
#define CHARGE_CONTROL		0x2b

/* With BIOS_GAMING */
#define FAN_COUNT		0x10	/* also starts two minutes of user control */
#define THERMAL_MODE		0x1a
#define GPU_POWER_GET		0x21
#define GPU_POWER_SET		0x22
#define TEMPERATURE		0x23
#define FAN_MAX			0x27
#define SYSTEM_DATA		0x28
#define CPU_POWER_SET		0x29
#define FAN_LEVELS_GET		0x2d
#define FAN_LEVELS_SET		0x2e
#define FAN_TABLE		0x2f

/* With BIOS_LIGHTING */
#define LIGHTING_SUPPORT	0x01
#define COLORS_GET		0x02
#define COLORS_SET		0x03
#define BACKLIGHT_GET		0x04
#define BACKLIGHT_SET		0x05

/* One bit for "on", and the firmware's own brightness in percent */
#define BACKLIGHT_LIT		BIT(7)
#define BACKLIGHT_FULL		100

#define COLOR_TABLE_SIZE	128
#define MAX_ZONES		4

/* A level is a hundred rpm. Level 0 can stop the fans, so nothing asks for it. */
#define FAN_LEVEL_MIN		20
/* Left behind for the firmware to fall back on. */
#define FAN_LEVEL_PARTING	30

/* Leaves a processor limit as it is */
#define CPU_POWER_KEEP		0xff

struct bios_request {
	__le32 signature;
	__le32 command;
	__le32 type;
	__le32 size;
	u8 data[128];
} __packed;

struct bios_reply {
	__le32 signature;
	__le32 code;
	u8 data[];
} __packed;

enum fan_request {
	FANS_NONE,
	FANS_SPEEDS,
	FANS_MAX,
};

enum omenhub_feature {
	HAS_FANS	= BIT(0),
	HAS_COLORS	= BIT(1),
	HAS_CPU_POWER	= BIT(2),
	HAS_GPU_POWER	= BIT(3),
	HAS_CHARGE	= BIT(4),
	HAS_SENSORS	= BIT(5),
};

/**
 * struct board - what is known about a mainboard beyond what its firmware tells
 * @sure: features known to do what they should. The firmware of every OMEN and
 *	Victus takes the same commands, but not every one was tried. What it
 *	offers beyond this is listed in the attribute "untested".
 * @cpu_power_min: the lowest processor limit HP's own software uses, in watts.
 * @cpu_power_max: the highest. 0 if that is not known, and then there is no
 *	such control.
 * @thermal_modes: whether the numbers of the thermal modes are known.
 */
struct board {
	unsigned int sure;
	u8 cpu_power_min;
	u8 cpu_power_max;
	bool thermal_modes;
};

struct omenhub {
	struct device *dev;
	const struct board *board;
	struct mutex lock;	/* one firmware call at a time, and all fields below */
	unsigned int features;

	bool fans_taken;	/* the firmware listens to fan levels */
	enum fan_request fans;
	u8 fan_levels[2];
	u8 fan_level_max;
	u8 thermal_mode;	/* 0 until told */

	u8 color_table[COLOR_TABLE_SIZE];
	u8 color_offset;		/* of the first zone in the table */
	u8 num_zones;
	u8 colors[MAX_ZONES][3];	/* at full brightness */
	u8 brightness;			/* percent, kept while the backlight is off */
	struct led_classdev led;

	u8 cpu_power;
};

/* Takes the data out of an answer, or finds out why there is none. */
static int bios_answer(struct omenhub *hub, u32 command, u32 type,
		       const union acpi_object *obj, void *out, size_t out_len)
{
	const struct bios_reply *reply;
	u32 code;

	if (!obj || obj->type != ACPI_TYPE_BUFFER ||
	    obj->buffer.length < sizeof(*reply) + (out ? out_len : 0)) {
		dev_dbg(hub->dev, "%#x/%#x: malformed reply\n", command, type);
		return -EPROTO;
	}

	reply = (const struct bios_reply *)obj->buffer.pointer;
	code = le32_to_cpu(reply->code);
	if (code) {
		dev_dbg(hub->dev, "%#x/%#x: firmware error %u\n", command, type, code);
		switch (code) {
		case 3: /* unknown command */
		case 4: /* unknown type */
			return -EOPNOTSUPP;
		case 5: /* bad parameters */
			return -EINVAL;
		default:
			return -EIO;
		}
	}

	if (out)
		memcpy(out, reply->data, out_len);
	return 0;
}

/**
 * bios_call() - run one firmware command
 * @hub: driver state, with its lock held
 * @command: command group
 * @type: command within the group
 * @in: request data
 * @in_len: its length, at most 128
 * @out: where the reply's data goes, or NULL if nobody wants it
 * @out_len: size of the reply: 0, 4 or 128
 *
 * Return: 0 or a negative error code.
 */
static int bios_call(struct omenhub *hub, u32 command, u32 type,
		     const void *in, size_t in_len, void *out, size_t out_len)
{
	struct bios_request request = {
		.signature = cpu_to_le32(BIOS_SIGNATURE),
		.command = cpu_to_le32(command),
		.type = cpu_to_le32(type),
		/* This firmware aborts on an empty request. */
		.size = cpu_to_le32(max_t(size_t, in_len, 4)),
	};
	/* The method is chosen by the size of the reply. */
	u32 method = out_len > 4 ? 3 : out_len ? 2 : 1;
	struct acpi_buffer input = { sizeof(request), &request };
	struct acpi_buffer output = { ACPI_ALLOCATE_BUFFER, NULL };
	acpi_status status;
	int ret;

	lockdep_assert_held(&hub->lock);

	if (WARN_ON(in_len > sizeof(request.data) || out_len > 128))
		return -EINVAL;
	memcpy(request.data, in, in_len);

	status = wmi_evaluate_method(BIOS_GUID, 0, method, &input, &output);
	if (ACPI_FAILURE(status)) {
		dev_dbg(hub->dev, "%#x/%#x: %s\n", command, type,
			acpi_format_exception(status));
		return -EIO;
	}

	ret = bios_answer(hub, command, type, output.pointer, out, out_len);
	kfree(output.pointer);
	return ret;
}

/* A command that takes up to four bytes and answers nothing */
static int bios_set(struct omenhub *hub, u32 command, u32 type,
		    u8 a, u8 b, u8 c, u8 d)
{
	const u8 in[4] = { a, b, c, d };

	return bios_call(hub, command, type, in, sizeof(in), NULL, 0);
}

/* A command that takes one byte and answers something */
static int bios_get(struct omenhub *hub, u32 command, u32 type, u8 arg,
		    void *out, size_t out_len)
{
	const u8 in[4] = { arg };

	return bios_call(hub, command, type, in, sizeof(in), out, out_len);
}

/* Splits a line into exactly @want words. */
static int split_words(char *line, char **words, int want)
{
	int n = 0;
	char *word;

	line = strim(line);
	while ((word = strsep(&line, " "))) {
		if (!*word || n == want)
			return -EINVAL;
		words[n++] = word;
	}
	return n == want ? 0 : -EINVAL;
}

/* ---- fans ---------------------------------------------------------------- */

static int fans_leave_max(struct omenhub *hub)
{
	if (hub->fans != FANS_MAX)
		return 0;
	return bios_set(hub, BIOS_GAMING, FAN_MAX, 0, 0, 0, 0);
}

static int fans_set_max(struct omenhub *hub)
{
	u8 count[4];
	int ret;

	ret = bios_get(hub, BIOS_GAMING, FAN_COUNT, 0, count, sizeof(count));
	if (!ret)
		ret = bios_set(hub, BIOS_GAMING, FAN_MAX, 1, 0, 0, 0);
	if (!ret)
		hub->fans = FANS_MAX;
	return ret;
}

static int fans_set_levels(struct omenhub *hub, u8 cpu, u8 gpu)
{
	u8 count[4];
	int ret;

	if (!hub->fans_taken)
		return -EBUSY;

	ret = bios_get(hub, BIOS_GAMING, FAN_COUNT, 0, count, sizeof(count));
	if (!ret)
		ret = fans_leave_max(hub);
	if (!ret)
		ret = bios_set(hub, BIOS_GAMING, FAN_LEVELS_SET, cpu, gpu, 0, 0);
	if (ret)
		return ret;

	hub->fans = FANS_SPEEDS;
	hub->fan_levels[0] = cpu;
	hub->fan_levels[1] = gpu;
	return 0;
}

/* What hp-wmi sends along with a profile. Sent again, it starts the firmware's fan logic afresh. */
static int thermal_mode_send(struct omenhub *hub, u8 mode)
{
	hub->thermal_mode = mode;
	if (!hub->board->thermal_modes)
		return 0;
	return bios_set(hub, BIOS_GAMING, THERMAL_MODE, 0xff, mode, 0, 0);
}

static int fans_take(struct omenhub *hub, u8 thermal_mode)
{
	int ret = thermal_mode_send(hub, thermal_mode);

	if (!ret)
		hub->fans_taken = true;
	return ret;
}

/*
 * Gives the fans back. The firmware keeps the last levels for up to two minutes
 * before it goes by its own again, so those are never left low, and leaving full
 * speed only takes effect with the next levels anyway.
 */
static int fans_release(struct omenhub *hub, u8 thermal_mode)
{
	int ret, err;

	ret = fans_leave_max(hub);
	if (hub->fans != FANS_NONE) {
		err = bios_set(hub, BIOS_GAMING, FAN_LEVELS_SET,
			       max(hub->fan_levels[0], FAN_LEVEL_PARTING),
			       max(hub->fan_levels[1], FAN_LEVEL_PARTING), 0, 0);
		ret = ret ?: err;
	}
	if (thermal_mode) {
		err = thermal_mode_send(hub, thermal_mode);
		ret = ret ?: err;
	}
	hub->fans = FANS_NONE;
	hub->fans_taken = false;
	return ret;
}

static ssize_t fan_speed_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	u8 levels[128];
	int ret;

	guard(mutex)(&hub->lock);
	ret = bios_get(hub, BIOS_GAMING, FAN_LEVELS_GET, 0, levels, sizeof(levels));
	if (ret)
		return ret;
	return sysfs_emit(buf, "%u %u\n", levels[0] * 100, levels[1] * 100);
}
static DEVICE_ATTR_RO(fan_speed);

/* The slowest and the fastest speed that can be asked for */
static ssize_t fan_range_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%u %u\n", FAN_LEVEL_MIN * 100, hub->fan_level_max * 100);
}
static DEVICE_ATTR_RO(fan_range);

static ssize_t fan_control_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);

	guard(mutex)(&hub->lock);
	switch (hub->fans) {
	case FANS_MAX:
		return sysfs_emit(buf, "max\n");
	case FANS_SPEEDS:
		return sysfs_emit(buf, "%u %u\n", hub->fan_levels[0] * 100,
				  hub->fan_levels[1] * 100);
	default:
		return sysfs_emit(buf, "%s\n", hub->fans_taken ? "software" : "firmware");
	}
}

/* The profiles of hp-wmi, by the names it gives them on one board or another */
static int parse_thermal_mode(const char *profile)
{
	static const char * const calm[] = { "low-power", "cool", "quiet", "balanced" };

	if (!strcmp(profile, "performance"))
		return 0x31;
	return match_string(calm, ARRAY_SIZE(calm), profile) < 0 ? -EINVAL : 0x30;
}

static int parse_fan_level(struct omenhub *hub, const char *word)
{
	unsigned int rpm;
	int ret;

	ret = kstrtouint(word, 10, &rpm);
	if (ret)
		return ret;
	if (rpm < FAN_LEVEL_MIN * 100 || rpm > hub->fan_level_max * 100)
		return -EINVAL;
	return DIV_ROUND_UP(rpm, 100);
}

/*
 * "firmware <profile>", "software <profile>", "max" or "<cpu rpm> <gpu rpm>".
 * The firmware drops speeds and full speed two minutes after the last request.
 */
static ssize_t fan_control_store(struct device *dev, struct device_attribute *attr,
				 const char *buf, size_t count)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	char line[32];
	char *words[2];
	int ret, second;

	if (strscpy(line, buf, sizeof(line)) < 0)
		return -EINVAL;

	guard(mutex)(&hub->lock);
	if (sysfs_streq(line, "max")) {
		ret = fans_set_max(hub);
		return ret ?: count;
	}

	ret = split_words(line, words, 2);
	if (ret)
		return ret;

	if (!strcmp(words[0], "firmware") || !strcmp(words[0], "software")) {
		second = parse_thermal_mode(words[1]);
		if (second < 0)
			return second;
		ret = words[0][0] == 'f' ? fans_release(hub, second) : fans_take(hub, second);
		return ret ?: count;
	}

	ret = parse_fan_level(hub, words[0]);
	if (ret < 0)
		return ret;
	second = parse_fan_level(hub, words[1]);
	if (second < 0)
		return second;
	ret = fans_set_levels(hub, ret, second);
	return ret ?: count;
}
static DEVICE_ATTR_RW(fan_control);

/* ---- keyboard ------------------------------------------------------------ */

/* The first byte of the colour table says how the rest is laid out. */
static const struct {
	u8 offset;
	u8 zones;
} color_layouts[] = {
	[1] = { 1, 1 },
	[2] = { 3, 4 },
	[3] = { 25, 4 },
	[4] = { 1, 4 },
};

/* Sends the zone colours at the current brightness. */
static int colors_send(struct omenhub *hub)
{
	int zone, c;

	for (zone = 0; zone < hub->num_zones; zone++) {
		for (c = 0; c < 3; c++)
			hub->color_table[hub->color_offset + zone * 3 + c] =
				DIV_ROUND_CLOSEST(hub->colors[zone][c] * hub->brightness, 100);
	}
	return bios_call(hub, BIOS_LIGHTING, COLORS_SET, hub->color_table,
			 sizeof(hub->color_table), NULL, COLOR_TABLE_SIZE);
}

static int backlight_get(struct omenhub *hub)
{
	u8 state[128];
	int ret;

	ret = bios_get(hub, BIOS_LIGHTING, BACKLIGHT_GET, 0, state, sizeof(state));
	return ret ?: !!(state[0] & BACKLIGHT_LIT);
}

static int backlight_set(struct omenhub *hub, bool lit)
{
	return bios_set(hub, BIOS_LIGHTING, BACKLIGHT_SET,
			(lit ? BACKLIGHT_LIT : 0) | BACKLIGHT_FULL, 0, 0, 0);
}

static enum led_brightness kbd_brightness_get(struct led_classdev *led)
{
	struct omenhub *hub = container_of(led, struct omenhub, led);
	int on;

	guard(mutex)(&hub->lock);
	on = backlight_get(hub);
	/* A key on the keyboard switches the backlight without telling anyone. */
	if (on < 0)
		return led->brightness;
	return on ? hub->brightness : 0;
}

static int kbd_brightness_set(struct led_classdev *led, enum led_brightness value)
{
	struct omenhub *hub = container_of(led, struct omenhub, led);
	int ret;

	guard(mutex)(&hub->lock);
	if (!value)
		return backlight_set(hub, false);

	hub->brightness = value;
	ret = colors_send(hub);
	if (ret)
		return ret;
	return backlight_set(hub, true);
}

static ssize_t zone_colors_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	int zone, len = 0;

	guard(mutex)(&hub->lock);
	for (zone = 0; zone < hub->num_zones; zone++)
		len += sysfs_emit_at(buf, len, "%s%*phN", zone ? " " : "", 3, hub->colors[zone]);
	return len + sysfs_emit_at(buf, len, "\n");
}

/* RRGGBB */
static int parse_color(const char *word, u8 *color)
{
	u32 rgb;

	if (strlen(word) != 6 || strspn(word, "0123456789ABCDEFabcdef") != 6 ||
	    kstrtou32(word, 16, &rgb))
		return -EINVAL;
	color[0] = rgb >> 16;
	color[1] = rgb >> 8;
	color[2] = rgb;
	return 0;
}

/* One word per zone: right, centre, left, WASD, or one for all keys */
static ssize_t zone_colors_store(struct device *dev, struct device_attribute *attr,
				 const char *buf, size_t count)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	u8 colors[MAX_ZONES][3] = {};
	char *words[MAX_ZONES];
	char line[32];
	int zone, ret;

	if (strscpy(line, buf, sizeof(line)) < 0)
		return -EINVAL;
	ret = split_words(line, words, hub->num_zones);
	if (ret)
		return ret;
	for (zone = 0; zone < hub->num_zones; zone++) {
		ret = parse_color(words[zone], colors[zone]);
		if (ret)
			return ret;
	}

	guard(mutex)(&hub->lock);
	memcpy(hub->colors, colors, sizeof(colors));
	ret = colors_send(hub);
	return ret ?: count;
}
static DEVICE_ATTR_RW(zone_colors);

/* ---- power --------------------------------------------------------------- */

static ssize_t cpu_power_limit_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);

	/* The firmware does not tell, so this is what was asked for last. */
	guard(mutex)(&hub->lock);
	return sysfs_emit(buf, "%u\n", hub->cpu_power);
}

/* Watts, or 0 for the firmware's own limit */
static ssize_t cpu_power_limit_store(struct device *dev, struct device_attribute *attr,
				     const char *buf, size_t count)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	u8 watts;
	int ret;

	ret = kstrtou8(buf, 10, &watts);
	if (ret)
		return ret;
	if (watts && (watts < hub->board->cpu_power_min || watts > hub->board->cpu_power_max))
		return -EINVAL;

	guard(mutex)(&hub->lock);
	ret = bios_set(hub, BIOS_GAMING, CPU_POWER_SET, watts, watts,
		       CPU_POWER_KEEP, CPU_POWER_KEEP);
	if (ret)
		return ret;
	hub->cpu_power = watts;
	return count;
}
static DEVICE_ATTR_RW(cpu_power_limit);

static ssize_t cpu_power_range_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%u %u\n", hub->board->cpu_power_min, hub->board->cpu_power_max);
}
static DEVICE_ATTR_RO(cpu_power_range);

static ssize_t gpu_power_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	u8 power[4];
	int ret;

	guard(mutex)(&hub->lock);
	ret = bios_get(hub, BIOS_GAMING, GPU_POWER_GET, 0, power, sizeof(power));
	if (ret)
		return ret;
	return sysfs_emit(buf, "%u %u\n", !!power[0], !!power[1]);
}

/* Two switches: the raised configurable TGP, and Dynamic Boost */
static ssize_t gpu_power_store(struct device *dev, struct device_attribute *attr,
			       const char *buf, size_t count)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	char *words[2];
	char line[8];
	u8 power[4];
	u8 on[2];
	int i, ret;

	if (strscpy(line, buf, sizeof(line)) < 0)
		return -EINVAL;
	ret = split_words(line, words, 2);
	if (ret)
		return ret;
	for (i = 0; i < 2; i++) {
		if (kstrtou8(words[i], 10, &on[i]) || on[i] > 1)
			return -EINVAL;
	}

	guard(mutex)(&hub->lock);
	/* The other two are the power state and the slowdown temperature. */
	ret = bios_get(hub, BIOS_GAMING, GPU_POWER_GET, 0, power, sizeof(power));
	if (!ret)
		ret = bios_set(hub, BIOS_GAMING, GPU_POWER_SET, on[0], on[1], power[2], power[3]);
	return ret ?: count;
}
static DEVICE_ATTR_RW(gpu_power);

/* ---- battery ------------------------------------------------------------- */

/*
 * The firmware knows more modes than these. One discharges the battery on the
 * charger and two switch the laptop off for shipping, so they have no name.
 */
static const char * const charge_modes[] = { "auto", "inhibit" };
static const u8 charge_codes[] = { 0x00, 0x05 };

static int charge_get(struct omenhub *hub)
{
	u8 mode[4];
	int ret;

	ret = bios_get(hub, BIOS_READ, CHARGE_CONTROL, 0, mode, sizeof(mode));
	return ret ?: mode[0];
}

static ssize_t charge_mode_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	int mode;

	guard(mutex)(&hub->lock);
	mode = charge_get(hub);
	if (mode < 0)
		return mode;
	/* 0 and 1 are both normal charging: idle and under way. */
	if (mode <= 1)
		return sysfs_emit(buf, "auto\n");
	return sysfs_emit(buf, "%s\n", mode == 4 ? "inhibit" : "other");
}

static ssize_t charge_mode_store(struct device *dev, struct device_attribute *attr,
				 const char *buf, size_t count)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	int mode, ret;

	mode = sysfs_match_string(charge_modes, buf);
	if (mode < 0)
		return mode;

	guard(mutex)(&hub->lock);
	ret = bios_set(hub, BIOS_WRITE, CHARGE_CONTROL, 0, charge_codes[mode], 0, 0);
	return ret ?: count;
}
static DEVICE_ATTR_RW(charge_mode);

/* ---- sensors ------------------------------------------------------------- */

static ssize_t temperatures_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct omenhub *hub = dev_get_drvdata(dev);
	u8 surface[4], air[4];
	int ret;

	guard(mutex)(&hub->lock);
	ret = bios_get(hub, BIOS_GAMING, TEMPERATURE, 0, surface, sizeof(surface));
	if (!ret)
		ret = bios_get(hub, BIOS_GAMING, TEMPERATURE, 1, air, sizeof(air));
	if (ret)
		return ret;
	return sysfs_emit(buf, "%u %u\n", surface[0], air[0]);
}
static DEVICE_ATTR_RO(temperatures);

/* ---- driver -------------------------------------------------------------- */

/* The controls that nobody is known to have tried on this board */
static ssize_t untested_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	static const char * const names[] = {
		"fans", "lighting", "cpu_limit", "gpu_boost", "charge", "sensors",
	};
	struct omenhub *hub = dev_get_drvdata(dev);
	unsigned long untested = hub->features & ~hub->board->sure;
	int i, len = 0;

	for_each_set_bit(i, &untested, ARRAY_SIZE(names))
		len += sysfs_emit_at(buf, len, "%s%s", len ? " " : "", names[i]);
	return len + sysfs_emit_at(buf, len, "\n");
}
static DEVICE_ATTR_RO(untested);

static struct attribute *omenhub_attrs[] = {
	&dev_attr_untested.attr,
	&dev_attr_fan_speed.attr,
	&dev_attr_fan_range.attr,
	&dev_attr_fan_control.attr,
	&dev_attr_zone_colors.attr,
	&dev_attr_cpu_power_limit.attr,
	&dev_attr_cpu_power_range.attr,
	&dev_attr_gpu_power.attr,
	&dev_attr_charge_mode.attr,
	&dev_attr_temperatures.attr,
	NULL
};

static umode_t omenhub_is_visible(struct kobject *kobj, struct attribute *attr, int n)
{
	struct omenhub *hub = dev_get_drvdata(kobj_to_dev(kobj));
	unsigned int needs = 0;

	if (attr == &dev_attr_untested.attr)
		return attr->mode;
	if (attr == &dev_attr_fan_speed.attr || attr == &dev_attr_fan_range.attr ||
	    attr == &dev_attr_fan_control.attr)
		needs = HAS_FANS;
	else if (attr == &dev_attr_zone_colors.attr)
		needs = HAS_COLORS;
	else if (attr == &dev_attr_cpu_power_limit.attr || attr == &dev_attr_cpu_power_range.attr)
		needs = HAS_CPU_POWER;
	else if (attr == &dev_attr_gpu_power.attr)
		needs = HAS_GPU_POWER;
	else if (attr == &dev_attr_charge_mode.attr)
		needs = HAS_CHARGE;
	else if (attr == &dev_attr_temperatures.attr)
		needs = HAS_SENSORS;
	return hub->features & needs ? attr->mode : 0;
}

static const struct attribute_group omenhub_group = {
	.attrs = omenhub_attrs,
	.is_visible = omenhub_is_visible,
};
__ATTRIBUTE_GROUPS(omenhub);

/* The table is the number of fans, that of rows, and in each CPU fan, GPU fan and noise. */
static bool find_fans(struct omenhub *hub)
{
	u8 table[128], levels[128];
	int i, end;

	if (bios_get(hub, BIOS_GAMING, FAN_LEVELS_GET, 0, levels, sizeof(levels)) ||
	    bios_get(hub, BIOS_GAMING, FAN_TABLE, 0, table, sizeof(table)))
		return false;
	end = min_t(int, 2 + table[1] * 3, sizeof(table));
	for (i = 2; i < end; i += 3)
		hub->fan_level_max = max(hub->fan_level_max, table[i]);
	return hub->fan_level_max > FAN_LEVEL_PARTING && hub->fan_level_max <= 100;
}

static bool find_colors(struct omenhub *hub)
{
	u8 support[4], layout;
	int zone;

	if (bios_get(hub, BIOS_LIGHTING, LIGHTING_SUPPORT, 0, support, sizeof(support)) ||
	    !(support[0] & BIT(0)) ||
	    bios_get(hub, BIOS_LIGHTING, COLORS_GET, 0, hub->color_table,
		     sizeof(hub->color_table)))
		return false;
	layout = hub->color_table[0];
	if (layout >= ARRAY_SIZE(color_layouts) || !color_layouts[layout].zones)
		return false;
	hub->color_offset = color_layouts[layout].offset;
	hub->num_zones = color_layouts[layout].zones;
	for (zone = 0; zone < hub->num_zones; zone++)
		memcpy(hub->colors[zone], &hub->color_table[hub->color_offset + zone * 3], 3);
	hub->brightness = 100;
	return backlight_get(hub) >= 0;
}

/* Finds out what the firmware offers, by reading only. */
static void find_features(struct omenhub *hub)
{
	u8 data[128];
	int charge;

	guard(mutex)(&hub->lock);
	if (find_fans(hub))
		hub->features |= HAS_FANS;
	if (find_colors(hub))
		hub->features |= HAS_COLORS;
	if (hub->board->cpu_power_max &&
	    !bios_get(hub, BIOS_GAMING, SYSTEM_DATA, 0, data, sizeof(data)))
		hub->features |= HAS_CPU_POWER;
	if (!bios_get(hub, BIOS_GAMING, GPU_POWER_GET, 0, data, 4))
		hub->features |= HAS_GPU_POWER;
	if (!bios_get(hub, BIOS_GAMING, TEMPERATURE, 0, data, 4) && data[0])
		hub->features |= HAS_SENSORS;
	charge = charge_get(hub);
	/* The answers it can give. 255 is not one: there is no battery. */
	if (charge >= 0 && charge <= 4)
		hub->features |= HAS_CHARGE;
}

static void omenhub_release_fans(void *data)
{
	struct omenhub *hub = data;

	guard(mutex)(&hub->lock);
	if ((hub->fans_taken || hub->fans != FANS_NONE) && fans_release(hub, hub->thermal_mode))
		dev_warn(hub->dev, "the firmware did not take the fans back\n");
}

/* The one that was found */
static const struct board *omenhub_board;

static int omenhub_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct omenhub *hub;
	int ret;

	hub = devm_kzalloc(dev, sizeof(*hub), GFP_KERNEL);
	if (!hub)
		return -ENOMEM;
	hub->dev = dev;
	hub->board = omenhub_board;
	mutex_init(&hub->lock);
	platform_set_drvdata(pdev, hub);

	find_features(hub);
	if (!hub->features)
		return dev_err_probe(dev, -ENODEV, "the firmware does not answer\n");

	/* When the driver goes, after its attributes */
	ret = devm_add_action_or_reset(dev, omenhub_release_fans, hub);
	if (ret)
		return ret;

	if (hub->features & HAS_COLORS) {
		/* The desktop looks for this ending to find a keyboard backlight. */
		hub->led.name = "omenhub::kbd_backlight";
		hub->led.max_brightness = 100;
		hub->led.brightness_get = kbd_brightness_get;
		hub->led.brightness_set_blocking = kbd_brightness_set;
		hub->led.flags = LED_RETAIN_AT_SHUTDOWN;
		ret = devm_led_classdev_register(dev, &hub->led);
		if (ret)
			return dev_err_probe(dev, ret, "no keyboard backlight\n");
	}
	return 0;
}

static void omenhub_shutdown(struct platform_device *pdev)
{
	omenhub_release_fans(platform_get_drvdata(pdev));
}

/* Nobody watches the temperatures while the laptop sleeps. */
static int omenhub_suspend(struct device *dev)
{
	omenhub_release_fans(dev_get_drvdata(dev));
	return 0;
}

static DEFINE_SIMPLE_DEV_PM_OPS(omenhub_pm_ops, omenhub_suspend, NULL);

static struct platform_driver omenhub_driver = {
	.driver = {
		.name = KBUILD_MODNAME,
		.dev_groups = omenhub_groups,
		.pm = pm_sleep_ptr(&omenhub_pm_ops),
	},
	.probe = omenhub_probe,
	.shutdown = omenhub_shutdown,
};

#define ANY_BOARD	(HAS_COLORS | HAS_SENSORS)
#define HP_WMI_BOARD	(ANY_BOARD | HAS_FANS | HAS_GPU_POWER)

/* Compared with the firmware command by command, and in daily use */
static const struct board tested_8bcd = {
	.sure = HP_WMI_BOARD | HAS_CPU_POWER | HAS_CHARGE,
	.cpu_power_min = 30,
	.cpu_power_max = 60,
	.thermal_modes = true,
};

/* hp-wmi drives the fans and the graphics power of these with the same commands. */
static const struct board known_board = { .sure = HP_WMI_BOARD };

static const struct board other_board = { .sure = ANY_BOARD };

#define BOARD(name, facts)					\
	{							\
		.matches = {					\
			DMI_EXACT_MATCH(DMI_SYS_VENDOR, "HP"),	\
			DMI_EXACT_MATCH(DMI_BOARD_NAME, name),	\
		},						\
		.driver_data = (void *)&(facts),		\
	}

/* The name is a part of the product's. Desktops have it, too, and other controls. */
#define LAPTOP(name, facts)						\
	{								\
		.matches = {						\
			DMI_EXACT_MATCH(DMI_SYS_VENDOR, "HP"),		\
			DMI_EXACT_MATCH(DMI_CHASSIS_TYPE, "10"),	\
			DMI_MATCH(DMI_PRODUCT_NAME, name),		\
		},							\
		.driver_data = (void *)&(facts),			\
	}

/* The first that fits counts. */
static const struct dmi_system_id omenhub_boards[] __initconst = {
	BOARD("8BCD", tested_8bcd),	/* OMEN 16-xd0xxx */
	BOARD("8902", known_board),
	BOARD("8A3D", known_board),
	BOARD("8A44", known_board),
	BOARD("8A4D", known_board),
	BOARD("8B2F", known_board),
	BOARD("8BA9", known_board),
	BOARD("8BAA", known_board),
	BOARD("8BAB", known_board),
	BOARD("8BB3", known_board),
	BOARD("8BBE", known_board),
	BOARD("8BC2", known_board),
	BOARD("8BCA", known_board),
	BOARD("8BD4", known_board),
	BOARD("8BD5", known_board),
	BOARD("8C76", known_board),
	BOARD("8C77", known_board),
	BOARD("8C78", known_board),
	BOARD("8C99", known_board),
	BOARD("8C9C", known_board),
	BOARD("8D26", known_board),
	BOARD("8D41", known_board),
	BOARD("8D87", known_board),
	BOARD("8D88", known_board),
	BOARD("8DD6", known_board),
	BOARD("8E35", known_board),
	LAPTOP("OMEN", other_board),
	LAPTOP("Victus", other_board),
	{ }
};
MODULE_DEVICE_TABLE(dmi, omenhub_boards);

static struct platform_device *omenhub_device;

static int __init omenhub_init(void)
{
	const struct dmi_system_id *match = dmi_first_match(omenhub_boards);

	if (!match || !wmi_has_guid(BIOS_GUID))
		return -ENODEV;

	omenhub_board = match->driver_data;
	omenhub_device = platform_create_bundle(&omenhub_driver, omenhub_probe, NULL, 0, NULL, 0);
	return PTR_ERR_OR_ZERO(omenhub_device);
}
module_init(omenhub_init);

static void __exit omenhub_exit(void)
{
	platform_device_unregister(omenhub_device);
	platform_driver_unregister(&omenhub_driver);
}
module_exit(omenhub_exit);

MODULE_DESCRIPTION("Fans, keyboard lighting, power limits and charge switch of HP OMEN laptops");
MODULE_AUTHOR("haq (@1hehaq)");
MODULE_LICENSE("GPL");
MODULE_VERSION("0.2.0");
