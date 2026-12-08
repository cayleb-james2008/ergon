# The library fixer improving its own instructions, with the real model

Model: deepseek-v4.1-flash through OpenCode Go. Demo data only: fourteen made-up tools, each broken in one ordinary way, with a sample and what a fixed run must print. Built-in instructions: "Improve the artifact concisely to fix failed checks and user edits without breaking passing tests."

## 1. The built-in fixer against itself (chance alone)

6 held-back cases, each tried 4 times by each side. Fixed on 55.6% of tries (side one) and 44.4% (side two). Average lift -11.1 points, noise 4.6 points, clear: false.

## 2. Better fixer instructions

Written by the real model from the practice cases it may see, with what the built-in instructions wrote on them:

> Fix tools with minimal edits. In this environment, variables are mutable by default: never write `mut`. Read files with `host_workspace_read(path)` (not `host_read_file`). Parse tables with `host_parse_csv(text)`; the result includes the header, so data-row count is `rows.len() - 1` and column loops start at `i = 1`. Use only supported string operations (`trim`, `split`, `contains`, `starts_with`, `ends_with`, `replace`, `len`, `parse`, `unwrap_or`); avoid `.lines()`, `.next()`, `.upper()`, `.to_uppercase()`, `.to_string()`. Get the first line with `text.split("\n").collect::<Vec>()[0]`. For uppercase, get the first line that way and apply a `replace` chain for `a`..`z` (or a manual char map). For numeric filters, parse with `.trim().parse::<i64>().unwrap_or(0)` and compare numbers, not strings. For percentages, use data rows only (`rows.len() - 1`) and guard zero. Preserve the exact output format.

The loop's own test on the held-back cases: fixed on 47.2% of tries before and 88.9% after; **adopted** (promoted v1 -> v2 (champion=0.472, candidate=0.889, cases=6, regressions=0)).

- Repeat 1: fixed on 47.2% before, 87.5% after; average lift +40.3 points, noise 15.7 points; clear: true.
- Repeat 2: fixed on 58.3% before, 88.9% after; average lift +30.6 points, noise 9.3 points; clear: true.

## 3. One step back

Undone: the built-in instructions are in force again, exactly as before.

RESULTS_JSON_START
{"adopted":true,"candidate":"Fix tools with minimal edits. In this environment, variables are mutable by default: never write `mut`. Read files with `host_workspace_read(path)` (not `host_read_file`). Parse tables with `host_parse_csv(text)`; the result includes the header, so data-row count is `rows.len() - 1` and column loops start at `i = 1`. Use only supported string operations (`trim`, `split`, `contains`, `starts_with`, `ends_with`, `replace`, `len`, `parse`, `unwrap_or`); avoid `.lines()`, `.next()`, `.upper()`, `.to_uppercase()`, `.to_string()`. Get the first line with `text.split(\"\\n\").collect::<Vec>()[0]`. For uppercase, get the first line that way and apply a `replace` chain for `a`..`z` (or a manual char map). For numeric filters, parse with `.trim().parse::<i64>().unwrap_or(0)` and compare numbers, not strings. For percentages, use data rows only (`rows.len() - 1`) and guard zero. Preserve the exact output format.","loop_after":0.8888888888888888,"loop_before":0.47222222222222215,"model":"deepseek-v4.1-flash","null":null,"repeats":[{"after":0.875,"before":0.47222222222222215,"by_case":[{"after":1.0,"before":0.75,"case":"improver-count_customer"},{"after":0.25,"before":0.25,"case":"improver-line_count"},{"after":1.0,"before":0.0,"case":"improver-average_amount"},{"after":1.0,"before":0.75,"case":"improver-list_names"},{"after":1.0,"before":0.25,"case":"improver-reverse_words"},{"after":1.0,"before":0.8333333333333333,"case":"improver-largest_amount"}],"cases":6,"clear":true,"lift":0.40277777777777785,"noise":0.1572575539413129,"runs":4},{"after":0.8888888888888888,"before":0.5833333333333334,"by_case":[{"after":1.0,"before":0.75,"case":"improver-count_customer"},{"after":0.3333333333333333,"before":0.25,"case":"improver-line_count"},{"after":1.0,"before":0.75,"case":"improver-average_amount"},{"after":1.0,"before":0.75,"case":"improver-list_names"},{"after":1.0,"before":0.25,"case":"improver-reverse_words"},{"after":1.0,"before":0.75,"case":"improver-largest_amount"}],"cases":6,"clear":true,"lift":0.3055555555555555,"noise":0.09296222517045286,"runs":4}]}
RESULTS_JSON_END
test the_fixer_improves_itself_with_the_real_model ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 1863.42s

