#!/bin/sh
# Checks for scripts/lab/aislot. Run it: sh scripts/lab/test_aislot.sh
here=$(cd "$(dirname "$0")" && pwd)
export AI_SLOT_DIR="$(mktemp -d)" AI_SLOT_POLL=0.2
log="$AI_SLOT_DIR/log"
fail() { echo "FAIL: $*"; exit 1; }

# Five at once, two slots: never more than two running, started in the order they arrived.
for i in 1 2 3 4 5; do
  "$here/aislot" sh -c "echo in $i >> $log; sleep 2; echo out $i >> $log" &
  sleep 0.5
done
wait
order=$(awk '$1=="in"{printf "%s", $2}' "$log")
[ "$order" = 12345 ] || fail "start order $order"
most=$(awk '$1=="in"{n++; if(n>m)m=n} $1=="out"{n--} END{print m}' "$log")
[ "$most" = 2 ] || fail "$most ran at once"

# A killed holder frees its slot; --status names holder and waiter; the wait limit gives up with 75.
AI_SLOTS=1 "$here/aislot" sleep 30 &
holder=$!
sleep 0.5
child=$(pgrep -P "$holder")
AI_SLOTS=1 AI_SLOT_WAIT=1 "$here/aislot" true 2> "$AI_SLOT_DIR/err"
[ $? = 75 ] || fail "wait limit did not give up"
grep -q "sleep 30" "$AI_SLOT_DIR/err" || fail "gave up without naming the holder"
AI_SLOTS=1 "$here/aislot" sh -c "echo took-over >> $log" &
next=$!
sleep 0.5
status=$(AI_SLOTS=1 "$here/aislot" --status)
echo "$status" | grep -q "slot1: .*sleep 30" || fail "status shows no holder: $status"
echo "$status" | grep -q "took-over" || fail "status shows no waiter: $status"
kill -9 "$holder"
wait "$next" || fail "the waiter failed after the holder was killed"
grep -q took-over "$log" || fail "a killed holder kept its slot"
kill $child 2>/dev/null

# The exit code passes through, and something the command leaves running does not keep the slot.
AI_SLOTS=1 "$here/aislot" sh -c "sleep 20 >/dev/null 2>&1 & echo \$! > $AI_SLOT_DIR/left; exit 7"
[ $? = 7 ] || fail "exit code lost"
AI_SLOTS=1 AI_SLOT_WAIT=2 "$here/aislot" true || fail "a leftover process kept the slot"
kill "$(cat "$AI_SLOT_DIR/left")"

rm -rf "$AI_SLOT_DIR"
echo "aislot: 5 at once on 2 slots ran in order $order, at most $most together; kill, wait limit, status, exit code, leftover all ok"
