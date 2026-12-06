#!/usr/bin/env bash
# Ergon ships the committed assets/ folder, not frontend/. This rebuilds it from
# frontend/ and fails unless the result is exactly what is committed, so nothing
# reaches users that is not in the source. Run after `npm ci` in frontend/.
set -euo pipefail
cd "$(dirname "$0")/.."

# Start from nothing: a file left in assets/ that the build does not produce
# would still be compiled into the program.
rm -rf assets
(cd frontend && npm run build)

changed="$(git diff --name-status -- assets; git ls-files --others --exclude-standard -- assets | sed 's/^/?\t/')"
if [ -n "$changed" ]; then
  echo "assets/ is not what frontend/ builds:" >&2
  echo "$changed" >&2
  echo "Run 'npm run build' in frontend/ and commit assets/. (D here means a committed file the build does not make.)" >&2
  exit 1
fi
echo "OK: assets/ matches a fresh build of frontend/"
