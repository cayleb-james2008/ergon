#!/bin/bash
# The speed trial on one build: every variant takes the same asks in turns (scripts/model_eval.py --interleave).
#   bash .speed/run.sh KEYFILE [reps]
KEY="$1"; REPS="${2:-3}"
BIN=target/debug/ergon
python3 scripts/model_eval.py --key-file "$KEY" --model deepseek-v4.1-flash --tasks speed --interleave --reps "$REPS" --out eval.json \
  --env first ERGON_REASONING_EFFORT=first \
  --env pf ERGON_REASONING_EFFORT=first --env pf ERGON_PREFETCH=1 \
  --env pfb ERGON_REASONING_EFFORT=first --env pfb ERGON_PREFETCH=1 --env pfb ERGON_BATCH_HINT=1 \
  --env pfbl ERGON_REASONING_EFFORT=first --env pfbl ERGON_PREFETCH=1 --env pfbl ERGON_BATCH_HINT=1 --env pfbl ERGON_LEAN_TOOLS=1 \
  --env pfbls ERGON_REASONING_EFFORT=first --env pfbls ERGON_PREFETCH=1 --env pfbls ERGON_BATCH_HINT=1 --env pfbls ERGON_LEAN_TOOLS=1 --env pfbls ERGON_LEAN_STABLE=1 --env pfbls ERGON_SESSION_KEY=person \
  --env low ERGON_REASONING_EFFORT=first --env low ERGON_FIRST_EFFORT=low --env low ERGON_PREFETCH=1 --env low ERGON_BATCH_HINT=1 --env low ERGON_LEAN_TOOLS=1 \
  base=$BIN first=$BIN pf=$BIN pfb=$BIN pfbl=$BIN pfbls=$BIN low=$BIN
python3 - <<'PY'
import json
for label, rs in json.load(open("eval.json")).items():
    for r in rs:
        print("RESULT", label, r["task"], "rep", r["rep"], "ok" if r["ok"] else "FAIL", r["secs"], "s calls", json.dumps(r["model_calls"]), "| trace:", ",".join(t.replace("Tool: ", "") for t in r["trace"]), "| reply:", r["reply"][:160].replace("\n", " "))
PY
