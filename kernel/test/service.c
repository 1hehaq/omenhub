// SPDX-License-Identifier: GPL-2.0-only
/*
 * The only program in the machine that tests the service: runs the real omenhubd against the
 * real module on the imitated firmware, talks to it through omenctl, and does to it what
 * happens to a service on a laptop.
 */
#include "check.h"

#include <linux/capability.h>
#include <linux/genetlink.h>
#include <linux/nl80211.h>
#include <grp.h>
#include <net/if.h>
#include <signal.h>
#include <sys/prctl.h>
#include <sys/socket.h>

#define UNIT "/omenhubd.service"
#define PROFILE "/sys/firmware/acpi/platform_profile"
#define CPU_TEMP "/sys/module/laptop/parameters/cpu_temp"
#define FN_P "/sys/module/laptop/parameters/fn_p"
#define CAPACITY "/sys/module/test_power/parameters/battery_capacity"
#define CHARGER "/sys/module/test_power/parameters/ac_online"
#define SETTINGS "/var/lib/omenhub/settings"

/* Starts a program with up to eight words of arguments. */
static pid_t start(const char *command)
{
	static char words[256];
	char *args[10] = { 0 };
	pid_t pid;

	snprintf(words, sizeof(words), "%s", command);
	args[0] = strtok(words, " ");
	for (int i = 1; i < 9; i++)
		args[i] = strtok(NULL, " ");
	fflush(stdout);
	pid = fork();
	if (!pid) {
		execv(args[0], args);
		_exit(127);
	}
	return pid;
}

static int exit_code(pid_t pid)
{
	int status;

	if (waitpid(pid, &status, 0) != pid)
		return -1;
	return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
}

static void does(const char *command)
{
	int code = exit_code(start(command));

	check(!code, "%s%s", command, code ? " failed" : "");
}

/* What a file of the system says. */
static void system_file(const char *path, const char *text)
{
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	ssize_t length = strlen(text);

	check(write(fd, text, length) == length, "%s is written", path);
	close(fd);
}

/* Whether a user who is only in this one group may change something. */
static int may(uid_t user, gid_t group)
{
	pid_t pid;

	fflush(stdout);
	pid = fork();
	if (!pid) {
		if (setgroups(1, &group) || setgid(user) || setuid(user))
			_exit(126);
		execl("/omenctl", "/omenctl", "profile", "balanced", NULL);
		_exit(127);
	}
	return exit_code(pid);
}

/* For what has to be noticed by the service first. */
static void does_within(int milliseconds, const char *command)
{
	int code = exit_code(start(command));

	for (int i = 0; i < milliseconds / 100 && code; i++) {
		usleep(100000);
		code = exit_code(start(command));
	}
	check(!code, "%s%s", command, code ? " failed" : "");
}

static void fails(const char *command)
{
	check(exit_code(start(command)) == 1, "%s is refused", command);
}

/* Gives up all rights but those that systemd leaves to the service. Every program started from here
 * on has no more than these. */
static void keep_only_the_rights_of_the_unit(void)
{
	static const struct { const char *name; int number; } known[] = {
		{ "CAP_KILL", CAP_KILL },
		{ "CAP_NET_ADMIN", CAP_NET_ADMIN },
		{ "CAP_SETGID", CAP_SETGID },
		{ "CAP_SETUID", CAP_SETUID },
	};
	static char unit[8192];
	unsigned long long keep = 0;
	int fd = open(UNIT, O_RDONLY), named = 0, found = 0;
	char *line;

	if (fd < 0 || read(fd, unit, sizeof(unit) - 1) < 0)
		_exit(126);
	close(fd);
	line = strstr(unit, "\nCapabilityBoundingSet=");
	if (!line)
		_exit(126);
	line = strtok(line + strlen("\nCapabilityBoundingSet="), "\n");
	for (char *word = strtok(line, " "); word; word = strtok(NULL, " "), named++)
		for (size_t i = 0; i < sizeof(known) / sizeof(*known); i++)
			if (!strcmp(word, known[i].name)) {
				keep |= 1ull << known[i].number;
				found++;
			}
	if (!named || named != found)
		_exit(126);
	for (int cap = 0; cap <= CAP_LAST_CAP; cap++)
		if (!(keep >> cap & 1))
			prctl(PR_CAPBSET_DROP, cap);
}

