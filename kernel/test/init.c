// SPDX-License-Identifier: GPL-2.0-only
/*
 * The only program in the test machine. Loads the module, checks every attribute, and powers
 * off. Results go to the console as "ok" and "not ok" lines; step names go to the firmware's
 * debug port as well, so each request there can be matched to what caused it.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/io.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#define DIR "/sys/devices/platform/omenhub/"
#define LED "/sys/class/leds/omenhub::kbd_backlight/brightness"

static int failed;

static void step(const char *name)
{
	printf("# %s\n", name);
	for (const char *c = "\n["; *c; c++)
		outb(*c, 0x5f0);
	for (const char *c = name; *c; c++)
		outb(*c, 0x5f0);
	for (const char *c = "]\n"; *c; c++)
		outb(*c, 0x5f0);
}

static void check(int ok, const char *format, ...)
{
	va_list args;

	va_start(args, format);
	printf("%s ", ok ? "ok" : "not ok");
	vprintf(format, args);
	printf("\n");
	va_end(args);
	failed += !ok;
}

static const char *path(const char *file)
{
	static char full[128];

	if (*file == '/')
		return file;
	snprintf(full, sizeof(full), DIR "%s", file);
	return full;
}

/* Writes and returns 0 or the error number. */
static int put(const char *file, const char *value)
{
	int fd = open(path(file), O_WRONLY), error;

	if (fd < 0)
		return errno;
	error = write(fd, value, strlen(value)) < 0 ? errno : 0;
	close(fd);
	return error;
}

static const char *get(const char *file)
{
	static char value[256];
	int fd = open(path(file), O_RDONLY);
	ssize_t n;

	if (fd < 0)
		return "(missing)";
	n = read(fd, value, sizeof(value) - 1);
	close(fd);
	if (n < 0)
		return "(error)";
	value[n] = 0;
	value[strcspn(value, "\n")] = 0;
	return value;
}

static void reads(const char *file, const char *want)
{
	const char *is = get(file);

	check(!strcmp(is, want), "%s reads \"%s\"%s%s", file, want, strcmp(is, want) ? ", not " : "",
	      strcmp(is, want) ? is : "");
}

/* The LED core applies a brightness from a work queue, a moment after the write returned. */
static void settles(const char *file, const char *want)
{
	for (int i = 0; i < 100 && strcmp(get(file), want); i++)
		usleep(1000);
	reads(file, want);
}

static void takes(const char *file, const char *value)
{
	int error = put(file, value);

	check(!error, "%s takes \"%s\"%s%s", file, value, error ? ": " : "", error ? strerror(error) : "");
}

static void refuses(const char *file, const char *value, int want)
{
	int error = put(file, value);

	check(error == want, "%s refuses \"%s\" with %s%s%s", file, value, strerror(want),
	      error == want ? "" : ", not ", error == want ? "" : strerror(error));
}

static int load(const char *module)
{
	int fd = open(module, O_RDONLY | O_CLOEXEC);
	int error = syscall(SYS_finit_module, fd, "", 0) ? errno : 0;

	close(fd);
	return error;
}

static int unload(const char *name)
{
	return syscall(SYS_delete_module, name, O_NONBLOCK) ? errno : 0;
}

