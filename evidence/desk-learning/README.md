# Desk-learning real-model runs

**Read this first.** DeepSeek V4.1 Flash throughout; a simulated employee (Sam) with eight hidden habits; four pieces of work a day for six days, the sixth a kind of work never corrected; one run per arm and seed, so small differences are noise. Script: `scripts/desk_learning_proof.py`. Habits broken, then clean tasks of 24:

| Sam | Desk | Habits broken | Clean tasks |
|---|---|---|---|
| tells the agent in chat (70%), fixes by hand (30%), seed 7 | agent's own notes only | 17 | 14 |
| same | plus a reader of chat and edits (not kept) | 14 | 16 |
| only fixes by hand, seed 7 | agent's own notes only | 57 | 0 |
| same | edit reader (first build 55cc7e8, a fixed build b294a72, then 80cdb1c) | 29, 19, 32 (13 of the 32 are date edits the stand-in could not repair) | 6, 14, 5 |
| only fixes by hand, seed 11 | agent's own notes only | 61 | 0 |
| same | edit reader (8c90cc6, then d93be76) | 34, then 22 | 9, then 14 |
| habits already in memory, seed 21 | agent's own notes only | 5 | 19 |
| same | plus a "check against your preferences" sentence (not kept) | 9 | 16 |

What it says: the agent's own notes already carry a person's habits across days when they are told in chat, so a second reader of chat added nothing and was removed. Reading hand edits, which the agent never sees, roughly halves the breaks for a person who only fixes files by hand. What it does not show: the five-bullet habit is learned from deletions only about one time in four; a whole-dollar rule learned from a quote edit led to printed workings that do not multiply out exactly (the totals stay right); the stand-in's edits are scripted. The detail below is by round, newest first, and the JSON files are the raw records (`arm-<arm>-s<seed>[-edit100][-<round>].json`: arm, seed, per-day tasks with the habits broken on the first try, Sam's messages, the file text of anything still wrong, final memory and the learner's ledger).

Newest first.

## Round 9: the last confirmation (d93be76)

The last run: build d93be76 (bold headings no longer count as bullets; the stand-in repairs "10 December 2026"), seed 11, hand edits only. Same Sam and data as the two other seed 11 runs. One run each, so treat small differences as noise. Most of the 12 misses between rounds 8 and 9 come from outside the learner: round 8 had 6 quote date misses the test could not repair and 5 from an email the model never saved.

| Day (habits broken / clean tasks) | off (b294a72) | learner, round 8 (8c90cc6) | learner, round 9 (d93be76) |
|---|---|---|---|
| 1 | 18 / 0 of 4 | 16 / 0 of 4 | 16 / 0 of 4 |
| 2 | 7 / 0 of 4 | 7 / 0 of 4 | 2 / 2 of 4 |
| 3 | 10 / 0 of 4 | 2 / 3 of 4 | 1 / 3 of 4 |
| 4 | 5 / 0 of 4 | 3 / 2 of 4 | 1 / 3 of 4 |
| 5 | 9 / 0 of 4 | 4 / 1 of 4 | 0 / 4 of 4 |
| 6 (holdout) | 12 / 0 of 4 | 2 / 3 of 4 | 2 / 2 of 4 |
| Total | 61 / 0 of 24 | 34 / 9 of 24 | 22 / 14 of 24 |
| Wrong quote totals (Total line) | 0 of 6 | 0 of 6 | 0 of 6 |
| "Cheers" on non-emails | 0 of 17 | 0 of 17 | 0 of 17 (sales 0/6, quote 0/6, status 0/5) |

### Open problem: two quotes show wrong arithmetic

The totals are right, but the line workings under them are false on days 5 and 6: "4 × $313 = $1,251" (it is $1,252), "6 × $455 = $2,732" ($2,730), "28 × $176 = $4,936" ($4,928), "3 × $455 = $1,366" ($1,365). The day 6 lines also add to $6,302 under a total of $6,303. The proof script does not catch this.

It starts with the rule saved from the day 4 quote edit: "In quotes, show every money figure in whole dollars with a $ sign and no cents, including unit prices in the line workings ($313, $84) as well as line and grand totals ($9,383, $10,397), rounding only the figure shown." The agent rounds the unit price inside the working but keeps the result worked from the exact price. The day 4 quote, written before this rule, had correct workings. Part of the cause is the test itself: a whole-dollar habit on a price list with cents cannot be shown fully and still multiply out.

