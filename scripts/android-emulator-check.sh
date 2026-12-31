#!/usr/bin/env bash
# Starts the Android package on a running phone emulator, taps a few times and keeps pictures and the log in target/android-check.
set -euo pipefail
cd "$(dirname "$0")/.."
out=target/android-check
package=dev.applemusicrust
mkdir -p "$out"

adb shell settings put global hide_error_dialogs 1
# A full screen app gets a panel of the system about it the first time, which
# takes the touches.
adb shell settings put secure immersive_mode_confirmations confirmed
adb install dist/apple-music-rust-android-emulator.apk
adb logcat -c
# Followed as it comes: the emulator itself can die and take the log with it.
adb logcat -v threadtime AppleMusicRust:V '*:F' > >(tee "$out/live.txt") &
# Left running it would hold the step of a CI job open.
follower=$!
# The names behind the addresses of a crash, from what was followed: this works
# even when the emulator is gone.
finish() {
    kill "$follower" 2>/dev/null || true
    "$ANDROID_NDK_HOME/ndk-stack" -sym target/x86_64-linux-android/debug \
        -dump "$out/live.txt" | head -150 || true
}
trap finish EXIT
adb shell am start -W -n "$package/.MainActivity"

# A small copy of each picture also goes in the log, for who can't get the
# artifact. Right away: the emulator can die before the end.
shot() {
    sleep "$1"
    adb exec-out screencap -p >"$out/$2.png"
    command -v convert >/dev/null || return 0
    echo "PICTURE $2 $(convert "$out/$2.png" -resize 480x -quality 60 jpg:- | base64 -w0)"
}
press() {
    adb shell input keyevent "$1"
    shot "$2" "$3"
}
# A tap at a place given in thousandths of the screen.
tap() {
    read -r width height < <(adb shell wm size | sed -n 's/.*: \([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -1)
    adb shell input tap $((width * $1 / 1000)) $((height * $2 / 1000))
    shot "$3" "$4"
}
swipe_up() {
    read -r width height < <(adb shell wm size | sed -n 's/.*: \([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -1)
    adb shell input swipe $((width / 2)) $((height * 8 / 10)) $((width / 2)) $((height * 3 / 10)) 900
    shot "$1" "$2"
}
# The emulator's own home screen can hang and put its question over the app.
adb shell settings put global hide_error_dialogs 1
adb shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS >/dev/null || true
# The first frames take long on the emulator: a swipe before them goes to the
# home screen behind the splash.
shot 45 01-start
# The greeting is left with a swipe, then a language is chosen (Italian) and the
# theme confirmed, which leads to the sign in.
# Which window gets the touches, for the log.
adb shell dumpsys window | grep -E 'mCurrentFocus|mFocusedApp' || true
swipe_up 10 02-language
adb shell dumpsys window | grep -E 'mCurrentFocus|mFocusedApp' || true
tap 500 822 10 03-theme
tap 500 630 6 03-theme-again
# Where the button is when the title takes two lines.
tap 500 697 12 04-sign-in
# A tap on a field brings up the keyboard; then two of its letters are typed.
tap 500 450 6 05-field
tap 500 520 6 06-field
tap 150 850 4 07-typed
tap 500 850 4 08-typed
# Another app in front and back: the surface goes and comes.
adb shell input keyevent HOME
shot 5 09-home
adb shell am start -W -n "$package/.MainActivity"
shot 8 10-back-in-the-app

adb logcat -d >"$out/logcat.txt"
# What the system did with the app: starts, deaths, configuration changes.
grep -E 'ActivityManager|ActivityTaskManager|ANR ' "$out/logcat.txt" | grep -i applemusicrust | head -40 || true
grep -E 'AppleMusicRust|Fatal signal|F DEBUG' "$out/logcat.txt" | tail -80 || true
if grep -E 'AppleMusicRust.*(panicked|could not start)' "$out/logcat.txt" >/dev/null; then
    echo "the app failed, see the log"
    exit 1
fi
adb shell pidof "$package" || {
    echo "the app is no longer running"
    exit 1
}
