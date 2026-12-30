#!/bin/bash
# One whole Spacewars bot match on a Picade, for paired runs of the match's
# builds (#194, #883). A copied client runs as the kiosk service, through a
# drop-in under /run, with a copy of the cabinet's saved settings: the device's
# installation service admits only the kiosk service's process past the
# client's startup check. The installed client and settings are not replaced.
# Cleanup removes the drop-in and restores the installed kiosk; a reboot also
# clears it. Run as root, one capture at a time.
#
# ROOT holds the copied CLIENT (engine-client, or another name that starts
# with it) and spacewars-cli. RUN names the capture's directory under ROOT.
# direct steps the match on the UI thread, worker on its simulation worker, and
# free on the worker with its clock left free of the screen's
# (SPACEWARS_WORKER_DISPLAY_PHASE=0).
#
# Set MATCH_CAPTURE_UNTRACED=1 (for example: sudo env MATCH_CAPTURE_UNTRACED=1
# ./match-live-capture.sh ...; placing the variable before sudo is stripped by
# sudo's default env reset) to omit periodic render-trace reads/restarts and
# poll status sparsely (default every 10s, override via MATCH_CAPTURE_POLL_SECS)
# so unmonitored match FPS can be measured separately from trace diagnostics.
# Sparse polls detect game over up to poll_secs late, so exclude the trailing
# post-game-over interval when comparing untraced runs.
# With MATCH_CAPTURE_PRESET=quiet-on, quiet-off, storm-on, storm-off,
# shots-on or shots-off, use the corresponding TOML in the staging folder
# instead of the cabinet settings. Set MATCH_CAPTURE_BACKEND to
# linuxkms-femtovg or linuxkms-software. See spacewars-atmosphere-qualification.md.
# MATCH_CAPTURE_SNAPSHOTS=0 omits the two in-play screenshots while retaining
# the final picture and any KMS trace recording.
# wind-quiet-on/off, wind-storm-on/off and wind-shots-on/off use the
# --wind presets. Both sides keep air, plants and water on with storms off.
# The --storms presets use the weather- prefix and leave wind on.
# In both sets the middle word "storm" means heavy asteroid arrivals.
# match-on/grass/off/missing and cut-on/grass/off use the plant qualification build.
# The grass control uses the same Plants On settings with moss admission suppressed.
# The cut controller edits seed 42 after 30 seconds. recovery-on/off
# excavates one cell on the first step of the same seed.
# scorched-bare, scorched-grass and scorched-round exercise the standalone
# duel at seed 19. They use temporary settings and run through the aftermath.
# scorched-recover and scorched-recover-round follow a real release on seed
# 455. scorched-established repeats the same Angular duel without rooting.
# Seed 19 also compares today's flowering grass alone (scorched-grass-only)
# with grass and moss (scorched-mixed, or scorched-mixed-round).
# scorched-pines and scorched-pines-round use the playable pine hills.
set -euo pipefail
if [[ $EUID != 0 || $# -lt 5 || $# -gt 6 ]]; then
  echo "Usage (as root): $0 /tmp/spacewars-match-NAME RUN direct|worker|free SEED LIMIT_SECONDS [CLIENT]" >&2
  exit 2
fi
root=$1
name=$2
simulation=$3
seed=$4
limit=$5
client=${6:-engine-client}
untraced=${MATCH_CAPTURE_UNTRACED:-0}
preset=${MATCH_CAPTURE_PRESET:-}
backend=${MATCH_CAPTURE_BACKEND:-}
snapshots=${MATCH_CAPTURE_SNAPSHOTS:-1}
scenario=spacewars
[[ "$snapshots" == 0 || "$snapshots" == 1 ]]
if [[ -n "$preset" ]]; then
  setting=match_atmospheres
  expected=${preset##*-}
  case "$preset" in
    scorched-bare|scorched-grass|scorched-round|scorched-grass-only|scorched-mixed|scorched-mixed-round|scorched-pines|scorched-pines-round)
      [[ "$seed" == 19 && "$simulation" == direct ]]
      scenario=scorched-earth ;;
    scorched-established|scorched-recover|scorched-recover-round)
      [[ "$seed" == 455 && "$simulation" == direct ]]
      scenario=scorched-earth ;;
    match-on|match-grass|match-off|match-missing)
      [[ "$seed" == 7 ]]
      setting=match_plants
      if [[ "$expected" == missing ]]; then expected=off; fi ;;
    cut-on|cut-grass|cut-off|recovery-on|recovery-off)
      [[ "$seed" == 42 ]]
      setting=match_plants ;;
    weather-*)
      [[ "$preset" =~ ^weather-(quiet|storm|shots)-(on|off)$ ]]
      setting=match_storms ;;
    wind-*)
      [[ "$preset" =~ ^wind-(quiet|storm|shots)-(on|off)$ ]]
      setting=match_wind ;;
    *) [[ "$preset" =~ ^(quiet|storm|shots)-(on|off)$ ]] ;;
  esac
  if [[ "$expected" == grass ]]; then expected=on; fi
  [[ "$scenario" == scorched-earth || -f "$root/$preset.toml" ]]
  [[ "$backend" == linuxkms-femtovg || "$backend" == linuxkms-software ]]