static void fans(void)
{
	step("fans: read");
	reads("fan_speed", "2600 2900");
	reads("fan_control", "firmware");
	step("fans: speeds need the fans to be taken");
	refuses("fan_control", "3000 3200", EBUSY);
	step("fans: take");
	takes("fan_control", "software balanced");
	reads("fan_control", "software");
	step("fans: speeds");
	takes("fan_control", "3000 3250");
	reads("fan_control", "3000 3300");
	reads("fan_speed", "3000 3300");
	takes("fan_control", "2000 6200\n");
	reads("fan_speed", "2000 6200");
	step("fans: refused");
	static const char * const bad[] = {
		"0 0", "0 3000", "3000 0", "1999 3000", "3000 6201", "3000", "3000 3000 3000", " ", "\n", "fast",
		"-3000 3000", "3000 -1", "99999999999 3000", "3000  3000", "3000,3000", "0x0 3000", "software",
		"software turbo", "firmware", "max max", "2000 2000 and a line that is far longer than any request",
	};
	for (size_t i = 0; i < sizeof(bad) / sizeof(*bad); i++)
		check(put("fan_control", bad[i]) != 0, "fan_control refuses bad line %zu", i);
	reads("fan_speed", "2000 6200");
	step("fans: max");
	takes("fan_control", "max");
	reads("fan_control", "max");
	step("fans: from max to speeds");
	takes("fan_control", "4000 4000");
	reads("fan_speed", "4000 4000");
	step("fans: give back from a low speed");
	takes("fan_control", "2000 2100");
	takes("fan_control", "firmware performance");
	reads("fan_control", "firmware");
	reads("fan_speed", "2600 2900");
	step("fans: max without taking them, and back");
	takes("fan_control", "max");
	refuses("fan_control", "3000 3000", EBUSY);
	takes("fan_control", "firmware balanced");
	reads("fan_control", "firmware");
}

static void keyboard(void)
{
	step("keyboard: read");
	reads("zone_colors", "fafa0f 0ffa84 ff0000 ffffff");
	reads(LED, "100");
	step("keyboard: colours");
	takes("zone_colors", "FF0000 00ff00 0000FF 64c832");
	reads("zone_colors", "ff0000 00ff00 0000ff 64c832");
	step("keyboard: refused");
	static const char * const bad[] = {
		"\n", "FF0000", "FF0000 00FF00 0000FF", "FF0000 00FF00 0000FF FFFFFF FFFFFF", "GG0000 000000 000000 000000",
		"FF0000 00FF00 0000FF FFFFF", "FF000000 0FF00 0000FF FFFFFF", "FF0000,00FF00,0000FF,FFFFFF",
	};
	for (size_t i = 0; i < sizeof(bad) / sizeof(*bad); i++)
		check(put("zone_colors", bad[i]) == EINVAL, "zone_colors refuses bad line %zu", i);
	reads("zone_colors", "ff0000 00ff00 0000ff 64c832");
	step("keyboard: half as bright");
	takes(LED, "50");
	settles(LED, "50");
	reads("zone_colors", "ff0000 00ff00 0000ff 64c832");
	step("keyboard: off");
	takes(LED, "0");
	settles(LED, "0");
	step("keyboard: on again");
	takes(LED, "100");
	settles(LED, "100");
}

static void power(void)
{
	step("cpu: limits");
	reads("cpu_power_limit", "0");
	takes("cpu_power_limit", "30");
	takes("cpu_power_limit", "60");
	reads("cpu_power_limit", "60");
	step("cpu: refused");
	refuses("cpu_power_limit", "29", EINVAL);
	refuses("cpu_power_limit", "61", EINVAL);
	refuses("cpu_power_limit", "255", EINVAL);
	refuses("cpu_power_limit", "300", ERANGE);
	refuses("cpu_power_limit", "-1", EINVAL);
	refuses("cpu_power_limit", "x", EINVAL);
	reads("cpu_power_limit", "60");
	step("cpu: default");
	takes("cpu_power_limit", "0");
	step("gpu: switches");
	reads("gpu_power", "0 1");
	takes("gpu_power", "1 1");
	reads("gpu_power", "1 1");
	takes("gpu_power", "0 0");
	step("gpu: refused");
	refuses("gpu_power", "2 0", EINVAL);
	refuses("gpu_power", "1", EINVAL);
	refuses("gpu_power", "1 1 1", EINVAL);
	step("battery: switch");
	reads("charge_mode", "auto");
	takes("charge_mode", "inhibit");
	reads("charge_mode", "inhibit");
	takes("charge_mode", "auto\n");
	reads("charge_mode", "auto");
	step("battery: refused");
	refuses("charge_mode", "discharge", EINVAL);
	refuses("charge_mode", "ship", EINVAL);
	refuses("charge_mode", "0x0600", EINVAL);
	refuses("charge_mode", "\n", EINVAL);
	step("sensors");
	reads("temperatures", "34 39");
}

