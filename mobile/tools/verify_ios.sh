#!/usr/bin/env bash
set -euo pipefail

# One-command iOS verification script:
#   1. xcodegen generate
#   2. xcodebuild test (Debug, iOS Simulator)
#   3. mobile/tools/check_ios_structure.py
#   4. xcodebuild build (Release, iOS Simulator)
#   Steps 2 and 4 fail on any compiler warning in our own Swift (the generated bindings excepted).
#   5. Optional (--stress): streaming stress runs (A: 2 turns, C: 51, D: 201, C-slow: 51 with 150 ms reads)
#   6. Optional (--shots): sample-mode screenshots compared with a baseline folder
#
# Usage:
#   mobile/tools/verify_ios.sh [--sim <UDID>] [--results <dir>] [--stress] [--stress-out <dir>]
#                              [--shots] [--shots-baseline <dir>] [--shots-out <dir>]
#
# --results keeps the build logs and the test result bundle (tests.xcresult) in <dir> (CI uploads it).
# --shots compares each shot below the status bar with <baseline>/before-<name>.png and fails above
# 0.5% changed pixels. A missing baseline file is recorded from the new shot (and reported).

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
IOS_DIR="$ROOT/mobile/ios"
DERIVED="$IOS_DIR/build/dd"
SIM_ID="${IOS_SIM_ID:-}"
RUN_STRESS=0
STRESS_OUT="${TMPDIR:-/tmp}/puppyone-ios-stress"
RUN_SHOTS=0
SHOTS_BASELINE="${IOS_SHOTS_BASELINE:-}"
SHOTS_OUT="${TMPDIR:-/tmp}/puppyone-ios-shots"
RESULTS_DIR="${IOS_RESULTS_DIR:-}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --sim)
      SIM_ID="${2:?missing UDID after --sim}"
      shift 2
      ;;
    --results)
      RESULTS_DIR="${2:?missing dir after --results}"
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
    --shots)
      RUN_SHOTS=1
      shift
      ;;
    --shots-baseline)
      SHOTS_BASELINE="${2:?missing dir after --shots-baseline}"
      shift 2
      ;;
    --shots-out)
      SHOTS_OUT="${2:?missing dir after --shots-out}"
      shift 2
      ;;
    -h|--help)
      sed -n '4,19p' "$0"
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

if [[ "$RUN_SHOTS" -eq 1 && -z "$SHOTS_BASELINE" ]]; then
  echo "ERROR: --shots needs --shots-baseline <dir> (or IOS_SHOTS_BASELINE)." >&2
  exit 2
fi

