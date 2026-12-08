#!/bin/bash
# Speed trial, round 3: the first-step-thinking + prefetched-look build, with the new batch line and the saved-file echo.
#   bash .speed/run3.sh KEYFILE [reps]
KEY="$1"; REPS="${2:-3}"
BIN=target/debug/ergon
python3 scripts/model_eval.py --key-file "$KEY" --model deepseek-v4.1-flash --tasks speed --interleave --reps "$REPS" --out eval.json \
  --env pf ERGON_REASONING_EFFORT=first --env pf ERGON_PREFETCH=1 \
  --env pfb ERGON_REASONING_EFFORT=first --env pfb ERGON_PREFETCH=1 --env pfb ERGON_BATCH_HINT=1 \
  --env pfbl ERGON_REASONING_EFFORT=first --env pfbl ERGON_PREFETCH=1 --env pfbl ERGON_BATCH_HINT=1 --env pfbl ERGON_LEAN_TOOLS=1 \
  --env pfble ERGON_REASONING_EFFORT=first --env pfble ERGON_PREFETCH=1 --env pfble ERGON_BATCH_HINT=1 --env pfble ERGON_LEAN_TOOLS=1 --env pfble ERGON_WRITE_ECHO=1 \
  base=$BIN pf=$BIN pfb=$BIN pfbl=$BIN pfble=$BIN
python3 - <<'PY'
import json
for label, rs in json.load(open("eval.json")).items():
    for r in rs:
        print("RESULT", label, r["task"], "rep", r["rep"], "ok" if r["ok"] else "FAIL", r["secs"], "s calls", json.dumps(r["model_calls"]), "| trace:", ",".join(t.replace("Tool: ", "") for t in r["trace"]), "| reply:", r["reply"][:160].replace("\n", " "))
PY
