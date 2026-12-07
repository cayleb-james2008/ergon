# Five people at once on one AI key, with the real model

Run 2026-12-07 18:41 on code at commit 49ede2487 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: all five chats finished
- PASS: nobody was told the AI is busy or failed
- PASS: each got their own file's total

Run: deepseek-v4.1-flash: 3 of 3 checks, 17 model calls (0 failed, 0 of them refused as busy, HTTP 429), 132744 tokens in, 1589 out, 14 s.

## Numbers

17 model calls from five people at once; 0 were refused as busy (HTTP 429). Each person's answer took 5 s, 6 s, 6 s, 6 s, 7 s. The service refused nothing during this run, so it does not show the waiting behaviour; `tests/model_line.rs` does, with a stand-in that refuses.

## Answers

- Erin: orders.csv lists four rows totalling 100 loaves: 20 sourdough, 30 rye, 10 brioche and 40 sourdough. Sourdough was ordered most, at 60 loaves in total across its two rows; rye came second with 30. From
- Marcus: From orders.csv: **104 loaves** ordered in total. The most-ordered bread is **sourdough** with 62 loaves (21 + 41 across its two rows), ahead of rye at 31 and brioche at 11. From: orders.csv
- Priya: From orders.csv, 112 loaves were ordered in total across the four lines. Sourdough was the most ordered bread at 66 loaves, ahead of rye (33) and brioche (13). From: orders.csv
- Lena: From orders.csv, 108 loaves were ordered in total across the four rows (64 sourdough, 32 rye, 12 brioche). Sourdough was ordered most, at 64 loaves — summing its two entries of 22 and 42. From: orders
- Tom: In orders.csv, 116 loaves were ordered across the four lines (24 sourdough, 34 rye, 14 brioche, 44 sourdough). Sourdough was the most-ordered bread, at 68 loaves combined — twice rye's 34. Brioche cam

## Not proven

One company box and one key. Several boxes sharing a key do not share a queue.

## When the service does refuse (stand-in, not the real model)

Added by hand. `tests/model_line.rs` (`a_crowd_waits_its_turn_and_nobody_is_failed`): 30 calls at once on one key against a stand-in that answers one every fifth of a second and tells the rest to slow down.

- Before this change: 11 of the 30 were failed with "the AI is busy".
- After: none failed; 52 refusals, about 15 s for all 30.