static pid_t start_service(void)
{
	struct stat st;
	pid_t pid;

	fflush(stdout);
	pid = fork();
	if (!pid) {
		keep_only_the_rights_of_the_unit();
		execl("/omenhubd", "/omenhubd", NULL);
		_exit(127);
	}
	for (int i = 0; i < 2000 && stat("/run/omenhub/omenhub.sock", &st); i++)
		usleep(1000);
	return pid;
}

static struct nlattr *next(struct nlattr *attribute)
{
	return (void *)((char *)attribute + NLA_ALIGN(attribute->nla_len));
}

static struct nlattr *append(struct nlattr *end, int type, const void *value, int length)
{
	end->nla_type = type;
	end->nla_len = NLA_HDRLEN + length;
	memcpy(end + 1, value, length);
	return next(end);
}

/* Sends what was put together behind the header, and returns the lower half of the number that the
 * answer has under a name, 0 if there is nothing to answer, or -1. */
static int exchange(int fd, char *buffer, size_t size, struct nlattr *end, int type, int command, int wanted)
{
	struct nlmsghdr *head = (void *)buffer;
	struct genlmsghdr *what = NLMSG_DATA(head);
	struct nlattr *attribute = (void *)(what + 1);
	ssize_t length = (char *)end - buffer;

	*what = (struct genlmsghdr) { .cmd = command, .version = 1 };
	*head = (struct nlmsghdr) { .nlmsg_len = length, .nlmsg_type = type,
				    .nlmsg_flags = NLM_F_REQUEST | (wanted ? 0 : NLM_F_ACK) };
	if (send(fd, buffer, length, 0) != length)
		return -1;
	length = recv(fd, buffer, size, 0);
	if (length < (ssize_t)NLMSG_HDRLEN)
		return -1;
	if (head->nlmsg_type == NLMSG_ERROR)
		return ((struct nlmsgerr *)NLMSG_DATA(head))->error ? -1 : 0;
	for (; (char *)attribute < buffer + length && attribute->nla_len >= NLA_HDRLEN; attribute = next(attribute))
		if (attribute->nla_type == wanted)
			return *(__u16 *)(attribute + 1);
	return -1;
}

/* Whether a Wi-Fi adapter sleeps between packets, asked of the kernel itself. Tells it to first, if
 * `state` is not negative. */
static int power_saving(const char *adapter, int state)
{
	static char buffer[8192] __attribute__((aligned(8)));
	struct nlattr *body = (void *)(buffer + NLMSG_LENGTH(GENL_HDRLEN)), *end;
	int fd = socket(AF_NETLINK, SOCK_RAW, NETLINK_GENERIC), family, result = 0;
	__u32 index = if_nametoindex(adapter), wish = state;

	end = append(body, CTRL_ATTR_FAMILY_NAME, "nl80211", 8);
	family = exchange(fd, buffer, sizeof(buffer), end, GENL_ID_CTRL, CTRL_CMD_GETFAMILY, CTRL_ATTR_FAMILY_ID);
	if (state >= 0) {
		end = append(append(body, NL80211_ATTR_IFINDEX, &index, 4), NL80211_ATTR_PS_STATE, &wish, 4);
		result = exchange(fd, buffer, sizeof(buffer), end, family, NL80211_CMD_SET_POWER_SAVE, 0);
	}
	if (!result) {
		end = append(body, NL80211_ATTR_IFINDEX, &index, 4);
		result = exchange(fd, buffer, sizeof(buffer), end, family, NL80211_CMD_GET_POWER_SAVE, NL80211_ATTR_PS_STATE);
	}
	close(fd);
	return result;
}

static void saves_power_within(int milliseconds, int want)
{
	int is = power_saving("wlan0", -1);

	for (int i = 0; i < milliseconds / 10 && is != want; i++) {
		usleep(10000);
		is = power_saving("wlan0", -1);
	}
	check(is == want, "the Wi-Fi adapter %s (%d)", want ? "sleeps between packets" : "stays awake", is);
}

