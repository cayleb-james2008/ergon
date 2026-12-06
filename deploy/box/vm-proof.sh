#!/usr/bin/env bash
# Checks a finished box from a computer that is on its private network (run it there, as a normal user).
#   vm-proof.sh <base-domain> <box-public-ip> <box-private-ip> <ergon-admin-password> [public-site-name]
# Prints PASS/FAIL per check. "Outside" checks use the box's public address from this same computer
# with the private network bypassed, so they show what a stranger sees.
set -u
BASE=$1 PUB=$2 PRIV=$3 PW=$4 SITE=${5:-}
fails=0
t() { # t NAME EXPECTED ACTUAL
  if [ "$2" = "$3" ]; then echo "PASS  $1 ($3)"; else echo "FAIL  $1: wanted $2, got $3"; fails=$((fails+1)); fi
}
code() { curl -s -o /dev/null -m 10 -w '%{http_code}' "$@"; }
closed() { nc -z -w 3 "$1" "$2" 2>/dev/null && echo open || echo closed; }

t "Ergon health over the private network" 200 "$(code "https://ergon.$BASE/api/health")"
tok=$(curl -s -m 10 -H 'Content-Type: application/json' -d "{\"username\":\"admin\",\"password\":\"$PW\"}" "https://ergon.$BASE/api/auth/login" | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
t "admin can sign in over the private network" yes "$([ -n "$tok" ] && echo yes || echo no)"
t "admin console answers over the private network" 200 "$(code -H "Authorization: Bearer $tok" "https://ergon.$BASE/api/management/installer/token" -X POST -d '{}' -H 'Content-Type: application/json')"
t "Coolify answers over the private network (login page redirect)" 302 "$(code "https://coolify.$BASE/")"

t "Ergon from outside" 403 "$(code --resolve "ergon.$BASE:443:$PUB" "https://ergon.$BASE/api/health")"
t "Coolify from outside" 403 "$(code --resolve "coolify.$BASE:443:$PUB" "https://coolify.$BASE/")"
t "network sign-in (hs) from outside" 200 "$(code --resolve "hs.$BASE:443:$PUB" "https://hs.$BASE/health")"
t "plain http from outside only redirects" 301 "$(code --resolve "ergon.$BASE:80:$PUB" "http://ergon.$BASE/")"
[ -z "$SITE" ] || t "opted-in public site from outside" 200 "$(code --resolve "$SITE.$BASE:443:$PUB" "https://$SITE.$BASE/")"

for p in 22 8000 6001 6002 8080; do t "port $p from outside" closed "$(closed "$PUB" $p)"; done
for p in 22 8000; do t "port $p over the private network" open "$(closed "$PRIV" $p)"; done
echo
[ $fails = 0 ] && echo "ALL PASSED" || echo "$fails FAILED"
exit $((fails > 0))
