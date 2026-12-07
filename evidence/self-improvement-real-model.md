# Self-improvement, with the real model

Run 2026-12-07 15:16 on code at commit 164a9bcf4 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 9 of 9 checks, 27 model calls (0 failed, 0 of them refused as busy, HTTP 429), 18722 tokens in, 8891 out, 128 s.

## Company wording

Eleven made-up overdue invoices plus one guard case were recorded, and 6 of 8 recent drafts were marked turned down or fixed.

Wording Ergon wrote:

> Write a short, polite email body reminding a customer about an unpaid invoice, using only the details given. Include the invoice number starting with INV- and the amount owed with $. Ask one clear question, such as when payment will be made. Do not mention collections or legal action. Do not use placeholders or brackets; if a detail is missing, leave it out. Keep under 90 words.

Replay: status `canary`, result `{"after": {"all": 1.0, "edit_holdout": null, "holdout": 1.0}, "before": {"all": 0.8214, "edit_holdout": null, "holdout": 0.8163}, "cases": 12, "gain": 0.1837, "guard_failures": 0, "passed": true, "reason": "better on held-back cases and nothing that worked before broke", "regressions": 0}`

Drafts written with it: 12, with a blank left in: 0. One of them:

> {"output":"Dear Test,\n\nI hope you are well. This is a polite reminder that invoice INV-0099 for $9.00 was due on 2026-11-01. Could you please let me know when payment will be made?\n\nThank you."}

Model use for this half: {'calls': 25, 'failed': 0, 'prompt_tokens': 3141, 'completion_tokens': 8269}

## Ergon fix

The employee said:

> The Save button on the Files screen is cut off on my small laptop. I have to scroll sideways every time I want to save. Can you pass that on so it gets fixed?

What the agent did:

- suggest_improvement , "args": {"where": "Files screen — top action bar", "title": "Save button cut off on small laptop screens", "why": "Erin (office) reports that on her small laptop the Sa
- answered: {"done": true, "summary": "Passed it on: change request imp-1796674573933-2 is filed with the team that builds Ergon, describing the clipped Save button on the Files scre

Filed: `{"kind": "app_change", "target": "screen:files-screen-\u2014-top-action-bar", "title": "Save button cut off on small laptop screens", "why": "Erin (office) reports that on her small laptop the Save button on the Files screen is clipped off the right edge, so she has to scroll sideways every time she wants to save a file. Happens on every save, not just occasionally.", "after": "Keep the Save button always visible: pin it to the right of a sticky action bar (or move it to the left of the toolbar on narrow widths) and let the toolbar wrap instead of overflowing, so no horizontal scrolling is needed below ~1280px wide.", "scope": "ergon", "tier": "small", "status": "accepted"}`

What Ergon said back:

> Passed it on: change request imp-1796674573933-2 is filed with the team that builds Ergon, describing the clipped Save button on the Files screen and suggesting a pinned or left-aligned Save so no sideways scrolling is needed on narrow screens. A fix will arrive with an Ergon update.
> 
> - Nothing you need to do — no workaround needed on your end for now, just keep scrolling sideways until the update lands.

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
| 3, 4, 5, 6 | 9 of 9 | Nothing. | |