fi
default_poll=1
if [[ "$untraced" == 1 ]]; then default_poll=10; fi
poll_secs=${MATCH_CAPTURE_POLL_SECS:-$default_poll}
[[ "$untraced" == 0 || "$untraced" == 1 ]]
[[ "$poll_secs" =~ ^[0-9]+$ ]] && ((poll_secs >= 1 && poll_secs <= 60))
[[ "$client" =~ ^engine-client[a-z0-9-]*$ && -x "$root/$client" ]]
out="$root/$name"
unit=spacewars-kiosk.service
dropin_dir=/run/systemd/system/$unit.d
dropin=$dropin_dir/zz-match-capture.conf
renderer_env=$dropin_dir/zz-match-capture.env
[[ "$root" == /tmp/spacewars-match-* && "$name" =~ ^[a-zA-Z0-9-]+$ ]]
[[ "$(readlink -f "$root")" == "$root" ]]
[[ "$simulation" == direct || "$simulation" == worker || "$simulation" == free ]]
[[ "$seed" =~ ^[0-9]+$ && "$limit" =~ ^[0-9]+$ ]]
if [[ -n "$preset" ]]; then
  ((limit >= 10 && limit <= 3600))
else
  ((limit >= 60 && limit <= 3600))
fi
[[ ! -e "$out" ]]
if [[ -e "$dropin" || -e "$renderer_env" ]]; then
  echo "Another match capture is active" >&2
  exit 1
fi
install -d -o spacewars -g spacewars -m 0750 "$out" "$out/config"
if [[ "$scenario" == scorched-earth ]]; then
  cat > "$out/settings.toml.new" <<SETTINGS
last_scenario = "scorched-earth"
[audio]
muted = true
[autostart]
enabled = false
[launch]
scenario = "scorched-earth"
seed = $seed
SETTINGS
elif [[ -n "$preset" ]]; then
  cp "$root/$preset.toml" "$out/settings.toml.new"
else
  # The cabinet's saved preset, with its attract-mode autostart off so that
  # nothing else starts after the round ends.
  awk '/^\[/ { section = $0 } section == "[autostart]" && /^enabled = / { $0 = "enabled = false" } { print }' \
    /var/lib/spacewars/settings.toml > "$out/settings.toml.new"
fi
install -o spacewars -g spacewars -m 0600 "$out/settings.toml.new" "$out/config/settings.toml"
rm -f "$out/settings.toml.new"
cli=(sudo -n -u spacewars -- "$root/spacewars-cli")
socket=/run/spacewars-kiosk/control.sock
was_active=$(systemctl is-active "$unit" || true)
started_at=$(date +%s)
cleanup() {
  systemctl stop "$unit" || true
  journalctl -u "$unit" --since "@$started_at" --no-pager > "$out/journal.txt" || true
  rm -f "$dropin" "$renderer_env"
  rmdir "$dropin_dir" 2>/dev/null || true
  systemctl daemon-reload
  if [[ "$was_active" == active ]]; then systemctl start "$unit"; fi
}
trap cleanup EXIT
trap 'exit 130' HUP INT TERM
worker=0
[[ "$simulation" != direct ]] && worker=1
# No --scenario: behind the kiosk build's startup check a direct launch leaves
# the launcher in front, and the host does not step under the launcher. The
# match starts from the launcher's Play, with the seed given here.
args=(--fullscreen --config-dir "$out/config" --renderer raster --seed "$seed")
if [[ "$scenario" == scorched-earth ]]; then args+=(--raster-scale 1.0 --ignore-physical-controllers); fi
printf '%s\n' "$simulation" > "$out/simulation.txt"
printf 'untraced=%s\npoll_secs=%s\n' "$untraced" "$poll_secs" > "$out/capture-mode.txt"
printf '%q ' "$root/$client" "${args[@]}" > "$out/command.txt"
printf 'snapshots=%s\n' "$snapshots" >> "$out/capture-mode.txt"
if [[ "$scenario" == scorched-earth ]]; then
  printf 'preset=%s\nbackend=%s\n' "$preset" "$backend" >> "$out/capture-mode.txt"
