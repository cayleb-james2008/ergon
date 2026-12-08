#!/bin/bash
# Quality gate for the speed change: today's setup against first-step thinking + prefetched look, same asks.
#   bash .speed/run4.sh KEYFILE tasks|cases
KEY="$1"; PART="$2"
BIN=target/debug/ergon
ENVS=(--env fast ERGON_REASONING_EFFORT=first --env fast ERGON_PREFETCH=1)
COMMON=(--key-file "$KEY" --model deepseek-v4.1-flash --out eval.json "${ENVS[@]}")
if [ "$PART" = tasks ]; then
  python3 scripts/model_eval.py "${COMMON[@]}" --tasks everyday --interleave --reps 4 base=$BIN fast=$BIN
else
  python3 scripts/model_eval.py "${COMMON[@]}" --cases evals/regressions.json --cases-only --case-reps 2 base=$BIN fast=$BIN
fi
python3 - <<'PY'
import json
for label, rs in json.load(open("eval.json")).items():
    for r in rs:
        print("RESULT", label, r["task"], "rep", r["rep"], "ok" if r["ok"] else "FAIL", r["secs"], "s | reply:", r["reply"][:200].replace("\n", " "))
PY
# (rerun after the build fix)
