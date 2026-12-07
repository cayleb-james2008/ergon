#!/usr/bin/env bash
# Builds a preinstalled voice pack: runs the real voice install once on a computer with internet, then tars the
# result so it can be unpacked into another computer's data folder (<data dir>/voice) with no download there.
# Same operating system and CPU type as the target (Linux x86_64 for the WSL2 laptop).
#   scripts/build-voice-pack.sh <path-to-ergon-binary> <output-dir>
# Output: voice-pack-<os>-<arch>.tar.gz split into 350 MB parts (*.part00, *.part01 ...) plus SHA256SUMS.
set -euo pipefail
BIN=$(realpath "$1"); OUT=$(mkdir -p "$2" && realpath "$2")
WORK=$(mktemp -d); PORT=$((20000 + RANDOM % 10000))
trap 'kill "$PID" 2>/dev/null || true; rm -rf "$WORK"' EXIT
ERGON_PORT=$PORT ERGON_DATA_DIR="$WORK/data" ERGON_UPDATE_MODE=off "$BIN" >"$WORK/ergon.log" 2>&1 & PID=$!
for _ in $(seq 60); do curl -fs "http://127.0.0.1:$PORT/api/voice/status" >/dev/null 2>&1 && break; sleep 1; done
curl -fs -X POST "http://127.0.0.1:$PORT/api/voice/install" -H 'Content-Type: application/json' -d '{"profile":"standard"}' >/dev/null
for _ in $(seq 1800); do
  S=$(curl -fs "http://127.0.0.1:$PORT/api/voice/status" | python3 -c 'import sys,json; d=json.load(sys.stdin); print(d["state"], d["progress"]["percent"], d["progress"].get("error") or "")')
  echo "$S"; case "$S" in ready*|installed*) break;; error*) echo "install failed" >&2; exit 1;; esac; sleep 2
done
kill "$PID"; wait "$PID" 2>/dev/null || true
NAME="voice-pack-$(uname -s | tr A-Z a-z)-$(uname -m)"
tar -C "$WORK/data" -czf - voice | split -b 350m -d - "$OUT/$NAME.tar.gz.part"
(cd "$OUT" && sha256sum "$NAME".tar.gz.part* > SHA256SUMS)
ls -la "$OUT"
