#!/usr/bin/env bash
# Boots the kernel in QEMU with an emulated 8BCD firmware. Three machines test the module: the
# real board, another board, and one without a keyboard light. A fourth runs the service on top
# of it. All run side by side. Needs qemu, iasl, gcc, cpio and cargo; changes nothing on this
# machine.
#
# Usage: run.sh [all|board|dark|service]...    only these machines
# KEEP=<directory> saves what the machines printed.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
kernel=${KERNEL:-$(uname -r)}
modules=/usr/lib/modules/$kernel
iasl=${IASL:-iasl}
chosen=("$@")
((${#chosen[@]})) || chosen=(all board dark service)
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
wait "$service"
wait "$laptop"
mkdir "$work/service/run"
for name in module service; do
  (cd "$work/$name" && find . | cpio -o -H newc --quiet) >"$work/$name.initramfs"
done

"$iasl" -p "$work/full" "$here/firmware.asl" >"$work/iasl.log" 2>&1 || { cat "$work/iasl.log"; exit 1; }
"$iasl" -D NO_LIGHTING -p "$work/dark" "$here/firmware.asl" >/dev/null 2>&1

# ---- the machines ----

accel=(-accel tcg)
[[ -w /dev/kvm ]] && accel=(-accel kvm -cpu host)

# boot <name> <initramfs> <firmware> <board>
boot() {
  local code=0
  timeout 55 qemu-system-x86_64 -machine q35 "${accel[@]}" -smp 4 -m 512 -nodefaults -no-reboot -display none \
    -kernel "$modules/vmlinuz" -initrd "$work/$2.initramfs" \
    -append "console=ttyS0 quiet loglevel=5 panic=-1 no_console_suspend omentest=$1" \
    -acpitable "file=$work/$3.aml" \
    -smbios "type=1,manufacturer=HP" -smbios "type=2,manufacturer=HP,product=$4" \
    -serial "file:$work/$1.log" \
    -chardev "file,id=firmware,path=$work/$1.requests" -device isa-debugcon,iobase=0x5f0,chardev=firmware \
    -device isa-debug-exit,iobase=0x5f4 \
    </dev/null >"$work/$1.qemu" 2>&1 || code=$?
  # What the exit port says when the machine is done.
  ((code == 1)) || echo "machine \"$1\" did not end by itself" >>"$work/$1.log"
}
for name in "${chosen[@]}"; do
  case $name in
    all) boot all module full 8BCD & ;;
    board) boot board module full 8A15 & ;;
    dark) boot dark module dark 8BCD & ;;
    service) boot service service full 8BCD & ;;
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

# Going to sleep has to give the fans back (thermal mode with the third byte set) before the
# service, awake again, takes them (third byte clear) and repeats its speeds.
if [[ -e $work/service.requests ]]; then
  asleep=$(sed -n '/^\[sleep\]/,/^$/p' "$work/service.requests" |
    { grep -oE '^8 (1A\.1 FF30..|2E\.1 ....)' || true; } | tr '\n' ' ')
  if [[ $asleep != "8 2E.1 1F20 8 1A.1 FF3001 8 1A.1 FF3000 8 2E.1 1F20 "* ]]; then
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
