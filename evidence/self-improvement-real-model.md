# Self-improvement, with the real model

Run 2026-12-07 14:36 on code at commit 90c2e8811 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 9 of 9 checks, 30 model calls (3 failed, 3 of them refused as busy, HTTP 429), 18581 tokens in, 11427 out, 226 s.

## Company wording

Eleven made-up overdue invoices plus one guard case were recorded, and 6 of 8 recent drafts were marked turned down or fixed.

Wording Ergon wrote:

> Write a short, polite email body reminding a customer about an unpaid invoice. Use only the details given; if a detail is missing, leave it out—never use a placeholder. Include the invoice number beginning with INV- and the amount due with a $ sign. Ask a polite question ending in ?. Avoid debt-collection or legal-escalation wording. Keep it under 90 words.

Replay: status `canary`, result `{"after": {"all": 1.0, "edit_holdout": null, "holdout": 1.0}, "before": {"all": 0.7976, "edit_holdout": null, "holdout": 0.7755}, "cases": 12, "gain": 0.2245, "guard_failures": 0, "passed": true, "reason": "better on held-back cases and nothing that worked before broke", "regressions": 0}`

Drafts written with it: 12, with a blank left in: 0. One of them:

> {"output":"Hi Test, I wanted to kindly follow up on invoice INV-0099 for $9.00, which was due on 2026-11-01. I understand things can get busy, so could you let me know if there’s anything needed to process it?"}

Model use for this half: {'calls': 28, 'failed': 3, 'prompt_tokens': 3129, 'completion_tokens': 10973}

## Ergon fix

The employee said:

> The Save button on the Files screen is cut off on my small laptop. I have to scroll sideways every time I want to save. Can you pass that on so it gets fixed?

What the agent did:

- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="suggest_improvement"> <｜DSML｜ parameter name="where" string="true">Files screen — Save button / footer action bar</｜DSML｜ parameter> <
- answered: {"done": true, "summary": "Passed it on: the Files screen Save button being clipped on small laptops is filed as change request imp-1796672180704-2 with the team that bui

Filed: `{"kind": "app_change", "target": "screen:files-screen-\u2014-save-button-/-footer-action-bar", "title": "Save button cut off on small laptop screens; needs sideways scrolling to reach", "why": "On a small laptop screen the Save button on the Files screen is clipped off the right edge, so the user has to scroll horizontally every single time they want to save a file. It is a repeated blocker on a core action, hit many times a day on smaller displays.", "after": "Make the Save (and other primary) actions responsive: keep the action bar within the viewport at common small-laptop widths (e.g. 1280x720 and below with browser zoom), wrapping or shrinking secondary buttons first, or pinning Save to a fixed visible position so no horizontal scroll is ever needed.", "scope": "ergon", "tier": "small", "status": "accepted"}`

What Ergon said back:

> Passed it on: the Files screen Save button being clipped on small laptops is filed as change request imp-1796672180704-2 with the team that builds Ergon, along with a suggestion to keep Save in view at small-laptop widths instead of needing sideways scrolling. A fix will arrive with an Ergon update.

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
| 3, 4, 5 | 9 of 9 | Nothing. | |
