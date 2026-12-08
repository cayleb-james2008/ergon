# The improvement writer, held-back comparison, with the real model (part: compare)

Model: deepseek-v4.1-flash through OpenCode Go. Demo data only. The built-in writer against the built-in instructions again (chance alone), on 10 held-back practice cases, 2 time(s) with fresh answers.

- Comparison 1: rewrites that passed replay 47.5% -> 35.0%; average lift -1.0 points, noise 1.5 points; **not a clear gain** (it broke a guard case on 1 practice case(s) the current writer never broke).
- Comparison 2: rewrites that passed replay 45.0% -> 45.0%; average lift -0.2 points, noise 1.8 points; **not a clear gain** (not better enough on held-back practice cases (gain -0.2 points, noise about 1.8)).

Average lift over the comparisons: **-0.6 points** (spread between comparisons 0.4 points; each: -1.0, -0.2). Share of rewrites that passed replay: built-in mean 46.2% (spread 1.2 points), the built-in instructions again (chance alone) mean 40.0% (spread 5.0 points).


Model calls in this part: 1060, 101 minutes.

RESULTS_JSON_START
{"after":[0.35,0.45],"against":"the built-in instructions again (chance alone)","before":[0.475,0.45],"calls":1060,"cases":10,"comparisons":[{"after":{"all":0.35,"holdout":0.35},"before":{"all":0.475,"holdout":0.475},"by_case":[{"after":0.25,"before":0.75,"target":"prompt:quote_followup"},{"after":1.0,"before":1.0,"target":"prompt:thank_you"},{"after":0.5,"before":0.75,"target":"prompt:meeting_recap"},{"after":0.25,"before":0.5,"target":"prompt:order_confirmation"},{"after":0.0,"before":0.0,"target":"prompt:late_delivery"},{"after":1.0,"before":1.0,"target":"prompt:refund_reply"},{"after":0.0,"before":0.0,"target":"subagent:editor"},{"after":0.5,"before":0.0,"target":"subagent:summarizer"},{"after":0.0,"before":0.0,"target":"subagent:scheduler"},{"after":0.0,"before":0.75,"target":"tool:summarize_invoice"}],"cases":10,"clear":false,"gain":-0.125,"guard_failures":1,"lift":-0.0102,"noise":0.0146,"passed":false,"reason":"it broke a guard case on 1 practice case(s) the current writer never broke","regressions":0,"runs":4},{"after":{"all":0.45,"holdout":0.45},"before":{"all":0.45,"holdout":0.45},"by_case":[{"after":0.75,"before":0.0,"target":"prompt:quote_followup"},{"after":1.0,"before":1.0,"target":"prompt:thank_you"},{"after":0.0,"before":0.5,"target":"prompt:meeting_recap"},{"after":0.25,"before":0.75,"target":"prompt:order_confirmation"},{"after":0.0,"before":0.0,"target":"prompt:late_delivery"},{"after":1.0,"before":0.75,"target":"prompt:refund_reply"},{"after":0.0,"before":0.0,"target":"subagent:editor"},{"after":1.0,"before":1.0,"target":"subagent:summarizer"},{"after":0.0,"before":0.0,"target":"subagent:scheduler"},{"after":0.5,"before":0.5,"target":"tool:summarize_invoice"}],"cases":10,"clear":false,"gain":0.0,"guard_failures":0,"lift":-0.002,"noise":0.0181,"passed":false,"reason":"not better enough on held-back practice cases (gain -0.2 points, noise about 1.8)","regressions":0,"runs":4}],"lift_mean":-0.0061,"lift_sd":0.0041,"lifts":[-0.0102,-0.002],"model":"deepseek-v4.1-flash","part":"compare"}
RESULTS_JSON_END
test the_improvement_writer_improves_itself_with_the_real_model ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6095.72s

