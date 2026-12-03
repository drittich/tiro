#!/usr/bin/env bash
# Checks that Tiro still cross-compiles for the phone: builds tiro-core and checks the Tauri crate for
# aarch64-linux-android, so a Linux-only dependency entering either fails here rather than on the phone.
set -euo pipefail

cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
# shellcheck source=android-env.sh
source scripts/android-env.sh

echo "Checking the Android build…"
cargo build -p tiro-core --target aarch64-linux-android
cargo check -p tiro --target aarch64-linux-android
