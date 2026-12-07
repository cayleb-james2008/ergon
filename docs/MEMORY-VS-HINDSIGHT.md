# Ergon's memory against Hindsight

Ergon's per-person memory (`src/hindsight_memory.rs`, `hindsight_recall.rs`, `hindsight_retain.rs`) is a native
copy of [Hindsight](https://github.com/vectorize-io/hindsight)'s design, not the Hindsight server, so
Hindsight's own viewer cannot read it (the Agent brain screen is built on Ergon's memory instead).
This audit was made against the real source of `hindsight-api-slim` 1.3.1 (MIT). Ergon's rule when it borrows
from another system: take the whole design, including the small tuned details, and say plainly what was left out.

Status: **Same** = already matched. **Ported** = brought over in this change. **Adapted** = same idea, different
means, with the reason. **Not ported** = left out, with the reason.

## Finding things (recall)

| Hindsight | Ergon now | Status |
|---|---|---|
| Semantic arm: vectors, minimum similarity 0.3, best `limit` kept | 256-d hashed vectors, minimum 0.2 (related pairs measured 0.38 to 0.72, unrelated 0.04 to 0.06) | Adapted: no embedding model on the box, so thresholds were measured instead of copied |
| Keyword arm (BM25) | BM25 over kind, names and text (k1 1.5, b 0.75) | Same |
| Graph arm: start from the 20 best semantic hits, collect what they link to, score `tanh(0.5 x shared entities) + similarity`, seeds are not results | Same walk over shared names and similarity | Ported |
| Temporal arm: read the date span out of the question, entry points inside it scored by closeness to its middle, spread one hop through memories made within a day at 70% | Same scores. The span is read by rule ("yesterday", "last week", "3 days ago", "in March", "in 2025") instead of a query analyser; spreads one hop, not several; a question that is only about *when* lets the whole span in | Ported / Adapted |
| Each arm returns only what it matched, capped per arm, then plain reciprocal-rank fusion (k 60) | Same. Before, every arm ranked every memory, recency was an arm and a 0.05 "relevance gate" kept unrelated ones in. Now an unrelated question returns nothing | Ported |
| Cross-encoder rerank | Not available offline. Hindsight's own slim build skips it the same way: base score = fusion rank mapped onto 1.0 down to 0.1 | Adapted |
| Boosts after rerank, all multiplicative: recency (alpha 0.2, linear over a year, floor 0.1), time asked about (alpha 0.2), proof count (alpha 0.1, `ln(count)/10`) | Same numbers, plus Ergon's own confidence factor for opinions | Ported |
| Per-arm priority boosts (`graph:high`) | Off by default in Hindsight | Not ported |
| Tags and visibility scopes | One bank per person; company notes carry scopes and roles | Same in effect |
| Unicode word splitting | Was ASCII only, so names like "José" or "Müller" were broken in two | Ported |

## Keeping things (retain)

| Hindsight | Ergon now | Status |
|---|---|---|
| Entity resolution: exact name first, otherwise the known entity scoring best at `0.5 x name ratio + 0.3 x shared company (each partner worth 1/sqrt(its links)) + 0.2 x seen within 7 days`, joined at 0.6; names within one batch merge at 0.5; every word of the shorter name must find a match (so John Smith is not Jane Smith) and two different numbers are two things (Room 101, Room 102) | Same scoring, rules and thresholds, with Python's `SequenceMatcher` ratio rewritten for words and names | Ported |
| Consolidation: repeated facts become one observation with a `proof_count` | A near-identical memory of the same kind (80% of its words shared) adds one proof to the old one instead of being stored twice. Different facts are still not merged into an observation | Ported / Adapted |
| Observations written by a model, with the earlier state kept in brackets | Beliefs that change keep the old memory, marked as replaced and pointing at the new one (the Agent brain draws this). `memory_reflect` still writes the mental model, with a model when one is set | Adapted |
| Memories link to each other by similarity and by time (a day, weight `1 - gap/24h`, never below 0.3) | Same, used by the Agent brain map | Same |
| No size limit (Postgres) | 1000 per person. Full bank used to drop the oldest. Now replaced beliefs go first, then the least proven, least sure, oldest; the memory just kept stays | Adapted |
| A model extracts facts, dates and causes from documents | The agent decides what to keep, and may pass the date of the event itself (`occurred`: a day, a month or a range). Without it, a date written in the memory ("on 4 March", "last Friday") is read by rules. Time questions and the recency boost use that event date; the day it was kept stays separate | Ported / Adapted: dates are read by rules, not by a model; facts and causes are still the agent's call |
| Causal links (`causes`, `enables`, `prevents`) | Not built | Not ported: written by a model |
| Directives, bank missions, templates, document chunks, attachments, webhooks | Company-wide customisation lives in the company memory and the company preset instead | Not ported |
| Reflect as a multi-step agent over the bank | `memory_reflect` makes one mental model | Not ported |

## Proof

- `hindsight_recall` unit tests: the question's time span is read correctly across ten phrasings; only matched memories come back and one found only through a shared name (the graph arm) does; "what happened yesterday" looks inside yesterday; boosts point the right way and stay within about a fifth.
- `hindsight_retain` unit tests: names join the spelling the bank uses, two rooms stay two, same-batch names merge; saying a thing again adds a proof; a full bank forgets replaced, then unproven memories and never the new one.
- `hindsight_dates` unit tests: days, months, ranges and "last Friday" are read from text; a whole-month date counts as coarse for recency; the agent's own `occurred` wins over the text.
- `main_session_hindsight_v048` runs the real tool path: retaining the same memory twice gives one memory with two proofs and the bank's own spelling of the name; a memory about "last Friday" is dated to that Friday (before it was written down), and one the agent dates to 1-5 March is the top answer to "what did the Kessler audit find in March 2026".
- Speed on 1000 memories: about 12 ms a recall in a release build (85 ms in a debug build); resolving four names takes under 1 ms.

## Open

- Real embeddings would lift the meaning arm the most. It needs a model file on the box; the hashed vectors are the offline stand-in.
- Several-hop spread in the time arm, and observations that merge different facts.
