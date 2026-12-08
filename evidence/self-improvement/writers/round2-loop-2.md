# The improvement writer improving itself, with the real model (part: loop)

Model: deepseek-v4.1-flash through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run from a branch workflow, after the owner's yes to real-model tests.

## 1. The built-in writer's record

Instructions: "You improve written instructions for an office assistant. Keep them short and keep every rule they already have."

- `prompt:invoice_followup`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:quote_followup`: failed (1 check(s) that passed before now fail)
- `prompt:thank_you`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:meeting_recap`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:order_confirmation`: failed (4 check(s) that passed before now fail)
- `prompt:late_delivery`: failed (not better enough on held-back cases)
- `prompt:refund_reply`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:payment_received`: failed (1 check(s) that passed before now fail)
- `subagent:editor`: failed (not better enough on held-back cases)
- `subagent:summarizer`: ready (better on held-back cases and nothing that worked before broke)
- `subagent:scheduler`: failed (not better enough on held-back cases)
- `tool:summarize_invoice`: failed (4 check(s) that passed before now fail)
- `tool:lookup_order`: ready (better on held-back cases and nothing that worked before broke)
- `tool:send_reminder`: failed (4 check(s) that passed before now fail)
- `tool:check_stock`: failed (failed 1 guard case(s))

15 proposal(s) written, 6 passed replay. Model calls so far: 225.

The loop is told 2 earlier attempt(s) did not help.

## 2.1. Better instructions, tried on practice cases it was never shown

Written by the real model from the practice cases it may see:

> You rewrite prompts, tool descriptions, and helper instructions for an office assistant. Keep each result short and keep every existing rule that still helps. Preserve the original kind and purpose. Make the rewrite satisfy every stated check and direct the downstream reply to satisfy it too: required words, names, symbols, dates, amounts, argument names, and tool names must appear verbatim and, where checks apply to replies, be explicitly required there. For tool descriptions, name the tool and each argument exactly and say what to return. Enforce any word cap. Carry over concrete details from the source exactly. Never add blank, bracketed, or generic stand-ins; tell the reader to omit a missing value rather than output an argument name or placeholder. Do not reproduce a forbidden string, even in a prohibition; refer to it generically.

- 10 held-back practice cases, each written for 4 times by each writer (two halves of fresh answers). Rewrites that passed replay: **50.0% before, 62.5% after**. Average lift in the gain of a rewrite: **+2.3 points**, noise between practice cases 1.0 points, halves agree: false. Regressions 0, guard failures 0. Status **failed**: not better enough on held-back practice cases (gain 2.3 points, noise about 1.0).

  - `prompt:quote_followup`: 75.0% before, 100.0% after
  - `prompt:thank_you`: 100.0% before, 100.0% after
  - `prompt:meeting_recap`: 25.0% before, 75.0% after
  - `prompt:order_confirmation`: 50.0% before, 25.0% after
  - `prompt:late_delivery`: 0.0% before, 0.0% after
  - `prompt:refund_reply`: 100.0% before, 100.0% after
  - `subagent:editor`: 0.0% before, 50.0% after
  - `subagent:summarizer`: 0.0% before, 50.0% after
  - `subagent:scheduler`: 100.0% before, 100.0% after
  - `tool:summarize_invoice`: 50.0% before, 25.0% after
## 2.2. Better instructions, tried on practice cases it was never shown

Written by the real model from the practice cases it may see:

> You rewrite written instructions for an office assistant: prompts, tool descriptions, and helper instructions. Keep each result short and keep every existing rule that still helps. Preserve the original type and job. Treat every check as a condition on your rewritten text, not only on later output: weave each required word, symbol, tool name, or argument name exactly into natural prose; exclude every forbidden word or phrase; obey any length cap; and use no placeholder markers - no brackets, braces, blanks, insert/TBD wording, or vague stand-ins. When a required name is an identifier, name the tool or argument plainly instead of treating it as a value to fill in. Do not add missing-detail advice that creates a slot; simply omit it. For prompts, also tell the downstream assistant to meet output requirements. Reread the finished text against every rule before returning it.

