// SPDX-License-Identifier: GPL-2.0-only
/*
 * Stands in for the parts of the laptop a virtual machine lacks, for testing the service: the
 * CPU's temperature sensor, and the performance profiles that hp-wmi offers. hp-wmi itself
 * cannot run there, because it reads the profile from an embedded controller.
 */
#include <linux/hwmon.h>
#include <linux/module.h>
#include <linux/platform_device.h>
#include <linux/platform_profile.h>

static int cpu_temp = 50000;
module_param(cpu_temp, int, 0644);
MODULE_PARM_DESC(cpu_temp, "what the CPU sensor says, in thousandths of a degree");

static enum platform_profile_option current_profile = PLATFORM_PROFILE_BALANCED;

static int profile_probe(void *data, unsigned long *choices)
{
	__set_bit(PLATFORM_PROFILE_LOW_POWER, choices);
	__set_bit(PLATFORM_PROFILE_BALANCED, choices);
	__set_bit(PLATFORM_PROFILE_PERFORMANCE, choices);
	return 0;
}

static int profile_get(struct device *dev, enum platform_profile_option *profile)
{
	*profile = current_profile;
	return 0;
}

static int profile_set(struct device *dev, enum platform_profile_option profile)
{
	current_profile = profile;
	return 0;
}

static const struct platform_profile_ops profile_ops = {
	.probe = profile_probe,
	.profile_get = profile_get,
	.profile_set = profile_set,
};

/* Writing anything here is the user pressing Fn+P. */
static int press_fn_p(const char *value, const struct kernel_param *param)
{
	return platform_profile_cycle();
}

static const struct kernel_param_ops fn_p_ops = { .set = press_fn_p };
module_param_cb(fn_p, &fn_p_ops, NULL, 0200);

static umode_t sensor_visible(const void *data, enum hwmon_sensor_types type, u32 attr, int channel)
{
	return 0444;
}

static int sensor_read(struct device *dev, enum hwmon_sensor_types type, u32 attr, int channel,
		       long *value)
{
	*value = cpu_temp;
	return 0;
}

static const struct hwmon_ops sensor_ops = { .is_visible = sensor_visible, .read = sensor_read };
static const struct hwmon_channel_info * const sensor_info[] = {
	HWMON_CHANNEL_INFO(temp, HWMON_T_INPUT),
	NULL
};
static const struct hwmon_chip_info sensor = { .ops = &sensor_ops, .info = sensor_info };

static struct platform_device *device;

static int __init laptop_init(void)
{
	struct device *part;

	device = platform_device_register_simple("omentest", PLATFORM_DEVID_NONE, NULL, 0);
	if (IS_ERR(device))
		return PTR_ERR(device);
	part = devm_platform_profile_register(&device->dev, "omentest", NULL, &profile_ops);
	if (!IS_ERR(part))
		part = devm_hwmon_device_register_with_info(&device->dev, "k10temp", NULL, &sensor,
							    NULL);
	if (IS_ERR(part)) {
		platform_device_unregister(device);
		return PTR_ERR(part);
	}
	return 0;
}
module_init(laptop_init);

static void __exit laptop_exit(void)
{
	platform_device_unregister(device);
}
module_exit(laptop_exit);

MODULE_DESCRIPTION("Imitates an OMEN 16's sensor and profiles for tests");
MODULE_LICENSE("GPL");
