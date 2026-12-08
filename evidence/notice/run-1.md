# Does Ergon notice repeated work and build the tool by itself?

Real model: deepseek-v4.1-flash. Made-up bakery data. Commit 527b74e88 (script `scripts/notice_proof.py`), run Dec 8 00:09Z to 00:19Z on the desktop, 609 s. All 16 checks passed.

## Checks

- PASS: the housekeeping pass ran
- PASS: nobody with only one-offs was offered anything
- PASS: nothing unrelated was suggested to the people who repeat a job
- PASS: sales totals: a Would-this-help card is waiting
- PASS: sales totals: the tool passed its own tests
- PASS: sales totals: it was tried on a real earlier file before asking
- PASS: sales totals: the card is plain words
- PASS: reorder list: a Would-this-help card is waiting
- PASS: reorder list: the tool passed its own tests
- PASS: reorder list: it was tried on a real earlier file before asking
- PASS: reorder list: the card is plain words
- PASS: nothing was shared before the yes
- PASS: the yes put a tool in the library for each
- PASS: sales totals: next time it ran the tool, and the numbers match
- PASS: reorder list: next time it ran the tool, and the numbers match
- PASS: a coworker's agent used the shared tool and got the right numbers

## The jobs

Three people each did one job three times, and one person did three unrelated one-offs: 326 s. All six repeat jobs came out right.

## The wait

From the housekeeping pass to the last card: 97 s. Model calls since then (calls, tokens in, tokens out): the notice looks 3 calls, 2787 in, 1186 out; Erin's tool build 4 calls, 41202 in, 1972 out; Sam's tool build 3 calls, 29439 in, 4316 out.

## The cards

### sales totals (erin)

```
Would this help? New tool: daily-category-totals
You do this often, so I made it ready. Totals a day's register export by category and saves a category,total CSV. It passed its check. Tried on copies of your files, it made sales-by-category-2026-12-03.csv. Say yes to keep it and share it in the company library.
tried on: tries/daily-category-totals/sales-by-category-2026-12-03.csv
```

### reorder list (sam)

```
Would this help? New tool: weekly-reorder-list
You do this often, so I made it ready. Builds the weekly reorder list from a stock count CSV: every item at or below its reorder level, grouped by supplier, saved with supplier,item,on_hand,reorder_at. It passed all 2 of its checks. Tried on copies of your files, it made reorder-2026-11-24.csv. Say yes to keep it and share it in the company library.
tried on: tries/weekly-reorder-list/reorder-2026-11-24.csv
```

## Next time

Erin's and Sam's next jobs ran the new tool in one step (read the file, run the tool); a coworker who never did the job found it in the company library, installed it and ran it. The numbers matched the files.

## What it did not get right

- The false warning "made no tool" in the log: the proof said yes to Sam's card before the build run had ended, and the log check only looked for a card still waiting. Fixed after this run.
- Erin's reply on the next job said "23 line items"; the file has 29 data rows (the totals were right). That is the chat agent's wording, not the tool. Checked again after merging the main-line fix that flags figures a run never saw.
- One run, two repeaters and one control, made-up data. The model line was shared with other test runs (20 rate-limit retries), which slowed it but did not change the result.

## Before this change (commit 5b9262a, same script)

0 of 2 cards. The model was asked to write the whole program in one reply, without seeing a file; both programs were written as Rust and failed to compile (`Vec<String>`, `Result<String, String>`), and the failure was dropped without a log line. The one-offs person was shown two unrelated suggestions, and both repeaters were shown "You keep ending up with spreadsheets" (the Expense sheet app).