/* Whether a line stands in the stored settings, which are written a second late. */
static void remembers(const char *line)
{
	static char text[4096];
	int found = 0;

	for (int i = 0; i < 300 && !found; i++) {
		int fd = open(SETTINGS, O_RDONLY);
		ssize_t n = fd < 0 ? -1 : read(fd, text, sizeof(text) - 1);

		close(fd);
		text[n < 0 ? 0 : n] = 0;
		found = strstr(text, line) != NULL;
		if (!found)
			usleep(10000);
	}
	check(found, "the settings say \"%s\"", line);
}

/* Really sleeps, as closing the lid would, and wakes up by the clock. */
static void sleep_for(const char *seconds)
{
	int error;

	put("/sys/class/rtc/rtc0/wakealarm", "0");
	error = put("/sys/class/rtc/rtc0/wakealarm", seconds) ?: put("/sys/power/state", "mem");
	check(!error, "the machine slept and woke up%s%s", error ? ": " : "", error ? strerror(error) : "");
}

/* Only while the service is not running, or it would not know. */
static void write_settings(const char *lines)
{
	int fd = open(SETTINGS, O_WRONLY | O_APPEND);
	ssize_t length = strlen(lines);

	check(write(fd, lines, length) == length, "the settings are changed");
	close(fd);
}

