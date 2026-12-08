#!/bin/sh
# Scratch: the same plain "test these ideas" asks on today's main and on the fix, side by side. Never merged.
set -eu
python3 -m pip install --quiet openpyxl 2>/dev/null || true
base=43b644661
cargo build --locked --bin ergon
cp target/debug/ergon "$RUNNER_TEMP/ergon-fix"
cp -r scripts "$RUNNER_TEMP/scripts"
git checkout -q $base
cargo build --locked --bin ergon
cp target/debug/ergon "$RUNNER_TEMP/ergon-base"
out="$RUNNER_TEMP/proof"; mkdir -p "$out/base" "$out/fix"
export IDEA_ASKS=explicit,loose,plain IDEA_REPS=2
python3 "$RUNNER_TEMP/scripts/real_model_proof.py" "$RUNNER_TEMP/ergon-base" --key-file "$1" --only reliable --out "$out/base" > "$out/base.txt" 2>&1 &
pa=$!
python3 "$RUNNER_TEMP/scripts/real_model_proof.py" "$RUNNER_TEMP/ergon-fix" --key-file "$1" --only reliable --out "$out/fix" > "$out/fix.txt" 2>&1 &
pb=$!
wait $pa || true
wait $pb || true
for f in "$out"/base/*.md "$out"/fix/*.md; do echo "=================== $f"; cat "$f"; done
cat "$out/base.txt" "$out/fix.txt"
