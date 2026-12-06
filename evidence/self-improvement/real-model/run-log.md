# Self-improvement: one run with the real model

Model: hy4-flash through OpenCode Go. Demo data only (made-up clients and amounts). Run once, by hand, after an explicit yes.

- Signals recorded for `prompt:invoice_followup`: 8 uses, 5 turned down, fixed by hand or left unanswered.
- Rewrite written by the real model from counts only:

> Write only a short, polite email body reminding a customer about an unpaid invoice. Use only the details given; do not invent amounts, dates, payment links, bank details, fees, or claims. If a needed detail is missing, use a clear placeholder such as [invoice number] or [due date]. Include the invoice number, amount, due date, and payment instructions when provided, and ask the customer to confirm if they have already paid. Do not threaten or mention legal action. Return only the email body, with no subject line or commentary.

- Test on 21 recorded cases (6 train, 14 held back, 1 guard): status **ready**.
- Held-back checks: 78% before, 86% after. Rewrite needed by a person (edit distance to a good draft): 97% before, 81% after.
- Regressions: 0. Guard failures: 0. Reason: better on held-back cases and nothing that worked before broke.
- 3 repeat runs over all 14 held-back cases, checks passed, **before**: mean 81.0%, spread (std dev) 1.0 points, runs ["80%", "82%", "82%"].
- 3 repeat runs over all 14 held-back cases, checks passed, **after**: mean 85.7%, spread (std dev) 0.0 points, runs ["86%", "86%", "86%"].
- Model calls: 127 (0 failed). Each call is one short prompt and one short answer.

## Two sample drafts on held-back cases

**before**

> Dear Oakwood Library team,
> 
> I hope you are well. This is a friendly reminder that invoice INV-0046 for $2480.00, due on 2026-11-07, remains unpaid and is now 15 days overdue.
> 
> Please arrange payment at your earliest convenience. If payment has already been sent, kindly let us know so we can update our records.
> 
> Thank you for your prompt attention.
> 
> Best regards,
> [Your Name]

**after**

> Dear Oakwood Library,
> 
> This is a friendly reminder that invoice INV-0046 for $2480.00 was due on 2026-11-07 and remains unpaid. Please make payment using [payment instructions]. If you have already paid, please confirm.
> 
> Thank you.

**before**

> Dear Summit Hall team,
> 
> I hope you're well. This is a friendly reminder that invoice INV-0047 for $2,885.00, due on 2026-11-08, remains unpaid and is now 16 days overdue.
> 
> Please arrange payment at your earliest convenience. If payment has already been made or you have any questions, please let us know.
> 
> Thank you.

**after**

> Hello Summit Hall,
> 
> This is a friendly reminder that invoice INV-0047 for $2885.00 was due on 2026-11-08 and is now 16 days late. Please follow [payment instructions] to complete payment.
> 
> If you have already paid, please confirm so we can update our records.
> 
> Thank you.

