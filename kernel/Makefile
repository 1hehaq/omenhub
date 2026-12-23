# SPDX-License-Identifier: GPL-2.0-only
obj-m := omenhub.o

KERNEL ?= $(shell uname -r)
KDIR ?= /usr/lib/modules/$(KERNEL)/build

.PHONY: all check test clean

all:
	$(MAKE) -C $(KDIR) M=$(CURDIR) modules

# Every warning the kernel's own build can give, and its style checker.
check:
	$(MAKE) -C $(KDIR) M=$(CURDIR) W=1 KCFLAGS=-Werror modules
	$(KDIR)/scripts/checkpatch.pl --no-tree --strict --terse --file omenhub.c

# Boots this kernel in QEMU with an emulated 8BCD firmware. Touches nothing on this machine.
test: all
	KERNEL=$(KERNEL) test/run.sh

clean:
	$(MAKE) -C $(KDIR) M=$(CURDIR) clean
