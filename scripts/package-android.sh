#!/usr/bin/env bash
# Builds the Android package for phones and TVs: dist/apple-music-rust-android.apk
#
# Needs ANDROID_HOME (platform 35, build-tools 35.0.0), ANDROID_NDK_HOME, a JDK
# and `rustup target add aarch64-linux-android armv7-linux-androideabi`.
# ANDROID_KEYSTORE (with ANDROID_KEYSTORE_PASSWORD) signs with a key of your own;
# without it a throwaway test key is made.
# ANDROID_X86=1 builds a quick, unoptimised package for the emulator instead.
set -euo pipefail
cd "$(dirname "$0")/.."

: "${ANDROID_HOME:?ANDROID_HOME must be set to the Android SDK root}"
: "${ANDROID_NDK_HOME:?ANDROID_NDK_HOME must be set to the Android NDK root}"

tools="$ANDROID_HOME/build-tools/35.0.0"
platform="$ANDROID_HOME/platforms/android-35/android.jar"
llvm="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r major minor patch <<<"${version%%-*}"
out=target/android-package
symbols=target/android-symbols
rm -rf "$out" "$symbols" && mkdir -p "$out" "$symbols" dist

# Older TV boxes and the Chromecast run 32-bit programs.
targets=(aarch64-linux-android:arm64-v8a:aarch64-linux-android26
    armv7-linux-androideabi:armeabi-v7a:armv7a-linux-androideabi26)
profile=release
apk=dist/apple-music-rust-android.apk
# ANDROID_X86=release builds an optimised one, for an emulator on a PC.
if [ "${ANDROID_X86:-}" = release ]; then
    targets=(x86_64-linux-android:x86_64:x86_64-linux-android26)
    apk=dist/apple-music-rust-android-emulator-pc.apk
elif [ -n "${ANDROID_X86:-}" ]; then
    targets=(x86_64-linux-android:x86_64:x86_64-linux-android26)
    profile=dev
    apk=dist/apple-music-rust-android-emulator.apk
fi

# Keep debug line tables in a separate unstripped copy for ndk-stack / llvm-symbolizer
# while still stripping the APK's .so files.
export CARGO_PROFILE_RELEASE_STRIP="${CARGO_PROFILE_RELEASE_STRIP:-none}"
export CARGO_PROFILE_RELEASE_DEBUG="${CARGO_PROFILE_RELEASE_DEBUG:-line-tables-only}"

for pair in "${targets[@]}"; do
    IFS=: read -r target abi clang <<<"$pair"
    env="${target//-/_}"
    upper="${env^^}"
    export "CC_$env=$llvm/$clang-clang" "CXX_$env=$llvm/$clang-clang++" "AR_$env=$llvm/llvm-ar"
    export "CARGO_TARGET_${upper}_LINKER=$llvm/$clang-clang"
    # 16 KB ELF LOAD segment alignment for Android 15+ page-size compatibility.
    rustflags_var="CARGO_TARGET_${upper}_RUSTFLAGS"
    export "$rustflags_var=${!rustflags_var:-} -C link-arg=-Wl,-z,max-page-size=16384"
    cargo build --profile "$profile" --locked -p am-android --target "$target"
    mkdir -p "$out/lib/$abi" "$symbols/$abi"
    folder=release
    [ "$profile" = dev ] && folder=debug
    cp "target/$target/$folder/libapple_music.so" "$symbols/$abi/libapple_music.so"
    cp "target/$target/$folder/libapple_music.so" "$out/lib/$abi/libapple_music.so"
    "$llvm/llvm-strip" "$out/lib/$abi/libapple_music.so"
    # The C++ runtime, when a dependency asks for it.
    if "$llvm/llvm-readelf" -d "$out/lib/$abi/libapple_music.so" | grep -q libc++_shared; then
        cp "$llvm/../sysroot/usr/lib/${target/armv7/arm}/libc++_shared.so" "$out/lib/$abi/"
    fi
done

"$tools/aapt2" compile --dir crates/am-android/res -o "$out/res.zip"
"$tools/aapt2" link -o "$out/unsigned.apk" -I "$platform" \
    --manifest crates/am-android/AndroidManifest.xml \
    --min-sdk-version 26 --target-sdk-version 34 \
    --version-code $((major * 10000 + minor * 100 + patch)) --version-name "$version" \
    "$out/res.zip"
# The few lines of Java around the native app.
mkdir -p "$out/classes"
javac -nowarn --release 8 -classpath "$platform" -d "$out/classes" \
    crates/am-android/java/dev/applemusicrust/*.java
"$tools/d8" --min-api 26 --lib "$platform" --output "$out" "$out"/classes/dev/applemusicrust/*.class
# Store .so files uncompressed so zipalign -P 16 can 16 KB page-align them.
(cd "$out" && zip -q -0 -r unsigned.apk lib && zip -q -r unsigned.apk classes.dex)
"$tools/zipalign" -P 16 -f 4 "$out/unsigned.apk" "$out/aligned.apk"
"$tools/zipalign" -c -P 16 4 "$out/aligned.apk"

keystore="${ANDROID_KEYSTORE:-}"
password="${ANDROID_KEYSTORE_PASSWORD:-android}"
if [ -z "$keystore" ]; then
    keystore="$out/test.keystore"
    keytool -genkeypair -keystore "$keystore" -storepass "$password" -keypass "$password" \
        -alias key -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Test" >/dev/null 2>&1
fi
"$tools/apksigner" sign --ks "$keystore" --ks-pass "pass:$password" \
    --out "$apk" "$out/aligned.apk"
"$tools/apksigner" verify --verbose "$apk"
ls -lh "$apk" "$symbols"/*/*.so