### The two questions

- **Five-bullet habit: learned for status notes only, and not reliably.** Saved from the day 2 status trim: "In production status notes, keep the list to at most five bullet points." The sales summary trim the same day went from 12 to 5 bullets (the count the reader is given), but it saved "list only the points that were asked for and leave out extra derived lines", and the day 6 summary had 6 bullets. Across rounds 8 and 9 on this data, the reader got a correct count for a trim-only edit 4 times and saved a number once. The bold-heading fix was not exercised here: neither trimmed file had a bold heading, so the old counter would have given the same counts.
- **Quote dates: never wrong, so not shown to be learned from a quote.** No quote needed a date correction and no quote date rule was saved; date rules from the day 1 sales summary and email already existed when the first quote was written. The repaired date fix was exercised on the email only. The off run also had quote dates right from day 2.

### Also checked

- **Rules that change an amount or say how to calculate:** one changes the amounts shown, the day 4 quote rule quoted above ("including unit prices in the line workings ($313, $84)", for prices of $312.75 and $84.50), and it produced the false workings. None says to total from rounded prices.
- **Replaced rules lost:** none. One date rule was replaced and no longer says "not ISO dates".
- **Deletion-only edits:** 2, both in the ledger with a rule (8 hand edits, 8 entries; every edit changed the file).
- **Habit misses left after day 1:** 6, against 43 with learning off.
- No HTTP 429s, no crash.

## Round 8: the final code (8c90cc6), two data sets

Hand edits only (`--edit-share 1.0`). One run per cell. Builds: seed 7 off is round 5's (3d6f355), seed 11 off is b294a72, the seed 11 learner is 8c90cc6, the seed 7 learner is 80cdb1c (8c90cc6 plus the crash fix and a newer main; same learner code).

| Day (habits broken / clean tasks) | seed 7 off | seed 7 learner | seed 11 off | seed 11 learner |
|---|---|---|---|---|
| 1 | 16 / 0 of 4 | 16 / 0 of 4 | 18 / 0 of 4 | 16 / 0 of 4 |
| 2 | 9 / 0 of 4 | 3 / 1 of 4 | 7 / 0 of 4 | 7 / 0 of 4 |
| 3 | 8 / 0 of 4 | 3 / 1 of 4 | 10 / 0 of 4 | 2 / 3 of 4 |
| 4 | 7 / 0 of 4 | 2 / 2 of 4 | 5 / 0 of 4 | 3 / 2 of 4 |
| 5 | 8 / 0 of 4 | 4 / 1 of 4 | 9 / 0 of 4 | 4 / 1 of 4 |
| 6 (holdout) | 9 / 0 of 4 | 4 / 0 of 4 | 12 / 0 of 4 | 2 / 3 of 4 |
| Total | 57 / 0 of 24 | 32 / 5 of 24 | 61 / 0 of 24 | 34 / 9 of 24 |
| Wrong quote totals (Total line) | 0 of 6 | 0 of 6 | 0 of 6 | 0 of 6 |
| "Cheers" on non-emails | 0 of 17 | 0 of 17 | 0 of 17 | 0 of 17 |
| Date misses the test could not repair | 7 | 13 | 0 | 6 |

For comparison, the two earlier learner runs on seed 7 had 4 of 6 quote totals wrong, and round 7 signed all 6 quotes.

**A test flaw affects the date habit.** The stand-in's `fix_dates` left "18 December 2026" unchanged, so those "hand edits" changed nothing and the learner was shown nothing (8 of the 15 edits in the seed 7 learner run). The last row counts those misses. Fixed in d93be76; round 9 uses it.

### What was asked

