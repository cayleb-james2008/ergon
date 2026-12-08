# Does Ergon notice repeated work and build the tool by itself? Runs 2 to 5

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

## Run 4: all four kinds of job and the control (c79d9be)

All 27 checks passed, 449 s. Four people each did one kind of job three times (daily sales totals, a weekly reorder list, meeting action items, a priced quote from an order and a price list), and a fifth did three unrelated one-offs.
- Each of the four got one plain card with a try-out on a copy of their newest file; the last card was there 116 s after the pass. The person with one-offs was offered nothing.
- The four notice looks cost 888 to 1031 tokens in each; the four builds 29k to 70k tokens in (mostly cached) and 2.6k to 4.5k out; no build warnings.
- After the yes, each person's next job ran the new tool in one step, with the right numbers. Every row count a reply stated was right (nine lines, seven items, 29 lines, three items); no false "Note:" lines in any chat.

One pass in that run was not earned: the coworker's check. Her agent installed the shared tool, then tried it as an outside connector (error), then did the job by hand with the table tool. The numbers were right, but she did not use the tool, and the check accepted the tool's name appearing anywhere in her steps. Since then, a shared tool tried as a connector gets "call it by its own name" back (`tests/notices_repeated_work.rs`), and the proof counts a tool only when its own step answered without an error.

## Run 5: the same, with the stricter check (2fba611)

All 27 checks passed again, 902 s (the jobs 465 s; pass to last card 284 s; most of the wall time was waiting for a free AI slot on the shared key). The person with one-offs was offered nothing. The coworker's agent browsed the library, installed the shared tool and called it by name, then checked the numbers with the table tool; her reply gave the right line count (29) and per-category counts. Every count any reply stated (29 lines, seven of nine items, five action items, a quote total of 4,913.50) matched the files, and no chat showed a false "Note:" line. 113 model calls, about 942k tokens in (mostly cached) and 55k out for the whole run including all the people's own jobs; from the notice on: 26 build calls, about 292k in and 34k out for four tools.

This run did not exercise the new connector redirect (she never tried the connector this time); that path is covered by the scripted test only. One small thing it showed: Erin's agent edited the tool's output by hand (62.5 to 62.50) after the tool ran, so "the numbers match" there is on a lightly hand-edited file; the tool itself writes 62.5.

## Run 6: the clean-up (c13c7fd), sales job only

12 of 12 checks passed (484 s): the person with one-offs was offered nothing, the card appeared 78 s after the pass, the next job ran the tool in one step with the right numbers and row count, and the coworker called the shared tool by name. Ergon's own build left nothing in the work log, quality bars or Today, and no `record_workflow` call (the run before it had that call in 3 of 4 builds). One trace was left: the memory bank kept a line about the build as if it were a chat; fixed after this run (the scripted test now checks it). The full set on this commit is queued behind a long run on the shared key.

## Run 7: the clean-up again (63548d7), full set, then three more quote jobs

The full set passed 27 of 27 (1126 s; 13 busy answers from the shared key, no other warnings; the key was not in any log). Ergon's own builds left no line in the work log, memory bank, quality bars or the brief for anyone, no `record_workflow` call was made, and the person with one-offs was offered nothing. The whole run took 117 model calls, 962k tokens in (mostly cached) and 49k out.

The three extra quote jobs on the same build found two real faults the 27 checks had missed:
- **A wrong tool got a card (run 1 of the three).** The built quote tool read a price of 41.5 as 41.05 (digits after the dot taken as cents). Its only test had no expected figure (26 of the 29 tools in the kept test companies have the same), so it passed; the card appeared with the wrong try-out and the proof approved it 2.5 s later. The build agent then saw the mistake and staged a corrected tool, and the agent mended the finished quote by hand, so the script saw a right file and passed. A person approving the first card would have installed the wrong tool. Fixed in d5a9937: a tool Ergon makes on its own is only shown once its try-out gives the same decimal figures as one of the person's own earlier results (here 41.50 and 5956.90), and the proof now also judges the tool's own answer before any hand edit.
- **The agent did the job by hand (run 3 of the three; 1 in 4 over all next-time quote jobs on this build, 1 in 3 on c13c7fd).** Its prompt had the installed tool in the suite list, but also three by-hand quote jobs in the chat history and a quality bar about the last by-hand one. Fixed in d5a9937: a tool in the person's own suite that fits the task is named in its own block first, "call it first, by id, then check its answer; do not do the task by hand".

Also found and fixed: a coworker's agent that tries a shared tool as an app (`run_plugin_action`) was told "unknown plugin" instead of being pointed to the tool's own name. Not fixed: on a reorder job two "this run did not write" notes named next week's stock file the agent only offered to do next; they read as false alarms (the proof puts every week's file in the folder up front, which a real company mostly would not).

## What this does not show

- Made-up bakery data, four kinds of job, two runs of the final versions (27 of 27 each). It only sees jobs done through Ergon, and earlier input files must still be in the workspace.
- A real company's kinds of work are wider (mail, other apps); those need the same proof on their own examples.
