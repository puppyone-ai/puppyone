#!/usr/bin/env bash
# Builds po-mobile for iOS and writes what the Xcode project links:
#   ios/Bridge/PuppyCore.xcframework   (static library + C header + module map)
#   ios/PuppyOne/Generated/po_mobile.swift
#   ios/PuppyOne/Resources/desktop-cloud.json   (the same endpoints desktop uses)
# Usage: mobile/tools/build_bridge_ios.sh [--device] [--release]
#   default: simulator only (aarch64-apple-ios-sim), debug.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
MOBILE="$ROOT/mobile"
export PATH="$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
export CARGO_TARGET_DIR="$TARGET_DIR"
export IPHONEOS_DEPLOYMENT_TARGET=26.0

PROFILE=debug
CARGO_PROFILE=()
TARGETS=(aarch64-apple-ios-sim)
for arg in "$@"; do
  case "$arg" in
    --device) TARGETS+=(aarch64-apple-ios) ;;
    --release) PROFILE=release; CARGO_PROFILE=(--release) ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

cd "$ROOT"
for target in "${TARGETS[@]}"; do
  cargo build -p po-mobile --lib --target "$target" ${CARGO_PROFILE[@]+"${CARGO_PROFILE[@]}"}
done

GEN="$(mktemp -d)"
cargo run -q -p po-mobile-bindgen --bin uniffi-bindgen -- generate \
  --library "$TARGET_DIR/aarch64-apple-ios-sim/$PROFILE/libpo_mobile.a" \
  --language swift --no-format --out-dir "$GEN"

HEADERS="$GEN/include"
mkdir -p "$HEADERS"
cp "$GEN/po_mobileFFI.h" "$HEADERS/"
cp "$GEN/po_mobileFFI.modulemap" "$HEADERS/module.modulemap"

BRIDGE="$MOBILE/ios/Bridge"
mkdir -p "$BRIDGE"
rm -rf "$BRIDGE/PuppyCore.xcframework"
ARGS=()
for target in "${TARGETS[@]}"; do
  ARGS+=(-library "$TARGET_DIR/$target/$PROFILE/libpo_mobile.a" -headers "$HEADERS")
done
xcodebuild -create-xcframework "${ARGS[@]}" -output "$BRIDGE/PuppyCore.xcframework" >/dev/null

mkdir -p "$MOBILE/ios/PuppyOne/Generated"
cp "$GEN/po_mobile.swift" "$MOBILE/ios/PuppyOne/Generated/po_mobile.swift"

CLOUD="$MOBILE/ios/PuppyOne/Resources/desktop-cloud.json"
if [[ -n "${VITE_DESKTOP_CLOUD_API_URL:-}" && -n "${VITE_DESKTOP_CLOUD_WEB_URL:-}" ]]; then
  printf '{"schemaVersion": 1, "apiBase": "%s", "webOrigin": "%s"}\n' \
    "$VITE_DESKTOP_CLOUD_API_URL" "$VITE_DESKTOP_CLOUD_WEB_URL" > "$CLOUD"
elif [[ -f "$ROOT/target/debug/desktop-cloud.json" ]]; then
  cp "$ROOT/target/debug/desktop-cloud.json" "$CLOUD"
elif [[ ! -f "$CLOUD" ]]; then
  echo "no cloud configuration: set VITE_DESKTOP_CLOUD_API_URL / VITE_DESKTOP_CLOUD_WEB_URL" >&2
  exit 1
fi
echo "bridge ready: ${TARGETS[*]} ($PROFILE)"
