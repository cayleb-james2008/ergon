# Locks per file, not per process

What changed: the last 36 process-wide locks in `src/` (connectors, secret vault, file history, tripwire log,
desk, API keys, records, improve, signals, MCP, plugins, pipelines and more) are one lock per file, through
`lock_file!` / `tools::path_lock`. `live_runs.json` (every person's running chats, rewritten at each step) is now one
file per person, `live_runs/<person>.json`; the first boot after the update splits the old file.

Proof, all run by `scripts/loadtest.py` on one 4-core cloud box (the server and the load generator share it), the
mock model, the same settings for old and new builds (release, no LTO). `--workers 6` spreads the people over six
generator processes, because one Python process tops out well before 500.

| Run | Build | Chats a minute | Chat p50 / p95 / p99 | Errors | Server cores used |
|---|---|---|---|---|---|
| 500 people, normal pace (think 5-15 s) | before | 1,201 | 2.0 / 4.2 / 6.0 s | 0 | 1.9 |
| 500 people, normal pace | after | 1,211 | 1.9 / 2.9 / 4.1 s | 0 | 1.7 |
| 500 people, hard pace (think 0.5-2 s, fast model) | before | 735 | 35.6 / 46.1 / 47.5 s | 0 | 2.0 |
| 500 people, hard pace | after | 1,956 | 11.1 / 15.2 / 17.2 s | 0 | 3.2 |
| 250 people, normal pace | after | 627 | 1.9 / 2.7 / 2.9 s | 0 | 0.5 |
| 125 people, normal pace | after | 313 | 1.9 / 2.7 / 2.9 s | 0 | 0.2 |

How to read it: the mock model answers in 0.3 to 1.5 s, so about 1.9 s is the floor for a chat. From 125 to 500 people the
chats a minute grow in step (313, 627, 1,211) and the slow-chat numbers do not move: no cliff. At the hard pace the old
build sat at 2 of 4 cores while people queued for locks; the new one uses the cores (3.2 of 4, the rest is the load
generator), so what limits it is the machine, not a lock. In that run page loads were slower (home page p95 2.7 s) and the
mail intake p95 was 6 s, because everything is competing for the same 4 cores and the one company mail file.

Not shown, said plainly:
- The server's processor use per chat rises with the number of people (34 ms at 125 people, 82 ms at 500). It is not a
  file lock: a `strace` of 40 s at 500 people shows the busiest shared file (`company/improve/recent_requests.json`) is
  rewritten about 10 times a second and everything else less often. The cause is not found.
- Mail intake is the next wall: `company/desk/mail.json` is one file that every inbound mail reads and rewrites whole
  (508 KB after 3 minutes of 500 people), under the company's one desk lock. It goes with moving the desk out of core.
- The load generator is on the same four cores as the server, so absolute numbers are lower than a real box would show.
  Before and after were run back to back on the same machine, one run each.

Real model (Dec 8, GitHub, DeepSeek V4.1 Flash, the six everyday tasks three times each, main built against this branch
on the same runner): main 18/18 passed, 30,892 prompt tokens and 74.6 s per task, 0 unreadable replies, 0 model failures;
this branch 18/18 passed, 28,847 prompt tokens and 66.5 s per task, 0 unreadable, 0 failures. Nothing changed for the AI.
The seconds are mostly the shared AI key being busy (the same task took 4 s or 100 s), so only the pass count and the
token count are comparable.

Rerun: `python3 scripts/loadtest.py /path/to/ergon --users 500 --workers 6 --minutes 3 --think 5,15`
(add `--think 0.5,2 --model-latency 0.1,0.4` for the hard pace).

Tests: `tests/no_global_locks.rs` (fails if any source file adds a `static ...: Mutex<()>` again),
`tests/live_runs_per_person.rs` (one person's steps never rewrite another's file; the old file is split once;
a damaged file is set aside without touching the others), `tests/file_locks.rs` (24 threads saving to one file lose
nothing; 12 companies in one process save side by side), and a unit test in `src/secret_store.rs` (holding one
person's vault lock does not stop another person's save, and does stop its own).