# The Rust bridge is built separately and is not checked in; without it the Xcode build fails with
# hundreds of unrelated errors, so stop early with the one command that fixes it.
MISSING=()
[[ -d "$IOS_DIR/Bridge/PuppyCore.xcframework" ]] || MISSING+=("mobile/ios/Bridge/PuppyCore.xcframework")
[[ -f "$IOS_DIR/PuppyOne/Generated/po_mobile.swift" ]] || MISSING+=("mobile/ios/PuppyOne/Generated/po_mobile.swift")
if [[ ${#MISSING[@]} -gt 0 ]]; then
  printf 'ERROR: missing %s\n' "${MISSING[@]}" >&2
  echo "Build the Rust bridge first: mobile/tools/build_bridge_ios.sh" >&2
  exit 2
fi

DEST="platform=iOS Simulator,id=$SIM_ID"
echo "==> Simulator: $SIM_ID"

if [[ -n "$RESULTS_DIR" ]]; then
  mkdir -p "$RESULTS_DIR"
  RESULTS_DIR="$(cd "$RESULTS_DIR" && pwd)"
  LOG_DIR="$RESULTS_DIR"
else
  LOG_DIR="$(mktemp -d)"
  trap 'rm -rf "$LOG_DIR"' EXIT
fi

# Prints the warnings xcodebuild reported for our own Swift files, once each.
own_warnings() {
  grep -E '\.swift:[0-9]+:[0-9]+: warning:' "$1" | grep -v '/Generated/' | sort -u || true
}
fail_on_warnings() {
  local found
  found="$(own_warnings "$1")"
  if [[ -n "$found" ]]; then
    echo "$found" >&2
    echo "ERROR: $2 has $(wc -l <<<"$found" | tr -d ' ') compiler warning(s) in our Swift" >&2
    exit 1
  fi
}

echo "==> [1] Generating Xcode project (xcodegen)"
(cd "$IOS_DIR" && xcodegen generate)

echo "==> [2] Running unit and UI tests (Debug)"
TEST_LOG="$LOG_DIR/tests.log"
RESULT_ARGS=()
if [[ -n "$RESULTS_DIR" ]]; then
  rm -rf "$RESULTS_DIR/tests.xcresult"
  RESULT_ARGS=(-resultBundlePath "$RESULTS_DIR/tests.xcresult")
fi
(cd "$IOS_DIR" && xcodebuild \
  -project PuppyOne.xcodeproj \
  -scheme PuppyOne \
  -destination "$DEST" \
  -parallel-testing-enabled NO \
  -derivedDataPath "$DERIVED" \
  ${RESULT_ARGS[@]+"${RESULT_ARGS[@]}"} \
  test) >"$TEST_LOG" 2>&1 || {
  grep -E ': error:|error: -\[' "$TEST_LOG" >&2 || true
  tail -n 80 "$TEST_LOG" >&2
  exit 1
}
grep -E 'Test Suite .* passed|Executed [0-9]+ tests|TEST SUCCEEDED' "$TEST_LOG" || true
python3 "$ROOT/tools/check_mobile_results.py" ios "$TEST_LOG"
fail_on_warnings "$TEST_LOG" "The Debug build"

echo "==> [3] Running structure checks (check_ios_structure.py)"
python3 "$ROOT/mobile/tools/check_ios_structure.py"
echo "check_ios_structure.py: OK"

echo "==> [4] Building Release (iOS Simulator)"
REL_LOG="$LOG_DIR/release.log"
(cd "$IOS_DIR" && xcodebuild \
  -project PuppyOne.xcodeproj \
  -scheme PuppyOne \
  -configuration Release \
  -destination "$DEST" \
  -derivedDataPath "$DERIVED" \
  build) >"$REL_LOG" 2>&1 || {
  grep -E ': error:' "$REL_LOG" >&2 || true
  tail -n 80 "$REL_LOG" >&2
  exit 1
}
grep -E 'BUILD SUCCEEDED' "$REL_LOG" || true
fail_on_warnings "$REL_LOG" "The Release build"

if [[ "$RUN_STRESS" -eq 1 || "$RUN_SHOTS" -eq 1 ]]; then
  APP="$DERIVED/Build/Products/Debug-iphonesimulator/PuppyOne.app"
  xcrun simctl boot "$SIM_ID" >/dev/null 2>&1 || true
  xcrun simctl install "$SIM_ID" "$APP"
  # Warm-launch once after install so the freshly replaced bundle registers with SpringBoard/logd.
  xcrun simctl launch "$SIM_ID" ai.puppyone.mobile -PuppyOneSampleData >/dev/null 2>&1 || true
  sleep 2
  xcrun simctl terminate "$SIM_ID" ai.puppyone.mobile >/dev/null 2>&1 || true
  sleep 1
fi

if [[ "$RUN_STRESS" -eq 1 ]]; then
  echo "==> [5] Running streaming stress scenarios (A, C, D, C-slow)"
  mkdir -p "$STRESS_OUT"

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
  run_scenario "D" "comp:todo,chat:c2" -PuppyOneStress c2 -PuppyOneLongChat 200
  run_scenario "C-slow" "comp:todo,chat:c2" -PuppyOneStress c2 -PuppyOneLongChat 50 -PuppyOneStressReadDelayMs 150
fi

if [[ "$RUN_SHOTS" -eq 1 ]]; then
  echo "==> [6] Sample-mode screenshots vs $SHOTS_BASELINE"
  mkdir -p "$SHOTS_OUT" "$SHOTS_BASELINE"
  DIFF_BIN="$DERIVED/shot_diff"
  xcrun swiftc -O "$ROOT/mobile/tools/shot_diff.swift" -o "$DIFF_BIN"
  SHOT_FAILED=0

  # name | -PuppyOneOpen value ("-" for none) | seconds to wait for navigation and sheets to settle
  SHOTS=(
    "home|-|6"
    "comp|comp:todo|6"
    "comp-mac|comp:mac|6"
    "chat|comp:todo,chat:c2|9"
    "approval|comp:mac,chat:c3|9"
    "files|files:todo|6"
    "screen|screen:todo|6"
    "settings|settings:todo|6"
  )
  for entry in "${SHOTS[@]}"; do
    IFS='|' read -r name open_arg wait_s <<<"$entry"
    xcrun simctl terminate "$SIM_ID" ai.puppyone.mobile >/dev/null 2>&1 || true
    sleep 1
    if [[ "$open_arg" == "-" ]]; then
      xcrun simctl launch "$SIM_ID" ai.puppyone.mobile -PuppyOneSampleData >/dev/null
    else
      xcrun simctl launch "$SIM_ID" ai.puppyone.mobile -PuppyOneSampleData -PuppyOneOpen "$open_arg" >/dev/null
    fi
    sleep "$wait_s"
    shot="$SHOTS_OUT/$name.png"
    xcrun simctl io "$SIM_ID" screenshot --type=png "$shot" >/dev/null 2>&1
    base="$SHOTS_BASELINE/before-$name.png"
    if [[ ! -f "$base" ]]; then
      cp "$shot" "$base"
      echo "  $name: no baseline, recorded $base"
      continue
    fi
    # 190 px = the status bar on a 3x iPhone; its clock always differs.
    if result="$("$DIFF_BIN" "$shot" "$base" 190 0.5)"; then
      echo "  $name: $result changed below the status bar"
    else
      echo "  $name: $result changed below the status bar  <-- FAILED ($shot)"
      SHOT_FAILED=1
    fi
  done
  xcrun simctl terminate "$SIM_ID" ai.puppyone.mobile >/dev/null 2>&1 || true
  if [[ "$SHOT_FAILED" -ne 0 ]]; then
    echo "ERROR: screenshots differ from the baseline" >&2
    exit 1
  fi
fi

echo "==> ALL CHECKS PASSED"
