#!/usr/bin/env bash
# Boots the kernel in QEMU with an emulated firmware. These machines test the module, and the
# last one the service on top of it. All run side by side.
#   all       board 8BCD
#   dark      the same without a keyboard light
#   known     an OMEN whose fans hp-wmi drives with the same commands
#   other     an OMEN nobody has tried, with a one-colour keyboard
#   pavilion  another laptop by HP, which the module leaves alone
#   desktop   an OMEN that is no laptop, which it leaves alone, too
#   service   board 8BCD with the service
# Needs qemu, iasl, gcc, cpio and cargo; changes nothing on this machine.
#
# Usage: run.sh [MACHINE]...    only these machines
# KEEP=<directory> saves what the machines printed.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
kernel=${KERNEL:-$(uname -r)}
modules=/usr/lib/modules/$kernel
iasl=${IASL:-iasl}
chosen=("$@")
((${#chosen[@]})) || chosen=(all dark known other pavilion desktop service)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# ---- what goes into the machines ----

build_service() {
  local target=x86_64-unknown-linux-gnu
  cd "$here/../.."
  cargo build --quiet --release --package omenhubd --target "$target" --target-dir target/static \
    --config "target.$target.rustflags=['-C', 'target-feature=+crt-static']" 2>&1 | grep -v '^warning: \|^$' >&2 || true
  cp "target/static/$target/release/"{omenhubd,omenctl} "$work/service/"
}
build_laptop() {
  mkdir "$work/laptop"
  cp "$here/laptop.c" "$work/laptop/"
  echo 'obj-m := laptop.o' >"$work/laptop/Makefile"
  make -s -C "$modules/build" "M=$work/laptop" modules
  cp "$work/laptop/laptop.ko" "$work/service/"
}
mkdir "$work/module" "$work/service"
build_service & service=$!
build_laptop & laptop=$!
for name in module service; do
  gcc -static -O1 -Wall -Wextra -o "$work/$name/init" "$here/$name.c"
  zstd -dqf "$modules/kernel/drivers/platform/wmi/wmi.ko.zst" -o "$work/$name/wmi.ko"
  cp "$here/../omenhub.ko" "$work/$name/"
done
zstd -dqf "$modules/kernel/drivers/power/supply/test_power.ko.zst" -o "$work/service/test_power.ko"
# A Wi-Fi adapter made of nothing, and all that it needs. Not every kernel comes with one.
if [[ -e $modules/kernel/drivers/net/wireless/virtual/mac80211_hwsim.ko.zst ]]; then
  for driver in net/rfkill/rfkill net/wireless/cfg80211 lib/crypto/libarc4 net/mac80211/mac80211 drivers/net/wireless/virtual/mac80211_hwsim; do
    zstd -dqf "$modules/kernel/$driver.ko.zst" -o "$work/service/${driver##*/}.ko"
  done
fi
cp "$here/../../packaging/omenhubd.service" "$work/service/"
wait "$service"
wait "$laptop"
mkdir "$work/service/run"
for name in module service; do
  (cd "$work/$name" && find . | cpio -o -H newc --quiet) >"$work/$name.initramfs"
done

"$iasl" -p "$work/full" "$here/firmware.asl" >"$work/iasl.log" 2>&1 || { cat "$work/iasl.log"; exit 1; }
"$iasl" -D NO_LIGHTING -p "$work/dark" "$here/firmware.asl" >/dev/null 2>&1
"$iasl" -D ONE_ZONE -p "$work/single" "$here/firmware.asl" >/dev/null 2>&1

# The chassis as the BIOS describes it: a notebook or a tower. QEMU has no option for that.
printf '\x03\x0d\x00\x03\x01\x0a\x00\x00\x00\x03\x03\x03\x03HP\0\0' >"$work/notebook.smbios"
printf '\x03\x0d\x00\x03\x01\x07\x00\x00\x00\x03\x03\x03\x03HP\0\0' >"$work/tower.smbios"

# ---- the machines ----

accel=(-accel tcg)
[[ -w /dev/kvm ]] && accel=(-accel kvm -cpu host)

# boot <name> <initramfs> <firmware> <board> <product> [chassis]
boot() {
  local code=0
  timeout 55 qemu-system-x86_64 -machine q35 "${accel[@]}" -smp 4 -m 384 -nodefaults -no-reboot -display none \
    -kernel "$modules/vmlinuz" -initrd "$work/$2.initramfs" \
    -append "console=ttyS0 quiet loglevel=5 panic=-1 no_console_suspend omentest=$1" \
    -acpitable "file=$work/$3.aml" \
    -smbios "type=1,manufacturer=HP,product=$5" -smbios "type=2,manufacturer=HP,product=$4" \
    -smbios "file=$work/${6:-notebook}.smbios" \
    -serial "file:$work/$1.log" \
    -chardev "file,id=firmware,path=$work/$1.requests" -device isa-debugcon,iobase=0x5f0,chardev=firmware \
    -device isa-debug-exit,iobase=0x5f4 \
    </dev/null >"$work/$1.qemu" 2>&1 || code=$?
  # What the exit port says when the machine is done.
  ((code == 1)) || echo "machine \"$1\" did not end by itself" >>"$work/$1.log"
}
for name in "${chosen[@]}"; do
  case $name in
    all) boot all module full 8BCD "OMEN by HP Gaming Laptop 16-xd0xxx" & ;;
    dark) boot dark module dark 8BCD "OMEN by HP Gaming Laptop 16-xd0xxx" & ;;
    known) boot known module full 8A44 "OMEN by HP Laptop" & ;;
    other) boot other module single 8A15 "OMEN by HP Laptop" & ;;
    pavilion) boot pavilion module full 8A1F "HP Pavilion Laptop" & ;;
    desktop) boot desktop module full 8A2C "OMEN by HP Gaming Desktop" tower & ;;
    service) boot service service full 8BCD "OMEN by HP Gaming Laptop 16-xd0xxx" & ;;
    *) echo "there is no machine \"$name\"" >&2; exit 2 ;;
  esac