fi
uname -a > "$out/device.txt"
tr '\0' '\n' < /proc/device-tree/model >> "$out/device.txt"
cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor >> "$out/device.txt"
cat /usr/share/spacewars/source.json > "$out/installed-source.json"
sha256sum "$root/$client" "$root/spacewars-cli" > "$out/binary.sha256"
install -d -m 0755 "$dropin_dir"
{
  echo "[Service]"
  echo "Environment=SPACEWARS_CONFIG_DIR=$out/config"
  echo "Environment=SPACEWARS_MATCH_SIMULATION_WORKER=$worker"
  if [[ "$simulation" == free ]]; then echo "Environment=SPACEWARS_WORKER_DISPLAY_PHASE=0"; fi
  if [[ "$scenario" == scorched-earth ]]; then
    echo "Environment=SPACEWARS_SCORCHED_PROFILE=1"
    case "$preset" in
      scorched-bare) echo "Environment=SPACEWARS_SCORCHED_TRIAL=bare" ;;
      scorched-grass-only) echo "Environment=SPACEWARS_SCORCHED_TRIAL=grass-only" ;;
      scorched-mixed|scorched-mixed-round) echo "Environment=SPACEWARS_SCORCHED_TRIAL=mixed" ;;
      scorched-pines|scorched-pines-round) echo "Environment=SPACEWARS_SCORCHED_TRIAL=pines" ;;
      scorched-recover|scorched-recover-round)
        echo "Environment=SPACEWARS_SCORCHED_TRIAL=rooting" ;;
      scorched-established|scorched-grass|scorched-round)
        echo "Environment=SPACEWARS_SCORCHED_TRIAL=established" ;;
    esac
  elif [[ -n "$preset" ]]; then
    echo "Environment=SPACEWARS_AIR_PROFILE=1"
    if [[ "$preset" == *-grass ]]; then echo "Environment=SPACEWARS_PLANT_GRASS_ONLY=1"; fi
    if [[ "$preset" == cut-* ]]; then echo "Environment=SPACEWARS_PLANT_CUT=1"; fi
    if [[ "$preset" == recovery-* ]]; then echo "Environment=SPACEWARS_PLANT_CUT=recovery"; fi
  fi
  if [[ -n "$preset" ]]; then
    echo "SLINT_BACKEND=$backend" > "$renderer_env"
    echo "EnvironmentFile=$renderer_env"
  fi
  echo "ExecStart="
  printf 'ExecStart=%s\n' "$(printf '%q ' "$root/$client" "${args[@]}")"
  echo "Restart=no"
  echo "RuntimeMaxSec=$((limit + 120))"
} > "$dropin"
cp "$dropin" "$out/dropin.conf"
systemctl daemon-reload
systemctl restart "$unit"
for _ in {1..60}; do
  [[ -S "$socket" ]] && break
  sleep 0.5
done
"${cli[@]}" --socket "$socket" ui wait --screen launcher.main --timeout 30s --json > "$out/ui-launcher.json"
"${cli[@]}" --socket "$socket" ui activate launcher.start --expect-screen launcher.main --json > "$out/ui-play.json"
"${cli[@]}" --socket "$socket" ui wait --screen gameplay --scenario "$scenario" --timeout 30s --json > "$out/ui-start.json"
if [[ "$scenario" == scorched-earth ]]; then
  # Verify human controls before a clean restart with both CPUs active.
  pad() {
    "${cli[@]}" --socket "$socket" input press "$1" --expect-screen gameplay --json > "$out/$1.json"
  }
  if [[ "$preset" == *-round ]]; then pad north; sleep 0.4; fi
  pad south
  sleep 2
  "${cli[@]}" --socket "$socket" status > "$out/manual.txt"
  grep -qx 'scorched_t1_shots=1' "$out/manual.txt"
  grep -qx "kms_renderer=${backend#linuxkms-}" "$out/manual.txt"
  grep -q '^scorched_profile=' "$out/manual.txt"
  if [[ "$preset" == scorched-bare ]]; then
    if grep -q '^scorched_grass=' "$out/manual.txt"; then exit 1; fi
  elif [[ "$preset" == scorched-mixed* || "$preset" == scorched-pines* || "$preset" == scorched-grass-only ]]; then
    grep -q '^scorched_grass=.*"seeds":' "$out/manual.txt"
    grep -q '^scorched_grass=.*"recovery":' "$out/manual.txt"
    if [[ "$preset" == scorched-pines* ]]; then
      grep -qx 'scorched_pine_duel=true' "$out/manual.txt"
      grep -q '^scorched_grass=.*"evergreen":' "$out/manual.txt"
    elif grep -q '^scorched_grass=.*"evergreen":' "$out/manual.txt"; then
      exit 1
    fi
    if [[ "$preset" != scorched-grass-only ]]; then
      grep -q '^scorched_grass=.*"moss":' "$out/manual.txt"
    elif grep -q '^scorched_grass=.*"moss":' "$out/manual.txt"; then
      exit 1
    fi
  else
    grep -q '^scorched_grass=' "$out/manual.txt"
    # Both historical comparisons isolate growth without seed dispersal.
    if grep -q '^scorched_grass=.*"seeds":' "$out/manual.txt"; then exit 1; fi
    if [[ "$preset" == scorched-recover* ]]; then
      grep -q '^scorched_grass=.*"recovery":' "$out/manual.txt"
    elif grep -q '^scorched_grass=.*"recovery":' "$out/manual.txt"; then
      exit 1
    fi
  fi
  pad right-shoulder
  sleep 0.5
  "${cli[@]}" --socket "$socket" host pause > "$out/pause.txt"
  "${cli[@]}" --socket "$socket" ui wait --screen pause.main --timeout 10s --json > "$out/pause-menu.json"
  "${cli[@]}" --socket "$socket" ui activate pause.restart --expect-screen pause.main --json > "$out/restart.json"
  "${cli[@]}" --socket "$socket" ui wait --screen gameplay --scenario "$scenario" --timeout 10s --json > "$out/restarted.json"
