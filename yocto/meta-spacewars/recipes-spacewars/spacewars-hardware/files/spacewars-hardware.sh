#!/bin/sh
# Read a data-only boot profile; never source shell code from the boot partition.
set -eu

boot_dir=${SPACEWARS_BOOT_DIR:-/boot}
run_dir=${SPACEWARS_HARDWARE_RUN_DIR:-/run/spacewars-hardware}
sys_dir=${SPACEWARS_SYS_DIR:-/sys}
profile_file="$boot_dir/spacewars-device.txt"
# The Picade X HAT's lines for a Pi 5. picade.txt turns the HAT on for a Pi 4
# only, so a Pi 5 Picade's own selection ends with these lines, verbatim.
# engine-ota's PICADE_PI5_LINES and the flash tool keep identical copies.
picade_pi5_lines='[pi5]
dtoverlay=picade,noactled
dtparam=button1=304
dtparam=button2=305
dtparam=button3=308
dtparam=button4=307
dtparam=button5=310
dtparam=button6=311
dtparam=coin=314
dtparam=start=315
[all]
'

if [ ! -f "$profile_file" ]; then
    echo "Missing $profile_file; flash a unified Pi 4/5 image first." >&2
    exit 1
fi
# Only the active lines count: comments, blank lines and CRs are dropped.
active=$(sed 's/\r$//' "$profile_file" | grep -Ev '^(#.*|[[:space:]]*)$' || true)
selection=$(printf '%s\n' "$active" | sed '/^\[pi5\]$/,$d')
pi5_lines=$(printf '%s\n' "$active" | sed -n '/^\[pi5\]$/,$p')
if [ -n "$pi5_lines" ] && [ "$pi5_lines" != "$(printf '%s' "$picade_pi5_lines")" ]; then
    echo "Invalid [pi5] lines in $profile_file; only the flash tool's Picade lines may end it." >&2
    exit 1
fi
if printf '%s\n' "$selection" | grep -Eqv '^(\[all\]|include spacewars-profiles/(hdmi|picade|hyperpixel)\.txt)$'; then
    echo "Invalid hardware selection in $profile_file; use only one profile include under [all]." >&2
    exit 1
fi
profile=$(printf '%s\n' "$selection" | sed -n 's/^include spacewars-profiles\/\([a-z]*\)\.txt$/\1/p')
case "$profile" in
    hdmi|picade|hyperpixel) ;;
    *) echo "Invalid or ambiguous hardware profile in $profile_file" >&2; exit 1 ;;
esac
if [ -n "$pi5_lines" ] && [ "$profile" != picade ]; then
    echo "The Pi 5 Picade lines in $profile_file need the Picade profile." >&2
    exit 1
fi

if [ "$profile" = picade ]; then
    model_file="$sys_dir/firmware/devicetree/base/model"
    model=$(tr -d '\000' < "$model_file")
    case "$model" in
        'Raspberry Pi 4 Model B'*) ;;
        'Raspberry Pi 5 Model B'*)
            if [ -z "$pi5_lines" ]; then
                echo "A Picade X HAT on a Pi 5 needs the Pi 5 lines in $profile_file; flash with --profile picade." >&2
                exit 1
            fi
            ;;
        *) echo "Picade X HAT profile supports Pi 4 and Pi 5 Model B, not $model" >&2; exit 1 ;;
    esac
fi

mkdir -p "$run_dir"
output="$run_dir/hardware.env"
temporary=$(mktemp "$run_dir/hardware.env.XXXXXX")
trap 'rm -f "$temporary"' EXIT HUP INT TERM

{
    printf 'SPACEWARS_HARDWARE_PROFILE=%s\n' "$profile"
    if [ "$profile" = hyperpixel ]; then
        printf 'SLINT_DRM_OUTPUT=DPI-1\nSLINT_KMS_ROTATION=90\nALSA_CARD=Audio\n'
    else
        printf 'SLINT_KMS_ROTATION=0\n'
        connector_name=""
        for connector in "$sys_dir"/class/drm/card*-HDMI-A-*; do
            [ -f "$connector/status" ] || continue
            [ "$(cat "$connector/status")" = connected ] || continue
            connector_name=${connector##*/}
            connector_name=${connector_name#card*-}
            printf 'SLINT_DRM_OUTPUT=%s\n' "$connector_name"
            break
        done
        if [ "$profile" = picade ]; then
            # Stable ALSA card ID from the HAT's hifiberry-dac driver, not card 0.
            printf 'ALSA_CARD=sndrpihifiberry\n'
        elif [ "$connector_name" = HDMI-A-1 ]; then
            printf 'ALSA_CARD=vc4hdmi0\n'
        elif [ "$connector_name" = HDMI-A-2 ]; then
            printf 'ALSA_CARD=vc4hdmi1\n'
        fi
    fi
} > "$temporary"
chmod 644 "$temporary"
mv "$temporary" "$output"

if [ "$profile" = hyperpixel ]; then
    # Preserve the existing kiosk's backlight workaround, but only for its profile.
    attempts=0
    while [ "$attempts" -lt 50 ]; do
        backlight="$sys_dir/class/backlight/backlight"
        if [ -e "$backlight/bl_power" ]; then
            printf '0\n' > "$backlight/bl_power"
            printf '1\n' > "$backlight/brightness"
            if [ "$(id -u)" = 0 ] && getent group spacewars >/dev/null 2>&1; then
                chgrp spacewars "$backlight/brightness" "$backlight/bl_power" 2>/dev/null || true
                chmod 0660 "$backlight/brightness" "$backlight/bl_power" 2>/dev/null || true
            fi
            break
        fi
        attempts=$((attempts + 1))
        sleep 0.1
    done
fi
echo "Space-Wars hardware profile: $profile ($output)"
