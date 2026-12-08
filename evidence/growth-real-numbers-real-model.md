# Growth: Ergon works the numbers out from the company's own data

Run 2026-12-07 21:02 on code at commit fcef6a59b with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: the data was imported for the second test
- PASS: the chat finished
- PASS: from a spreadsheet, asked in chat: four ideas tested as one batch
- PASS: from a spreadsheet, asked in chat: the starting number is the data's own (198.69)
- PASS: from a spreadsheet, asked in chat: each promo's number matches an independent sum
- PASS: from a spreadsheet, asked in chat: it counted every one of that promo's completed rows
- PASS: from a spreadsheet, asked in chat: no number for the idea with no rows
- PASS: one card, proposing the bundle
- PASS: the web request started a batch on imported data
- PASS: imported data, started over the web: four ideas tested as one batch
- PASS: imported data, started over the web: the starting number is the data's own (198.69)
- PASS: imported data, started over the web: each promo's number matches an independent sum
- PASS: imported data, started over the web: it counted every one of that promo's completed rows
- PASS: imported data, started over the web: no number for the idea with no rows
- PASS: its card proposes the bundle

Run: deepseek-v4.1-flash: 15 of 15 checks, 41 model calls (2 failed, 2 of them refused as busy, HTTP 429), 345027 tokens in, 18830 out, 155 s.

## The data

6000 orders in a spreadsheet and the same rows imported into the company database: money written as text and as numbers, stray capitals and spaces, cancelled and void rows holding junk, refunds in brackets, blanks.

## Numbers

| Rows | Independent sum | Completed rows | Chat run | Web run |
|---|---|---|---|---|
| no code | 198.69 | 2764 | 198.69 | 198.69 |
| FREESHIP | 228.81 | 771 | 228.81 | 228.81 |
| BUNDLE10 | 259.54 | 723 | 259.54 | 259.54 |
| LOYALTY | 193.92 | 809 | 193.92 | 193.92 |

## The card

```
Tested 4 ideas for Lift average order value (completed orders only) on average order value (baseline 198.69), all at once.
- free shipping code FREESHIP: +15.2%, stopped early ($0.0108, 771 rows where Promo Code is FREESHIP)
- bundle discount code BUNDLE10: best, +30.6% ($0.0131, 723 rows where Promo Code is BUNDLE10 and Status is Completed)
- loyalty points code LOYALTY: -2.4%, stopped early ($0.0125, 809 rows where Promo Code is LOYALTY and Status is completed)
- postcard mailing: stopped before it measured anything ($0.0086)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026.xlsx, only rows where Status is completed. Normal is 198.69, from 2764 rows.
Spent $0.0450 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
---
Tested 4 ideas for a bigger average order on average completed order (baseline 198.69), all at once.
- free shipping code FREESHIP: +15.2%, stopped early ($0.0097, 771 rows where Promo Code is FREESHIP or freeship or Freeship or FREESHIP  and Status is Completed or completed )
- bundle discount code BUNDLE10: best, +30.6% ($0.0074, 723 rows where Promo Code is BUNDLE10)
- loyalty points code LOYALTY: -2.4%, stopped early ($0.0112, 809 rows where Promo Code is LOYALTY)
- a postcard mailing: stopped before it measured anything ($0.0112)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026, only rows where Status is completed. Normal is 198.69, from 2764 rows.
Spent $0.0396 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> I ran all four as one test batch on orders-2026.xlsx, counting completed orders only. It spent $0.045 of your $0.30 cap.
> 
> Baseline first: your no-promo average is $198.69 across 2,764 completed orders — a little below your $215 guess.
> 
> - Bundle discount (BUNDLE10): best result, +30.6%, average $259.54 over 723 completed orders.
> - Free shipping (FREESHIP): +15.2%, average $228.81 over 771 completed orders.
> - Loyalty points (LOYALTY): -2.4%, average $193.92 over 809 completed orders, so it doesn't lift the basket.
> - Postcard mailing: no number. The export has no postcard code, so there is no completed order carrying one; it can only be tested by mailing with its own code and waiting for orders.
> 
> So two of the four raise the average. Bundle is the strongest, and free shipping is the real surprise since it usually costs basket size rather than adding to it.
> 
> One caveat: these are averages of

## A number that disagreed

The model never stated its own number in this run; the refusal is shown by the scripted test.

## What the main agent did

- list_dir , "args": {"path": "."}}, {"tool": "tally_imported", "args": {"source": "orders-2026", "group_by": "Promo Code"}}]</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- tally_imported , "args": {"source": "orders-2026", "group_by": "Promo Code"}}]</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- read_file ,"args":{"path":"orders-2026.xlsx"}},{"tool":"query_table","args":{"path":"orders-2026.xlsx","group_by":["Status"],"aggregates":[{"col":"Order Total ($)","fn":"avg","as":
- query_table ,"args":{"path":"orders-2026.xlsx","group_by":["Status"],"aggregates":[{"col":"Order Total ($)","fn":"avg","as":"avg_total"}],"save_as":"status_rollup.csv"}}]}
- growth_loop }
- answered: I ran all four as one test batch through Ergon's experiment tool on `orders-2026.xlsx`, counting completed orders only. It spent $0.045 of your $0.30 cap. Baseline first:
- answered: {"done": true, "summary": "I ran all four as one test batch on orders-2026.xlsx, counting completed orders only. It spent $0.045 of your $0.30 cap.\n\nBaseline first: you

## Busy answers

2 refused; the service's Retry-After on them: ['16']. First said: {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}

## Not proven

The orders are made up for this proof. Ergon checks the arithmetic; which rows belong to an idea is still the agent's choice, and the card shows that choice so a person can see it.
