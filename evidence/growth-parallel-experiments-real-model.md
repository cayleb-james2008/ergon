# Growth: four ideas at once, with the real model

Run 2026-12-07 14:32 on code at commit 90c2e8811 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 11 of 13 checks, 115 model calls (50 failed, 50 of them refused as busy, HTTP 429), 545008 tokens in, 14313 out, 839 s, did not pass: the agent ran the four ideas as one batch, did not pass: exactly one card, proposing the best idea; hy4-flash: 13 of 13 checks, 38 model calls (0 failed, 0 of them refused as busy, HTTP 429), 310359 tokens in, 14260 out, 103 s.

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
| cookie | 56.0 | 56.0 | $0.0032 | 39672/1557 | 5 | 0 to 20 |
| receipt | 42.0 | 42.0 | $0.0031 | 39602/1266 | 5 | 0 to 17 |
| text | 40.0 | 40.0 | $0.0031 | 39594/1231 | 5 | 0 to 18 |
| poster | never tried | None | $0.0071 | 82293/4666 | 10 | 0 to 47 |

Total $0.0165 of the $0.20 cap. Each idea's share was $0.05; the dearest used $0.0071. Dollars are Ergon's estimate from token counts at its price table, not a bill.

## The card the employee saw

```
Tested 4 ideas for Increase weekly bakery loyalty club sign-ups above the current 40 per week on weekly new sign-ups (baseline 40), all at once.
- A free cookie when you join: best, +40.0% ($0.0032)
- A QR code on every receipt: +5.0%, stopped early ($0.0031)
- A Friday text reminder: +0.0%, stopped early ($0.0031)
- A poster in the window: stopped before it measured anything ($0.0071)
Spent $0.0165 of your $0.2000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> I tested all four ideas within the $0. 20 cap and spent $0. 0165. The free cookie was the clear winner, with 56 sign-ups a week versus the 40-sign-up baseline.
> 
> From: pilot-signups.csv

## The coworker's answer

> Yes. The company playbook has one verified breakthrough: “A free cookie when you join.” It lifted weekly new sign-ups from 40.00 to 56.00, a +40.0% lift.
> 
> It’s marked team-verified and recommended for your active work. The current company priority is to increase weekly bakery loyalty club sign-ups from 0.0 toward 100.0.

## What the model did

- receipt: list_dir ,"args":{"path":"."}}
- receipt: read_file }
- receipt: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"QR code on every receipt"}],"group_by":["what we tried"],"aggregates":[{"col":"new
- receipt: growth_loop }
- receipt: answered: {"done":true,"summary":"Measured from Erin’s pilot-signups.csv: the QR-code-on-every-receipt weeks averaged 42 new sign-ups per week (41 and 43), versus the 40 baseline. 
- cookie: list_dir ,"args":{"path":"."}}
- cookie: read_file }
- cookie: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"free cookie when you join"}],"group_by":["what we tried"],"aggregates":[{"col":"new
- cookie: growth_loop }
- cookie: answered: {"done":true,"summary":"Measured from Erin’s pilot-signups.csv: the “free cookie when you join” weeks averaged 56 new sign-ups per week (54 and 58), versus the 40 baselin
- poster: list_dir ,"args":{"path":"."}}
- poster: read_file ,"args":{"path":"pilot-signups.csv"}},{"tool":"growth_loop","args":{"action":"list_experiments"}}]}
- poster: growth_loop ,"args":{"action":"list_experiments"}}]}
- poster: query_table }
- poster: answered: {"tool":"multi_tool_use.parallel","args":{"tool_uses":[{"recipient_name":"functions.query_company_db","parameters":{"table":"outcomes","query":"poster","limit":50}},{"rec
- poster: query_company_db ,"args":{"table":"outcomes","query":"poster","limit":50}}
- poster: query_company_db }
- poster: company_files }
- poster: company_files }
- poster: search_vault }
- poster: answered: {"done":true,"summary":"I found no measured weekly sign-up result for “A poster in the window” in Erin’s pilot-signups.csv or the company records I checked. The file only
- text: list_dir ,"args":{"path":"."}}
- text: read_file }
- text: query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"Friday text reminder"}],"group_by":["what we tried"],"aggregates":[{"col":"new sign
- text: growth_loop ,"args":{"action":"record_experiment_result","experiment_id":"exp-1796671898714-4","metric_after":40,"verdict":"running","promote_to_playbook":false}}
- text: answered: {"done":true,"summary":"Measured from Erin’s pilot-signups.csv: the Friday text reminder averaged 40 new sign-ups per week across 2 weeks (39 and 41), unchanged from the 

## What the main agent did

- read_file ,"args":{"path":"pilot-signups.csv"}}
- query_table ,"args":{"path":"pilot-signups.csv","where":[{"col":"what we tried","op":"eq","value":"nothing new (normal week)"}],"group_by":["what we tried"],"aggregates":[{"col":"new
- recall_lessons ,"args":{"query":"growth experiments small budget loyalty sign-ups bakery","top":5}},{"tool":"growth_loop","args":{"action":"list_bottlenecks"}}]}
- growth_loop ,"args":{"action":"list_bottlenecks"}}]}
- query_table }
- recall_lessons ,"args":{"query":"testing ideas to increase weekly sign-ups with a small budget","domain":"growth","top":5}}
- growth_loop }
- growth_loop }
- growth_loop }
- growth_loop }
- growth_loop }
- emit_ui_card }
- answered: {"done":true,"summary":"I tested all four ideas within the $0.20 cap and spent $0.0165. The free cookie was the clear winner, with 56 sign-ups a week versus the 40-sign-u

## Not proven

The numbers come from a file written for this proof. Ergon still cannot check a reported number against real business data (GROW-2). Unless an idea above used up its share, this run does not show the cap stopping one; `tests/growth_parallel_experiments.rs` does, with a scripted model.