elif [[ -n "$preset" ]]; then
  # The first gameplay snapshot can precede the worker's first update.
  for _ in {1..40}; do
    "${cli[@]}" --socket "$socket" status > "$out/ready.txt"
    if grep -q "^$setting=" "$out/ready.txt"; then break; fi
    sleep 0.25
  done
  grep -qx "$setting=$expected" "$out/ready.txt"
  if [[ "$setting" == match_wind || "$setting" == match_storms ]]; then
    if [[ "$setting" == match_storms ]]; then
      grep -qx 'match_wind=on' "$out/ready.txt"
    else
      grep -qx 'match_storms=off' "$out/ready.txt"
    fi
    grep -qx 'match_atmospheres=on' "$out/ready.txt"
    grep -qx 'match_plants=on' "$out/ready.txt"
  fi
  if [[ "$setting" == match_plants && "$expected" == on ]]; then
    grep -q '^plant_steps=' "$out/ready.txt" || {
      echo "Use the plant-qualification build for planted runs" >&2
      exit 1
    }
    if [[ "$preset" == *-grass ]]; then
      grep -qx 'plant_moss_patches=0' "$out/ready.txt"
    else
      grep -Eq '^plant_moss_patches=[1-3]$' "$out/ready.txt"
    fi
  fi
  grep -qx "match_seed=$seed" "$out/ready.txt"
  grep -qx "kms_renderer=${backend#linuxkms-}" "$out/ready.txt"
fi
if [[ "$untraced" == 0 && "$backend" != linuxkms-software ]]; then
  "${cli[@]}" --socket "$socket" host render-trace start-work > "$out/trace-start.txt"
fi
pid=$(systemctl show -p MainPID --value "$unit")
# The kiosk service must be running the copied client.
tr '\0' ' ' < "/proc/$pid/cmdline" | grep -q "^$root/$client "
echo "$pid" > "$out/pid.txt"
undervolt=/dev/null
for hwmon in /sys/class/hwmon/hwmon*; do
  if [[ "$(cat "$hwmon/name" 2>/dev/null)" == rpi_volt ]]; then undervolt=$hwmon/in0_lcrit_alarm; fi
