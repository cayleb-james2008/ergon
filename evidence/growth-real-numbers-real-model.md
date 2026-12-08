# Growth: Ergon works the numbers out from the company's own data

Run 2026-12-08 00:32 on code at commit 56e148048 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Run: deepseek-v4.1-flash: 15 of 15 checks, 78 model calls (15 failed, 15 of them refused as busy, HTTP 429), 725677 tokens in, 24349 out, 828 s.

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
Tested 4 ideas for Which promotion actually raises average order value on completed orders on average order total (baseline 198.69), all at once.
- free shipping code FREESHIP: +15.2%, stopped early ($0.0073, 771 rows where Promo Code is FREESHIP)
- bundle discount code BUNDLE10: best, +30.6% ($0.0131, 723 rows where Promo Code is BUNDLE10)
- loyalty points code LOYALTY: -2.4%, stopped early ($0.0079, 809 rows where Promo Code is LOYALTY)
- a postcard mailing: stopped before it measured anything ($0.0196)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026.xlsx#Orders, only rows where Status is Completed. Normal is 198.69, from 2764 rows.
Spent $0.0479 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
---
Tested 4 ideas for a bigger average order on average completed order (baseline 198.69), all at once.
- free shipping code FREESHIP: +15.2%, stopped early ($0.0127, 771 rows where Promo Code is FREESHIP)
- bundle discount code BUNDLE10: best, +30.6% ($0.0093, 723 rows where Promo Code is BUNDLE10)
- loyalty points code LOYALTY: -2.4%, stopped early ($0.0074, 809 rows where Promo Code is LOYALTY)
- a postcard mailing: stopped before it measured anything ($0.0083)
Ergon worked the numbers out itself: the average Order Total ($) in orders-2026, only rows where Status is completed. Normal is 198.69, from 2764 rows.
Spent $0.0377 of your $0.3000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> BUNDLE10 is the one that actually lifts the average: completed orders with it run $259.54 against $198.69 for normal no-promo orders, +30.6% (+$60.85 an order). FREESHIP is real but smaller (+15.2%, $228.81), LOYALTY is slightly below normal (-2.4%, $193.92). The postcard mailing could not be tested — the export has no column or code that marks who received one, so there is no group to measure; if you have a mailed-customer list I can match it in.
> 
> The test itself used $0.048 of your $0.30 cap, on 6,000 rows; your guess of about $215 was high — normal comes out at $198.69 across 2,764 completed orders. Amounts were cleaned first ($ signs, commas, (123.45) as negatives) and Cancelled, Refunded, VOID and n/a totals were excluded, so the headline numbers are not skewed by the big orders in those statuses. One caution: this compares orders that already happened, it is not a controlled test, 

## A number that disagreed

The model never stated its own number in this run; the refusal is shown by the scripted test.

## What the main agent did

- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="list_dir"> <｜DSML｜ parameter name="path" string="true">.</｜DSML｜ parameter> </｜DSML｜ invoke> <｜DSML｜ invoke name="query_company_db"> <
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="run_plugin_action"> <｜DSML｜ parameter name="plugin_id" string="true">office-excel</｜DSML｜ parameter> <｜DSML｜ parameter name="action" s
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- read_file }
- growth_loop }
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">orders-2026.xlsx#Orders</｜DSML｜ parameter> <｜DSML｜ parameter name="group_by"
- query_table }
- query_table }
- query_table }
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">orders-2026.xlsx#Orders</｜DSML｜ parameter> <｜DSML｜ parameter name="group_by"
- query_table }
- clean_dataset }
- read_file }
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="args" string="false">false</｜DSML｜ parameter> <｜DSML｜ parameter name="where" string="false">fals
- query_table }
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="args" string="false">false</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- query_table }
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- build_tool }
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- build_tool }
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="args" string="true">true</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- query_table }
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- query_table ,"args":{"aggregates":[{"as":"rows","col":"order","fn":"count"},{"as":"avg_total","col":"order_total","fn":"avg"}],"limit":10,"path":"Orders Cleaned.csv","where":[{"col":
- query_table ,"args":{"aggregates":[{"as":"rows","col":"order","fn":"count"},{"as":"avg_total","col":"order_total","fn":"avg"}],"limit":10,"path":"Orders Cleaned.csv","where":[{"col":
- query_table ,"args":{"aggregates":[{"as":"rows","col":"order","fn":"count"},{"as":"avg_total","col":"order_total","fn":"avg"}],"limit":10,"path":"Orders Cleaned.csv","where":[{"col":
- write_file ,"args":{"path":"Promo Lift Test - orders-2026.md","content":"# Promo lift test — orders-2026.xlsx (sheet \"Orders\")\n\nCompleted orders only, with a real numeric total.
- HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- emit_ui_card }
- emit_ui_card }
- answered: {"done":true,"summary":"BUNDLE10 is the one that actually lifts the average: completed orders with it run $259.54 against $198.69 for normal no-promo orders, +30.6% (+$60

## Busy answers

15 refused; the service's Retry-After on them: ['34', '37', '41', '42', '45', '47', '48', '50', '51', '52']. First said: {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}

## Not proven

The orders are made up for this proof. Ergon checks the arithmetic; which rows belong to an idea is still the agent's choice, and the card shows that choice so a person can see it.
