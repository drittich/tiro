#!/usr/bin/env bash
# Builds Tiro's signed release APK for the phone (arm64-v8a, Android 15 and later) at the workspace version, without
# changing it. `scripts/build-rpm.sh --apk` raises the version and builds the RPM and this APK together.
#
# The APK's version name is the workspace version and its version code is derived from it by Tauri:
# major * 1000000 + minor * 1000 + patch (0.8.4 is 8004), so every newer build installs over the last.
#
# The signing key lives outside the repo. Point the build at it with these variables, or put the same names without
# the TIRO_ANDROID_ prefix (storeFile, storePassword, keyAlias, keyPassword) in
# ~/.config/tiro-release/android-signing.properties (or the file TIRO_ANDROID_SIGNING names):
#   TIRO_ANDROID_KEYSTORE           the keystore file
#   TIRO_ANDROID_KEYSTORE_PASSWORD  its password
#   TIRO_ANDROID_KEY_ALIAS          the key's alias (default: tiro)
#   TIRO_ANDROID_KEY_PASSWORD       the key's password (default: the keystore's)
# `--check-signing` only checks that the key can be found, and builds nothing.
# The README says how to create the key. Keep it and its passwords backed up: an APK signed with another key can't
# install over the one on the phone without uninstalling it, which deletes its Meetings.
set -euo pipefail

cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

signing=${TIRO_ANDROID_SIGNING:-$HOME/.config/tiro-release/android-signing.properties}
property() {
  if [ -f "$signing" ]; then sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$signing" | tail -n 1; fi
}
keystore=${TIRO_ANDROID_KEYSTORE:-$(property storeFile)}
keystore=${keystore/#\~/$HOME}
export TIRO_ANDROID_KEYSTORE_PASSWORD=${TIRO_ANDROID_KEYSTORE_PASSWORD:-$(property storePassword)}
alias=${TIRO_ANDROID_KEY_ALIAS:-$(property keyAlias)}
alias=${alias:-tiro}
export TIRO_ANDROID_KEY_PASSWORD=${TIRO_ANDROID_KEY_PASSWORD:-$(property keyPassword)}
TIRO_ANDROID_KEY_PASSWORD=${TIRO_ANDROID_KEY_PASSWORD:-$TIRO_ANDROID_KEYSTORE_PASSWORD}

if [ -z "$keystore" ] || [ ! -f "$keystore" ] || [ -z "$TIRO_ANDROID_KEYSTORE_PASSWORD" ]; then
  echo "No signing key: set TIRO_ANDROID_KEYSTORE and TIRO_ANDROID_KEYSTORE_PASSWORD, or fill in $signing." >&2
  echo "The README's \"Building the Android app\" says how to create one." >&2
  exit 1
fi
case "$(realpath "$keystore")" in
  "$(pwd)"/*)
    echo "The signing key $keystore is inside the repository; keep it outside, where it can't be committed." >&2
    exit 1
    ;;
esac
[ "${1:-}" = --check-signing ] && exit 0

# shellcheck source=android-env.sh
source scripts/android-env.sh
# The Android Gradle plugin runs on JDK 17 to 21; use ~/.local/opt/jdk-21 when JAVA_HOME doesn't name one.
if [ -z "${JAVA_HOME:-}" ] && [ -d "$HOME/.local/opt/jdk-21" ]; then
  export JAVA_HOME=$HOME/.local/opt/jdk-21
fi
[ -n "${JAVA_HOME:-}" ] && export PATH="$JAVA_HOME/bin:$PATH"
export NDK_HOME=$ANDROID_NDK_HOME
build_tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)
IFS=. read -r major minor patch <<<"$version"
code=$((major * 1000000 + minor * 1000 + patch))
echo "Building the Tiro $version APK (version code $code)…"

# tauri.conf.json leaves the version to Cargo.toml, but Tauri versions an APK only from a configured one.
npm run tauri android build -- --apk --target aarch64 --config "{\"version\": \"$version\"}"

unsigned=src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk
badging=$("$build_tools/aapt2" dump badging "$unsigned")
if ! grep -q "versionCode='$code' versionName='$version'" <<<"$badging"; then
  echo "The APK's version isn't $version ($code):" >&2
  head -n 1 <<<"$badging" >&2
  exit 1
fi

out=target/android
mkdir -p "$out"
apk=$out/Tiro-$version-arm64.apk
"$build_tools/zipalign" -p -f 4 "$unsigned" "$out/aligned.apk"
"$build_tools/apksigner" sign --ks "$keystore" --ks-key-alias "$alias" \
  --ks-pass env:TIRO_ANDROID_KEYSTORE_PASSWORD --key-pass env:TIRO_ANDROID_KEY_PASSWORD \
  --out "$apk" "$out/aligned.apk"
rm -f "$out/aligned.apk" "$apk.idsig"
"$build_tools/apksigner" verify "$apk"

echo
echo "Built $apk. Install it on the phone (over an older Tiro, keeping its Meetings and settings) with:"
echo "  adb install -r $apk"
