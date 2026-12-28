#!/usr/bin/env bash

# Each target owns a distinct prefix. Drain all writers before returning a
# failure, so the caller cannot start rollback while a sibling is still writing.
# Invoke this directly from a `set -euo pipefail` step, never in an if/|| list:
# Bash disables errexit inside functions whose status is tested by their caller.
run_release_targets() {
  local task="$1"
  shift
  local pid status=0
  local -a pids=()
  if (( $# < 2 || $# % 2 )); then
    echo "Expected source and destination for each target." >&2
    return 2
  fi
  while (( $# )); do
    (
      set -euo pipefail
      echo "[release-upload] start $task $1"
      "$task" "$1" "$2"
      echo "[release-upload] complete $task $1"
    ) &
    pids+=("$!")
    shift 2
  done
  for pid in "${pids[@]}"; do
    wait "$pid" || status=1
  done
  if [ "$status" -ne 0 ]; then
    echo "Release target transfer failed; all target writers have stopped." >&2
  fi
  return "$status"
}
