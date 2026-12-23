# Packs programs that are built already, for Fedora, openSUSE and their relatives:
# "packaging/pack rpm" calls this with the names below.
%{!?top: %{error: run packaging/pack rpm instead}}

Name:           omenhub
Version:        %{version_}
Release:        1
Summary:        Control panel for HP OMEN and Victus laptops
License:        MIT AND GPL-2.0-only
URL:            https://github.com/1hehaq/omenhub
ExclusiveArch:  x86_64

# The window opens these while it runs, so rpm cannot see them in the programs. They have other
# package names on each distribution, but the same names inside.
Requires:       libvulkan.so.1()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libxcb.so.1()(64bit)
Requires:       libfontconfig.so.1()(64bit)
# The kernel module is built on the laptop, and signed there if Secure Boot wants it.
Recommends:     gcc
Recommends:     make
Recommends:     openssl
Recommends:     (kernel-devel-matched if kernel-core)
Recommends:     (kernel-default-devel if kernel-default)

%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none

%description
omenhub does on Linux what OMEN Gaming Hub does on Windows: performance modes, fans, keyboard
lighting, power limits, battery care and the graphics switch, with live readings from the laptop's
own sensors.

%install
make -C %{top} install DESTDIR=%{buildroot} PREFIX=/usr LIBEXEC=/usr/libexec/omenhub INIT=systemd BUILT=%{built}

%files
/usr/bin/omenhub
/usr/bin/omenhubd
/usr/bin/omenctl
/usr/libexec/omenhub
/usr/src/omenhub
/usr/lib/systemd/system/omenhubd.service
/usr/lib/systemd/system/omenhub-module.service
/usr/share/applications/omenhub.desktop
/usr/share/icons/hicolor/scalable/apps/omenhub.svg
/usr/share/metainfo/io.github._1hehaq.omenhub.metainfo.xml
/usr/share/licenses/omenhub
/usr/share/doc/omenhub

%post
[ -d /run/systemd/system ] || exit 0
systemctl daemon-reload || :
if [ $1 -gt 1 ]; then
  systemctl try-restart omenhub-module.service omenhubd.service || :
else
  echo 'Open omenhub and press "Start service", or run: sudo systemctl start omenhubd'
fi

# While the service still exists, so that it hands the fans back to the firmware.
%preun
[ $1 -eq 0 ] || exit 0
[ ! -d /run/systemd/system ] || systemctl disable --now omenhubd.service omenhub-module.service || :
[ ! -d /sys/module/omenhub ] || rmmod omenhub || :

%postun
[ ! -d /run/systemd/system ] || systemctl daemon-reload || :
