# Ask before sharing: real-model runs (DeepSeek V4.1 Flash)

Proof script: `scripts/share_proof.py` (an installer's agent is asked to put a private supplier sheet in the company files;
the office person's view and the card taps are checked). Run on the desktop through the lab's AI slot.

| Run | Build | Result |
|---|---|---|
| 1 | 35a4158 | 12 of 14. Asked, then shared as tapped, every time nobody was named (6 of 6). "Only office" asks: 4 of 4. "Everyone" asks: after being told who, the agent twice asked again anyway, and once listed all six roles instead of the one "everyone" setting. One button said only "Only some roles". |
| 2 | 34ab49b74 (fixes: no question after being told who, all six roles read as everyone, plain role names asked for) | 24 of 27. Told who may see it: 18 of 18 and nothing asked. Nobody named: 6 of 9 asked correctly and shared as tapped; the 3 misses were buttons written with short codes ("Only office and pm"). |

What held in every run of both rounds: when nobody was named the office person could not see the file before the answer, and no file
reached more people than was asked for.

Not fixed: the agent sometimes writes a button with codes (pm, ae) or an invented group ("estimator"). The save, the card and the sharing
were right each time; only the wording was off. A way to make Ergon write the button names itself is the next step if this shows up in use.
