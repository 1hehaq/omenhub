#!/usr/bin/env bash
# Finds out what the firmware does with the fans after software has set a speed and given them
# back. On a sibling of this board they stood still for minutes.
#
# Takes the fans, holds a speed for a while, gives them back, and writes down speeds and
# temperature until the firmware has clearly taken over. If the processor reaches 80 °C while the
# fans stand still, or 88 °C at all, it asks for full speed at once and stops.
#
# Usage: sudo tools/watch-handover.sh [rpm [seconds to hold [seconds to watch]]]
set -euo pipefail

rpm=${1:-3000}
hold=${2:-30}
watch=${3:-480}
sys=${SYS:-/sys}
step=${STEP:-2}
hub=$sys/devices/platform/omenhub

fail() {
  echo "$*" >&2
  exit 1
}
[[ -w $hub/fan_control ]] || fail "Needs the omenhub module and sudo."
for hwmon in "$sys"/class/hwmon/hwmon*; do
  [[ $(<"$hwmon/name") == k10temp ]] && cpu=$hwmon/temp1_input
done
[[ -r ${cpu:-} ]] || fail "Found no processor temperature."
profile=$(<"$sys/firmware/acpi/platform_profile")

temperature() { echo $(($(<"$cpu") / 1000)); }
order() { echo "$*" >"$hub/fan_control"; }

# However this ends, the firmware gets the fans, and not before the processor is cool.
hot=no
finish() {
  trap - EXIT INT TERM
  if [[ $hot == yes ]]; then
    for ((i = 0; i < 90 && $(temperature) > 65; i++)); do
      ((i % 10)) || order max
      sleep "$step"
    done
  fi
  order "firmware $profile" || echo "The firmware did not take the fans back. Restart the laptop." >&2
  [[ $service == no ]] || systemctl start omenhubd
}
service=no
if [[ $sys == /sys ]] && systemctl --quiet is-active omenhubd; then
  service=yes
  systemctl stop omenhubd
fi
trap finish EXIT
trap 'exit 130' INT TERM

still=0 longest=0 hottest=0 lowest=99999
look() { # look <what is going on>
  local cpu_fan gpu_fan t
  read -r cpu_fan gpu_fan <"$hub/fan_speed"
  t=$(temperature)
  ((t <= hottest)) || hottest=$t
  ((cpu_fan >= lowest)) || lowest=$cpu_fan
  if ((cpu_fan == 0 || gpu_fan == 0)); then still=$((still + step)); else still=0; fi
  ((still <= longest)) || longest=$still
  printf '%4d s  %-8s  %5d %5d rpm  %3d °C\n' $((SECONDS - began)) "$1" "$cpu_fan" "$gpu_fan" "$t"
  if ((t >= 88 || (t >= 80 && still >= 2 * step))); then
    hot=yes
    order max
    echo "Too warm. Full speed until it has cooled down."
    exit 2
  fi
}

(($(temperature) < 70)) || fail "The processor is at $(temperature) °C. Try again when the laptop has little to do."
echo "Profile $profile, asking for $rpm rpm."
began=$SECONDS
order "software $profile"
order "$rpm $rpm"
while ((SECONDS - began < hold)); do
  look held
  sleep "$step"
done

order "firmware $profile"
handed=$SECONDS still=0 longest=0 hottest=0 lowest=99999
while ((SECONDS - handed < watch)); do
  look given
  sleep "$step"
done
echo "In $watch seconds after giving the fans back: the slowest speed was $lowest rpm, a fan stood"
echo "still for $longest seconds at most, and the processor reached $hottest °C."
