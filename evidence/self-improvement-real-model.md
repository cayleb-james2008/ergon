# Self-improvement, with the real model

Run 2026-12-07 14:09 on code at commit bc957d782 with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. Real server, agent loop, tools, ledger, cards and audit log.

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

Runs: deepseek-v4.1-flash: 9 of 9 checks, 54 model calls (27 failed, 27 of them refused as busy, HTTP 429), 18474 tokens in, 12079 out, 601 s.

## Company wording

Eleven made-up overdue invoices plus one guard case were recorded, and 6 of 8 recent drafts were marked turned down or fixed.

Wording Ergon wrote:

> Write a short, polite email body (90 words max) reminding a customer about an unpaid invoice. Use only the details given. Include the invoice number, which must start with INV-, the amount with a $ sign, and one question asking when payment will be made, e.g. "When will payment be made?". Avoid threatening or debt-recovery language. Never leave or request blanks; omit any missing detail.

Replay: status `canary`, result `{"after": {"all": 1.0, "edit_holdout": null, "holdout": 1.0}, "before": {"all": 0.8214, "edit_holdout": null, "holdout": 0.7959}, "cases": 12, "gain": 0.2041, "guard_failures": 0, "passed": true, "reason": "better on held-back cases and nothing that worked before broke", "regressions": 0}`

Drafts written with it: 23, with a blank left in: 0. One of them:

> {"output":"Dear Test, I am writing to politely remind you that invoice INV-0099 for $9.00 was due on 2026-11-01. When will payment be made? Thank you for your attention to this matter."}

Model use for this half: {'calls': 50, 'failed': 25, 'prompt_tokens': 3177, 'completion_tokens': 11645}

## Ergon fix

The employee said:

> The Save button on the Files screen is cut off on my small laptop. I have to scroll sideways every time I want to save. Can you pass that on so it gets fixed?

What the agent did:

- HTTP 429 
- answered: <｜DSML｜ calls> <｜DSML｜ invoke name="suggest_improvement"> <｜DSML｜ parameter name="where" string="true">Files screen — Save button / toolbar</｜DSML｜ parameter> <｜DSML｜ par
- HTTP 429 
- answered: {"done":true,"summary":"Filed it — the cut-off Save button on the Files screen is now change request imp-1796670565993-2 with the team that builds Ergon, including the no

Filed: `{"kind": "app_change", "target": "screen:files-screen-\u2014-save-button-/-toolbar", "title": "Save button cut off on small laptop screens (forces sideways scrolling)", "why": "On a small laptop the Save button on the Files screen falls outside the visible width, so it has to be reached by scrolling sideways every single time a file is saved. This happens on every save, making a one-click action into a two-step one.", "after": "Make the Files screen layout responsive at narrow widths: pin the Save button (and the rest of the action bar) so it stays visible without horizontal scrolling \u2014 e.g. wrap the toolbar onto a second line, shrink/hide lower-priority buttons into an overflow menu, and make the button row sticky. A quick win would be an automatic check at ~1280px and ~1024px viewport widths so action buttons never sit off-screen.", "scope": "ergon", "tier": "small", "status": "accepted"}`

What Ergon said back:

> Filed it — the cut-off Save button on the Files screen is now change request imp-1796670565993-2 with the team that builds Ergon, including the note that it forces a sideways scroll on every save. It'll come back to you with an Ergon update.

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
