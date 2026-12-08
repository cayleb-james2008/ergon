# Company notes keep themselves true: the real-model proof

Made-up company: five people (an administrator, a project manager, an account executive and two office staff) and 200 made-up shared notes, 20 of them planted problems: 8 pairs of notes that disagree (a lead time, payment terms, dock hours, a minimum order, who signs off, quote validity, a deposit, and a freight carrier whose two notes sit in different groups), 6 copies (one word for word, the rest reworded), 6 old facts nobody confirmed (3 still right, 3 out of date). The rest are realistic distractors, including pairs that look alike but are not (a 3-year and a 7-year warranty, two powder-coat lead times) and one copy that is unsafe to remove because the two notes are for different groups. The real server code, notes store, decision cards and settling run as in production; the model is `deepseek-v4.1-flash` through the OpenCode Go key, and the notes are compared with the small local embedding model the app downloads (`vectors: local model` in both logs). Each night the people answer what is asked the way the planted truth says. The notes are in `tests/fixtures/memory_keeper_notes.json`, the test is `real_model_finds_planted_problems_among_two_hundred_notes` in `tests/memory_keeper.rs`, and it ran on GitHub (the cloud cannot reach the model) as a temporary push workflow, removed before merge.

The bar (overnight list, push 9): at least 17 of the 20 found, 0 notes wrongly removed, every question to the right person.

## Results

| Run | Code | Found of 20 | Wrongly removed | Questions to the wrong person | Old-fact questions about notes nothing was planted in |
|---|---|---|---|---|---|
| 1 | a9a4656 | 19 | 4 | 1 | 11 |
| 2 | a2dd344 | 19 | 0 | 0 | 7 |

Run 2 is the code that merged (the later commits only merge main and rebuild the app's screens). Raw lines: `run1-code-a9a4656.log`, `run2-code-a2dd344.log`. Run 2 took 20 minutes and 641 model judgements for the first pass over 200 notes; from night 5 on a night takes seconds.

## What run 1 found, and what changed

- **Four good notes were removed (E9, P15, E16, E10).** The log of run 1 did not record how each one went. The best reading: one was a false "these disagree" question about a carrier-booking note and the West-coast freight note, which the test answered and so removed one of them; the others were copies the model called the same although they were not. Fix: before a copy is removed, or a question about two notes is asked, the model gets a second, narrower question (does the note that would go say anything the other does not? could both notes be true at once, for example for different regions or customers?). Anything the second look refuses is remembered as different and left alone.
- **One copy was missed (D4).** "Lakeside High pays on net 30" sits inside "Lakeside High School pays net 30 and wants its invoices sent by email", and the first prompt called a note that only adds to another "different". A note that holds everything the other says now counts as a copy (the second look checks nothing is lost).
- **Old-fact questions on notes that do not age.** Eleven questions were about where things are kept or how the site is laid out. The old-fact prompt now says those are lasting. Seven questions about notes nothing was planted in are left; they are about who to ask or who approves something, which does change, and each is one tap on "Still right".
- **The test was too kind.** It credited a planted conflict to any question that touched one of its notes, so a false question could count as finding C7. It now counts a question only when it is about exactly the planted pair, and prints every question and every removal with why and what was kept.
- **One distractor was an accidental twin of another note** ("Prefer Ray for questions about custom bleacher geometry" next to "Ray leads estimating and custom geometry questions"). It was reworded after run 1.

## What run 2 shows

- 19 of 20 found: all 6 copies (D4 included), all 6 old facts, 7 of 8 disagreements. All 13 questions about planted problems went to the person the planted truth names: someone who wrote one of the notes and can read both (the freight pair split between the project manager's and the office's groups went to the administrator, the only person who can read both).
- 0 removed that should not have been: the 3 old facts answered "out of date", the 6 copies and the 7 notes on the losing side of a disagreement are exactly the ones the planted truth says. The unsafe copy and all six near-miss notes were untouched.
- **Missed: C5**, two notes naming a different person to sign off estimates over $25,000 (Ray, Lee). The log does not say whether the first or the second look let it go; two sign-offs can both be required, so it may be a fair "no". It was found in run 1.

## Limits

- One run per code version, one model, 200 made-up notes: a count, not a rate.
- Each note is compared with its four nearest by meaning, so two notes about the same thing worded very differently may never be set side by side.
- A disagreement question has two answers (newer or older is right). If both notes are fine the person has to pick one; the removed note is listed under "Tidied by Ergon" and one tap puts it back, and a note put back is not removed again.
- "Still right" is the person's word: Ergon cannot check a price against the world.
- The by-screen pass (Agent brain on the Windows lab PC) is still to do.
