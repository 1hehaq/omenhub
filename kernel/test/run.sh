#!/usr/bin/env bash
# Boots the kernel in QEMU with an emulated 8BCD firmware and runs the module through its paces.
# Three machines run side by side: the real board, another board, and one without a keyboard
# light. Needs qemu, iasl, gcc and cpio; changes nothing on this machine.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
kernel=${KERNEL:-$(uname -r)}
modules=/usr/lib/modules/$kernel
iasl=${IASL:-iasl}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir "$work/root"
gcc -static -O1 -Wall -Wextra -o "$work/root/init" "$here/init.c"
zstd -dqf "$modules/kernel/drivers/platform/wmi/wmi.ko.zst" -o "$work/root/wmi.ko"
cp "$here/../omenhub.ko" "$work/root/"
(cd "$work/root" && find . | cpio -o -H newc --quiet) >"$work/initramfs"

"$iasl" -p "$work/full" "$here/firmware.asl" >"$work/iasl.log" 2>&1 || { cat "$work/iasl.log"; exit 1; }
"$iasl" -D NO_LIGHTING -p "$work/dark" "$here/firmware.asl" >/dev/null 2>&1

accel=(-accel tcg)
[[ -w /dev/kvm ]] && accel=(-accel kvm -cpu host)

# boot <name> <firmware> <board>
boot() {
  timeout 55 qemu-system-x86_64 -machine q35 "${accel[@]}" -smp 4 -m 512 -nodefaults -no-reboot -display none \
    -kernel "$modules/vmlinuz" -initrd "$work/initramfs" \
    -append "console=ttyS0 quiet loglevel=5 panic=-1 omentest=$1" \
    -acpitable "file=$work/$2.aml" \
    -smbios "type=1,manufacturer=HP" -smbios "type=2,manufacturer=HP,product=$3" \
    -serial "file:$work/$1.log" \
    -chardev "file,id=firmware,path=$work/$1.requests" -device isa-debugcon,iobase=0x5f0,chardev=firmware \
    </dev/null >"$work/$1.qemu" 2>&1 || echo "machine \"$1\" did not power off" >>"$work/$1.log"
}
boot all full 8BCD &
boot board full 8A15 &
boot dark dark 8BCD &
wait

status=0
for name in all board dark; do
  tr -d '\r' <"$work/$name.log" >"$work/$name.txt"
  passed=$(grep -c '^ok ' "$work/$name.txt" || true)
  bad=$(grep -E '^not ok |did not power off|BUG|WARNING|Oops|Call Trace|ACPI (BIOS )?Error|UBSAN|sysfs: cannot|refcount' \
    "$work/$name.txt" || true)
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
if ! diff -u "$here/requests.txt" \
  <(sed '/^\[stress\]/,/^$/d; /^9 04\.3 /d; s/00\{20,\}$/…/' "$work/all.requests"); then
  status=1
  echo "FAILED: the requests to the firmware changed (see above)"
else
  echo "requests to the firmware are as recorded"
fi
if [[ -n ${KEEP:-} ]]; then
  mkdir -p "$KEEP" && cp "$work"/*.txt "$work"/*.requests "$KEEP/"
fi
exit $status
