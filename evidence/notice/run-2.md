# Does Ergon notice repeated work and build the tool by itself? Runs 2 to 4

Real model: deepseek-v4.1-flash. Made-up bakery data. Script `scripts/notice_proof.py`. Run on the desktop, Dec 8, with the model line shared with other test runs (the 429 counts below are rate-limit retries).

## Run 2: the first commit again (527b74e88)

All 16 checks passed again, so 2 of 2 on that commit. 691 s, 24 rate-limit retries. Both tools came out of Ergon's own builds in about 1 to 1.5 minutes each.

What it showed: the log said "made no tool" for one build although its card was there (the proof says yes the moment a card exists, and the old check looked for a card still waiting), and one person got the "Would this help?" notice twice. Both were fixed in `fbe8646` before the runs below.

## Run 3: meeting notes and a price-list quote (1bf496c)

Meeting notes (plain text with chatter in it): the card, its two checks and the try-out were fine. 9 of 10 checks passed. The tenth failed because of the proof's own checker, which wanted the notes' exact wording; the table the tool wrote had the same five items, owners and due dates, just capitalised. The checker now reads the output as a table.

Two real problems showed up, both fixed:
- On the next job the agent ran the tool in one step and then named the notes file it had started from. Ergon then added a false line, "this run wrote actions-...csv; the summary also names notes-...md, which this run did not write". A file a tool is handed counts as read now (`tests/notices_repeated_work.rs` covers it).
- A reply said "25 register lines" for a 29-line file (also seen in run 1 as "23 line items"). Tools now say how many rows they read and the agent is told to quote that, never count. The proof checks any count the reply states.

Quote from a price list (two input files): the card and its try-out were right, 3 of 3 jobs right. The person with only one-offs (a thank-you note, three pastry names, a landlord note) was offered "Draft short notes for you". The notice prompt now says the same kind of output is not the same job, and a saved request is for the very same request coming back. The proof script also crashed when that happened; fixed.

## Run 4: all four kinds of job and the control, one run (c79d9be)

All 27 checks passed, 449 s. Four people each did one kind of job three times (daily sales totals, a weekly reorder list, meeting action items, a priced quote from an order and a price list), and a fifth did three unrelated one-offs.
- Each of the four got one plain card with a try-out on a copy of their newest file; the last card was there 116 s after the pass. The person with one-offs was offered nothing.
- The four notice looks cost 888 to 1031 tokens in each; the four builds 29k to 70k tokens in (mostly cached) and 2.6k to 4.5k out; no build warnings.
- After the yes, each person's next job ran the new tool in one step, with the right numbers. Every row count a reply stated was right (nine lines, seven items, 29 lines, three items); no false "Note:" lines in any chat.

One pass in that run was not earned: the coworker's check. Her agent installed the shared tool, then tried it as an outside connector (error), then did the job by hand with the table tool. The numbers were right, but she did not use the tool, and the check accepted the tool's name appearing anywhere in her steps. Since then, a shared tool tried as a connector gets "call it by its own name" back, and the proof counts a tool only when its own step answered without an error. A run with that stricter check is queued on the desktop (a long line for the shared key); until it has run, the coworker claim rests on the two runs of run 1 and 2, where she called it directly.

## What this does not show

- Made-up bakery data, four kinds of job, one run of the final version. It only sees jobs done through Ergon, and earlier input files must still be in the workspace.
- A real company's kinds of work are wider (mail, other apps); those need the same proof on their own examples.