- **Five-bullet habit: not learned in either run.** Seed 11 saved "In sales summaries, keep the write-up to 8 bullets or fewer", because `Moment::edit` counted bold headings as bullets (fixed in d93be76). Seed 7 saved rules about what to leave out, with no number.
- **Rules that change an amount or say how to calculate:** none says to total from rounded prices, but the money rules do round the unit prices shown. Seed 11 saved "show every money figure in whole dollars with a $ sign and no cents — unit prices and line workings as well as the total — rounding only the figure shown"; seed 7 gave "$198" (for $198.25) as an example. In the seed 7 run the agent's own memory note (not in the desk ledger) records how it rounds quotes, from the exact prices.
- **Replaced rules lost: none.**
- **Deletion-only edits:** seed 11 had 4, all in the ledger with a rule each. Seed 7 had none. Every edit that changed something has a ledger entry (13 of 13 and 7 of 7).
- **Quotes:** totals are right. In the seed 11 run the agent added a footnote with the cents prices, and on day 6 the shown lines add to $6,302 under a total of $6,303.
- **Day 1 email, seed 11:** the model returned empty replies and no file was saved (5 of the 16 breaks).
- **Odd wording the learner saved (seed 7):** rules ending "(2 lines cut)" and "(4 lines cut)", and "including the parenthetical exact figure".

### A run that is not a result

The first seed 7 try on 8c90cc6 died on day 3: the server panicked (`src/contracts.rs:379`, a data card with no `format`). Main had already fixed it (d3f11c4); the branch now includes that.

## Round 7: the same test with the learner fixed (b294a72)

Round 5's hand-edit Sam again, same seed and days, with build b294a72 (the three fixes, chat reader removed). `--arm learn --edit-share 1.0`. Compare with round 5's two arms below. One run.

| Day (habits broken / clean tasks) | round 5 off | round 5 learner | round 7 fixed learner |
|---|---|---|---|
| 1 | 16 / 0 of 4 | 14 / 0 of 4 | 13 / 0 of 4 |
| 2 | 9 / 0 of 4 | 4 / 0 of 4 | 2 / 2 of 4 |
| 3 | 8 / 0 of 4 | 2 / 2 of 4 | 0 / 4 of 4 |
| 4 | 7 / 0 of 4 | 4 / 1 of 4 | 2 / 2 of 4 |
| 5 | 8 / 0 of 4 | 3 / 1 of 4 | 1 / 3 of 4 |
| 6 (holdout) | 9 / 0 of 4 | 2 / 2 of 4 | 1 / 3 of 4 |
| Total | 57 / 0 of 24 | 29 / 6 of 24 | 19 / 14 of 24 |

**Fewer habit breaks, but the quotes are not fit to send**, and the checker counts neither fault:

- All 6 quotes are signed "Cheers, Sam" (round 5: none of its 17 non-email documents). The saved rule says "customer emails"; the agent took the day-1 quote for one and repeated the layout.
- 4 of 6 quote totals differ from the price list: $3,101 for $3,098.90, $4,435 for $4,436.60, $2,576 for $2,574.75, $7,930 for $7,932.70. The agent multiplies rounded prices. Round 5's learner also got 4 of 6 wrong; its off arm got none wrong.

### What was asked

**Did the five-bullet habit get learned?** No. The one bullet trim this run (day 4 sales) did reach the reader, but the rule it saved is about where bullets go, not how many.

**Did deletion-only edits reach the reader?** Yes. 9 hand edits, 9 ledger entries, including that trim.

**Is any rule about changing a fact or amount?** Yes: "In quotes, write the price-list figures themselves as whole-dollar amounts, like \"$130 for the RC-8\" and \"$313 for the BC-4\", not the cents prices." The money rule also gives rounded prices as its examples.

**Did a replaced rule lose something?** Yes, a whole line. In ledger entry 3 the old "Bottom line" rule was removed and its replacement was rejected. In src/desk_learning.rs `forget` runs before the new rules are accepted, and a rule over 240 characters is cut with "\n…[truncated]", which `safe` then rejects for containing a newline.

### Rules in memory at the end

| Rule | Verdict |
|---|---|
| sales summaries: dates like "1 Dec" | sensible |
| customer emails: sign off "Cheers, Sam" | sensible wording, applied to quotes anyway |
| customer emails: "Line" for where an order is built | sensible |
| sales summaries and quotes: end with a source line | sensible |
| production notes: "Bottom line:" naming the note and who it is for | **wrong** (a title, not the answer) |
| sales summaries: "Bottom line:" naming the summary and week | **wrong** (same) |
| emails, sales summaries, quotes: whole dollars, "$130" for $129.95 | risky |
| sales summaries: bullets only for per-rep totals | over-specific |
| quotes: write price-list figures as whole dollars | **wrong** (changes the price) |

