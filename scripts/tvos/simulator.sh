#!/bin/bash
# Builds the app for the Apple TV simulator, opens it there and takes a picture
# of the screen. Needs a Mac with Xcode and its tvOS simulator.
# CONFIGURATION=Debug builds faster.
set -euo pipefail
cd "$(dirname "$0")/../.."

xcodebuild -project scripts/tvos/AMRust.xcodeproj -scheme AMRust -sdk appletvsimulator \
  -configuration "${CONFIGURATION:-Release}" CONFIGURATION_BUILD_DIR="$PWD/target/tvos" \
  CODE_SIGN_IDENTITY=- build
app=target/tvos/AMRust.app

device=$(xcrun simctl list devices available -j | python3 -c '
import json, sys
found = [d["udid"] for runtime, devices in json.load(sys.stdin)["devices"].items()
         if "tvOS" in runtime for d in devices]
print(found[0] if found else "")')
[ -n "$device" ] || { echo "No tvOS simulator: add it in Xcode, Settings, Components."; exit 1; }

xcrun simctl boot "$device" 2>/dev/null || true
xcrun simctl bootstatus "$device"
xcrun simctl install "$device" "$app"
xcrun simctl launch --stdout="$PWD/target/tvos/out.log" --stderr="$PWD/target/tvos/err.log" \
  "$device" dev.apple-music-rust.tv
sleep 45
xcrun simctl io "$device" screenshot target/tvos/screen.png
# Fails here when the app has already closed by itself.
xcrun simctl terminate "$device" dev.apple-music-rust.tv
