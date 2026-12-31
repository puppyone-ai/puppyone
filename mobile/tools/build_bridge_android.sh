#!/usr/bin/env bash
# Builds po-mobile for Android (arm64-v8a) and writes what the Gradle app uses:
#   android/app/src/main/jniLibs/arm64-v8a/libpo_mobile.so
#   android/app/src/main/java/uniffi/po_mobile/po_mobile.kt
#   android/app/src/main/assets/desktop-cloud.json   (the same endpoints desktop uses)
# Usage: mobile/tools/build_bridge_android.sh [--release]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
MOBILE="$ROOT/mobile"
export PATH="$HOME/.cargo/bin:$PATH"
ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
NDK="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
HOST_TAG="$(uname -s | tr '[:upper:]' '[:lower:]')-x86_64"
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/$HOST_TAG/bin"
API=31
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
export CARGO_TARGET_DIR="$TARGET_DIR"

PROFILE=debug
CARGO_PROFILE=()
for arg in "$@"; do
  case "$arg" in
    --release) PROFILE=release; CARGO_PROFILE=(--release) ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

export CC_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android$API-clang"
export CXX_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android$API-clang++"
export AR_aarch64_linux_android="$TOOLCHAIN/llvm-ar"
export RANLIB_aarch64_linux_android="$TOOLCHAIN/llvm-ranlib"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"

cd "$ROOT"
cargo build --locked -p po-mobile --lib --target aarch64-linux-android ${CARGO_PROFILE[@]+"${CARGO_PROFILE[@]}"}
SO="$TARGET_DIR/aarch64-linux-android/$PROFILE/libpo_mobile.so"

JNI="$MOBILE/android/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$JNI"
cp "$SO" "$JNI/libpo_mobile.so"
# The C++ runtime the core's native parts link against.
cp "$NDK/toolchains/llvm/prebuilt/$HOST_TAG/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$JNI/"

cargo run --locked -q -p po-mobile-bindgen --bin uniffi-bindgen -- generate \
  --library "$SO" --language kotlin --no-format \
  --out-dir "$MOBILE/android/app/src/main/java"

ASSETS="$MOBILE/android/app/src/main/assets"
mkdir -p "$ASSETS"
CLOUD="$ASSETS/desktop-cloud.json"
if [[ -n "${VITE_DESKTOP_CLOUD_API_URL:-}" && -n "${VITE_DESKTOP_CLOUD_WEB_URL:-}" ]]; then
  printf '{"schemaVersion": 1, "apiBase": "%s", "webOrigin": "%s"}\n' \
    "$VITE_DESKTOP_CLOUD_API_URL" "$VITE_DESKTOP_CLOUD_WEB_URL" > "$CLOUD"
elif [[ -f "$ROOT/target/debug/desktop-cloud.json" ]]; then
  cp "$ROOT/target/debug/desktop-cloud.json" "$CLOUD"
elif [[ ! -f "$CLOUD" ]]; then
  echo "no cloud configuration: set VITE_DESKTOP_CLOUD_API_URL / VITE_DESKTOP_CLOUD_WEB_URL" >&2
  exit 1
fi
echo "bridge ready: arm64-v8a ($PROFILE)"
