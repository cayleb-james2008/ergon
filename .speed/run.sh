#!/bin/bash
# One copy of the speed trial: every arm on one build, tasks taken in turns (scripts/model_eval.py --interleave).
KEY="$1"
BIN=target/debug/ergon
python3 scripts/model_eval.py --key-file "$KEY" --model deepseek-v4.1-flash --tasks speed --interleave --reps 1 --out eval.json \
  --env first ERGON_REASONING_EFFORT=first \
  --env auto ERGON_REASONING_EFFORT=auto \
  --env lean ERGON_LEAN_TOOLS=1 \
  --env batch ERGON_BATCH_HINT=1 \
  --env all ERGON_LEAN_TOOLS=1 --env all ERGON_BATCH_HINT=1 --env all ERGON_REASONING_EFFORT=first \
  base=$BIN first=$BIN auto=$BIN lean=$BIN batch=$BIN all=$BIN
python3 - <<'PY'
import json
for label, rs in json.load(open("eval.json")).items():
    for r in rs:
        print("RESULT", label, r["task"], "rep", r["rep"], "ok" if r["ok"] else "FAIL", r["secs"], "s calls", json.dumps(r["model_calls"]), "|", "; ".join(s[:70] for s in r["steps"][-8:]), "| reply:", r["reply"][:120].replace("\n", " "))
PY
