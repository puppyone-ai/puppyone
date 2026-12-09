#!/usr/bin/env bash
set -euo pipefail

# One-command iOS verification script:
#   1. xcodegen generate
#   2. xcodebuild test (Debug, iOS Simulator)
#   3. mobile/tools/check_ios_structure.py
#   4. xcodebuild build (Release, iOS Simulator)
#   5. Optional (--stress): streaming render-count stress run (Scenarios A & C)
#
# Usage:
#   mobile/tools/verify_ios.sh [--sim <UDID>] [--stress] [--stress-out <dir>]

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
IOS_DIR="$ROOT/mobile/ios"
DERIVED="$IOS_DIR/build/dd"
SIM_ID="${IOS_SIM_ID:-}"
RUN_STRESS=0
STRESS_OUT="${TMPDIR:-/tmp}/puppyone-ios-stress"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --sim)
      SIM_ID="${2:?missing UDID after --sim}"
      shift 2
      ;;
    --stress)
      RUN_STRESS=1
      shift
      ;;
    --stress-out)
      STRESS_OUT="${2:?missing dir after --stress-out}"
      shift 2
      ;;
    -h|--help)
      sed -n '3,12p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$SIM_ID" ]]; then
  # Prefer the dedicated architecture simulator if present; never pick an arbitrary device.
  SIM_ID="$(xcrun simctl list devices available | awk -F '[()]' '/PuppyOne Arch/ {print $2; exit}')"
fi
if [[ -z "$SIM_ID" ]]; then
  echo "ERROR: Pass --sim <UDID> or set IOS_SIM_ID (no 'PuppyOne Arch' simulator found)." >&2
  exit 2
fi

DEST="platform=iOS Simulator,id=$SIM_ID"
echo "==> Simulator: $SIM_ID"

echo "==> [1/4] Generating Xcode project (xcodegen)"
(cd "$IOS_DIR" && xcodegen generate)

echo "==> [2/4] Running unit tests (Debug)"
TEST_LOG="$(mktemp)"
trap 'rm -f "$TEST_LOG"' EXIT
(cd "$IOS_DIR" && xcodebuild \
  -project PuppyOne.xcodeproj \
  -scheme PuppyOne \
  -destination "$DEST" \
  -derivedDataPath "$DERIVED" \
  test) >"$TEST_LOG" 2>&1 || {
  tail -n 80 "$TEST_LOG" >&2
  exit 1
}
grep -E 'Test Suite .* passed|Executed [0-9]+ tests|TEST SUCCEEDED|warning:' "$TEST_LOG" || true

echo "==> [3/4] Running structure checks (check_ios_structure.py)"
python3 "$ROOT/mobile/tools/check_ios_structure.py"
echo "check_ios_structure.py: OK"

echo "==> [4/4] Building Release (iOS Simulator)"
REL_LOG="$(mktemp)"
(cd "$IOS_DIR" && xcodebuild \
  -project PuppyOne.xcodeproj \
  -scheme PuppyOne \
  -configuration Release \
  -destination "$DEST" \
  -derivedDataPath "$DERIVED" \
  build) >"$REL_LOG" 2>&1 || {
  tail -n 80 "$REL_LOG" >&2
  rm -f "$REL_LOG"
  exit 1
}
grep -E 'BUILD SUCCEEDED|warning:' "$REL_LOG" || true
rm -f "$REL_LOG"

if [[ "$RUN_STRESS" -eq 1 ]]; then
  echo "==> [5/5] Running optional streaming stress scenarios (A & C)"
  mkdir -p "$STRESS_OUT"
  APP="$DERIVED/Build/Products/Debug-iphonesimulator/PuppyOne.app"
  xcrun simctl install "$SIM_ID" "$APP"
  # Warm-launch once after install so the freshly replaced bundle registers with SpringBoard/logd.
  xcrun simctl launch "$SIM_ID" ai.puppyone.mobile -PuppyOneSampleData >/dev/null 2>&1 || true
  sleep 2
  xcrun simctl terminate "$SIM_ID" ai.puppyone.mobile >/dev/null 2>&1 || true
  sleep 1

  run_scenario() {
    local label="$1"
    local open_arg="$2"
    shift 2
    local log_file="$STRESS_OUT/stress-${label}.log"
    xcrun simctl terminate "$SIM_ID" ai.puppyone.mobile >/dev/null 2>&1 || true
    sleep 1
    xcrun simctl spawn "$SIM_ID" log stream --style compact --predicate 'subsystem == "ai.puppyone.mobile"' >"$log_file" 2>&1 &
    local log_pid=$!
    sleep 2
    xcrun simctl launch "$SIM_ID" ai.puppyone.mobile \
      -PuppyOneSampleData -PuppyOneRenderLog -PuppyOneOpen "$open_arg" "$@" >/dev/null
    sleep 22
    xcrun simctl terminate "$SIM_ID" ai.puppyone.mobile >/dev/null 2>&1 || true
    kill "$log_pid" >/dev/null 2>&1 || true
    wait "$log_pid" >/dev/null 2>&1 || true
    echo "--- Scenario $label ($log_file) ---"
    grep -E '\[render |\[stress\]' "$log_file" || true
    if ! grep -q '\[stress\] end' "$log_file"; then
      echo "ERROR: Scenario $label did not record '[stress] end' in $log_file" >&2
      exit 1
    fi
  }

  run_scenario "A" "comp:todo,chat:c2" -PuppyOneStress c2
  run_scenario "C" "comp:todo,chat:c2" -PuppyOneStress c2 -PuppyOneLongChat 50
fi

echo "==> ALL CHECKS PASSED"
