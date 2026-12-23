# Builds and installs omenhub. Packages use the same rules, with DESTDIR.
#
#   make                       builds the programs
#   sudo make install          into /usr/local
#   sudo make uninstall
#
# Where things go, for those who want them elsewhere:
PREFIX ?= /usr/local
LIBEXEC ?= $(PREFIX)/libexec/omenhub
UNITS ?= $(PREFIX)/lib/systemd/system
# What starts the services of this system: systemd, openrc or runit. A package has to say so.
INIT ?= $(or $(if $(DESTDIR),systemd),$(RUNNING),systemd)
# Others have a folder /run/systemd as well, for logind.
RUN ?= /run
RUNNING = $(patsubst system,systemd,$(notdir $(firstword $(wildcard $(RUN)/systemd/system $(RUN)/openrc $(RUN)/runit))))
CARGO ?= cargo
# The archive for download brings the programs along.
BUILT ?= $(if $(wildcard bin/omenhubd),bin,target/release)

BIN = $(DESTDIR)$(PREFIX)/bin
LIB = $(DESTDIR)$(LIBEXEC)
SOURCE = $(DESTDIR)$(PREFIX)/src/omenhub
SHARE = $(DESTDIR)$(PREFIX)/share
PROGRAMS = omenhub omenhubd omenctl
SERVICES = omenhubd.service omenhub-module.service
METAINFO = io.github._1hehaq.omenhub.metainfo.xml
# Those of all parts that the programs are made of want to be passed on with them.
LICENSES = LICENSE kernel/LICENSE $(shell find rune -name '*LICENSE*' -o -name '*NOTICES*')

# The files name the places of a package. $(call place,<mode>,<file>,<to>) puts in the ones chosen here.
PLACES = -e 's!/usr/lib/omenhub!$(LIBEXEC)!g' -e 's!/usr/\(bin\|src\|share\)/!$(PREFIX)/\1/!g'
place = install -d $(dir $(3)) && sed $(PLACES) $(2) >$(3) && chmod $(1) $(3)

.PHONY: all check check-rust check-packaging check-kernel install install-systemd install-openrc install-runit uninstall clean

all:
ifneq ($(BUILT),bin)
	$(CARGO) build --release --locked
endif

# Everything that can be checked without touching the laptop. The kernel module has more tests,
# in a virtual machine: make -C kernel test
check: check-rust check-packaging check-kernel

check-rust:
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings
	$(CARGO) test --workspace --locked

check-packaging:
	packaging/test-load-module
	packaging/test-install
	desktop-file-validate packaging/omenhub.desktop
	appstreamcli validate --no-net packaging/$(METAINFO)

check-kernel:
	$(MAKE) -C kernel check

install: install-$(INIT)
	install -d $(BIN) $(SOURCE) $(SHARE)/applications $(SHARE)/metainfo $(SHARE)/icons/hicolor/scalable/apps
	install -d $(SHARE)/doc/omenhub
	install -m 755 $(PROGRAMS:%=$(BUILT)/%) $(BIN)
	install -m 644 kernel/omenhub.c kernel/Makefile $(SOURCE)
	install -m 644 packaging/omenhub.desktop $(SHARE)/applications
	install -m 644 packaging/$(METAINFO) $(SHARE)/metainfo
	install -m 644 crates/omenhub/assets/omen.svg $(SHARE)/icons/hicolor/scalable/apps/omenhub.svg
	install -m 644 README.md CHANGELOG.md $(wildcard docs/*.md) $(SHARE)/doc/omenhub
	$(foreach file,$(LICENSES),install -D -m 644 $(file) $(SHARE)/licenses/omenhub/$(file) &&) true
	$(call place,755,packaging/load-module,$(LIB)/load-module)

install-systemd:
	$(foreach unit,$(SERVICES),$(call place,644,packaging/$(unit),$(DESTDIR)$(UNITS)/$(unit)) &&) true
ifeq ($(DESTDIR),)
	-systemctl daemon-reload
endif

install-openrc:
	$(call place,755,packaging/omenhubd.openrc,$(DESTDIR)/etc/init.d/omenhubd)

install-runit:
	$(foreach script,run finish,$(call place,755,packaging/runit/$(script),$(DESTDIR)/etc/sv/omenhubd/$(script)) &&) true

# Leaves /var/lib/omenhub, where the settings are.
uninstall:
ifeq ($(DESTDIR),)
ifeq ($(INIT),systemd)
	-systemctl disable --now $(SERVICES)
else ifeq ($(INIT),openrc)
	-rc-service omenhubd stop
	-rc-update del omenhubd
else
	-rm -f /var/service/omenhubd && sleep 7
endif
	-rmmod omenhub
endif
	rm -f $(PROGRAMS:%=$(BIN)/%) $(SERVICES:%=$(DESTDIR)$(UNITS)/%) $(DESTDIR)/etc/init.d/omenhubd
	rm -f $(SHARE)/applications/omenhub.desktop $(SHARE)/metainfo/$(METAINFO) $(SHARE)/icons/hicolor/scalable/apps/omenhub.svg
	rm -rf $(SOURCE) $(LIB) $(SHARE)/licenses/omenhub $(SHARE)/doc/omenhub $(DESTDIR)/etc/sv/omenhubd

clean:
	$(CARGO) clean
	$(MAKE) -C kernel clean
