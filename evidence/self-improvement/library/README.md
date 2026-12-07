# The shared library looking after itself: what was measured

`scripts/simulate.py BINARY --library`, once with a build that has `src/upkeep.rs` and once without.

## Real model (hy4-flash), one made-up company (furniture), 4 people, 5 weeks, one run

Jobs done by a shared tool, out of 12 a week (`real-on.json`, `real-off.json`):

| Week | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|
| With upkeep | 11 | 12 | 12 | 12 | 12 |
| Without | 6 | 2 | 1 | 2 | 4 |

The server's own use log for the run with upkeep: the two tools that broke on real files went from 5 working uses in 18 (version 1) to 32 in 32 (the model's rewrite, version 2). A two-step routine was saved to the library.

Limits: the tools are tiny test scripts with planted faults. The weekly figure reads each chat's recent messages, so it can count an earlier success again. One run, one company. No automatic undo happened in this run (the planted bad change was refused by the example tests first). The build measured predates the merge of later main commits and per-step scoring of nested tools.
