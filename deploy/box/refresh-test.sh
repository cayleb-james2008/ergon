#!/usr/bin/env bash
# Checks the refresh step's way back without a box: the real refresh_main from install-box.sh, with the box's parts faked.
#   deploy/box/refresh-test.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
fn=$(sed -n '/^refresh_main() {/,/^}/p' "$here/install-box.sh")
[ -n "$fn" ] || { echo "FAIL  refresh_main not found"; exit 1; }
fails=0
run() { # run GOOD: the faked proxy_setup rewrites the files; the box's own check passes only when GOOD=1
  local dir; dir=$(mktemp -d)
  mkdir -p "$dir/proxy/dynamic" "$dir/proxy/offnet"
  echo old-rules > "$dir/proxy/dynamic/ergon-box.yaml"; echo old-page > "$dir/proxy/offnet/index.html"
  (
    GOOD=$1; CONF=$dir/box.conf; echo "COOLIFY_TOKEN=x" > "$CONF"; . "$CONF"; HS_HOST=hs.test
    die() { echo "error: $*" >&2; exit 1; }
    docker() { case "$1" in ps) if [ "${2:-}" = "-a" ]; then echo abc123; else echo "hs headscale/headscale:v0.29.7"; fi ;; esac; return 0; }
    curl() { echo 200; }
    proxy_setup() { echo new-rules > "$dir/proxy/dynamic/ergon-box.yaml"; echo new-page > "$dir/proxy/offnet/index.html"; }
    rules_live() { [ "$GOOD" = 1 ]; }
    eval "${fn//\/data\/coolify\/proxy/$dir/proxy}"
    refresh_main
  ) >/dev/null 2>&1
  echo "$? $(cat "$dir/proxy/dynamic/ergon-box.yaml") $(cat "$dir/proxy/offnet/index.html")"
  rm -rf "$dir"
}
t() { if [ "$2" = "$3" ]; then echo "PASS  $1"; else echo "FAIL  $1: wanted '$2', got '$3'"; fails=$((fails+1)); fi; }
t "a refresh that checks out keeps the new rules and page" "0 new-rules new-page" "$(run 1)"
t "a refresh whose check fails puts the old rules and page back" "1 old-rules old-page" "$(run 0)"
[ $fails = 0 ] && echo "ALL PASSED" || { echo "$fails FAILED"; exit 1; }
