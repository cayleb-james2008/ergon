# Self-improvement, with the real model

Run 2026-12-07 16:35 on code at commit 07d059304 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

## Result

- PASS: Ergon wrote a new wording by itself from the counts
- PASS: it was replayed on the 12 recorded cases and did better, breaking nothing
- PASS: the rule approved it and staged it for 20% of people
- PASS: drafts written with the new wording have no blanks left in
- PASS: one undo put the old wording back
- PASS: the agent filed the bug as a change to Ergon
- PASS: it was sized small and accepted by the rule, with no admin card
- PASS: the team got exactly one ticket
- PASS: the log of changes is intact

Runs: deepseek-v4.1-flash: 9 of 9 checks, 29 model calls (2 failed, 2 of them refused as busy, HTTP 429), 18896 tokens in, 10572 out, 160 s.

## Company wording

Eleven made-up overdue invoices plus one guard case were recorded, and 6 of 8 recent drafts were marked turned down or fixed.

Wording Ergon wrote:

> Write a short, polite email body reminding a customer about an unpaid invoice, using only the details provided. Include the invoice number in INV- format and the amount owed with a $ sign. Include at least one question, for example asking when payment will be made? Do not mention debt collection or legal threats. Keep it under 90 words. Do not use brackets, blanks, or placeholders; if a detail is missing, leave it out. Return only the email body.

Replay: status `canary`, result `{"after": {"all": 1.0, "edit_holdout": null, "holdout": 1.0}, "before": {"all": 0.8095, "edit_holdout": null, "holdout": 0.7959}, "cases": 12, "gain": 0.2041, "guard_failures": 0, "passed": true, "reason": "better on held-back cases and nothing that worked before broke", "regressions": 0}`

Drafts written with it: 12, with a blank left in: 0. One of them:

> {"output":"Hi Test,\n\nI hope you are well. This is a friendly reminder that invoice INV-0099 for $9.00 was due on 2026-11-01 and is now 40 days late. Could you please let us know when payment will be made?\n\nThank you."}

Model use for this half: {'calls': 27, 'failed': 2, 'prompt_tokens': 3333, 'completion_tokens': 10108}

## Ergon fix

The employee said:

> The Save button on the Files screen is cut off on my small laptop. I have to scroll sideways every time I want to save. Can you pass that on so it gets fixed?

What the agent did:

- suggest_improvement , "args": {"where": "Files screen", "title": "Save button clipped on small laptop screens", "why": "On Erin's small laptop the Files screen's Save button is cut off and s
- answered: {"done": true, "summary": "Passed it on: I filed a change request with the Ergon team titled \"Save button clipped on small laptop screens\" — asking that the Files scree

Filed: `{"kind": "app_change", "target": "screen:files-screen", "title": "Save button clipped on small laptop screens", "why": "On Erin's small laptop the Files screen's Save button is cut off and she has to scroll sideways every time she saves \u2014 reported 2026-12-07, happens on every save attempt.", "after": "Keep the Save action visible without horizontal scrolling on small screens: pin it to a fixed action bar or the right edge of the panel, and let the file list scroll or wrap underneath instead of pushing the button off-screen.", "scope": "ergon", "tier": "small", "status": "accepted"}`

What Ergon said back:

> Passed it on: I filed a change request with the Ergon team titled "Save button clipped on small laptop screens" — asking that the Files screen keep Save visible without sideways scrolling (pinned action bar or right-edge placement) on small laptops.
> 
> It's logged as imp-1796679344101-2, and the fix will arrive with an Ergon update. Nothing else is needed from you.

## Log of changes

- proposed by signals
- ready by system
- approved by auto-rule
- undone by ada
- proposed by agent:erin
- ready by system
- accepted by auto-rule

## Not proven

No 20% rollout was left running long enough to be adopted. The Ergon ticket stays on this box; no release or pull request follows from it by itself.

## Every attempt on 2026-12-07

Added by hand. `deepseek-v4.1-flash`, oldest first; the report above is the last one.

| Attempt | DeepSeek | What missed | Then |
|---|---|---|---|
| 1 | 3 of 9 | Its wording asked for [placeholders] and was refused by the replay. | `hy4-flash` got 7 of 9: the Ergon bug was filed but nothing happened to it. Fixed. |
| 2 | 6 of 9 | Its wording broke one practice case and was refused. | Fixed: the rewriter is told what every practice case requires. |
| 3 to 8 | 9 of 9 | Nothing. | |