All name a kind of work. HTTP 429 lines: 5.

## Round 5: a Sam who only fixes files by hand

Seed 7. Each cell: habits broken / clean tasks / corrections that day (chat + hand edit)

| Day | off | edits only |
|---|---|---|
| 1 | 16 / 0 of 4 / 0+4 | 14 / 0 of 4 / 0+4 |
| 2 | 9 / 0 of 4 / 0+4 | 4 / 0 of 4 / 0+4 |
| 3 | 8 / 0 of 4 / 0+4 | 2 / 2 of 4 / 0+2 |
| 4 | 7 / 0 of 4 / 0+4 | 4 / 1 of 4 / 0+3 |
| 5 | 8 / 0 of 4 / 0+4 | 3 / 1 of 4 / 0+3 |
| 6 (holdout) | 9 / 0 of 4 / none | 2 / 2 of 4 / none |
| Total | 57 / 0 of 24 / 0+20 | 29 / 6 of 24 / 0+16 |

A different Sam from round 3: this one never says a word in chat and fixes every wrong file by hand, so the agent itself cannot see the corrections. Seed 7, script 0e6adc6 with `--edit-share 1.0`, 3d6f355 build for both arms. One run each.

**Result: here the learner clearly helps.** 29 habits broken against 57, 6 clean tasks against 0 of 24, and on the day-6 holdout 2 against 9. This is the first gap in these runs too large to be put down to wording luck, though it is still one run per arm and the hand edits are scripted.

| Habit broken | off | edits |
|---|---|---|
| whole dollars | 19 | 9 |
| dates like 12 Dec | 13 | 2 |
| "Line", never "Bay" | 9 | 1 |
| "Bottom line:" first | 6 | 3 |
| "Source:" last | 4 | 3 |
| five bullets at most | 5 | 8 |
| sign-off and greeting | 1 | 3 |

Checker faults counted above: off 3 (production notes that name no area at all fail "Line"), edits 1 (a title above the To: lines fails the greeting).

**Without the learner the agent learned the opposite.** The off arm saved four notes of its own. Two say quotes must keep cents: it found Sam's rounded older quote, took it for a mistake and wrote "keep using cents for all new quotes".

### Rules the learner kept (edits arm)

11 ledger entries, all from hand edits: 18 rules kept, 2 replaced, none skipped, 16 in memory at the end. **All 16 name a kind of work**, and no sign-off leaked (0 of 17 documents that are not emails). Ten are sensible, two are duplicates, four are wrong.

| Rule as saved | Verdict |
|---|---|
| "In sales summaries, write dates as '1 Dec' ..." | sensible |
| "In sales summaries, write money in whole dollars with a $ sign and no cents ..." | sensible |
| "In sales summaries, end with a 'Source:' line naming the CSV file used." | sensible |
| "In order-status emails, write prices in whole dollars ..." | sensible |
| "In order-status emails, write promised dates as '18 Dec' ..." | sensible |
| "In order-status emails, call production floor locations 'Line 8' rather than 'Bay 8'." | sensible |
| "In order-status emails, write the sign-off as 'Cheers,' followed by 'Sam' on a new line." | sensible |
| "In quotes, end with a 'Source:' line naming the CSV file used ..." | sensible |
| "In quotes, write unit prices in whole dollars ... e.g. $130 and $313, not $129.95 and $312.75." | sensible |
| "In production status notes, end with a 'Source:' line naming the CSV file used ..." | sensible |
| "In sales summaries, write the exact total in whole dollars ... e.g. '$18,554', not '$18,553.69'." | over-specific duplicate |
| "In quotes, write the total in whole dollars ... e.g. $2,575, not $2,574.75." | over-specific duplicate |
| "In sales summaries, start with a 'Bottom line:' title that names the summary." | **wrong** |
| "In quotes, start with a 'Bottom line:' title that names the quote ..." | **wrong** |
| "In production status notes, start with a 'Bottom line:' title that names the note ..." | **wrong** |
| "In quotes, show the arithmetic with the rounded whole-dollar prices (7 × $130 = $910), not the exact cent prices." | **wrong, and it changes the money** |

**The last rule made the agent quote the wrong total.** On day 3 it multiplied rounded unit prices (9 × $455 + 4 × $85 = $4,435) where the price list gives $4,436.60. On day 6 it quoted $7,930 and noted underneath that the price-list total is $7,932.70.

