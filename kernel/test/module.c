// SPDX-License-Identifier: GPL-2.0-only
/*
 * The only program in the machines that test the module: loads it, checks every attribute, and
 * powers off.
 */
#include "check.h"

static void fans(void)
{
	step("fans: read");
	reads("fan_speed", "2600 2900");
	reads("fan_range", "2000 6200");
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
	takes("fan_control", "2000 3400");
	takes("fan_control", "firmware performance");
	reads("fan_control", "firmware");
	/* These last until the firmware's two minutes are over. */
	reads("fan_speed", "3000 3400");
	step("fans: max without taking them, and back");
	takes("fan_control", "max");
	refuses("fan_control", "3000 3000", EBUSY);
	takes("fan_control", "firmware balanced");
	reads("fan_control", "firmware");
	step("fans: profiles by their other names");
	takes("fan_control", "software cool");
	takes("fan_control", "firmware quiet");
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
	reads("cpu_power_range", "30 60");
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

/* A laptop nobody has tried, whose keyboard has one colour */
static void other(void)
{
	step("what is not certain");
	reads("untested", "fans gpu_boost charge");
	reads("cpu_power_limit", "(missing)");
	reads("cpu_power_range", "(missing)");
	reads("temperatures", "34 39");
	step("one colour");
	reads("zone_colors", "123456");
	reads(LED, "100");
	takes("zone_colors", "ff8000");
	reads("zone_colors", "ff8000");
	refuses("zone_colors", "ff8000 ff8000 ff8000 ff8000", EINVAL);
	takes(LED, "50");
	settles(LED, "50");
	takes(LED, "0");
	settles(LED, "0");
	step("fans without a thermal mode");
	takes("fan_control", "software balanced");
	takes("fan_control", "2500 2600");
	reads("fan_speed", "2500 2600");
	takes("fan_control", "firmware balanced");
	reads("fan_control", "firmware");
	reads("fan_speed", "3000 3000");
}

int main(void)
{
	struct stat st;
	const char *mode;
	int error;

	begin();
	mode = getenv("omentest") ?: "all";

	error = load("/wmi.ko");
	check(!error, "wmi loads%s%s", error ? ": " : "", error ? strerror(error) : "");
	step("load");
	error = load("/omenhub.ko");

	if (!strcmp(mode, "pavilion") || !strcmp(mode, "desktop")) {
		check(error == ENODEV, "this computer is refused: %s", strerror(error));
		check(stat(DIR, &st) != 0, "nothing was created");
	} else if (!strcmp(mode, "other")) {
		check(!error, "omenhub loads%s%s", error ? ": " : "", error ? strerror(error) : "");
		other();
	} else if (!strcmp(mode, "known")) {
		check(!error, "omenhub loads%s%s", error ? ": " : "", error ? strerror(error) : "");
		reads("untested", "charge");
		reads("cpu_power_limit", "(missing)");
		reads("fan_range", "2000 6200");
	} else if (!strcmp(mode, "dark")) {
		check(!error, "loads without lighting%s%s", error ? ": " : "", error ? strerror(error) : "");
		reads("zone_colors", "(missing)");
		reads(LED, "(missing)");
		reads("fan_speed", "2600 2900");
	} else {
		check(!error, "omenhub loads%s%s", error ? ": " : "", error ? strerror(error) : "");
		reads("untested", "");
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
	finish();
	return 0;
}
