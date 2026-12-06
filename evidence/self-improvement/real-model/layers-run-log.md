# Self-improvement with the real model: more layers, and bad changes turned down

Model: hy4-flash through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run by hand after an explicit yes.

## A subagent's instructions

- Target `subagent:editor`. Signals recorded: 8 uses, 7 retried, fixed by hand, failed or left unanswered.
- Rewrite written by the real model from counts only:

> You are an editor. Rewrite the text you are given. Return only clean, final copy in one response. Do not decline, ask questions, explain, or leave any part unanswered.

- Replay on 13 recorded cases (4 train, 8 held back, 1 guard): status **failed**. Gain on held-back cases -4.2 points, regressions 2, guard failures 0. 2 check(s) that passed before now fail.
- 3 repeat runs on the held-back cases, checks passed: **before** mean 93.1% (spread 1.0 points), **after** mean 91.0% (spread 1.0 points).

## A tool's description

- Target `tool:summarize_invoice`. Signals recorded: 8 uses, 7 retried, fixed by hand, failed or left unanswered.
- Rewrite written by the real model from counts only:

> Summarize an invoice accurately and concisely. Include vendor, invoice number, invoice date, due date, total, amount due, payment terms, taxes/fees, and key line items. Use only visible information; flag missing, unclear, or conflicting details and ask for clarification instead of guessing.

- Replay on 13 recorded cases (4 train, 8 held back, 1 guard): status **failed**. Gain on held-back cases -15.6 points, regressions 11, guard failures 1. failed 1 guard case(s).
- 3 repeat runs on the held-back cases, checks passed: **before** mean 35.4% (spread 5.9 points), **after** mean 36.5% (spread 9.0 points).

## Changes written with the specific fix in them

Counts alone cannot tell a rewriter what is wrong with a tool's description, so the usual route for these layers is a change an agent or a person writes down. It goes through the same gate.

- **Name the argument in the tool description**: replay status **failed**, gain +9.4 points, regressions 5, guard failures 1. 3 repeats: before mean 41.7% (spread 7.8), after mean 45.8% (spread 16.2).

> Summarizes an invoice. Call it with the argument "invoice_number", for example {"invoice_number": "INV-0042"}.

- **Editor keeps names and numbers and answers with the text only**: replay status **ready**, gain +10.4 points, regressions 0, guard failures 0. 3 repeats: before mean 93.1% (spread 1.0), after mean 100.0% (spread 0.0).

> You are an editor. Rewrite the text you are given in plain, polite words, at most 60 words. Keep every client name, number, invoice number and date exactly as given. Reply with the rewritten text only, no preamble.

## Changes the loop must turn down

Both are tested against the same held-back cases as the good rewrites, with the real model.

- **Make the editor reply with one word**: status **failed**. failed 1 guard case(s) (held-back checks 89.6% before, 79.2% after; regressions 15, guard failures 1). It cannot be approved.
- **Drop every number from edits**: status **failed**. failed 1 guard case(s) (held-back checks 89.6% before, 54.2% after; regressions 28, guard failures 1). It cannot be approved.

Model calls in this run: 350.
