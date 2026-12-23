// SPDX-License-Identifier: GPL-2.0-only
/*
 * The only program in the machine that tests the service: runs the real omenhubd against the
 * real module on the imitated firmware, talks to it through omenctl, and does to it what
 * happens to a service on a laptop.
 */
#include "check.h"

#include <signal.h>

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

static void fails(const char *command)
{
	check(exit_code(start(command)) == 1, "%s is refused", command);
}

static pid_t start_service(void)
{
	pid_t pid = start("/omenhubd");
	struct stat st;

	for (int i = 0; i < 2000 && stat("/run/omenhub/omenhub.sock", &st); i++)
		usleep(1000);
	return pid;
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
	pid_t service;

	begin();
	mount("run", "/run", "tmpfs", 0, "");
	mkdir("/var", 0755);
	mkdir("/var/lib", 0755);
	check(!load("/wmi.ko") && !load("/laptop.ko") && !load("/test_power.ko"), "the laptop is ready");
	put(CAPACITY, "60");

	step("the module arrives while the service runs");
	service = start_service();
	does("/omenctl fan 3000 3200");
	reads("fan_control", "(missing)");
	check(!load("/omenhub.ko"), "omenhub loads");
	settles_within(2000, "fan_control", "3000 3200");
	reads("fan_speed", "3000 3200");
	does("/omenctl");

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
	service = start_service();
	settles_within(2000, "fan_control", "3100 3200");
	settles_within(2000, "charge_mode", "inhibit");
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
	/* hp-wmi does not start with the switches of no profile. */
	reads("gpu_power", "1 1");
	finish();
	return 0;
}
