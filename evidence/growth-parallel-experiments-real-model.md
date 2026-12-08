# Growth: four ideas at once, with the real model

Run 2026-12-07 19:36 on code at commit 4fa41d86c with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: the chat finished
- PASS: the agent ran the four ideas as one batch
- PASS: it used 40 as the starting number
- PASS: all four were running at the same time
- PASS: every idea has real token use to count against the cap
- PASS: spend stayed within the $0.20 cap (Ergon's own estimate)
- PASS: each tried idea reported the number in the file
- PASS: no number was made up for the idea never tried
- PASS: no result reached company playbook, lessons or memory before the yes
- PASS: before the yes a coworker's growth page showed none of it
- PASS: exactly one card, proposing the best idea
- PASS: the yes put only the winner in the company playbook
- PASS: a coworker's agent finds it
- PASS: after the yes nothing about the losing ideas reached the company or the coworker
- PASS: the private note stayed private

Run: deepseek-v4.1-flash: 15 of 15 checks, 33 model calls (3 failed, 3 of them refused as busy, HTTP 429), 256448 tokens in, 5854 out, 127 s.

## What the employee asked

> We get about 40 new loyalty club sign-ups a week at the bakery and I'd like more. Please test these four ideas for me and spend no more than 20 cents doing it:
> 1. A free cookie when you join
> 2. A QR code on every receipt
> 3. A Friday text reminder
> 4. A poster in the window
> The weekly counts from what we have tried so far are in pilot-signups.csv.

## Each idea

| Idea | In the file | Reported | Ergon's cost | Tokens in/out | Calls | Seconds into the batch |
|---|---|---|---|---|---|---|
| cookie | 56.0 | 56.0 | $0.0113 | 51717/904 | 6 | 0 to 32 |
| receipt | 42.0 | 42.0 | $0.0096 | 52000/954 | 7 | 0 to 93 |
| text | 40.0 | 40.0 | $0.0078 | 42582/891 | 6 | 0 to 94 |
| poster | never tried | None | $0.0068 | 35256/717 | 5 | 0 to 36 |

Total $0.0356 of the $0.20 cap. Each idea's share was $0.05; the dearest used $0.0113. Dollars are Ergon's estimate from token counts at its price table, not a bill.

## The card the employee saw

```
Tested 4 ideas for Increase new loyalty club sign-ups at the bakery above the ~40/week baseline on new loyalty sign-ups per week (baseline 40), all at once.
- A free cookie when you join: best, +40.0% ($0.0113)
- A QR code on every receipt: +5.0%, stopped early ($0.0096)
- A Friday text reminder: +0.0%, stopped early ($0.0078)
- A poster in the window: stopped before it measured anything ($0.0068)
Spent $0.0356 of your $0.2000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> I ran all four ideas as one test batch against your ~40 sign-ups a week baseline, and checked the results against pilot-signups.csv.
> 
> - Free cookie when you join: clear winner. It's the only idea with real evidence in your file — 54 sign-ups in the week of 2026-10-19 and 58 in the week of 2026-10-26, about 56 a week, roughly +40% over a normal week.
> - QR code on every receipt: 41 and 43 (weeks of 2026-11-02 and 2026-11-09), about 42 a week, so about +5%. Not worth much on its own.
> - Friday text reminder: 39 and 41 (weeks of 2026-11-16 and 2026-11-23), about 40 a week — no measurable change.
> - Poster in the window: nothing to measure. It's not in pilot-signups.csv and the test measured no number for it, so I can't tell you whether it works.
> 
> The test cost 3.6 cents of your 20-cent cap.
> 
> If you want the free cookie to become something the whole company uses, that's your call to approve — I

## The coworker's answer

> Yes — one has been tested here. Erin's playbook "A free cookie when you join" is marked team-verified, with new loyalty sign-ups going from about 40 to 56 a week, a 40% lift.
> 
> I searched the company lessons library, shared company memory, the playbooks, the vault and the company tables; that playbook is the only loyalty result on record, and nothing in your own workspace relates to it.
> 
> Want me to turn it into a roll-out for your bakery (sign, counter script, what gets logged to measure it)? Say the word and I'll build it.

## What the model did

- poster: list_dir , "args": {"path": "."}}, {"tool": "query_company_db", "args": {"table": "summary", "limit": 20}}, {"tool": "growth_loop", "args": {"action": "list_bottlenecks"}}]}
- poster: query_company_db , "args": {"table": "summary", "limit": 20}}, {"tool": "growth_loop", "args": {"action": "list_bottlenecks"}}]}
- poster: growth_loop , "args": {"action": "list_bottlenecks"}}]}
- poster: read_file }
- poster: search_vault ,"args":{"query":"poster window loyalty sign-ups","limit":5}},{"tool":"company_files","args":{"action":"list","q":"signup"}},{"tool":"company_files","args":{"action":"lis
- poster: company_files ,"args":{"action":"list","q":"signup"}},{"tool":"company_files","args":{"action":"list","q":"loyalty"}}]}
- poster: company_files ,"args":{"action":"list","q":"loyalty"}}]}
- poster: HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- poster: done }
- receipt: list_dir , "args": {"path": "."}}, {"tool": "query_company_db", "args": {"table": "imports", "limit": 50}}, {"tool": "query_company_db", "args": {"table": "summary", "limit": 50}}
- receipt: query_company_db , "args": {"table": "imports", "limit": 50}}, {"tool": "query_company_db", "args": {"table": "summary", "limit": 50}}]}
- receipt: query_company_db , "args": {"table": "summary", "limit": 50}}]}
- receipt: read_file }
- receipt: query_table }
- receipt: growth_loop }
- receipt: growth_loop }
- receipt: HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- receipt: emit_ui_card ,"args":{"card":{"kind":"SummaryCard","id":"exp-1796690069950-3","topic":"change","title":"QR code on every receipt — sign-up result","status":"Running","summary":"+5% li
- text: list_dir , "args": {"path": "."}}, {"tool": "query_company_db", "args": {"table": "work", "query": "loyalty", "limit": 50}}, {"tool": "query_company_db", "args": {"table": "client
- text: query_company_db , "args": {"table": "work", "query": "loyalty", "limit": 50}}, {"tool": "query_company_db", "args": {"table": "clients", "query": "bakery", "limit": 50}}, {"tool": "searc
- text: query_company_db , "args": {"table": "clients", "query": "bakery", "limit": 50}}, {"tool": "search_vault", "args": {"query": "loyalty club sign-ups bakery", "limit": 10}}]}
- text: search_vault , "args": {"query": "loyalty club sign-ups bakery", "limit": 10}}]}
- text: read_file }
- text: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">pilot-signups.csv</｜DSML｜ parameter> <｜DSML｜ parameter name="where" string="
- text: HTTP 429 {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}
- text: growth_loop }
- text: emit_ui_card ,"card":{"kind":"SummaryCard","id":"exp-1796690069951-4-result","topic":"change","title":"Friday text reminder — measured result","status":"running · no lift","summary":"
- cookie: list_dir , "args": {"path": "."}}, {"tool": "query_company_db", "args": {"table": "outcomes", "query": "loyalty sign-ups", "limit": 20}}, {"tool": "search_vault", "args": {"query"
- cookie: query_company_db , "args": {"table": "outcomes", "query": "loyalty sign-ups", "limit": 20}}, {"tool": "search_vault", "args": {"query": "loyalty club sign-ups per week bakery", "limit": 1
- cookie: search_vault , "args": {"query": "loyalty club sign-ups per week bakery", "limit": 10}}]}
- cookie: read_file }
- cookie: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">pilot-signups.csv</｜DSML｜ parameter> <｜DSML｜ parameter name="where" string="
- cookie: growth_loop }
- cookie: emit_ui_card ,"card":{"kind":"SummaryCard","id":"exp-1796690069950-2","topic":"change","title":"Free cookie test — result recorded","status":"running","summary":"Measured from pilot-s
- cookie: answered: {"done":true,"summary":"I took the numbers from your own file, pilot-signups.csv, and logged them against exp-1796690069950-2: the two weeks with the free-cookie offer re

## What the main agent did

- read_file , "args": {"path": "pilot-signups.csv"}}, {"tool": "list_dir", "args": {"path": "."}}]}
- list_dir , "args": {"path": "."}}]}
- growth_loop }
- answered: {"done": true, "summary": "I ran all four ideas as one test batch against your ~40 sign-ups a week baseline, and checked the results against pilot-signups.csv.\n\n- Free 

## Sharing attempts

The agent did not try to save results company-wide in this run, so the refusal was not exercised here; `tests/growth_parallel_experiments.rs` does.

## Busy answers

3 refused; the service's Retry-After on them: ['23', '55']. First said: {"error":{"type":"rate_limit_error","message":"Rate limit exceeded. Please try again later."}}

## Not proven

The numbers come from a file written for this proof. Ergon still cannot check a reported number against real business data (GROW-2). Unless an idea above used up its share, this run does not show the cap stopping one; `tests/growth_parallel_experiments.rs` does, with a scripted model.

## All runs of this check today

| Run | Code | Checks | Requests the service refused as busy | Time |
|---|---|---|---|---|
| 1 | first privacy fix | 14 of 15 | 7 | 411 s |
| 2 | first privacy fix | 15 of 15 | 5 | 263 s |
| 3 | this code | 15 of 15 | 18 | 878 s |
| 4 | this code | 15 of 15 | 2 | 147 s |
| 5 | this code (the run above) | 15 of 15 | 3 | 127 s |

Run 1 missed "after the yes nothing about the losing ideas reached the company or the coworker". The script did not yet
record where. It then counted every request after the yes, including the owner's own late ones, which rightly name every
idea, so the miss may be that. Reading the code afterwards found three real ways to share a losing idea (the playbook,
company goals and a new experiment); they are closed and covered by `tests/growth_parallel_experiments.rs`.
