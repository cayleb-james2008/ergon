#!/usr/bin/env bash
# Scratch: three real-model runs of the promises proof (removed before merge).
set -uo pipefail
umask 077
printf %s "$OPENCODE_API_KEY" > "$RUNNER_TEMP/model-key"
export ERGON_REAL_MODEL_KEY_FILE="$RUNNER_TEMP/model-key"
cargo test --locked --test promises --no-run 2>&1 | tail -3
for i in 1 2 3; do
  echo "=== real-model run $i ($(date -u +%H:%M:%S)) ==="
  cargo test --locked --test promises -- --ignored --nocapture 2>&1 | grep -v "^warning\|^ *Compiling\|^ *Finished\|^ *Running" | tail -80
done
rm -f "$RUNNER_TEMP/model-key"
# stamp 2