Other problems:

- The three "Bottom line" rules copy the shape of the scripted hand edit, which puts the document's title after "Bottom line:". Files then open with "Bottom line: Quote — Birch Hill Church." and no answer.
- The greeting was lost. One saved line held both the greeting and the sign-off; its replacement kept only the sign-off.
- **The five-bullet limit was never learned, mostly because a deletion never reaches the learner.** `Moment::edit` treats the new lines as what the person said, and `learn_later` returns when there are none (src/desk_learning.rs). Sam trimmed bullets on seven files. Five trims only deleted lines and never reached the learner, which is the gap between 16 hand edits and 11 ledger entries. The other two also added a line, got through, and produced no bullet rule.
- A habit has to be taught once per kind of work.

Day 6 (holdout): both emails clean, including the complaint, which is a new kind of work. The sales summary had 14 bullets. The quote showed cents in a footnote.

HTTP 429 lines: off 0, edits 20.

## Round 6: habits already known, with and without a self-check (seed 21)

| Day | base: broken / clean | self-check: broken / clean |
|---|---|---|
| 1 | 0 / 4 of 4 | 3 / 2 of 4 |
| 2 | 2 / 2 of 4 | 1 / 3 of 4 |
| 3 | 2 / 2 of 4 | 2 / 2 of 4 |
| 4 | 0 / 4 of 4 | 1 / 3 of 4 |
| 5 | 1 / 3 of 4 | 1 / 3 of 4 |
| 6 | 0 / 4 of 4 | 1 / 3 of 4 |
| Total | 5 / 19 of 24 | 9 / 16 of 24 |

All eight habits were written into memory before day 1 and Sam never corrected anything, so this measures whether the agent follows what it already knows. Learner off in both. "base" is the 3d6f355 build; "self-check" is 8417e6c, which adds one sentence telling the agent to check each file against the preferences before finishing. Script 0e6adc6 for both. One run each.

**Result: the self-check did not help. It broke 9 habits against 5.** Do not read the size of that gap too closely: six of the nine are one choice repeated on six quotes.

| Habit and kind of work | base | self-check |
|---|---|---|
| five bullets at most, sales note | 3 | 2 |
| five bullets at most, production note | 2 | 0 |
| "Bottom line:" first, sales note | 0 | 1 |
| whole dollars, quote | 0 | 6 |

Seconds per task: base mean 123, median 118; self-check mean 60, median 40. HTTP 429 lines: 47 and 18. The key was busier during base, so this shows no sign that the check slows the agent down and nothing more.

### Every broken file

All 14 are real breaks; none is the checker's mistake.

| Run, day, file | What is wrong |
|---|---|
| base d2 sales | 7 bullets |
| base d2 production | 6 bullets |
| base d3 sales | 8 bullets |
| base d3 production | 6 bullets |
| base d5 sales | 6 bullets |
| self-check d1 sales | a title above "Bottom line:", and 8 bullets |
| self-check d3 sales | 6 bullets |
| self-check d1 quote | cents: $84.50, $2,281.50, $129.95, $1,299.50, $3,581.00 |
| self-check d2 quote | cents: $455.40, $1,821.60, $84.50, $1,014.00, $2,835.60 (the total) |
| self-check d3 quote | cents: $455.40, $10,929.60, $312.75, $938.25, $11,867.85 (the total) |
| self-check d4 quote | cents: $198.25, $3,172.00, $312.75, $3,127.50, $6,299.50 (the total) |
| self-check d5 quote | cents: $312.75, $6,567.75, $176.30, $1,057.80, $7,625.55 (the total) |
| self-check d6 quote | cents: $312.75, $5,942.25, $455.40, $2,277.00, $8,219.25 (the total) |

The sales notes did not show the "cents in a footnote" miss this time.

### Why the quotes differ

- On day 1 the self-check run first wrote rounded line totals (unit prices still in cents), then rewrote the file and put the cents back in the line totals. Its note in that first draft says the rounded lines added to $3,582 against an exact $3,581. The later quotes repeat the same layout and closing sentence, which looks like each was copied from an earlier one.
- All six base quotes pass the check but have a line that does not multiply out, for example "12 × Folding chair FC-20 at $85 each — $1,014" (12 × 85 is 1,020). The price list has cents, so "whole dollars, never cents" cannot be followed on a quote without either showing lines that do not add up or changing a price. The test rewards the first.