done
wait

# ---- what they said ----

status=0
for name in "${chosen[@]}"; do
  tr -d '\r' <"$work/$name.log" >"$work/$name.txt"
  passed=$(grep -c '^ok ' "$work/$name.txt" || true)
  # QEMU's own firmware cannot switch off the clock's wake-up event.
  bad=$(grep -E '^not ok |did not end by itself|BUG|WARNING|Oops|Call Trace|ACPI (BIOS )?Error|UBSAN|sysfs: cannot|refcount' \
    "$work/$name.txt" | grep -v 'Could not disable RealTimeClock events' || true)
  if [[ -n $bad ]] || ! grep -q '^# done, 0 failed' "$work/$name.txt"; then
    status=1
    echo "FAILED in machine \"$name\" ($passed checks passed):"
    echo "${bad:-it stopped early; its last lines were:
$(tail -n 15 "$work/$name.txt" "$work/$name.qemu")}"
  else
    echo "machine \"$name\": $passed checks passed"
  fi
done

# A thermal mode has another number on every board, so it only goes to boards it is known for.
if [[ -e $work/other.requests ]]; then
  if grep -q '^8 1A' "$work/other.requests" || ! grep -q '^8 2E' "$work/other.requests"; then
    status=1
    echo "FAILED: the board nobody has tried was sent a thermal mode, or no fan speeds"
  else
    echo "the board nobody has tried got its fan speeds and no thermal mode"
  fi
fi

# What reached the firmware, compared with what should have. Left out: the stress test, and
# reads of the backlight, whose number depends on when the LED core gets to apply a change.
if [[ ! -e $work/all.requests ]]; then
  :
elif ! diff -u "$here/requests.txt" \
  <(sed '/^\[stress\]/,/^$/d; /^9 04\.3 /d; s/00\{20,\}$/…/' "$work/all.requests"); then
  status=1
  echo "FAILED: the requests to the firmware changed (see above)"
else
  echo "requests to the firmware are as recorded"
fi

# Going to sleep has to give the fans back, with speeds to part with and the thermal mode,
# before the service, awake again, takes them with the same mode and repeats its speeds.
if [[ -e $work/service.requests ]]; then
  asleep=$(sed -n '/^\[sleep\]/,/^$/p' "$work/service.requests" |
    { grep -oE '^8 (1A\.1 FF30..|2E\.1 ....)' || true; } | tr '\n' ' ')
  if [[ $asleep != "8 2E.1 1F20 8 1A.1 FF3000 8 1A.1 FF3000 8 2E.1 1F20 "* ]]; then
    status=1
    echo "FAILED: around the sleep the firmware was asked: $asleep"
  else
    echo "the fans were given back for the sleep and taken again after it"
  fi
fi
if [[ -n ${KEEP:-} ]]; then
  mkdir -p "$KEEP" && cp "$work"/*.txt "$work"/*.requests "$KEEP/"
fi
exit $status
