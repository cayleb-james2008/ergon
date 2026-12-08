# Growth: Ergon works the numbers out from the company's own data

Run 2026-12-07 22:40 on code at commit 7c6614dd8 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Run: deepseek-v4.1-flash: 15 of 15 checks, 83 model calls (24 failed, 24 of them refused as busy, HTTP 429), 585181 tokens in, 26240 out, 1086 s.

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
Tested 4 ideas for Raise average completed-order value on avg completed order total (baseline 198.69), all at once.
- free shipping code FREESHIP: +15.2%, stopped early ($0.0097, 771 rows where Promo Code is FREESHIP)
- bundle discount code BUNDLE10: best, +30.6% ($0.0099, 723 rows where Promo Code is BUNDLE10 and Status is Completed)
- loyalty points code LOYALTY: -2.4%, stopped early ($0.0177, 809 rows where Promo Code is LOYALTY)
- a postcard mailing: stopped before it measured anything ($0.0156)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026.xlsx, only rows where Status is Completed. Normal is 198.69, from 2764 rows.
Spent $0.0529 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
---
Tested 4 ideas for a bigger average order on average completed order (baseline 198.69), all at once.
- free shipping code FREESHIP: +15.2%, stopped early ($0.0188, 771 rows where Promo Code is FREESHIP or Freeship or freeship or FREESHIP  and Status is completed)
- bundle discount code BUNDLE10: best, +30.6% ($0.0155, 723 rows where Promo Code is BUNDLE10 and Status is completed)
- loyalty points code LOYALTY: -2.4%, stopped early ($0.0159, 809 rows where Promo Code is LOYALTY)
- a postcard mailing: stopped before it measured anything ($0.0109)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026, only rows where Status is completed. Normal is 198.69, from 2764 rows.
Spent $0.0612 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> BUNDLE10 is the one that actually lifts your average order: completed orders with that code average $256.54 against $198.53 for orders with no promo — about 29% higher. FREESHIP lifts too, to $230.25 (about 16%), and LOYALTY is flat-to-down at $195.25. The postcard mailing left no trace in the order export, so it couldn't be tested from this data. The four tests cost $0.053 of the $0.30 you allowed.
> 
> Two things worth knowing before you bank on this: your $215 guess was a bit high — the real no-promo average is $198.53, since about 400 rows have blank or unreadable totals left out of the maths. And a promo code being on an order doesn't prove the promo caused a bigger basket; bigger spenders may just use codes more. What it does show is that BUNDLE10 buyers spend the most, and the data supports promoting it. Say the word and I'll add it to the playbook.
> 
> From: orders-2026.xlsx

## A number that disagreed

The model never stated its own number in this run; the refusal is shown by the scripted test.

## What the main agent did

- list_dir , "args": {"path": "."}}, {"tool": "query_table", "args": {"path": "orders-2026.xlsx", "limit": 5}}]}
- query_table , "args": {"path": "orders-2026.xlsx", "limit": 5}}]}
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- query_table ,"args":{"path":"orders-2026.xlsx","group_by":["Status"],"aggregates":[{"col":"Order Total ($)","fn":"sum","as":"total"},{"col":"Order #","fn":"count","as":"n"}]}},{"tool
- query_table ,"args":{"path":"orders-2026.xlsx","group_by":["Promo Code"],"aggregates":[{"col":"Order #","fn":"count","as":"n"}],"sort":{"col":"n","dir":"desc"},"limit":50}}]}
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">orders-2026.xlsx</｜DSML｜ parameter> <｜DSML｜ parameter name="group_by" string
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="clean_dataset"> <｜DSML｜ parameter name="input_file" string="true">orders-2026.xlsx</｜DSML｜ parameter> <｜DSML｜ parameter name="key_colu
- read_file , "args": {"path": "Orders 2026 Cleaned - Diff Report.md"}}, {"tool": "query_table", "args": {"path": "Orders 2026 Cleaned.csv", "limit": 3}}, {"tool": "query_table", "ar
- query_table , "args": {"path": "Orders 2026 Cleaned.csv", "limit": 3}}, {"tool": "query_table", "args": {"path": "orders-2026.xlsx", "limit": 2, "where": [{"col": "Order Total ($)",
- query_table , "args": {"path": "orders-2026.xlsx", "limit": 2, "where": [{"col": "Order Total ($)", "op": "gte", "value": -999999999999}]}}]</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DS
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">orders-2026.xlsx</｜DSML｜ parameter> <｜DSML｜ parameter name="where" string="f
- growth_loop ,"args":{"action":"run_experiments","goal":"Raise average completed-order value","metric_name":"avg completed order total","ideas":["free shipping code FREESHIP","bundle
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">orders-2026.xlsx</｜DSML｜ parameter> <｜DSML｜ parameter name="where" string="f
- query_table ,"args":{"path":"orders-2026.xlsx","where":[{"col":"Status","op":"eq","value":"Completed"},{"col":"Promo Code","op":"eq","value":""},{"col":"Order Total ($)","op":"gte","
- query_table ,"args":{"path":"orders-2026.xlsx","where":[{"col":"Status","op":"eq","value":"Completed"},{"col":"Promo Code","op":"eq","value":"FREESHIP"},{"col":"Order Total ($)","op"
- query_table ,"args":{"path":"orders-2026.xlsx","where":[{"col":"Status","op":"eq","value":"Completed"},{"col":"Promo Code","op":"eq","value":"BUNDLE10"},{"col":"Order Total ($)","op"
- query_table ,"args":{"path":"orders-2026.xlsx","where":[{"col":"Status","op":"eq","value":"Completed"},{"col":"Promo Code","op":"eq","value":"LOYALTY"},{"col":"Order Total ($)","op":
- update_memory ,"args":{"note":"Erin's order exports (e.g. orders-2026.xlsx) have messy data: promo codes and statuses vary in case and trailing spaces, order totals arrive as text with
- emit_ui_card ,"card":{"kind":"SummaryCard","id":"promo-test-2026","topic":"estimate","title":"Which promo raises average order value","status":"BUNDLE10 wins","summary":"Completed ord
- answered: {"done":true,"summary":"BUNDLE10 is the one that actually lifts your average order: completed orders with that code average $256.54 against $198.53 for orders with no pro

## Busy answers

24 refused; the service's Retry-After on them: ['13', '20', '40', '45', '46', '48', '50', '52', '54', '55']. First said: {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}

## Not proven

The orders are made up for this proof. Ergon checks the arithmetic; which rows belong to an idea is still the agent's choice, and the card shows that choice so a person can see it.
