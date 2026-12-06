# Self-improvement: one run with the real model

Model: hy4-flash through OpenCode Go. Demo data only (made-up clients and amounts). Run once, by hand, after an explicit yes.

- Signals recorded for `prompt:invoice_followup`: 8 uses, 5 turned down, fixed by hand or left unanswered.
- Rewrite written by the real model from counts only:

> Write only a short, polite email body reminding the customer about the unpaid invoice. Use only the details provided—customer name, invoice number, amount, due date, and payment link or instructions if given. Do not invent details or add threats or late fees. Include a clear request to pay and a polite line inviting questions. If a needed detail is missing, use a simple placeholder.

- Test on 9 recorded cases (4 train, 4 held back, 1 guard): status **ready**.
- Held-back checks: 67% before, 83% after. Rewrite needed by a person (edit distance to a good draft): 97% before, 89% after.
- Regressions: 0. Guard failures: 0. Reason: better on held-back cases and nothing that worked before broke.
- Model calls: 19 (0 failed). About 400 tokens in each direction at most per call.

## Two sample drafts on held-back cases

**before**

> Dear Cedar Ridge Academy team,
> 
> This is a friendly reminder that invoice INV-0044 for $5,100.00, due on 2026-11-05, remains unpaid and is now 13 days overdue.
> 
> Please arrange payment at your earliest convenience, or let us know if you have any questions.
> 
> Thank you.

**after**

> Hello Cedar Ridge Academy,
> 
> This is a friendly reminder that invoice INV-0044 for $5100.00 was due on 2026-11-05. Please pay the amount due.
> 
> If you have any questions, please let us know.

**before**

> Dear Northfield Gym team,
> 
> This is a friendly reminder that invoice INV-0045 for $5,950.00 was due on November 6, 2026, and is now 14 days overdue. Please arrange payment at your earliest convenience. If payment has already been made, kindly let us know so we can update our records.
> 
> Thank you.
> 
> Kind regards,
> [Your Name]

**after**

> Dear Northfield Gym,
> 
> This is a polite reminder that invoice INV-0045 for $5950.00 was due on 2026-11-06. Please pay the outstanding amount using [payment link/instructions]. If you have any questions, please let us know.


## What differed from the scripted run, and what this run shows

- The scripted run moved held-back checks from 20% to 80% with a hand-written rewrite. Here the real model wrote the rewrite itself and the gain was smaller: 67% to 83% (one held-back case more passing, out of four). One small run on eight made-up invoices cannot tell a real gain from luck. It shows that the whole road works with a real model: signals, a real rewrite, a real test, nothing broken, nothing adopted without an administrator.
- The real model's drafts sometimes leave placeholders such as "[Your Name]" or "[payment link/instructions]". The rewrite the model wrote even tells it to "use a simple placeholder" when a detail is missing. The test checks did not look for them, so they did not count against either wording. A check for placeholders should be added to the recorded cases before the loop is trusted with real follow-ups.
- Not done in this run: approval, staged rollout and undo (proven with the scripted model; they do not depend on which model writes the text), and any use of real customer data.