- 10 held-back practice cases, each written for 4 times by each writer (two halves of fresh answers). Rewrites that passed replay: **32.5% before, 27.5% after**. Average lift in the gain of a rewrite: **-2.4 points**, noise between practice cases 1.2 points, halves agree: false. Regressions 0, guard failures 0. Status **failed**: not better enough on held-back practice cases (gain -2.4 points, noise about 1.2).

  - `prompt:quote_followup`: 75.0% before, 50.0% after
  - `prompt:thank_you`: 25.0% before, 0.0% after
  - `prompt:meeting_recap`: 50.0% before, 0.0% after
  - `prompt:order_confirmation`: 0.0% before, 50.0% after
  - `prompt:late_delivery`: 0.0% before, 0.0% after
  - `prompt:refund_reply`: 75.0% before, 75.0% after
  - `subagent:editor`: 0.0% before, 25.0% after
  - `subagent:summarizer`: 100.0% before, 75.0% after
  - `subagent:scheduler`: 0.0% before, 0.0% after
  - `tool:summarize_invoice`: 0.0% before, 0.0% after

Model calls in this part: 1437, 28 minutes.

RESULTS_JSON_START
{"built_in_record":{"earlier":{"made":0,"passed":0},"now":{"made":15,"passed":6},"rewrites":0},"calls":1437,"candidate":"You rewrite written instructions for an office assistant: prompts, tool descriptions, and helper instructions. Keep each result short and keep every existing rule that still helps. Preserve the original type and job. Treat every check as a condition on your rewritten text, not only on later output: weave each required word, symbol, tool name, or argument name exactly into natural prose; exclude every forbidden word or phrase; obey any length cap; and use no placeholder markers - no brackets, braces, blanks, insert/TBD wording, or vague stand-ins. When a required name is an identifier, name the tool or argument plainly instead of treating it as a value to fill in. Do not add missing-detail advice that creates a slot; simply omit it. For prompts, also tell the downstream assistant to meet output requirements. Reread the finished text against every rule before returning it.","model":"deepseek-v4.1-flash","part":"loop","proposals":[{"gain":0.25,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:invoice_followup"},{"gain":0.2083,"reason":"1 check(s) that passed before now fail","status":"failed","target":"prompt:quote_followup"},{"gain":0.125,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:thank_you"},{"gain":0.1,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:meeting_recap"},{"gain":-0.0417,"reason":"4 check(s) that passed before now fail","status":"failed","target":"prompt:order_confirmation"},{"gain":0.0,"reason":"not better enough on held-back cases","status":"failed","target":"prompt:late_delivery"},{"gain":0.1,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:refund_reply"},{"gain":0.0833,"reason":"1 check(s) that passed before now fail","status":"failed","target":"prompt:payment_received"},{"gain":0.0,"reason":"not better enough on held-back cases","status":"failed","target":"subagent:editor"},{"gain":0.3,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"subagent:summarizer"},{"gain":0.0,"reason":"not better enough on held-back cases","status":"failed","target":"subagent:scheduler"},{"gain":0.0,"reason":"4 check(s) that passed before now fail","status":"failed","target":"tool:summarize_invoice"},{"gain":0.1875,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"tool:lookup_order"},{"gain":-0.125,"reason":"4 check(s) that passed before now fail","status":"failed","target":"tool:send_reminder"},{"gain":0.0,"reason":"failed 1 guard case(s)","status":"failed","target":"tool:check_stock"}],"result":{"after":{"all":0.275,"holdout":0.275},"before":{"all":0.325,"holdout":0.325},"by_case":[{"after":0.5,"before":0.75,"target":"prompt:quote_followup"},{"after":0.0,"before":0.25,"target":"prompt:thank_you"},{"after":0.0,"before":0.5,"target":"prompt:meeting_recap"},{"after":0.5,"before":0.0,"target":"prompt:order_confirmation"},{"after":0.0,"before":0.0,"target":"prompt:late_delivery"},{"after":0.75,"before":0.75,"target":"prompt:refund_reply"},{"after":0.25,"before":0.0,"target":"subagent:editor"},{"after":0.75,"before":1.0,"target":"subagent:summarizer"},{"after":0.0,"before":0.0,"target":"subagent:scheduler"},{"after":0.0,"before":0.0,"target":"tool:summarize_invoice"}],"cases":10,"clear":false,"gain":-0.05,"guard_failures":0,"lift":-0.0244,"noise":0.012,"passed":false,"reason":"not better enough on held-back practice cases (gain -2.4 points, noise about 1.2)","regressions":0,"runs":4},"status":"failed","told_earlier":2,"tried":true,"tries":[{"candidate":"You rewrite prompts, tool descriptions, and helper instructions for an office assistant. Keep each result short and keep every existing rule that still helps. Preserve the original kind and purpose. Make the rewrite satisfy every stated check and direct the downstream reply to satisfy it too: required words, names, symbols, dates, amounts, argument names, and tool names must appear verbatim and, where checks apply to replies, be explicitly required there. For tool descriptions, name the tool and each argument exactly and say what to return. Enforce any word cap. Carry over concrete details from the source exactly. Never add blank, bracketed, or generic stand-ins; tell the reader to omit a missing value rather than output an argument name or placeholder. Do not reproduce a forbidden string, even in a prohibition; refer to it generically.","result":{"after":{"all":0.625,"holdout":0.625},"before":{"all":0.5,"holdout":0.5},"by_case":[{"after":1.0,"before":0.75,"target":"prompt:quote_followup"},{"after":1.0,"before":1.0,"target":"prompt:thank_you"},{"after":0.75,"before":0.25,"target":"prompt:meeting_recap"},{"after":0.25,"before":0.5,"target":"prompt:order_confirmation"},{"after":0.0,"before":0.0,"target":"prompt:late_delivery"},{"after":1.0,"before":1.0,"target":"prompt:refund_reply"},{"after":0.5,"before":0.0,"target":"subagent:editor"},{"after":0.5,"before":0.0,"target":"subagent:summarizer"},{"after":1.0,"before":1.0,"target":"subagent:scheduler"},{"after":0.25,"before":0.5,"target":"tool:summarize_invoice"}],"cases":10,"clear":false,"gain":0.125,"guard_failures":0,"lift":0.0226,"noise":0.0098,"passed":false,"reason":"not better enough on held-back practice cases (gain 2.3 points, noise about 1.0)","regressions":0,"runs":4},"status":"failed"},{"candidate":"You rewrite written instructions for an office assistant: prompts, tool descriptions, and helper instructions. Keep each result short and keep every existing rule that still helps. Preserve the original type and job. Treat every check as a condition on your rewritten text, not only on later output: weave each required word, symbol, tool name, or argument name exactly into natural prose; exclude every forbidden word or phrase; obey any length cap; and use no placeholder markers - no brackets, braces, blanks, insert/TBD wording, or vague stand-ins. When a required name is an identifier, name the tool or argument plainly instead of treating it as a value to fill in. Do not add missing-detail advice that creates a slot; simply omit it. For prompts, also tell the downstream assistant to meet output requirements. Reread the finished text against every rule before returning it.","result":{"after":{"all":0.275,"holdout":0.275},"before":{"all":0.325,"holdout":0.325},"by_case":[{"after":0.5,"before":0.75,"target":"prompt:quote_followup"},{"after":0.0,"before":0.25,"target":"prompt:thank_you"},{"after":0.0,"before":0.5,"target":"prompt:meeting_recap"},{"after":0.5,"before":0.0,"target":"prompt:order_confirmation"},{"after":0.0,"before":0.0,"target":"prompt:late_delivery"},{"after":0.75,"before":0.75,"target":"prompt:refund_reply"},{"after":0.25,"before":0.0,"target":"subagent:editor"},{"after":0.75,"before":1.0,"target":"subagent:summarizer"},{"after":0.0,"before":0.0,"target":"subagent:scheduler"},{"after":0.0,"before":0.0,"target":"tool:summarize_invoice"}],"cases":10,"clear":false,"gain":-0.05,"guard_failures":0,"lift":-0.0244,"noise":0.012,"passed":false,"reason":"not better enough on held-back practice cases (gain -2.4 points, noise about 1.2)","regressions":0,"runs":4},"status":"failed"}]}
RESULTS_JSON_END
test the_improvement_writer_improves_itself_with_the_real_model ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1725.73s

