# Builds and installs omenhub. The package uses the same rules with DESTDIR.
PREFIX ?= /usr
UNITS ?= $(PREFIX)/lib/systemd/system
CARGO ?= cargo

BIN = $(DESTDIR)$(PREFIX)/bin
LIB = $(DESTDIR)$(PREFIX)/lib/omenhub
SOURCE = $(DESTDIR)$(PREFIX)/src/omenhub
SHARE = $(DESTDIR)$(PREFIX)/share
PROGRAMS = omenhub omenhubd omenctl
SERVICES = omenhubd.service omenhub-module.service

.PHONY: all check check-rust check-packaging check-kernel install uninstall clean

all:
	$(CARGO) build --release --locked

# Everything that can be checked without touching the laptop. The kernel module has more tests,
# in a virtual machine: make -C kernel test
check: check-rust check-packaging check-kernel

check-rust:
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings
	$(CARGO) test --workspace --locked

check-packaging:
	packaging/test-load-module
	desktop-file-validate packaging/omenhub.desktop

check-kernel:
	$(MAKE) -C kernel check

install:
	install -D -m 755 -t $(BIN) $(PROGRAMS:%=target/release/%)
	install -D -m 755 -t $(LIB) packaging/load-module
	install -D -m 644 -t $(DESTDIR)$(UNITS) $(SERVICES:%=packaging/%)
	install -D -m 644 -t $(SOURCE) kernel/omenhub.c kernel/Makefile
	install -D -m 644 -t $(SHARE)/applications packaging/omenhub.desktop
	install -D -m 644 crates/omenhub/assets/omen.svg $(SHARE)/icons/hicolor/scalable/apps/omenhub.svg
	install -D -m 644 -t $(SHARE)/doc/omenhub README.md $(wildcard docs/*.md)
	install -D -m 644 -t $(SHARE)/licenses/omenhub LICENSE

# Leaves /var/lib/omenhub, where the settings are.
uninstall:
ifeq ($(DESTDIR),)
	-systemctl disable --now $(SERVICES)
	-rmmod omenhub
endif
	rm -f $(PROGRAMS:%=$(BIN)/%) $(SERVICES:%=$(DESTDIR)$(UNITS)/%)
	rm -f $(SHARE)/applications/omenhub.desktop $(SHARE)/icons/hicolor/scalable/apps/omenhub.svg
	rm -f $(SOURCE)/omenhub.c $(SOURCE)/Makefile $(LIB)/load-module $(SHARE)/licenses/omenhub/LICENSE
	rm -f $(SHARE)/doc/omenhub/*.md
	-rmdir $(SOURCE) $(LIB) $(SHARE)/licenses/omenhub $(SHARE)/doc/omenhub

clean:
	$(CARGO) clean
	$(MAKE) -C kernel clean
