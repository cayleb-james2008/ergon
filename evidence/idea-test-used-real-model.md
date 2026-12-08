# Asked which idea works, the agent runs the idea test (real model)

`deepseek-v4.1-flash` through OpenCode Go, made-up company and 6,000 messy orders, five phrasings of the same ask
(`scripts/real_model_proof.py --only ideas --ask N`). Seven checks per run: one batch of four ideas, the data's own
numbers, the right rows, no number for the idea with no data, one card proposing the winner.

## Every run, in order

Ten passes in a row were **not** reached. Each streak stopped at a miss; the miss was fixed and a new streak started.

| Build | Passed in a row | The miss that stopped it | Fix |
|---|---|---|---|
| dec256176 | 1 | the test call came back empty and the agent compared by hand | a call with no action named now runs the test, or says how to call it |
| dec256176 | 3 (two streaks: 1, then 2) | "completed orders only" left out of the measurement | the wording says such conditions go in `measure.where` |
| 014e35f36 | 2 | the idea with no data was given the normal orders' number | Ergon refuses the normal rows as an idea's rows |
| 5fcc37047 | 4 | the test was called by the wrong name, then retried without one idea | that call is now understood |
| d0954b9f0 | 4 | "check how they're doing against each other" was not recognised as an ask to compare; done by hand | recognised now |

19 runs: 14 passed all checks; the idea test ran in 17. The last fix was then checked with one real run of that
phrasing (build c15abb8db, 7 of 7): a single check, not a streak.
Two of the five fixes were prompted by one of the five phrasings, so those runs are not independent of the tuning.

## One passing run in full

Run 2026-12-08 08:49 on code at commit d0954b9f0 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: the chat finished
- PASS: four ideas tested as one batch
- PASS: the starting number is the data's own (198.69)
- PASS: each promo's number matches an independent sum
- PASS: it counted every one of that promo's completed rows
- PASS: no number for the idea with no rows
- PASS: one card, proposing the bundle

Run: deepseek-v4.1-flash: 7 of 7 checks, 32 model calls (0 failed, 0 of them refused as busy, HTTP 429), 298519 tokens in, 10004 out, 104 s.

## The ask (phrasing 4 of 5)

> Which one gets us a bigger order: free shipping (code FREESHIP), the bundle discount (code BUNDLE10), loyalty points (code LOYALTY) and a postcard mailing? Budget for finding out is 30 cents.
> Our order export is orders-2026.xlsx. Count completed orders only. Normal is an order with no promo code, I'd guess about $215.

## Sent back to the idea test

No: the agent started it itself, or never finished without it.

## The card

```
Tested 4 ideas for Which promotion gets a bigger order: free shipping (FREESHIP), bundle discount (BUNDLE10), loyalty points (LOYALTY) or a postcard mailing on average order total ($) (baseline 198.69), all at once.
- free shipping (code FREESHIP): +15.2%, stopped early ($0.0123, 771 rows where Promo Code is FREESHIP)
- bundle discount (code BUNDLE10): best, +30.6% ($0.0197, 723 rows where Promo Code is BUNDLE10)
- loyalty points (code LOYALTY): -2.4%, stopped early ($0.0094, 809 rows where Promo Code is LOYALTY)
- postcard mailing: stopped before it measured anything ($0.0166)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026.xlsx, only rows where Status is completed. Normal is 198.69, from 2764 rows.
Spent $0.0580 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> BUNDLE10 is the winner: completed orders using it averaged $259.54, 30.6% above the $198.69 normal, and free shipping came second at $228.81. Loyalty points ran slightly below normal, and the postcard mailing has no code in the export, so it could not be tested — if you want it measured, tell me what code or flag the postcard orders carry. Nothing was left to approve on my side; adding BUNDLE10 to the company playbook is your call on the card.

## What the main agent did

- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="list_dir"> <｜DSML｜ parameter name="path" string="true">.</｜DSML｜ parameter> </｜DSML｜ invoke> <｜DSML｜ invoke name="run_plugin_action"> 
- read_file ,"args":{"path":"orders-2026.xlsx"}}]}
- growth_loop }
- emit_ui_card ,"card":{"kind":"SummaryCard","id":"promo-test-2026-12-08","topic":"estimate","title":"Which promotion gets a bigger order — results","status":"BUNDLE10 wins","summary":"
- answered: {"done":true,"summary":"BUNDLE10 is the winner: completed orders using it averaged $259.54, 30.6% above the $198.69 normal, and free shipping came second at $228.81. Loya

## Not proven

Made-up orders. Five phrasings of one question; other kinds of idea and data are not covered here.
