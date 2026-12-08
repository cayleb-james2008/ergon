#!/usr/bin/env bash
# Scratch: runs the tool-vetting proof on the runner. Removed before the pull request lands.
set -uo pipefail
node --version; npm --version; python3 --version
cargo build --locked --bin ergon 2>&1 | tail -3
umask 077
printf %s "$OPENCODE_API_KEY" > "$RUNNER_TEMP/model-key"
python3 scripts/tool_vet_proof.py target/debug/ergon --key-file "$RUNNER_TEMP/model-key" --out proof-out 2>&1 | tee proof.txt
code=${PIPESTATUS[0]}
rm -f "$RUNNER_TEMP/model-key"
echo "=========== RESULT JSON ==========="
cat proof-out/tool-vet-proof.json 2>/dev/null | head -c 60000
echo "=========== SERVER LOG TAIL ==========="
tail -n 40 proof-out/server.log 2>/dev/null
echo "exit code: $code"
exit 0