done
started=$(cut -d. -f1 /proc/uptime)
over=0
for ((i = 0; ; i++)); do
  {
    printf 'BEGIN %s\n' "$i"
    cat /proc/uptime
    awk '/^cpu/ { print }' /proc/stat
    printf 'PROCESS '; cat "/proc/$pid/stat" 2>/dev/null || echo
    for task in /proc/"$pid"/task/*/stat; do
      # Short-lived threads may exit between listing and reading.
      if stat=$(cat "$task" 2>/dev/null); then printf 'THREAD %s\n' "$stat"; fi
    done
    printf 'TEMP '; cat /sys/class/thermal/thermal_zone0/temp
    printf 'FREQ '; cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq
    # This kernel has no firmware throttle flags; the voltage monitor's
    # under-voltage alarm stands in, and -1 marks a reading not taken.
    printf 'UNDERVOLT '; cat "$undervolt" 2>/dev/null || echo -1
    printf 'END\n'
  } >> "$out/cpu.txt"
  if ! timeout 8 "${cli[@]}" --socket "$socket" status > "$out/status-$i.txt"; then
    echo "status $i failed" >> "$out/errors.txt"
  fi
  if [[ "$untraced" == 0 && "$backend" != linuxkms-software ]] && grep -q '^kms_trace_state=complete' "$out/status-$i.txt"; then
    "${cli[@]}" --socket "$socket" host render-trace read > "$out/trace-$i.txt" || true
    "${cli[@]}" --socket "$socket" host render-trace start-work > "$out/trace-start-$i.txt" || true
  fi
  if [[ -n "$preset" && "$snapshots" == 1 && ( "$i" == 1 || "$i" == 10 ) ]]; then
    "${cli[@]}" --socket "$socket" screenshot "$out/capture-$i.png" > "$out/shot-$i.txt" || true
  fi
  if [[ "$preset" =~ ^(wind-|weather-)?shots- && "$i" == 0 ]]; then
    for seat in 1 2; do
      for button in south west left-shoulder; do
        "${cli[@]}" --socket "$socket" input press "$button" --player "$seat" --hold-ms 650 --expect-screen gameplay --json > "$out/pad-$seat-$button.json"
        # The regular poll resumes after the pause. Preserve the rolling
        # timings during the burst too, before those ticks leave the window.
        "${cli[@]}" --socket "$socket" status > "$out/burst-$seat-$button.txt"
      done
    done
    "${cli[@]}" --socket "$socket" host pause > "$out/pause.txt"
    "${cli[@]}" --socket "$socket" ui activate pause.resume --expect-screen pause.main --json > "$out/resume.json"
    "${cli[@]}" --socket "$socket" ui wait --screen gameplay --scenario spacewars --timeout 10s --json > "$out/resumed.json"
  fi
  if grep -q '^game_over=true' "$out/status-$i.txt"; then
    over=1
    break
  fi
  if [[ "$(systemctl show -p MainPID --value "$unit")" != "$pid" ]]; then
    echo "client stopped at sample $i" >> "$out/errors.txt"
    break
  fi
  if (($(cut -d. -f1 /proc/uptime) - started >= limit)); then
    break
  fi
  sleep "$poll_secs"
done
# The round's last picture and the match's final report.
sleep 2
"${cli[@]}" --socket "$socket" status > "$out/status-final.txt" || true
if [[ "$untraced" == 0 && "$backend" != linuxkms-software ]]; then
  "${cli[@]}" --socket "$socket" host render-trace read > "$out/trace-final.txt" || true
fi
"${cli[@]}" --socket "$socket" screenshot "$out/final.png" > "$out/screenshot.txt" || true
echo "game_over=$over" > "$out/end.txt"
if [[ "$scenario" == scorched-earth ]]; then
  grep -Eq '^scorched_t2_shots=[1-9]' "$out/status-final.txt"
  "${cli[@]}" --socket "$socket" host pause > "$out/paused.txt"
  "${cli[@]}" --socket "$socket" ui wait --screen pause.main --timeout 10s --json > "$out/menu.json"
  for i in 1 2; do
    sleep 1
    "${cli[@]}" --socket "$socket" status | grep '^scorched_' > "$out/frozen-$i.txt"
  done
  cmp "$out/frozen-1.txt" "$out/frozen-2.txt"
  "${cli[@]}" --socket "$socket" ui activate pause.resume --expect-screen pause.main --json > "$out/resume.json"
  sleep 2
  "${cli[@]}" --socket "$socket" status | grep '^scorched_' > "$out/resumed.txt"
  if cmp -s "$out/frozen-2.txt" "$out/resumed.txt"; then exit 1; fi
elif [[ "$preset" == recovery-* ]]; then
  grep -Eq '^air_removed_cells=[1-9]' "$out"/status-*.txt
  if [[ "$expected" == on ]]; then
    grep -Eq '^plant_recovered=[1-9]' "$out"/status-*.txt
  fi
elif [[ "$preset" == cut-* ]]; then
  # A normal client ignores the test switch. Reject it instead of reporting
  # an untouched control or a growing bed as a damaged run.
  grep -Eq '^air_(removed_cells|fragments|loose_cells)=[1-9]' "$out"/status-*.txt
  if [[ "$expected" == on ]]; then
    grep -qx 'plant_tissues=42' "$out"/status-*.txt
    grep -Eq '^plant_severed=[1-9]' "$out"/status-*.txt
  fi
fi
echo "$name complete"
