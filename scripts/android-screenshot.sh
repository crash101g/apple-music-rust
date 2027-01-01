#!/usr/bin/env bash
# Save a connected Android device's screen in the caller's current directory.
# Usage: android-screenshot.sh [device-serial]
# With no argument, adb selects the device (or uses ANDROID_SERIAL).
set -euo pipefail

if (( $# > 1 )); then
    echo "Usage: $0 [device-serial]" >&2
    exit 2
fi

command -v adb >/dev/null || { echo "adb is required on PATH." >&2; exit 1; }
device_args=()
if (( $# == 1 )); then
    device_args=(-s "$1")
fi

output=$(mktemp "./android-screenshot-$(date +%Y%m%d-%H%M%S)-XXXXXX.png")
trap 'rm -f -- "$output"' EXIT
adb "${device_args[@]}" exec-out screencap -p > "$output"
if [[ ! -s "$output" ]]; then
    echo "Device returned an empty screenshot." >&2
    exit 1
fi
trap - EXIT
printf 'Saved %s/%s\n' "$PWD" "${output#./}"
