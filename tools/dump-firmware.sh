#!/usr/bin/env bash
# Copy the ACPI tables and WMI class descriptions that describe this laptop's
# firmware interface, so a board can be studied before any write is attempted.
#
# This script only reads. It never evaluates an ACPI method, never touches the
# embedded controller and never writes anywhere except the output directory.
#
# The MSDM table is left out on purpose: it contains the Windows product key.
#
# Usage: sudo tools/dump-firmware.sh <output-directory>
set -euo pipefail

out=${1:?usage: sudo tools/dump-firmware.sh <output-directory>}

if [[ $EUID -ne 0 ]]; then
    echo "The kernel lets only root read ACPI tables. Run this with sudo." >&2
    exit 1
fi

owner=${SUDO_UID:-0}:${SUDO_GID:-0}
install -d -m 0755 "$out"

for table in /sys/firmware/acpi/tables/DSDT /sys/firmware/acpi/tables/SSDT*; do
    [[ -f $table ]] || continue
    cat "$table" > "$out/$(basename "$table").aml"
done

for bmof in /sys/bus/wmi/devices/*/bmof; do
    [[ -f $bmof ]] || continue
    cat "$bmof" > "$out/bmof-$(basename "$(dirname "$bmof")").bin"
done

{
    for field in board_name board_version product_name product_sku bios_version bios_date ec_firmware_release; do
        printf '%s=%s\n' "$field" "$(cat "/sys/class/dmi/id/$field" 2>/dev/null || true)"
    done
    printf 'kernel=%s\n' "$(uname -r)"
} > "$out/board.txt"

chown -R "$owner" "$out"
echo "Saved $(find "$out" -type f | wc -l) files to $out"