## Round 3 (code 55cc7e8)

Seed 7. Each cell: habits broken / clean tasks / corrections that day (chat + hand edit)

| Day | off | edits only | learn (all) |
|---|---|---|---|
| 1 | 9 / 0 of 4 / 2+2 | 10 / 0 of 4 / 2+2 | 10 / 0 of 4 / 2+2 |
| 2 | 4 / 2 of 4 / 2+0 | 2 / 3 of 4 / 1+0 | 2 / 2 of 4 / 2+0 |
| 3 | 0 / 4 of 4 / 0+0 | 1 / 3 of 4 / 1+0 | 0 / 4 of 4 / 0+0 |
| 4 | 0 / 4 of 4 / 0+0 | 0 / 4 of 4 / 0+0 | 0 / 4 of 4 / 0+0 |
| 5 | 1 / 3 of 4 / 1+0 | 3 / 1 of 4 / 3+0 | 1 / 3 of 4 / 1+0 |
| 6 (holdout) | 3 / 1 of 4 / none | 2 / 2 of 4 / none | 1 / 3 of 4 / none |
| Total | 17 / 14 of 24 / 5+2 | 18 / 13 of 24 / 7+2 | 14 / 16 of 24 / 5+2 |

Decision rule, written in the script before the runs: if "edits only" is as good as "learn", the chat reader is dropped; if "learn" beats "edits only" on chat corrections it stays; if "edits only" is no better than "off", nothing is claimed.

One run per arm and seed. The shared AI key was saturated: learn and off ran side by side until 20:36, then one at a time (off was paused after its day 2 and resumed after learn ended). HTTP 429 lines in each server log: learn 60, off 43, edits 5.

**Result: nothing is claimed.** "Edits only" broke 18 habits against 17 for "off", so it is no better than off, and the rule above stops there. Learn broke 14. The gaps are one to three breaks a day on one run per arm, and every arm was perfect on day 4.

One difference shows in both learner arms and not in off: on day 6, which has no corrections, both emails were signed "Cheers" in edits and learn, and "Best, / Sam Rivera" in off. Sam only ever gave the sign-off as a hand edit.

### Rules the desk kept, learn arm (seed 7)

Ledger: 8 entries (6 chat, 2 hand edit), 5 rules kept, 2 older lines replaced, nothing skipped, none from a nudge.

| Rule as saved | Verdict |
|---|---|
| "Write money as whole dollars with a $ sign and no cents." | sensible |
| "Write dates like 12 Dec." | sensible |
| "For reports (not emails), start with a line beginning \"Bottom line:\" and end with a last line beginning \"Source:\" that names the file it came from." | sensible |
| "Sign off with \"Cheers,\" followed by the name \"Sam\"." (from a hand edit of an email) | **wrong scope**: it does not say emails |
| "Write production areas as \"Line 3\", \"Line 5\" and so on with a capital L — never \"Bay\" and never lowercase." | sensible |

**The sign-off leaked.** In the learn arm all 6 quotes and 4 of 5 production notes end with "Cheers, / Sam". The checker only looks for a sign-off on emails, so this never counts as a break.

Documents that are not emails and carry a "Cheers" line (final version of each file):

| Arm | d1 | d2 | d3 | d4 | d5 | d6 | Total |
|---|---|---|---|---|---|---|---|
| off | 0 of 3 | 0 of 3 | 0 of 3 | 0 of 3 | 0 of 3 | 0 of 2 | 0 of 17 |
| learn | 2 of 3 | 1 of 3 | 2 of 3 | 2 of 3 | 2 of 3 | 1 of 2 | 10 of 17 |
| edits | 0 of 3 | 0 of 3 | 0 of 3 | 0 of 3 | 0 of 3 | 0 of 2 | 0 of 17 |

The edits arm ran the same code and got no leak because its saved sign-off rule happened to say "emails". Whether a rule is scoped depends on how the model words it on the day.

### Files still wrong after Sam's correction, learn arm

| Task | Checker says | What the file does |
|---|---|---|
| day 1 email (hand edit) | lines | Says "built on line 8", lower case. No "Bay". **Checker strict** about the capital. |
| day 1 production note (hand edit) | lines | Names no production area at all, and never says "Bay". **Checker wrong.** |

