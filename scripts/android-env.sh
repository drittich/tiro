# Source this to cross-compile Tiro for the phone (aarch64-linux-android) with the Android NDK's clang.
# Finds the NDK from ANDROID_NDK_HOME, or else the newest one under ANDROID_HOME/ndk (ANDROID_HOME defaults to
# Android Studio's ~/Android/Sdk). Needs `rustup target add aarch64-linux-android`.

ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk" ]; then
  ANDROID_NDK_HOME=$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)
fi
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "No Android NDK found: set ANDROID_NDK_HOME, or install one under \$ANDROID_HOME/ndk." >&2
  return 1 2>/dev/null || exit 1
fi
export ANDROID_HOME ANDROID_NDK_HOME
export ANDROID_NDK_ROOT=$ANDROID_NDK_HOME

# The phone's minimum SDK (Android 15); the NDK names its clang wrappers after it.
android_api=${ANDROID_API:-35}
android_bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_aarch64_linux_android=$android_bin/aarch64-linux-android$android_api-clang
export CXX_aarch64_linux_android=$android_bin/aarch64-linux-android$android_api-clang++
export AR_aarch64_linux_android=$android_bin/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
# The phone has no system libopus, so audiopus_sys builds its bundled copy, whose CMakeLists asks for a CMake
# older than 3.5; CMake 4 refuses that without this.
export CMAKE_POLICY_VERSION_MINIMUM=3.5
unset android_api android_bin
