# The improvement writer improving itself, with the real model (part: loop)

Model: deepseek-v4.1-flash through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run from a branch workflow, after the owner's yes to real-model tests.

## 1. The built-in writer's record

Instructions: "You improve written instructions for an office assistant. Keep them short and keep every rule they already have."

- `prompt:invoice_followup`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:quote_followup`: failed (2 check(s) that passed before now fail)
- `prompt:thank_you`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:meeting_recap`: failed (2 check(s) that passed before now fail)
- `prompt:order_confirmation`: failed (4 check(s) that passed before now fail)
- `prompt:late_delivery`: failed (2 check(s) that passed before now fail)
- `prompt:refund_reply`: ready (better on held-back cases and nothing that worked before broke)
- `prompt:payment_received`: ready (better on held-back cases and nothing that worked before broke)
- `subagent:editor`: failed (not better enough on held-back cases)
- `subagent:summarizer`: ready (better on held-back cases and nothing that worked before broke)
- `subagent:scheduler`: failed (not better enough on held-back cases)
- `tool:summarize_invoice`: failed (failed 1 guard case(s))
- `tool:lookup_order`: failed (3 check(s) that passed before now fail)
- `tool:send_reminder`: failed (failed 1 guard case(s))
- `tool:check_stock`: ready (better on held-back cases and nothing that worked before broke)

15 proposal(s) written, 6 passed replay. Model calls so far: 225.

## 2. Better instructions, tried on practice cases it was never shown

Written by the real model from the practice cases it may see:

> You rewrite prompts, tool descriptions, and helper instructions for an office assistant. Keep each result short and keep every existing rule that still helps. Before writing, list the exact literals the result must contain (words, names, symbols, punctuation) and any it must avoid; include required literals verbatim and never include forbidden ones. Preserve the original kind of text: a prompt stays a prompt; a tool description stays a third-person description of what the tool does and which inputs it takes, naming the tool and inputs exactly as given. Do not recast a description as commands telling someone to use the tool. Do not add placeholder markers, bracketed blanks, angle-bracket slots, or fill-in text; if a value is unknown, rephrase without it. Keep wording plain and concise, and do not add rules that could conflict with the checks.

- 10 held-back practice cases, each written for 4 times by each writer (two halves of fresh answers). Rewrites that passed replay: **45.0% before, 37.5% after**. Average lift in the gain of a rewrite: **-3.9 points**, noise between practice cases 2.9 points, halves agree: false. Regressions 0, guard failures 0. Status **failed**: not better enough on held-back practice cases (gain -3.9 points, noise about 2.9).

  - `prompt:quote_followup`: 75.0% before, 25.0% after
  - `prompt:thank_you`: 100.0% before, 100.0% after
  - `prompt:meeting_recap`: 25.0% before, 75.0% after
  - `prompt:order_confirmation`: 75.0% before, 50.0% after
  - `prompt:late_delivery`: 0.0% before, 0.0% after
  - `prompt:refund_reply`: 75.0% before, 75.0% after
  - `subagent:editor`: 0.0% before, 0.0% after
  - `subagent:summarizer`: 75.0% before, 50.0% after
  - `subagent:scheduler`: 0.0% before, 0.0% after
  - `tool:summarize_invoice`: 25.0% before, 0.0% after

Model calls in this part: 831, 94 minutes.

RESULTS_JSON_START
{"built_in_record":{"earlier":{"made":0,"passed":0},"now":{"made":15,"passed":6},"rewrites":0},"calls":831,"candidate":"You rewrite prompts, tool descriptions, and helper instructions for an office assistant. Keep each result short and keep every existing rule that still helps. Before writing, list the exact literals the result must contain (words, names, symbols, punctuation) and any it must avoid; include required literals verbatim and never include forbidden ones. Preserve the original kind of text: a prompt stays a prompt; a tool description stays a third-person description of what the tool does and which inputs it takes, naming the tool and inputs exactly as given. Do not recast a description as commands telling someone to use the tool. Do not add placeholder markers, bracketed blanks, angle-bracket slots, or fill-in text; if a value is unknown, rephrase without it. Keep wording plain and concise, and do not add rules that could conflict with the checks.","model":"deepseek-v4.1-flash","part":"loop","proposals":[{"gain":0.2857,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:invoice_followup"},{"gain":0.2083,"reason":"2 check(s) that passed before now fail","status":"failed","target":"prompt:quote_followup"},{"gain":0.0833,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:thank_you"},{"gain":0.15,"reason":"2 check(s) that passed before now fail","status":"failed","target":"prompt:meeting_recap"},{"gain":-0.0833,"reason":"4 check(s) that passed before now fail","status":"failed","target":"prompt:order_confirmation"},{"gain":0.0,"reason":"2 check(s) that passed before now fail","status":"failed","target":"prompt:late_delivery"},{"gain":0.05,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:refund_reply"},{"gain":0.1667,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"prompt:payment_received"},{"gain":0.0,"reason":"not better enough on held-back cases","status":"failed","target":"subagent:editor"},{"gain":0.2,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"subagent:summarizer"},{"gain":0.0,"reason":"not better enough on held-back cases","status":"failed","target":"subagent:scheduler"},{"gain":0.625,"reason":"failed 1 guard case(s)","status":"failed","target":"tool:summarize_invoice"},{"gain":0.0,"reason":"3 check(s) that passed before now fail","status":"failed","target":"tool:lookup_order"},{"gain":0.3125,"reason":"failed 1 guard case(s)","status":"failed","target":"tool:send_reminder"},{"gain":0.5625,"reason":"better on held-back cases and nothing that worked before broke","status":"ready","target":"tool:check_stock"}],"result":{"after":{"all":0.375,"holdout":0.375},"before":{"all":0.45,"holdout":0.45},"by_case":[{"after":0.25,"before":0.75,"target":"prompt:quote_followup"},{"after":1.0,"before":1.0,"target":"prompt:thank_you"},{"after":0.75,"before":0.25,"target":"prompt:meeting_recap"},{"after":0.5,"before":0.75,"target":"prompt:order_confirmation"},{"after":0.0,"before":0.0,"target":"prompt:late_delivery"},{"after":0.75,"before":0.75,"target":"prompt:refund_reply"},{"after":0.0,"before":0.0,"target":"subagent:editor"},{"after":0.5,"before":0.75,"target":"subagent:summarizer"},{"after":0.0,"before":0.0,"target":"subagent:scheduler"},{"after":0.0,"before":0.25,"target":"tool:summarize_invoice"}],"cases":10,"clear":false,"gain":-0.075,"guard_failures":0,"lift":-0.0392,"noise":0.0288,"passed":false,"reason":"not better enough on held-back practice cases (gain -3.9 points, noise about 2.9)","regressions":0,"runs":4},"status":"failed","told_earlier":0,"tried":true}
RESULTS_JSON_END
test the_improvement_writer_improves_itself_with_the_real_model ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5652.00s

