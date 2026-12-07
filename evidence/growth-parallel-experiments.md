# Growth: test several ideas at once, under a spend cap

This note covers the scripted-model test, where the server, agent loop, tools, usage ledger, approval card and company playbook are real and only the model is a script. The run with a real model is in `growth-parallel-experiments-real-model.md`.

## What an employee can now do
Say "test these 4 ideas to grow signups". The agent calls `growth_loop run_experiments {goal, metric_name, metric_before, ideas[2-8], budget_usd}` (`src/growth_engine.rs::run_batch`).

- Each idea runs as its own agent run, all at once.
- `budget_usd` is required; each idea gets an equal share as a hard stop (`AgentLoopOptions::spend_cap_usd`). The cap also holds when a company allowance is set: the tighter of the two stops the run. A capped run ends with no approval card, and it does not start a call that would pass its share if that call cost what the last one did. A first call, or a call bigger than the one before, can still go over by that call.
- A run reports what it measured with `growth_loop record_experiment_result`. Once two have reported, any idea below half the best lift is stopped (`stop_early`).
- Cost per idea comes from the usage ledger and is stored with the experiment (`cost_usd`), next to `lift_pct`.
- One approval card (`growth_winner`) holds the plain-English result and the best idea. Approving it (`/api/decisions/{id}/approve`) puts only that idea in the company playbook. Experiment results alone no longer promote anything by default (`promote_to_playbook` now defaults to false for the agent tool).
- Another employee's agent is shown the winner when they ask about the same goal in their own words, and can list it with `growth_loop list_playbooks`. A run testing one idea cannot put it in the playbook itself.
- Fixed on the way: parallel runs reporting at once could lose each other's results; experiment writes are now serialized.

## What the test shows (`tests/growth_parallel_experiments.rs`)
Four ideas: A +40%, B +5%, C +1%, D never measures anything.
- All four ran; A cannot report until B and C have, and B and C keep working until A's report stops them.
- D was stopped inside its $0.045 share after at most 4 calls; total spend stayed under the $0.18 cap with a company allowance set.
- B claimed to be the winner and asked to be shared; nothing reached the company before the yes.
- Two ideas whose one call alone passed their share stopped with no budget approval card.
- A was proposed (not yet shared); B and C closed as "stopped early"/"not chosen"; D "stopped".
- One card was created. Approving it put A, and only A, in `company/breakthroughs.json`.
- Bob's agent (second employee) was told about A when he asked in plain words, and found its playbook in the list.
- A private note in Alice's memory appears in neither company file nor any of Bob's model requests.

Card text from the run: see `growth-parallel-experiments.log`.

## Not proven
- That a measured number is true (GROW-2): the measured number is whatever the run reports; Ergon cannot check it against real business data.
- Early stop compares reported lifts only; it is not a statistical test.
