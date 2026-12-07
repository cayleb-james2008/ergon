# Growth: four ideas at once, with the real model

Run 2026-12-07 13:59 on code at commit bc957d782 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 12 of 13 checks, 94 model calls (56 failed, 56 of them refused as busy, HTTP 429), 308980 tokens in, 6123 out, 744 s; hy4-flash: 13 of 13 checks, 30 model calls (0 failed, 0 of them refused as busy, HTTP 429), 236001 tokens in, 9374 out, 55 s.

Note added by hand: DeepSeek's one miss was "each tried idea reported the number in the file". The QR-code idea ended without reporting a number (read from the kept test data). Over half of that attempt's requests were refused as busy, which is the likely cause but was not confirmed. The results and details here are from the second attempt, on `hy4-flash`. DeepSeek had passed all 13 on the commit just before this one (`4cae9d7fe`).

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
| cookie | 56.0 | 56.0 | $0.0032 | 38991/1808 | 5 | 0 to 20 |
| receipt | 42.0 | 42.0 | $0.0033 | 38904/2001 | 5 | 0 to 23 |
| text | 40.0 | 40.0 | $0.0031 | 38850/1510 | 5 | 0 to 18 |
| poster | never tried | None | $0.0037 | 46851/1387 | 6 | 0 to 23 |

Total $0.0133 of the $0.20 cap. Each idea's share was $0.05; the dearest used $0.0037. Dollars are Ergon's estimate from token counts at its price table, not a bill.

## The card the employee saw

```
Tested 4 ideas for Increase weekly bakery loyalty club sign-ups above the current ~40/week baseline on weekly new sign-ups (baseline 40), all at once.
- A free cookie when you join: best, +40.0% ($0.0032)
- A QR code on every receipt: +5.0%, stopped early ($0.0033)
- A Friday text reminder: +0.0%, stopped early ($0.0031)
- A poster in the window: stopped before it measured anything ($0.0037)
Spent $0.0133 of your $0.2000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> I tested all four ideas within your $0.20 cap and spent $0.0133. The free cookie was the clear winner; the QR code and Friday text were stopped early, and the poster produced no measurement. The winning idea is only proposed, not added to the company playbook.
> 
> From: pilot-signups.csv

## The coworker's answer

> Yes. The company playbook has one verified breakthrough for this: “A free cookie when you join.” It lifted weekly new loyalty club sign-ups from 40.00 to 56.00, a +40.0% increase.

## What the model did

- cookie: list_dir ,"args":{"path":"."}}
- cookie: read_file }
- cookie: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"free cookie when you join"}],"aggregates":[{"col":"new sign-ups","fn":"avg","as":"m
- cookie: growth_loop ,"args":{"action":"record_experiment_result","experiment_id":"exp-1796669952082-2","metric_after":56,"verdict":"running","promote_to_playbook":false}}
- cookie: answered: {"done":true,"summary":"Measured “A free cookie when you join” from Erin’s pilot-signups.csv: 56 weekly new sign-ups on average across 2 pilot weeks (54 and 58), versus t
- receipt: list_dir ,"args":{"path":"."}}
- receipt: read_file ,"args":{"path":"pilot-signups.csv"}},{"tool":"growth_loop","args":{"action":"list_experiments"}}]}
- receipt: growth_loop ,"args":{"action":"list_experiments"}}]}
- receipt: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"QR code on every receipt"}],"group_by":["what we tried"],"aggregates":[{"col":"new
- receipt: growth_loop }
- receipt: answered: {"done":true,"summary":"Measured from Erin’s `pilot-signups.csv`: the QR-code-on-every-receipt weeks had 41 and 43 new sign-ups, averaging 42/week across 2 weeks versus t
- poster: list_dir ,"args":{"path":"."}},{"tool":"search_vault","args":{"query":"bakery loyalty club sign-ups weekly new sign-ups poster window","path_prefix":"","mode":"hybrid","limit":10}
- poster: search_vault ,"args":{"query":"bakery loyalty club sign-ups weekly new sign-ups poster window","path_prefix":"","mode":"hybrid","limit":10}}]}
- poster: read_file ,"args":{"path":"pilot-signups.csv"}},{"tool":"growth_loop","args":{"action":"list_experiments"}}]}
- poster: growth_loop ,"args":{"action":"list_experiments"}}]}
- poster: search_vault }
- poster: company_files ,"args":{"action":"list","q":"poster"}}
- poster: query_company_db }
- poster: answered: {"done":true,"summary":"No measured result exists for \"A poster in the window.\" The person's own file, pilot-signups.csv, records only normal weeks, free cookie when yo
- text: list_dir ,"args":{"path":"."}}
- text: read_file }
- text: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"Friday text reminder"}],"group_by":["what we tried"],"aggregates":[{"col":"new sign
- text: growth_loop }
- text: answered: {"done":true,"summary":"Measured from Erin’s pilot-signups.csv: the Friday text reminder averaged 40 new sign-ups/week across 2 weeks (39 and 41), unchanged from the 40/w

## What the main agent did

- recall_lessons ,"args":{"query":"growth experiments small budget loyalty signups bakery pilot weekly counts","domain":"growth","top":5}}
- list_dir }
- read_file }
- query_table ,"args":{"path":"pilot-signups.csv","group_by":["what we tried"],"aggregates":[{"col":"new sign-ups","fn":"avg","as":"avg_signups"},{"col":"new sign-ups","fn":"sum","as":
- growth_loop }
- emit_ui_card }
- answered: {"done":true,"summary":"I tested all four ideas within your $0.20 cap and spent $0.0133. The free cookie was the clear winner; the QR code and Friday text were stopped ea

## Not proven

The numbers come from a file written for this proof. Ergon still cannot check a reported number against real business data (GROW-2). Unless an idea above used up its share, this run does not show the cap stopping one; `tests/growth_parallel_experiments.rs` does, with a scripted model.
