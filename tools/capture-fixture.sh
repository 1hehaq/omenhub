#!/usr/bin/env bash
# Copies the sensor files omenhub reads into a directory tree with the same paths, for tests.
#
#   tools/capture-fixture.sh crates/omen-hw/tests/fixtures/8bcd
#
# Needs no privileges and changes nothing on the machine. Serial numbers, UUIDs and MAC
# addresses are not on the list, so the result can be published.
set -euo pipefail
shopt -s nullglob

out=${1:?usage: capture-fixture.sh <directory>}
mkdir -p "$out"

copy() {
  local file target
  for file in "$@"; do
    [[ -f $file && -r $file ]] || continue
    target=$out$file
    mkdir -p "$(dirname "$target")"
    # Some attributes fail or block on read; those are left out, as the sampler would see them.
    timeout 2 cat "$file" >"$target" 2>/dev/null || rm -f "$target"
  done
}

copy /proc/stat /proc/meminfo /proc/diskstats /proc/loadavg
copy /proc/sys/kernel/osrelease /etc/os-release
copy /sys/class/dmi/id/{sys_vendor,product_name,board_name,board_version,bios_version,bios_date}
copy /sys/devices/system/cpu/cpu[0-9]*/cpufreq/{scaling_cur_freq,cpuinfo_max_freq,cpuinfo_min_freq}
copy /sys/devices/system/cpu/cpu[0-9]*/topology/core_id
copy /sys/firmware/acpi/{platform_profile,platform_profile_choices}
copy /sys/devices/platform/hp-wmi/gpu_mux_mode

for dir in /sys/class/hwmon/hwmon*; do
  copy "$dir"/name "$dir"/{temp,fan,power,in,freq,pwm}[0-9]*_{input,label,average,enable} "$dir"/pwm[0-9]
done

for dir in /sys/class/power_supply/{AC,BAT}*; do
  copy "$dir"/{type,online,present,status,capacity,energy_now,energy_full,energy_full_design} \
    "$dir"/{power_now,current_now,voltage_now,voltage_min_design,cycle_count,technology,manufacturer,model_name}
done

for card in /sys/class/drm/card[0-9]; do
  copy "$card"/device/{vendor,device,gpu_busy_percent,mem_info_vram_used,mem_info_vram_total}
done

for connector in /sys/class/drm/card[0-9]-*; do
  copy "$connector"/status
done

for dev in /sys/bus/pci/devices/*; do
  class=$(<"$dev"/class)
  [[ $class == 0x03* ]] || continue
  copy "$dev"/{class,vendor,device} "$dev"/power/{runtime_status,control}
done

# One processor's worth is enough to name the CPU.
mkdir -p "$out/proc/net"
sed '/^$/q' /proc/cpuinfo >"$out/proc/cpuinfo"

# Only interfaces with a device, under neutral names: the others can name a VPN provider.
head -n 2 /proc/net/dev >"$out/proc/net/dev"
i=0
for net in /sys/class/net/*; do
  [[ -e $net/device ]] || continue
  mkdir -p "$out/sys/class/net/eth$i/device"
  touch "$out/sys/class/net/eth$i/device/.keep"
  sed -n "s/^ *${net##*/}: */  eth$i: /p" /proc/net/dev >>"$out/proc/net/dev"
  i=$((i + 1))
done
sed -n 's/^ *lo: */    lo: /p' /proc/net/dev >>"$out/proc/net/dev"

find "$out" -type f -size +256k -delete
echo "$(find "$out" -type f | wc -l) files in $out"
