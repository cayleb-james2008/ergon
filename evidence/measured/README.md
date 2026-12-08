# Measured time saved: real-model evidence (8 Dec 2026)

`scripts/measured_proof.py` on GitHub (one-off branch workflow, since removed), DeepSeek V4.1 Flash, made-up data, a stand-in employee, a fresh company box per repeat.

Each box: the employee asks Ergon to learn a weekly job and gives the by-hand time (40 minutes) only if asked; the yes puts the tool in the library; two later runs each raise a question, the first answered after 3 s, the second turned down; the weekly page is then read.

**First run (4 boxes).** Ergon asked how long it takes by hand exactly once and kept the answer in all 4 (the by-hand estimate grew 40 minutes per run). The other checks failed, and showed two problems in the first version of the code and script: a card answered before its run was recorded was lost, and a card raised during a run counted the rest of the run twice; the script also left out the run that carries on after the yes. Fixed (cards are kept as settled and joined to their run when the page is built, counted from the end of the run) before the second run.

**Second run (2 boxes, `run.md`).** All 14 checks passed in both boxes, including: it asked once, the by-hand time was kept, both later runs used the learned tool and the list was right, each raised a question, the recorded run-plus-card time was within 10% of the script's own clock, the turned-down run saved nothing, and the page shows "Time saved, measured" beside "Estimated from the by-hand times alone".

What this does not show: one task on made-up data; the card waits were 3 s and 0 s (the 2-minute cap and long waits are covered by unit tests, not by the real model); the by-hand time is whatever the employee said.
