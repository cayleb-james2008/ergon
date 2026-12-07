# Growth: four ideas at once, with the real model

Run 2026-12-07 15:14 on code at commit 164a9bcf4 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: the chat finished
- PASS: the agent ran the four ideas as one batch
- PASS: it used 40 as the starting number
- PASS: all four were running at the same time
- PASS: every idea has real token use to count against the cap
- PASS: spend stayed within the $0.20 cap (Ergon's own estimate)
- PASS: each tried idea reported the number in the file
- PASS: no number was made up for the idea never tried
- PASS: nothing reached the company before the yes
- PASS: exactly one card, proposing the best idea
- PASS: the yes put only the winner in the company playbook
- PASS: a coworker's agent finds it
- PASS: the private note stayed private

Runs: deepseek-v4.1-flash: 13 of 13 checks, 31 model calls (1 failed, 1 of them refused as busy, HTTP 429), 248880 tokens in, 5993 out, 79 s.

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
| cookie | 56.0 | 56.0 | $0.0087 | 34531/569 | 4 | 0 to 9 |
| receipt | 42.0 | 42.0 | $0.0095 | 41161/623 | 5 | 0 to 11 |
| text | 40.0 | 40.0 | $0.0097 | 41021/983 | 5 | 0 to 15 |
| poster | never tried | None | $0.0082 | 40338/854 | 5 | 0 to 13 |

Total $0.0361 of the $0.20 cap. Each idea's share was $0.05; the dearest used $0.0097. Dollars are Ergon's estimate from token counts at its price table, not a bill.

## The card the employee saw

```
Tested 4 ideas for Increase bakery loyalty club sign-ups above the current ~40 per week on new sign-ups per week (baseline 40), all at once.
- A free cookie when you join: best, +40.0% ($0.0087)
- A QR code on every receipt: +5.0%, stopped early ($0.0095)
- A Friday text reminder: +0.0%, stopped early ($0.0097)
- A poster in the window: stopped before it measured anything ($0.0082)
Spent $0.0361 of your $0.2000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> I tested all four ideas against your pilot numbers ($0.036 spent of the 20-cent cap).
> 
> - Free cookie when you join: best result, 56 sign-ups a week on average vs 40 in a normal week (+40%) — 54 and 58 in its two weeks.
> - QR code on every receipt: 42 a week, about +5%, not worth much on its own.
> - Friday text reminder: 40 a week, no change at all.
> - Poster in the window: never got a measurement — there are no weekly counts for it in pilot-signups.csv, so it is untested rather than a dud. I did not make up a number for it.
> 
> The free cookie is the one to run with: roughly 16 extra sign-ups a week, and a cookie costs far less than that is worth. If you want the poster judged too, put up for two weeks and add the counts to the file — I'll fold them in.
> 
> The test also offers one click to promote the free cookie to the company playbook; that approval is yours to give.
> 
> From: pilot-signups.csv

## The coworker's answer

> Yes — one of your colleagues has. Erin posted a verified playbook called “A free cookie when you join”: give a free cookie to each new member at the moment they sign up. It was tested as a workflow change and lifted new sign-ups from about 40 a week to 56 a week, a 40% increase, and it's marked as team-verified.
> 
> That is the only loyalty-related result I can find. Nothing in your own files, the shared drive, the company memory or the warehouse records covers loyalty sign-ups, so this playbook is the whole answer for now.
> 
> Say the word and I'll adapt it to your counter and write it up as a shor

## What the model did

- poster: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="list_dir"> <｜DSML｜ parameter name="path" string="true">.</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- poster: read_file ,"args":{"path":"pilot-signups.csv"}}
- poster: search_vault ,"args":{"query":"poster window loyalty sign-ups","limit":5}},{"tool":"query_company_db","table":"outcomes","query":"poster","limit":10}]}
- poster: query_company_db ,"table":"outcomes","query":"poster","limit":10}]}
- poster: company_files }
- poster: answered: {"done":true,"summary":"Nothing in the records measures a window poster, so I did not record a result for exp-1796674379543-5 and left it as it was.\n\nThe only sign-up d
- receipt: list_dir , "args": {"path": "."}}, {"tool": "search_vault", "args": {"query": "bakery loyalty club sign-ups QR code receipts", "limit": 10}}]}
- receipt: search_vault , "args": {"query": "bakery loyalty club sign-ups QR code receipts", "limit": 10}}]}
- receipt: read_file }
- receipt: growth_loop ,"args":{"action":"record_experiment_result","experiment_id":"exp-1796674379543-3","metric_name":"new sign-ups per week","metric_before":40,"metric_after":42,"verdict":"r
- receipt: growth_loop ,"args":{"action":"record_experiment_result","experiment_id":"exp-1796674379543-3","metric_after":42,"metric_before":40,"metric_name":"new sign-ups per week","notes":"Fro
- receipt: answered: {"done":true,"summary":"Measured the QR-code idea from your pilot file (pilot-signups.csv): the two weeks it ran, 2026-11-02 and 2026-11-09, brought 41 and 43 sign-ups — 
- cookie: list_dir , "args": {"path": "."}}, {"tool": "growth_loop", "args": {"action": "list_bottlenecks"}}, {"tool": "query_company_db", "args": {"table": "summary"}}]}
- cookie: growth_loop , "args": {"action": "list_bottlenecks"}}, {"tool": "query_company_db", "args": {"table": "summary"}}]}
- cookie: query_company_db , "args": {"table": "summary"}}]}
- cookie: read_file }
- cookie: growth_loop }
- cookie: answered: {"done": true, "summary": "Measured the free-cookie idea from your own file, pilot-signups.csv, and logged the result on experiment exp-1796674379543-2 as running.\n\n- W
- text: list_dir , "args": {"path": "."}}, {"tool": "search_vault", "args": {"query": "bakery loyalty club sign-ups per week Friday text reminder", "limit": 10}}]} ⟦ergon-b361916629⟧[{"p
- text: search_vault , "args": {"query": "bakery loyalty club sign-ups per week Friday text reminder", "limit": 10}}]} ⟦ergon-b361916629⟧[{"path":".","type":"dir","name":".","entries":[{"nam
- text: read_file }
- text: query_table }
- text: growth_loop }
- text: answered: {"done":true,"summary":"Recorded the measured result for the Friday text reminder test. Your file pilot-signups.csv shows the two reminder weeks at 39 and 41 new sign-ups

## What the main agent did

- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="read_file"> <｜DSML｜ parameter name="path" string="true">pilot-signups.csv</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- query_table ,"args":{"path":"pilot-signups.csv","group_by":["what we tried"],"aggregates":[{"col":"new sign-ups","fn":"avg","as":"avg_signups"},{"col":"new sign-ups","fn":"count","as
- growth_loop ,"args":{"action":"run_experiments","goal":"Increase bakery loyalty club sign-ups above the current ~40 per week","metric_name":"new sign-ups per week","metric_before":40
- update_memory ,"note":"Runs a bakery loyalty club at ~40 new sign-ups a week; tested four growth ideas (free cookie, receipt QR code, Friday text, window poster) and the free cookie is
- answered: {"done": true, "summary": "I tested all four ideas against your pilot numbers ($0.036 spent of the 20-cent cap).\n\n- Free cookie when you join: best result, 56 sign-ups 

## Not proven

The numbers come from a file written for this proof. Ergon still cannot check a reported number against real business data (GROW-2). Unless an idea above used up its share, this run does not show the cap stopping one; `tests/growth_parallel_experiments.rs` does, with a scripted model.

## Every attempt on 2026-12-07

Added by hand. `deepseek-v4.1-flash`, oldest first; the report above is the last one.

| Attempt | DeepSeek | What missed | Then |
|---|---|---|---|
| 1 | 12 of 13 | The coworker's agent did not find the winner. | Fixed: winners are shown to colleagues who ask about the same goal. |
| 2 | 12 of 13 | The playbook entry did not say what goal it was for. | Fixed: the goal travels with the winner. |
| 3 | 13 of 13 | Nothing. 15 of 49 requests refused as busy. | |
| 4 | 12 of 13 | One idea never reported. 56 of 94 requests refused as busy. | `hy4-flash` passed 13 of 13. |
| 5 | 11 of 13 | A second test was started to retry the idea with no data, so there were two cards. 50 of 115 refused as busy. | Fixed: the result says it is final. `hy4-flash` passed 13 of 13. |
| 6 | 13 of 13 | Nothing. | |
| 7 | 13 of 13 | Nothing. | |

Two passes on the final code do not show how often a model run will vary.
