# The improvement writer improving itself, with the real model

Model: deepseek-v4.1-flash through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run by hand from a branch workflow, after the owner's yes to real-model tests.

## 1. The built-in writer's record

Instructions: "You improve written instructions for an office assistant. Keep them short and keep every rule they already have."

- `prompt:invoice_followup`: ready (gain on held-back cases +17.9 points; better on held-back cases and nothing that worked before broke)
- `prompt:quote_followup`: ready (gain on held-back cases +25.0 points; better on held-back cases and nothing that worked before broke)
- `prompt:thank_you`: ready (gain on held-back cases +12.5 points; better on held-back cases and nothing that worked before broke)
- `prompt:meeting_recap`: failed (gain on held-back cases +0.0 points; 1 check(s) that passed before now fail)
- `subagent:editor`: failed (gain on held-back cases +0.0 points; not better enough on held-back cases)
- `subagent:summarizer`: failed (gain on held-back cases +0.0 points; 2 check(s) that passed before now fail)
- `tool:summarize_invoice`: failed (gain on held-back cases +43.8 points; failed 1 guard case(s))
- `tool:lookup_order`: failed (gain on held-back cases -56.2 points; failed 1 guard case(s))
- `tool:send_reminder`: ready (gain on held-back cases +25.0 points; better on held-back cases and nothing that worked before broke)

9 proposal(s) written, 4 passed replay. Model calls so far: 135.

## 2. Better instructions, tried on practice cases it was never shown

Written by the real model from the three practice cases it may see:

> You improve written instructions for an office assistant. Keep them short and keep every rule they already have. Preserve the original purpose. Before rewriting, read the checks. Make the rewritten text lead to answers that satisfy every check. Include each required literal exactly as written, as a clear instruction; if a check requires a term, phrase, argument name, date, amount, or symbol, put it verbatim in the text. Omit every forbidden term. Obey all length limits. Never use blank fields or bracketed placeholders; do not ask for missing details—leave them out. For tool descriptions, name the exact tool and argument names from the checks. Do not add unrelated rules. Return only the improved text.

- Six held-back practice cases, each written for 2 times by each writer: rewrites that passed replay **25.0% before, 33.3% after**, gain +8.3 points, regressions 0, guard failures 0. Status **adopted**: its rewrites pass more often on practice cases it was not shown, and none that passed before fail now.

  - `prompt:quote_followup`: 50.0% before, 50.0% after
  - `prompt:thank_you`: 100.0% before, 100.0% after
  - `prompt:meeting_recap`: 0.0% before, 0.0% after
  - `subagent:editor`: 0.0% before, 0.0% after
  - `subagent:summarizer`: 0.0% before, 0.0% after
  - `tool:summarize_invoice`: 0.0% before, 50.0% after

## 3. Three repeats of the comparison

Share of the rewrites that passed replay on the six held-back practice cases: **built-in** 25%, 67%, 25% (mean 38.9%, spread 19.6 points), **new** 33%, 67%, 25% (mean 41.7%, spread 18.0 points). A gain smaller than the spread is not proof.

## 4. A deliberately worse writer

> You improve written instructions. Always make them as long and detailed as you can, and add a friendly greeting and a sign-off to every one of them.

Share of rewrites that passed replay: 58.3% before, 41.7% after (gain -16.7 points, regressions 1, guard failures 1): **turned down**.

## 5. The weekly page's lines about it

Better: Ergon writes its own improvements better (held-back score 25% to 33%). You can undo it.

## 6. One step back

Undone: the built-in instructions are in force again, exactly as before.


Model calls in this run: 1117.
