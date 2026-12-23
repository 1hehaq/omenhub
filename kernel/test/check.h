/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * What the programs in the test machines share: steps, checks and ways to get at attributes.
 * Results go to the console as "ok" and "not ok" lines; step names go to the firmware's debug
 * port as well, so each request there can be matched to what caused it.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/io.h>
#include <sys/mount.h>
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

/* For values that something else changes a moment later. */
static void settles_within(int milliseconds, const char *file, const char *want)
{
	for (int i = 0; i < milliseconds && strcmp(get(file), want); i++)
		usleep(1000);
	reads(file, want);
}

/* The LED core applies a brightness from a work queue, a moment after the write returned. */
static void settles(const char *file, const char *want)
{
	settles_within(100, file, want);
}

static void takes(const char *file, const char *value)
{
	int error = put(file, value);

	check(!error, "%s takes \"%s\"%s%s", file, value, error ? ": " : "", error ? strerror(error) : "");
}

static void __attribute__((unused)) refuses(const char *file, const char *value, int want)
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

static int __attribute__((unused)) unload(const char *name)
{
	return syscall(SYS_delete_module, name, O_NONBLOCK) ? errno : 0;
}

static void begin(void)
{
	mkdir("/proc", 0755);
	mkdir("/sys", 0755);
	mount("proc", "/proc", "proc", 0, "");
	mount("sysfs", "/sys", "sysfs", 0, "");
	setvbuf(stdout, NULL, _IOLBF, 0);
	if (ioperm(0x5f0, 5, 1))
		perror("ioperm");
}

/* Ends the machine through QEMU's exit port, which works in any state the kernel is in. */
static void finish(void)
{
	printf("# done, %d failed\n", failed);
	tcdrain(STDOUT_FILENO);
	usleep(50000);
	outb(0, 0x5f4);
	for (;;)
		pause();
}
