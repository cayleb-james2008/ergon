#!/bin/sh
# Checks for scripts/lab/aislot. Run it: sh scripts/lab/test_aislot.sh
here=$(cd "$(dirname "$0")" && pwd)
export AI_SLOT_DIR="$(mktemp -d)" AI_SLOT_POLL=0.2
log="$AI_SLOT_DIR/log"
fail() { echo "FAIL: $*"; exit 1; }

# Five short runs at once, two slots: never more than two running, started in the order they arrived.
for i in 1 2 3 4 5; do
  "$here/aislot" --max 1m sh -c "echo in $i >> $log; sleep 2; echo out $i >> $log" &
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
echo "$status" | grep -q "slot1 .*sleep 30" || fail "status shows no holder: $status"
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


# A lock put on a slot file by hand, with no command running under aislot, does not block.
flock "$AI_SLOT_DIR/slot1" sleep 20 &
hand=$!
sleep 0.3
AI_SLOTS=1 AI_SLOT_WAIT=5 "$here/aislot" true || fail "a hand-held lock blocked the place"
kill $(pgrep -P "$hand") "$hand" 2>/dev/null

# A record left by a process that is gone is not shown as a holder.
echo "pid 999999999 in /gone: nothing" > "$AI_SLOT_DIR/slot1.who"
"$here/aislot" --status | grep -q "/gone" && fail "a stale record is still shown"

# A silent command is ended at its limit, with everything it started, and the log says so.
AI_SLOTS=1 AI_SLOT_GRACE=1 "$here/aislot" --max 2s sh -c "sleep 30 & echo \$! > $AI_SLOT_DIR/deep; wait" 2>/dev/null
[ $? = 124 ] || fail "a silent command was not ended at its limit"
kill -0 "$(cat "$AI_SLOT_DIR/deep")" 2>/dev/null && fail "what the ended command started still runs"
grep -q "no progress for 2s" "$log" || fail "ending it was not logged"
AI_SLOTS=1 AI_SLOT_WAIT=2 "$here/aislot" true || fail "the place was not freed after the limit"

# Output, or a watched file that grows, restarts the clock; --status shows the limit.
out=$("$here/aislot" --max 2s sh -c 'for i in 1 2 3 4 5; do echo .; sleep 0.8; done') || fail "a command that kept printing was ended"
[ "$(echo "$out" | wc -l)" = 5 ] || fail "output lost: $out"
"$here/aislot" --max 2s --watch "$AI_SLOT_DIR/grows" sh -c "for i in 1 2 3 4 5; do echo . >> $AI_SLOT_DIR/grows; sleep 0.8; done" || fail "a command whose file kept growing was ended"
"$here/aislot" --max 10h sleep 2 &
sleep 0.5
"$here/aislot" --status | grep -q "ends after 180m without progress" || fail "limit not shown or not capped at 3 hours"
wait

# Lanes. Long runs never run together, and a later short run does not wait behind a queued long one.
run() { "$here/aislot" --max "$1" sh -c "echo in $2 >> $log; sleep $3; echo out $2 >> $log" & sleep 0.4; }
: > "$log"
run 40m L1 3
run 40m L2 1
run 10m S1 1
wait
[ "$(awk '$1=="in"{printf "%s ", $2}' "$log")" = "L1 S1 L2 " ] || fail "short run waited behind a long one: $(tr '\n' ' ' < "$log")"
awk '$2 ~ /^L/ { if ($1=="in") { if (++n > 1) bad=1 } else n-- } END { exit bad }' "$log" || fail "two long runs ran together"

# A second short run takes the long place when it is free...
: > "$log"
run 10m S1 2
run 10m S2 1
"$here/aislot" --status > "$AI_SLOT_DIR/st"
grep -q "slot1 (short lane)" "$AI_SLOT_DIR/st" && grep -q "slot2 (short run on the long lane)" "$AI_SLOT_DIR/st" || fail "lanes not shown: $(cat "$AI_SLOT_DIR/st")"
wait
[ "$(head -n 2 "$log" | tr '\n' ' ')" = "in S1 in S2 " ] || fail "second short run did not use the free long place"
# ...and waits when a long run holds it.
: > "$log"
run 40m L1 3
run 10m S1 1
run 10m S2 1
"$here/aislot" --status > "$AI_SLOT_DIR/st"
grep -A1 "waiting for the short lane" "$AI_SLOT_DIR/st" | grep -q "S2" || fail "queued short run not shown: $(cat "$AI_SLOT_DIR/st")"
ls "$AI_SLOT_DIR" | grep -q "^wait\.0\." || fail "with both places taken, the queued short run must stay ahead of old waiters: $(ls "$AI_SLOT_DIR")"
wait
[ "$(awk '$2=="S2" && $1=="in"{print NR}' "$log")" -gt "$(awk '$2=="S1" && $1=="out"{print NR}' "$log")" ] || fail "second short run did not wait: $(tr '\n' ' ' < "$log")"

# A short run with room in its lane goes ahead of runs the first aislot queued, which sort by file name.
run 40m L1 2
printf 'pid %s: queued by the first aislot\n' $$ > "$AI_SLOT_DIR/wait.1000000000000000000.$$"
AI_SLOTS=1 "$here/aislot" --max 10m true > /dev/null 2>&1 &
quick=$!
sleep 0.8
ls "$AI_SLOT_DIR" | grep "^wait\." | sort | head -n 1 | grep -q "^wait\.0\.[0-9]*\.$quick$" || fail "a short run does not sort ahead of old waiters: $(ls "$AI_SLOT_DIR")"
rm -f "$AI_SLOT_DIR/wait.1000000000000000000.$$"
wait

rm -rf "$AI_SLOT_DIR"
echo "aislot: lanes ok; 5 short on 2 slots ran in order $order, at most $most together; kill, wait limit, status, exit code, leftover, hand lock, stale record, time limit, progress all ok"