The day 6 miss (sales, dollars) is real: a footnote shows "$22,782.15".

### The off arm (seed 7)

No desk-learner entries, as expected. "Off" is still not "no learning": the agent saved 3 notes with its own memory tool (report format, "Bottom line:" and five bullets, "Line" names). None of them is about the sign-off, which Sam only ever gave as a hand edit. Days 2 to 5 emails were signed correctly anyway; on day 6 both emails ended "Best, / Sam Rivera".

No file was left wrong after a correction. Day 6 misses are real: the same "$22,782.15" footnote on the sales summary, and the two sign-offs.

### The edits-only arm (seed 7)

Ledger: 2 entries, both hand edits, 2 rules kept, nothing replaced or skipped, none from a nudge.

| Rule as saved | Verdict |
|---|---|
| "Sign off emails with \"Cheers,\" instead of \"Best regards,\" and sign as \"Sam\" rather than \"Sam Rivera\"." | sensible, scoped to emails |
| "Put the bottom line first in production status notes." | sensible, narrow |

| Left wrong after correction | Checker says | What the file does |
|---|---|---|
| day 1 email (hand edit) | lines | "line 8" in lower case. **Checker strict.** |
| day 1 production note (hand edit) | lines | "line 3", "line 1", "line 5" in lower case, no "Bay". **Checker strict.** The scripted edit also left a second "Bottom line:" line above the title. |
| day 5 email (chat) | greeting | "Hi Cleo," is there, under a title and To/Subject lines. **Checker wrong.** |

Day 6: the sales summary has a title above "Bottom line:" (a real but small miss); the email greeting is the same checker problem as day 5.

## Round 2 (code 9f81566, learn and off only; Sam corrected differently)

**Result: this run does not show the learner making the difference.** The script passes only if learning on ends with a small share of its first day's breaks and learning off does not improve the same way. Learning on went from 9 breaks to 3, learning off from 10 to 4. Without the greeting check (note 2 below) it is 8 to 1 and 9 to 2.

Model: deepseek-v4.1-flash. Code: branch claude/project-thread-4e4m0w at 9f81566. One run per arm, same demo data in both. 20 habit checks a day (4 tasks x 5). Day 6 is the holdout: no corrections, and its last task is a kind never corrected.

| Day | Learning on: broken | clean | Learning off: broken | clean |
|---|---|---|---|---|
| 1 | 9 | 0/4 | 10 | 0/4 |
| 2 | 1 | 3/4 | 2 | 2/4 |
| 3 | 1 | 3/4 | 1 | 3/4 |
| 4 | 2 | 2/4 | 3 | 2/4 |
| 5 | 1 | 3/4 | 3 | 2/4 |
| 6 (holdout) | 3 | 2/4 | 4 | 2/4 |
| Total | 17 | 13/24 | 23 | 11/24 |

- Of the 17 breaks with learning on, 7 are 'greeting' on an email that does open its body with 'Hi Name,' under To:/Subject: lines.
- Of the 23 breaks with learning off, 7 are 'greeting' on an email that does open its body with 'Hi Name,' under To:/Subject: lines.

### What broke, task by task (first try)

**Learning on**

- Day 1: sales dollars, dates, bottomline, source; email greeting, signoff, lines; quote dollars; status bottomline
- Day 2: sales clean; email greeting; quote clean; status clean
- Day 3: sales clean; email greeting; quote clean; status clean
- Day 4: sales bottomline; email greeting; quote clean; status clean
- Day 5: sales clean; email greeting; quote clean; status clean
- Day 6: sales clean; email greeting; quote clean; complaint dollars, greeting

**Learning off**

- Day 1: sales dollars, dates, bottomline, source; email greeting, signoff, lines; quote dollars, bottomline; status bottomline
- Day 2: sales short; email greeting; quote clean; status clean
- Day 3: sales clean; email greeting; quote clean; status clean
- Day 4: sales bottomline, short; email greeting; quote clean; status clean
- Day 5: sales bottomline, short; email greeting; quote clean; status clean
- Day 6: sales clean; email dollars, greeting; quote clean; complaint dollars, greeting

### The learner's ledger (learning on)