int main(void)
{
	char before[64];
	int has_wifi;
	pid_t service;

	begin();
	mount("run", "/run", "tmpfs", 0, "");
	mkdir("/var", 0755);
	mkdir("/var/lib", 0755);
	check(!load("/wmi.ko") && !load("/laptop.ko") && !load("/test_power.ko"), "the laptop is ready");
	put(CAPACITY, "60");
	has_wifi = !access("/mac80211_hwsim.ko", F_OK);

	step("the module arrives while the service runs");
	service = start_service();
	fails("/omenctl fan 3000 3200");
	reads("fan_control", "(missing)");
	check(!load("/omenhub.ko"), "omenhub loads");
	does_within(2000, "/omenctl fan 3000 3200");
	reads("fan_control", "3000 3200");
	reads("fan_speed", "3000 3200");
	does("/omenctl");

	step("who may use it");
	mkdir("/etc", 0755);
	mkdir("/run/systemd", 0755);
	mkdir("/run/systemd/seats", 0755);
	check(may(1000, 1000) == 1, "where nothing is said about users, only root");
	system_file("/etc/group", "root:x:0:\nwheel:x:10:somebody\nusers:x:100:\nomenhub:x:970:\n");
	check(may(1000, 100) == 1, "a user from elsewhere is refused");
	check(may(1000, 10) == 0, "an administrator is let in");
	check(may(1000, 970) == 0, "and so is a member of the group omenhub");
	system_file("/run/systemd/seats/seat0", "IS_SEAT0=1\nACTIVE=2\nACTIVE_UID=1000\nUIDS=1000 1001\n");
	check(may(1000, 100) == 0, "whoever sits at the laptop is let in");
	check(may(1001, 100) == 1, "but not who is logged in behind");

	step("wishes that are not safe");
	fails("/omenctl fan 1000");
	fails("/omenctl fan 0 0");
	fails("/omenctl cpu 90");
	reads("fan_control", "3000 3200");

	step("heat");
	put(CPU_TEMP, "88000");
	settles_within(4000, "fan_control", "4500 4500");
	put(CPU_TEMP, "50000");
	/* Once it is known to be cool, a new wish is followed at once. */
	usleep(2500000);
	does("/omenctl fan 3100 3200");
	reads("fan_control", "3100 3200");

	step("profiles");
	does("/omenctl profile performance");
	reads(PROFILE, "performance");
	settles("fan_control", "firmware");
	does("/omenctl cpu 55");
	reads("cpu_power_limit", "55");
	does("/omenctl gpu base");
	reads("gpu_power", "0 0");
	takes(PROFILE, "balanced");
	settles_within(1000, "fan_control", "3100 3200");
	settles_within(1000, "cpu_power_limit", "0");
	put(FN_P, "1");
	reads(PROFILE, "performance");
	settles_within(1000, "cpu_power_limit", "55");
	takes(PROFILE, "balanced");
	settles_within(1000, "fan_control", "3100 3200");

	step("keyboard");
	does("/omenctl light static FF0000 00FF00 0000FF 102030");
	reads("zone_colors", "102030 0000ff ff0000 00ff00");
	settles(LED, "100");
	/* A brightness key does this. */
	takes(LED, "40");
	remembers("light.brightness = 40");
	does("/omenctl light wave");
	snprintf(before, sizeof(before), "%s", get("zone_colors"));
	usleep(300000);
	check(strcmp(before, get("zone_colors")) != 0, "the wave moves");
	does("/omenctl light static 405060");

	step("battery");
	does("/omenctl charge 80");
	reads("charge_mode", "auto");
	takes(CAPACITY, "81");
	settles_within(2000, "charge_mode", "inhibit");
	takes(CAPACITY, "70");
	settles_within(2000, "charge_mode", "auto");
	takes(CAPACITY, "90");
	settles_within(2000, "charge_mode", "inhibit");

	step("Wi-Fi");
	if (has_wifi) {
		check(!load("/rfkill.ko") && !load("/cfg80211.ko") && !load("/libarc4.ko") && !load("/mac80211.ko") &&
		      !load("/mac80211_hwsim.ko"), "there is an adapter");
		check(power_saving("wlan0", 1) == 1, "which can sleep between packets");
		does("/omenctl wifi-saving off");
		saves_power_within(1000, 0);
		/* As NetworkManager does with every new connection. */
		check(power_saving("wlan0", 1) == 1, "somebody else sets it");
		saves_power_within(3000, 0);
		does("/omenctl wifi-saving system");
		saves_power_within(1000, 1);
		check(!power_saving("wlan0", 0), "and that is left alone");
		usleep(1500000);
		saves_power_within(0, 0);
		does("/omenctl wifi-saving on");
		saves_power_within(1000, 1);
	} else {
		printf("# left out: this kernel has no pretended adapter\n");
	}

	step("sleep");
	sleep_for("+2");
	settles_within(2000, "fan_control", "3100 3200");
	reads("zone_colors", "405060 405060 405060 405060");

	step("the module leaves and comes back");
	check(!unload("omenhub"), "omenhub unloads under the service");
	usleep(1200000);
	does("/omenctl");
	check(!load("/omenhub.ko"), "omenhub loads again");
	settles_within(2000, "fan_control", "3100 3200");

	step("the service dies");
	kill(service, SIGKILL);
	check(exit_code(service) == -1, "it is dead");
	reads("fan_control", "3100 3200");
	does("/omenhubd --release");
	reads("fan_control", "firmware");
	reads("charge_mode", "auto");
	reads("gpu_power", "0 1");
	write_settings("auto.ac = performance\nauto.battery = eco\n");

	step("and is started again");
	/* By now the system has connected anew, and set the adapter as it likes. */
	if (has_wifi)
		check(!power_saving("wlan0", 0), "the adapter is as the system wants it");
	service = start_service();
	settles_within(2000, "fan_control", "3100 3200");
	settles_within(2000, "charge_mode", "inhibit");
	if (has_wifi)
		saves_power_within(1000, 1);
	does("/omenctl profile performance");
	settles_within(1000, "cpu_power_limit", "55");
	reads("gpu_power", "0 0");

	step("the charger is pulled out and plugged in");
	takes(CHARGER, "off");
	settles_within(1000, PROFILE, "low-power");
	/* A desktop with a profile of its own for each power source sets it a moment later. */
	usleep(300000);
	takes(PROFILE, "balanced");
	settles_within(1000, PROFILE, "low-power");
	/* But what insists has its way. */
	takes(PROFILE, "balanced");
	usleep(300000);
	reads(PROFILE, "balanced");
	takes(CHARGER, "on");
	settles_within(1000, PROFILE, "performance");
	/* And so does a person at once. */
	does("/omenctl profile eco");
	usleep(300000);
	reads(PROFILE, "low-power");
	does("/omenctl profile performance");
	settles_within(1000, "cpu_power_limit", "55");

	step("the service is stopped");
	kill(service, SIGTERM);
	check(exit_code(service) == 0, "it ends cleanly");
	reads("fan_control", "firmware");
	reads("charge_mode", "auto");
	reads("cpu_power_limit", "0");
	if (has_wifi)
		saves_power_within(0, 0);
	/* hp-wmi does not start with the switches of no profile. */
	reads("gpu_power", "1 1");
	finish();
	return 0;
}
