#!/bin/bash
# Run by the Xcode project: builds the app with cargo and puts it in the bundle,
# before Xcode signs it.
set -euo pipefail
cd "$SRCROOT/../.."

case "$PLATFORM_NAME" in
  appletvos) target=aarch64-apple-tvos ;;
  appletvsimulator) target=aarch64-apple-tvos-sim ;;
  *) echo "error: only Apple TV and its simulator"; exit 1 ;;
esac
profile=release
folder=release
if [ "$CONFIGURATION" = Debug ]; then profile=dev; folder=debug; fi

# Xcode's own variables point the compiler at the tvOS SDK, which breaks the
# parts of the build that run on the Mac: cargo gets a clean environment.
cargo_env=(env -i "HOME=$HOME" "PATH=$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
  "DEVELOPER_DIR=$DEVELOPER_DIR" "TVOS_DEPLOYMENT_TARGET=$TVOS_DEPLOYMENT_TARGET")
"${cargo_env[@]}" rustup target add "$target"
"${cargo_env[@]}" cargo build --locked --profile "$profile" -p am-app --target "$target"
cp "target/$target/$folder/apple-music-rust" "$TARGET_BUILD_DIR/$EXECUTABLE_PATH"