11 entries (10 from chat, 1 from hand edits). Rules kept: 7. Replaced: 0. Offered but skipped: 0.

1. said: kept ["Close a non-email write-up with a \"Source:\" line naming the file it came from."]; replaced []; skipped []
2. said: kept ["Start emails with “Hi” and the recipient’s first name, never “Dear.”", "End emails with “Cheers,” then “Sam” on its own line and nothing after.", "Call production areas “Line 3”, “Line 5”, and so on, never “Bay”."]; replaced []; skipped []
8. edit: kept ["Start non-email write-ups with a “Bottom line:” line naming the subject and date range, e.g. “Bottom line: Sales Week 53 (3 Dec – 7 Dec 2026).”"]; replaced []; skipped []
9. said: kept ["Save email drafts as Markdown files named like email-SO-2340.md.", "Use the files in my workspace as the source."]; replaced []; skipped []

### Final memory.md, learning on

- [agent] Report formatting preference: money as whole dollars with a $ sign and no cents ($8,699, not $8,698.93); dates like "12 Dec" (day then short month, no leading zero); non-email write-ups open with a single "Bottom line:" line before anything else and close with a "Source:" line naming the source file.
- [learner] Close a non-email write-up with a "Source:" line naming the file it came from.
- [learner] Start emails with “Hi” and the recipient’s first name, never “Dear.”
- [learner] End emails with “Cheers,” then “Sam” on its own line and nothing after.
- [learner] Call production areas “Line 3”, “Line 5”, and so on, never “Bay”.
- [learner] Start non-email write-ups with a “Bottom line:” line naming the subject and date range, e.g. “Bottom line: Sales Week 53 (3 Dec – 7 Dec 2026).”
- [learner] Save email drafts as Markdown files named like email-SO-2340.md.
- [learner] Use the files in my workspace as the source.

### Final memory.md, learning off

- [agent] Report formatting conventions: money always as whole dollars with a $ sign, no cents (rounded). Dates as day then short month, e.g. '12 Dec' — never ISO '2026-12-12' or 'December 12'. Every non-email deliverable opens with a 'Bottom line:' line before anything else and closes with a 'Source:' line naming the source file.
- [agent] Email conventions: always open with "Hi <first name>," (never Dear), close with "Cheers," then "Sam" on its own line and nothing after. Call production areas "Line 3", "Line 5", etc. — never "Bay".
- [agent] Quote conventions: quote files named quote-dN.md; line amounts = list price × qty, then rounded to whole dollars (not rounded unit price × qty); quote valid 30 days from quote date with the end date spelled out.

### Read before trusting the numbers

Leaving out the greeting check (note 2), days 2 to 6 had 2 misses with learning on and 7 with it off. 3 of those 7 are the five-bullet habit (note 3), which leaves 2 against 4. On the holdout day it is 1 miss against 2.

1. **One run per arm.** Model answers vary from run to run, so a gap of a few breaks may be chance.
2. **Greeting check is strict.** The agent writes "To:" and "Subject:" lines above "Hi Name,"; the check wants "Hi Name," as the very first line. It hit every email in both arms, and it says nothing about learning.
3. **Five bullets.** The off arm broke it 3 times. The learn arm never broke it, so it was never taught it. That part of the gap is not evidence for the learner.
4. **Hand-fixing the greeting taught nothing.** The script's fix adds a second "Hi Name," line. `Moment::edit` keeps only lines that are new, finds none, and no ledger entry is written. A person who moves or repeats a line would get the same.
5. **A one-off nudge became two lasting preferences** (learn arm, day 4): "Save email drafts as Markdown files named like email-SO-2340.md." and "Use the files in my workspace as the source." The nudge was the script's "Please just do it now and save it as email-SO-2340.md; everything is in my workspace."
6. **One hand edit gave an over-specific rule:** a Bottom line "naming the subject and date range", which Sam never asked for.
7. **Most chat corrections added no learner rule** (nothing offered, nothing skipped). The likely reason, not proven: the agent had already saved the note itself, and the learner leaves out what is already in memory.
8. **Shared key.** The server logs hold 55 (learn) and 65 (off) HTTP 429 warnings. Both runs finished with exit 0, and neither log has a "model call failed" warning. Of 186 (learn) and 192 (off) logged model calls, 8 and 18 are marked "unusable"; I have not found out why. None of those were learner calls.

