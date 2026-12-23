# SPDX-License-Identifier: GPL-2.0-only
obj-m := omenhub.o

KERNEL ?= $(shell uname -r)
KDIR ?= /lib/modules/$(KERNEL)/build

# The kernel tells what it was built with, such as gcc-12 where plain gcc is 11 and lacks some of its
# options. If that is here, it is taken.
OWN_CC = $(shell sed -n 's/^CONFIG_CC_VERSION_TEXT="\([^ "]*gcc[^ "]*\) .*/\1/p' $(KDIR)/.config 2>/dev/null)
WITH = $(if $(shell command -v "$(OWN_CC)" 2>/dev/null),CC=$(OWN_CC))

.PHONY: all check test clean

all:
	$(MAKE) -C $(KDIR) M=$(CURDIR) $(WITH) modules

# Every warning the kernel's own build can give, and its style checker.
check:
	$(MAKE) -C $(KDIR) M=$(CURDIR) $(WITH) W=1 KCFLAGS=-Werror modules
	$(KDIR)/scripts/checkpatch.pl --no-tree --strict --terse --file omenhub.c

# Boots this kernel in QEMU with an emulated OMEN firmware. Touches nothing on this machine.
test: all
	KERNEL=$(KERNEL) test/run.sh

clean:
	$(MAKE) -C $(KDIR) M=$(CURDIR) clean
