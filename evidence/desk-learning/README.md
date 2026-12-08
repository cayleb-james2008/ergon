# Desk-learning real-model run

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

## What broke, task by task (first try)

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

## The learner's ledger (learning on)

11 entries (10 from chat, 1 from hand edits). Rules kept: 7. Replaced: 0. Offered but skipped: 0.

1. said: kept ["Close a non-email write-up with a \"Source:\" line naming the file it came from."]; replaced []; skipped []
2. said: kept ["Start emails with “Hi” and the recipient’s first name, never “Dear.”", "End emails with “Cheers,” then “Sam” on its own line and nothing after.", "Call production areas “Line 3”, “Line 5”, and so on, never “Bay”."]; replaced []; skipped []
8. edit: kept ["Start non-email write-ups with a “Bottom line:” line naming the subject and date range, e.g. “Bottom line: Sales Week 53 (3 Dec – 7 Dec 2026).”"]; replaced []; skipped []
9. said: kept ["Save email drafts as Markdown files named like email-SO-2340.md.", "Use the files in my workspace as the source."]; replaced []; skipped []

## Final memory.md, learning on

- [agent] Report formatting preference: money as whole dollars with a $ sign and no cents ($8,699, not $8,698.93); dates like "12 Dec" (day then short month, no leading zero); non-email write-ups open with a single "Bottom line:" line before anything else and close with a "Source:" line naming the source file.
- [learner] Close a non-email write-up with a "Source:" line naming the file it came from.
- [learner] Start emails with “Hi” and the recipient’s first name, never “Dear.”
- [learner] End emails with “Cheers,” then “Sam” on its own line and nothing after.
- [learner] Call production areas “Line 3”, “Line 5”, and so on, never “Bay”.
- [learner] Start non-email write-ups with a “Bottom line:” line naming the subject and date range, e.g. “Bottom line: Sales Week 53 (3 Dec – 7 Dec 2026).”
- [learner] Save email drafts as Markdown files named like email-SO-2340.md.
- [learner] Use the files in my workspace as the source.

## Final memory.md, learning off

- [agent] Report formatting conventions: money always as whole dollars with a $ sign, no cents (rounded). Dates as day then short month, e.g. '12 Dec' — never ISO '2026-12-12' or 'December 12'. Every non-email deliverable opens with a 'Bottom line:' line before anything else and closes with a 'Source:' line naming the source file.
- [agent] Email conventions: always open with "Hi <first name>," (never Dear), close with "Cheers," then "Sam" on its own line and nothing after. Call production areas "Line 3", "Line 5", etc. — never "Bay".
- [agent] Quote conventions: quote files named quote-dN.md; line amounts = list price × qty, then rounded to whole dollars (not rounded unit price × qty); quote valid 30 days from quote date with the end date spelled out.

## Read before trusting the numbers

Leaving out the greeting check (note 2), days 2 to 6 had 2 misses with learning on and 7 with it off. 3 of those 7 are the five-bullet habit (note 3), which leaves 2 against 4. On the holdout day it is 1 miss against 2.

1. **One run per arm.** Model answers vary from run to run, so a gap of a few breaks may be chance.
2. **Greeting check is strict.** The agent writes "To:" and "Subject:" lines above "Hi Name,"; the check wants "Hi Name," as the very first line. It hit every email in both arms, and it says nothing about learning.
3. **Five bullets.** The off arm broke it 3 times. The learn arm never broke it, so it was never taught it. That part of the gap is not evidence for the learner.
4. **Hand-fixing the greeting taught nothing.** The script's fix adds a second "Hi Name," line. `Moment::edit` keeps only lines that are new, finds none, and no ledger entry is written. A person who moves or repeats a line would get the same.
5. **A one-off nudge became two lasting preferences** (learn arm, day 4): "Save email drafts as Markdown files named like email-SO-2340.md." and "Use the files in my workspace as the source." The nudge was the script's "Please just do it now and save it as email-SO-2340.md; everything is in my workspace."
6. **One hand edit gave an over-specific rule:** a Bottom line "naming the subject and date range", which Sam never asked for.
7. **Most chat corrections added no learner rule** (nothing offered, nothing skipped). The likely reason, not proven: the agent had already saved the note itself, and the learner leaves out what is already in memory.
8. **Shared key.** The server logs hold 55 (learn) and 65 (off) HTTP 429 warnings. Both runs finished with exit 0, and neither log has a "model call failed" warning. Of 186 (learn) and 192 (off) logged model calls, 8 and 18 are marked "unusable"; I have not found out why. None of those were learner calls.

