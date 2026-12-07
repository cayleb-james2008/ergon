# Growth: four ideas at once, with the real model

Run 2026-12-07 15:04 on code at commit 6695b72ba with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 13 of 13 checks, 29 model calls (0 failed, 0 of them refused as busy, HTTP 429), 232881 tokens in, 7101 out, 79 s.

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
| cookie | 56.0 | 56.0 | $0.0121 | 41283/2519 | 5 | 0 to 31 |
| receipt | 42.0 | 42.0 | $0.0092 | 40710/640 | 5 | 0 to 11 |
| text | 40.0 | 40.0 | $0.0081 | 32599/516 | 4 | 0 to 10 |
| poster | never tried | None | $0.0084 | 32471/737 | 4 | 0 to 14 |

Total $0.0379 of the $0.20 cap. Each idea's share was $0.05; the dearest used $0.0121. Dollars are Ergon's estimate from token counts at its price table, not a bill.

## The card the employee saw

```
Tested 4 ideas for Increase new loyalty club sign-ups at the bakery from about 40 a week on new sign-ups per week (baseline 40), all at once.
- A free cookie when you join the loyalty club: best, +40.0% ($0.0121)
- A QR code on every receipt: +5.0%, stopped early ($0.0092)
- A Friday text reminder to sign up: +0.0%, stopped early ($0.0081)
- A poster in the bakery window: stopped before it measured anything ($0.0084)
Spent $0.0379 of your $0.2000 cap.
Approve to add the best idea to the company playbook.
```

## What Ergon said back

> The four ideas were tested against your pilot weeks, and one clearly wins.
> 
> - Free cookie when you join: best result, 54 and 58 sign-ups against your 39 and 41 normal weeks — about 56 a week, roughly 16 more than now (+40%).
> - QR code on every receipt: small lift, 41 and 43 (about 42 a week, +5%).
> - Friday text reminder: no change, 39 and 41.
> - Window poster: nothing to measure yet — no sign-up weeks in pilot-signups.csv, so I can't say whether it works.
> 
> Total spend was $0.04 of your 20-cent cap, so the cost was never a concern. Your normal baseline is 40 a week, so the cookie idea would put the club at about 56 a week — an extra 16 sign-ups weekly.
> 
> Two caveats: each idea only has two weeks of data, so treat the numbers as a strong signal rather than proof, and the poster still needs two clean weeks before it can be judged. Adding the cookie offer to the company playbook is your call —

## The coworker's answer

> Yes — Erin tested this here and it's in the company playbook.
> 
> - Winner: a free cookie when you join the loyalty club. New sign-ups went from about 40 a week to 56 a week (+40%).
> - Receipt QR code: only +5% (43 vs 41).
> - Friday text reminder: no change at all (41 vs 39).
> - Poster: no data came back, so it's untested.
> 
> Her takeaway was to test one incentive at a time against a two-week baseline rather than stacking several. If you want, I can lay out a two-week cookie test plan for your location.

## What the model did

