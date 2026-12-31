#!/usr/bin/env bash
# Runs every test and reports how much of the code they reach.
#
#   bash tools/coverage.sh            the normal tests
#   sudo bash tools/coverage.sh       the drive tests as well
#
# Fails if less than MIN_LINES percent of the lines are reached.
# Needs cargo-llvm-cov, and everything tools/test.sh needs.
set -euo pipefail
cd "$(dirname "$0")/.."

min="${MIN_LINES:-74}"

# Every build and test below is measured, and counted in one report.
# shellcheck disable=SC1090
source <(cargo llvm-cov show-env --sh)
cargo llvm-cov clean --workspace

bash tools/test.sh
if [ "$(id -u)" = 0 ] && [ -z "${CI:-}" ]; then
    DRIVES_TARGET="${CARGO_TARGET_DIR:-target}" bash tools/test-drives.sh
else
    echo "Skipping the drive tests. They need root and a real system."
fi

cargo llvm-cov report --fail-under-lines "$min"