/* Many programs at once, for two seconds. */
static void stress(void)
{
	step("stress");
	takes("fan_control", "software balanced");
	for (int child = 0; child < 8; child++) {
		if (fork())
			continue;
		time_t end = time(NULL) + 2;
		int calls = 0, error = 0, what = 0;

		srand(child);
		for (; time(NULL) < end && !error; calls++) {
			switch (what = rand() % 6) {
			case 0:
				error = put("zone_colors", child % 2 ? "FF0000 FF0000 FF0000 FF0000" :
					    "00FF00 00FF00 00FF00 00FF00");
				break;
			case 1: error = !strcmp(get("fan_speed"), "(error)"); break;
			case 2: error = put("fan_control", "software balanced"); break;
			case 3: error = put("fan_control", "3000 3000"); break;
			case 4: error = put("cpu_power_limit", "45"); break;
			case 5: error = !strcmp(get(LED), "(error)"); break;
			}
		}
		if (error)
			printf("# program %d: operation %d failed after %d: %s\n", child, what, calls,
			       strerror(error));
		_exit(error || calls < 10);
	}
	int status, errors = 0;

	while (wait(&status) > 0)
		errors += !WIFEXITED(status) || WEXITSTATUS(status);
	check(!errors, "eight programs at once, %d of them saw an error", errors);
	takes("fan_control", "firmware balanced");
}

static void sleeping(void)
{
	int error;

	step("sleep: take the fans first");
	takes("fan_control", "software performance");
	takes("fan_control", "2000 2000");
	/* Runs every driver's suspend and resume without really sleeping. */
	if (put("/sys/power/pm_test", "devices")) {
		printf("# this kernel cannot rehearse sleeping\n");
		return;
	}
	put("/sys/module/suspend/parameters/pm_test_delay", "1");
	step("sleep: now");
	error = put("/sys/power/state", "freeze");
	check(!error, "the machine slept and woke up%s%s", error ? ": " : "", error ? strerror(error) : "");
	step("sleep: awake");
	reads("fan_control", "firmware");
}

int main(void)
{
	struct stat st;
	const char *mode;
	int error;

	mkdir("/proc", 0755);
	mkdir("/sys", 0755);
	mount("proc", "/proc", "proc", 0, "");
	mount("sysfs", "/sys", "sysfs", 0, "");
	setvbuf(stdout, NULL, _IOLBF, 0);
	if (ioperm(0x5f0, 1, 1))
		perror("ioperm");
	mode = getenv("omentest") ?: "all";

	error = load("/wmi.ko");
	check(!error, "wmi loads%s%s", error ? ": " : "", error ? strerror(error) : "");
	step("load");
	error = load("/omenhub.ko");

	if (!strcmp(mode, "board")) {
		check(error == ENODEV, "another board is refused: %s", strerror(error));
		check(stat(DIR, &st) != 0, "nothing was created");
	} else if (!strcmp(mode, "dark")) {
		check(!error, "loads without lighting%s%s", error ? ": " : "", error ? strerror(error) : "");
		reads("zone_colors", "(missing)");
		reads(LED, "(missing)");
		reads("fan_speed", "2600 2900");
	} else {
		check(!error, "omenhub loads%s%s", error ? ": " : "", error ? strerror(error) : "");
		fans();
		keyboard();
		power();
		stress();
		sleeping();
		step("unload with the fans taken");
		takes("fan_control", "software performance");
		takes("fan_control", "2000 2000");
		error = unload("omenhub");
		check(!error, "omenhub unloads%s%s", error ? ": " : "", error ? strerror(error) : "");
		check(stat(DIR, &st) != 0, "nothing is left behind");
		step("load again");
		error = load("/omenhub.ko");
		check(!error, "omenhub loads again%s%s", error ? ": " : "", error ? strerror(error) : "");
		reads("fan_control", "firmware");
	}
	printf("# done, %d failed\n", failed);
	/* Let the console finish, or the kernel's own last words land in the middle of ours. */
	tcdrain(STDOUT_FILENO);
	usleep(50000);
	reboot(RB_POWER_OFF);
	return 0;
}