- cookie: list_dir , "args": {"path": "."}}, {"tool": "query_company_db", "args": {"table": "summary"}}]} ⟦ergon-39c4351848⟧ {"result": {"files": ["Notes.md", "inbox.md", "notes.md", "repo
- cookie: query_company_db , "args": {"table": "summary"}}]} ⟦ergon-39c4351848⟧ {"result": {"files": ["Notes.md", "inbox.md", "notes.md", "reports/", "exp-1796673781450-2.md"], "dirs": []}} {"res
- cookie: read_file , "args": {"path": "exp-1796673781450-2.md"}}, {"tool": "read_file", "args": {"path": "notes.md"}}, {"tool": "read_file", "args": {"path": "Notes.md"}}, {"tool": "list_di
- cookie: read_file , "args": {"path": "notes.md"}}, {"tool": "read_file", "args": {"path": "Notes.md"}}, {"tool": "list_dir", "args": {"path": "reports"}}]} ⟦ergon-39c4351848⟧ {"result": "
- cookie: read_file , "args": {"path": "Notes.md"}}, {"tool": "list_dir", "args": {"path": "reports"}}]} ⟦ergon-39c4351848⟧ {"result": "content": "# Growth experiment exp-1796673781450-2\n\
- cookie: list_dir , "args": {"path": "reports"}}]} ⟦ergon-39c4351848⟧ {"result": "content": "# Growth experiment exp-1796673781450-2\n\nGoal: Increase new loyalty club sign-ups at the bak
- cookie: read_file , "args": {"path": "inbox.md"}}, {"tool": "search_vault", "args": {"query": "loyalty club sign-ups bakery weekly count", "limit": 10}}, {"tool": "company_files", "args":
- cookie: search_vault , "args": {"query": "loyalty club sign-ups bakery weekly count", "limit": 10}}, {"tool": "company_files", "args": {"action": "list", "q": "loyalty"}}, {"tool": "company_f
- cookie: company_files , "args": {"action": "list", "q": "loyalty"}}, {"tool": "company_files", "args": {"action": "list", "q": "bakery"}}]} ⟦ergon-39c4351848⟧ {"result": "content": "(empty)"}
- cookie: company_files , "args": {"action": "list", "q": "bakery"}}]} ⟦ergon-39c4351848⟧ {"result": "content": "(empty)"} {"result": {"query": "loyalty club sign-ups bakery weekly count", "re
- cookie: query_company_db , "args": {"table": "mail", "query": "loyalty", "limit": 25}}, {"tool": "query_company_db", "args": {"table": "clients", "query": "bakery", "limit": 25}}, {"tool": "query
- cookie: query_company_db , "args": {"table": "clients", "query": "bakery", "limit": 25}}, {"tool": "query_company_db", "args": {"table": "work", "query": "bakery", "limit": 25}}, {"tool": "query_
- cookie: query_company_db , "args": {"table": "work", "query": "bakery", "limit": 25}}, {"tool": "query_company_db", "args": {"table": "outcomes", "query": "loyalty", "limit": 25}}]} ⟦ergon-39c43
- cookie: query_company_db , "args": {"table": "outcomes", "query": "loyalty", "limit": 25}}]} ⟦ergon-39c4351848⟧ {"result": {"rows": [], "count": 0}} {"result": {"rows": [], "count": 0}} {"resu
- cookie: query_company_db , "args": {"table": "imports", "limit": 25}}, {"tool": "board", "args": {"action": "find", "text": "bakery"}}, {"tool": "company_files", "args": {"action": "list", "q": "
- cookie: board , "args": {"action": "find", "text": "bakery"}}, {"tool": "company_files", "args": {"action": "list", "q": "sign"}}, {"tool": "query_company_db", "args": {"table": "mail"
- cookie: company_files , "args": {"action": "list", "q": "sign"}}, {"tool": "query_company_db", "args": {"table": "mail", "limit": 10}}]} ⟦ergon-39c4351848⟧ {"result": {"rows": [], "count": 0}
- cookie: query_company_db , "args": {"table": "mail", "limit": 10}}]} ⟦ergon-39c4351848⟧ {"result": {"rows": [], "count": 0}} {"result": {"lines": [], "jobs": []}} {"result": "note": "files: []
- cookie: company_files , "args": {"action": "list"}}, {"tool": "query_company_db", "args": {"table": "clients", "limit": 20}}]} ⟦ergon-39c4351848⟧ {"result": "note": "files: []"} {"result": {
- cookie: query_company_db , "args": {"table": "clients", "limit": 20}}]} ⟦ergon-39c4351848⟧ {"result": "note": "files: []"} {"result": {"rows": [], "count": 0}} ⟦/ergon-39c4351848⟧ No data anyw
- cookie: read_file ,"args":{"path":"pilot-signups.csv"}},{"tool":"query_company_db","table":"work","limit":50}]}
- cookie: query_company_db ,"table":"work","limit":50}]}
- cookie: answered: <｜DSML｜ calls> <｜DSML｜ invoke name="query_table"> <｜DSML｜ parameter name="path" string="true">pilot-signups.csv</｜DSML｜ parameter> <｜DSML｜ parameter name="where" string="
- cookie: growth_loop }
- cookie: answered: {"done": true, "summary": "Measured it from your pilot-signups.csv rather than a guess: the two weeks running \"free cookie when you join\" (2026-10-19 and 2026-10-26) dr
- text: list_dir , "args": {"path": "."}}, {"tool": "search_vault", "args": {"query": "loyalty club sign-ups bakery weekly sign ups", "limit": 10}}]}
- text: search_vault , "args": {"query": "loyalty club sign-ups bakery weekly sign ups", "limit": 10}}]}
- text: read_file }
- text: growth_loop }
- text: answered: {"done": true, "summary": "Measured the Friday text reminder idea from your own file, pilot-signups.csv: the two weeks it ran brought 39 then 41 new sign-ups (2026-11-16 
- receipt: list_dir , "args": {"path": "."}} {"tool": "search_vault", "query": "loyalty club sign-ups bakery receipts QR code", "limit": 10} {"tool": "query_company_db", "table": "summary"}
- receipt: search_vault , "query": "loyalty club sign-ups bakery receipts QR code", "limit": 10} {"tool": "query_company_db", "table": "summary"} {"tool": "recall_lessons", "query": "loyalty clu
- receipt: query_company_db , "table": "summary"} {"tool": "recall_lessons", "query": "loyalty club sign-ups bakery measurement"}
- receipt: recall_lessons , "query": "loyalty club sign-ups bakery measurement"}
- receipt: read_file ,"args":{"path":"pilot-signups.csv"}}
- receipt: growth_loop }
- receipt: emit_ui_card }
- receipt: answered: {"done":true,"summary":"Measured the receipt-QR idea from your pilot-signups.csv: the two QR weeks came in at 41 and 43 new sign-ups, averaging 42 a week against the 40 b
- poster: list_dir , "args": {"path": "."}}, {"tool": "search_vault", "args": {"query": "loyalty club sign-ups bakery", "limit": 10}}]} ⟦ergon-3ace4b0ca8⟧{"result": ...}⟧ Wait—I must wait
- poster: search_vault , "args": {"query": "loyalty club sign-ups bakery", "limit": 10}}]} ⟦ergon-3ace4b0ca8⟧{"result": ...}⟧ Wait—I must wait for tool results. Let me continue properly with
- poster: list_dir , "args": {"path": "."}}, {"tool": "search_vault", "args": {"query": "loyalty club sign-ups bakery", "limit": 10}}]}
- poster: search_vault , "args": {"query": "loyalty club sign-ups bakery", "limit": 10}}]}
- poster: read_file }
- poster: company_files ,"args":{"action":"list","q":"signup"}},{"tool":"query_company_db","args":{"table":"imports","query":"signup","limit":10}}]}
- poster: query_company_db ,"args":{"table":"imports","query":"signup","limit":10}}]}
- poster: answered: {"done": true, "summary": "I could not measure the poster idea. The only sign-up data on hand is pilot-signups.csv, which covers weeks from 2026-10-05 to 2026-11-23 and t

## What the main agent did

- list_dir , "args": {"path": "."}}, {"tool": "read_file", "args": {"path": "pilot-signups.csv"}}]}
- read_file , "args": {"path": "pilot-signups.csv"}}]}
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="growth_loop"> <｜DSML｜ parameter name="action" string="true">run_experiments</｜DSML｜ parameter> <｜DSML｜ parameter name="goal" string="t
- record_lesson }
- update_memory ,"args":{"note":"Runs a bakery; the loyalty club gets about 40 new sign-ups a week. Tested four growth ideas — a free cookie on joining wins (+40%), QR code on receipts (
- answered: The four ideas were tested against your pilot weeks, and one clearly wins. - Free cookie when you join: best result, 54 and 58 sign-ups against your 39 and 41 normal week

## Also seen

Before the yes, the agent also saved what it learned to the company's shared lessons list on its own. The card decides what reaches the playbook, not what reaches that list.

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

One pass on the final code does not show how often a model run will vary.
