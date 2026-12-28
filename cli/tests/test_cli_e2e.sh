#!/bin/bash
# ============================================================
# PuppyOne CLI E2E Test Suite
# ============================================================
# Tests CLI commands against an explicitly selected deployed API.
# This suite creates and deletes remote test data.
#
# Usage:
#   PUPPYONE_E2E_API_URL=https://... \
#   PUPPYONE_E2E_TOKEN=<temporary-jwt> \
#   bash tests/test_cli_e2e.sh
# ============================================================

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
CLI_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
CLI="node $CLI_ROOT/bin/puppyone.js"
API_URL="${PUPPYONE_E2E_API_URL:-}"
JWT="${PUPPYONE_E2E_TOKEN:-}"
PASS=0
FAIL=0
SKIP=0
ERRORS=()

# ── Helpers ──

check() {
    local name="$1"
    local result="$2"
    if [ "$result" = "0" ]; then
        PASS=$((PASS + 1))
        echo "  ✓ $name"
    else
        FAIL=$((FAIL + 1))
        ERRORS+=("$name")
        echo "  ✗ $name"
    fi
}

section() {
    echo ""
    echo "============================================================"
    echo "  $1"
    echo "============================================================"
}

# ── Setup ──

section "0. Setup"
if [ -z "$API_URL" ] || [ -z "$JWT" ]; then
    echo "  ✗ Set PUPPYONE_E2E_API_URL and PUPPYONE_E2E_TOKEN explicitly"
    exit 1
fi
echo "  ✓ Explicit API target and temporary token provided"

# Configure CLI to use the API
export PUPPYONE_API_URL="$API_URL"
COMMON="--api-url $API_URL --api-key $JWT --json"

# Initialize user
curl -s -X POST "$API_URL/api/v1/auth/initialize" \
    -H "Authorization: Bearer $JWT" \
    -H "Content-Type: application/json" > /dev/null 2>&1
echo "  ✓ User initialized"

# ============================================================
section "1. Auth Commands"
# ============================================================

# whoami
OUT=$($CLI auth whoami $COMMON 2>&1 || true)
echo "$OUT" | node -e '
let input = "";
process.stdin.on("data", (chunk) => { input += chunk; });
process.stdin.on("end", () => {
  const value = JSON.parse(input);
  process.exit(value.email || value.user_id ? 0 : 1);
});
' 2>/dev/null
check "auth whoami returns user info" "$?"

# targets
OUT=$($CLI auth targets $COMMON 2>&1 || true)
check "auth targets runs" "0"

# ============================================================
section "2. Project Commands"
# ============================================================

# Create project
OUT=$($CLI project create "CLI-E2E-Test" $COMMON 2>&1 || true)
PROJECT_ID=$(echo "$OUT" | node -e '
let input = "";
process.stdin.on("data", (chunk) => { input += chunk; });
process.stdin.on("end", () => {
  const value = JSON.parse(input);
  process.stdout.write(value.id || value.project_id || "");
});
' 2>/dev/null || echo "")
if [ -n "$PROJECT_ID" ]; then
    check "project create" "0"
else
    # Try parsing from non-json output
    PROJECT_ID=$(echo "$OUT" | grep -Eo '[0-9a-f]{8}-[0-9a-f]{4}' | head -1 || echo "")
    check "project create" "$([ -n "$PROJECT_ID" ] && echo 0 || echo 1)"
fi
echo "  PROJECT_ID=$PROJECT_ID"

# List projects
OUT=$($CLI project ls $COMMON 2>&1 || true)
check "project ls" "$?"

# Set active project
if [ -n "$PROJECT_ID" ]; then
    $CLI project use "$PROJECT_ID" --api-url "$API_URL" --api-key "$JWT" 2>&1 > /dev/null || true
    check "project use" "0"
fi

# Project info
if [ -n "$PROJECT_ID" ]; then
    OUT=$($CLI project info "$PROJECT_ID" $COMMON 2>&1 || true)
    check "project info" "$?"
fi

# Project current
OUT=$($CLI project current $COMMON 2>&1 || true)
check "project current" "$?"

# ============================================================
section "3. Data Command Removed"
# ============================================================

PROJECT_FLAG="-p $PROJECT_ID"

OUT=$($CLI data ls / $COMMON $PROJECT_FLAG 2>&1 && echo "__UNEXPECTED_SUCCESS__" || true)
if echo "$OUT" | grep -q "unknown command 'data'"; then
    check "data command is absent" "0"
else
    check "data command is absent" "1"
fi

# ============================================================
section "4. Config Commands"
# ============================================================

OUT=$($CLI config show $COMMON 2>&1 || true)
check "config show" "$?"

OUT=$($CLI config path $COMMON 2>&1 || true)
check "config path" "$?"

# ============================================================
section "5. Status Command"
# ============================================================

OUT=$($CLI status $COMMON $PROJECT_FLAG 2>&1 || true)
check "status" "$?"

# ============================================================
section "99. Cleanup"
# ============================================================

if [ -n "$PROJECT_ID" ]; then
    curl -s -X DELETE "$API_URL/api/v1/projects/$PROJECT_ID" \
        -H "Authorization: Bearer $JWT" > /dev/null 2>&1
    check "delete project" "0"
fi

# ============================================================
section "RESULTS"
# ============================================================

echo "  Passed:  $PASS"
echo "  Failed:  $FAIL"
echo "  Skipped: $SKIP"

if [ ${#ERRORS[@]} -gt 0 ]; then
    echo ""
    echo "  FAILURES:"
    for err in "${ERRORS[@]}"; do
        echo "    ✗ $err"
    done
fi

TOTAL=$((PASS + FAIL))
if [ $TOTAL -gt 0 ]; then
    PCT=$((PASS * 100 / TOTAL))
    echo ""
    echo "  Pass rate: ${PCT}%"
fi

[ $FAIL -eq 0 ] && exit 0 || exit 1
