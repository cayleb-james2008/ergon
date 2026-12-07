# Growth: four ideas at once, with the real model

Run 2026-12-07 17:00 on code at commit 8d1cc4246 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 13 of 13 checks, 31 model calls (2 failed, 2 of them refused as busy, HTTP 429), 239541 tokens in, 5050 out, 69 s.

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
| cookie | 56.0 | 56.0 | $0.0110 | 50205/795 | 6 | 0 to 10 |
| receipt | 42.0 | 42.0 | $0.0072 | 40610/533 | 5 | 0 to 9 |
| text | 40.0 | 40.0 | $0.0059 | 31992/636 | 4 | 0 to 10 |
| poster | never tried | None | $0.0079 | 32203/426 | 4 | 0 to 8 |

Total $0.0320 of the $0.20 cap. Each idea's share was $0.05; the dearest used $0.0110. Dollars are Ergon's estimate from token counts at its price table, not a bill.

## The card the employee saw

```
Tested 4 ideas for Raise weekly loyalty club sign-ups at the bakery above the ~40/week baseline on new loyalty sign-ups per week (baseline 40), all at once.
- A free cookie when you join: best, +40.0% ($0.0110)
- A QR code on every receipt: +5.0%, stopped early ($0.0072)
- A Friday text reminder: +0.0%, stopped early ($0.0059)
- A poster in the window: stopped before it measured anything ($0.0079)
Spent $0.0320 of your $0.2000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> The free cookie on join is your winner — it lifted sign-ups to 54 and 58 a week against a 39–41 baseline in pilot-signups.csv, while the QR code added only about 2 a week and the Friday text reminder changed nothing. The poster hasn't been measured yet, so if you want that one settled, run it alone next; the test cost 3 cents of your 20, and there's an approval waiting if you want the cookie offer added to the company playbook.
> 
> From: pilot-signups.csv

## The coworker's answer

> Yes — there's one proven answer in the shared company playbook, from Erin.
> 
> **"A free cookie when you join"** — tested as a workflow change, not just a one-off promo. Measured lift: new loyalty club sign-ups went from 40 per week to 56 per week, about +40%. It's marked team-verified.
> 
> That's the only loyalty idea recorded anywhere I can see — I checked company memory, the shared lessons library, the library of shared skills, the company files, the vault, and the work/outcomes/client tables, and found nothing else on sign-ups.
> 
> Want me to apply it? I can draft the sign-up offer wording and a sh

## What the model did

- receipt: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="list_dir"> <｜DSML｜ parameter name="path" string="true">.</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- receipt: read_file ,"args":{"path":"pilot-signups.csv"}}
- receipt: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"QR code on every receipt"}],"aggregates":[{"col":"new sign-ups","fn":"avg","as":"av
- receipt: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"nothing new (normal week)"}],"aggregates":[{"col":"new sign-ups","fn":"avg","as":"b
- receipt: growth_loop }
- receipt: emit_ui_card ,"card":{"kind":"SummaryCard","id":"exp-1796680742609-3","topic":"change","title":"QR code on receipts — sign-ups measured","status":"running","summary":"2 pilot weeks av
- poster: list_dir , "args": {"path": "."}}, {"tool": "query_company_db", "args": {"table": "work", "query": "loyalty", "limit": 50}}]}
- poster: query_company_db , "args": {"table": "work", "query": "loyalty", "limit": 50}}]}
- poster: read_file }
- poster: search_vault ,"args":{"query":"poster window loyalty sign-ups bakery","limit":10}},{"tool":"company_files","args":{"action":"list","q":"loyalty"}}]}
- poster: company_files ,"args":{"action":"list","q":"loyalty"}}]}
- poster: answered: {"done": true, "summary": "No measurement exists for the window-poster idea, so I didn't estimate a number. The only sign-up data is in pilot-signups.csv, and it covers t
- cookie: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="list_dir"> <｜DSML｜ parameter name="path" string="true">.</｜DSML｜ parameter> </｜DSML｜ invoke> <｜DSML｜ invoke name="search_vault"> <｜DSM
- cookie: read_file }
- cookie: growth_loop }
- cookie: growth_loop ,"args":{"action":"record_experiment_result","experiment_id":"exp-1796680742609-2","metric_after":56,"verdict":"running","promote_to_playbook":false,"notes":"Free cookie
- cookie: emit_ui_card }
- cookie: answered: {"done":true,"summary":"The free-cookie-on-join trial measured from pilot-signups.csv averaged 56 new sign-ups a week (54 the week of Oct 19, 58 the week of Oct 26) again
- text: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="list_dir"> <｜DSML｜ parameter name="path" string="true">.</｜DSML｜ parameter> </｜DSML｜ invoke> </｜DSML｜ calls>
- text: read_file ,"args":{"path":"pilot-signups.csv"}}]}
- text: growth_loop }
- text: answered: {"done":true,"summary":"The Friday text reminder is already in your pilot file — two weeks of it, in pilot-signups.csv.\n\n- Week of 2026-11-16: 39 new sign-ups\n- Week o

## What the main agent did

- list_dir , "args": {"path": "."}}, {"tool": "read_file", "args": {"path": "pilot-signups.csv"}}]}
- read_file , "args": {"path": "pilot-signups.csv"}}]}
- growth_loop }
- HTTP 429 
- update_memory }
- emit_ui_card }
- answered: The free cookie on join is your winner — it lifted sign-ups to 54 and 58 a week against a 39–41 baseline in pilot-signups.csv, while the QR code added only about 2 a week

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
| 8 | 7 of 13 | On newer Ergon the agent reworded the ideas into variants with no data. | Fixed: ideas as the person put them. |
| 9 to 16 | 6 of 8 passed | Once the winner's number was not recorded; once only 2 of the 4 ideas were tested. | Fixed: every idea named. |
| 17 to 27 | 8 of 11 passed | Once the winner's number was not recorded; once the starting number was 40.5, not 40; once the goal text carried the losing ideas' numbers into the playbook. | Fixed: the entry keeps the goal's first sentence. |
| 28 to 31 | 4 of 4 passed | Nothing. | |

21 of 31 DeepSeek attempts passed every check, across several versions of the code. A run does not always pass.
