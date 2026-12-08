# Does Ergon ask once how long a task takes by hand, and measure what it really saves?
Real model: deepseek-v4.1-flash. Made-up data. 2 run(s), each on a fresh company box.
## Run 1
- PASS: the agent asked how long it takes by hand
- PASS: it asked only once
- PASS: a Would-this-help card is waiting
- PASS: the yes put a tool in the library
- PASS: the by-hand time was kept for the new task
- PASS: run 1: it ran the learned tool and the list is right
- PASS: run 1: it raised a question for the employee
- PASS: run 2: it ran the learned tool and the list is right
- PASS: run 2: it raised a question for the employee
- PASS: both runs were recorded
- PASS: the by-hand estimate grew by 2 x 40
- PASS: clocked time is within 10% of the script's own clock (1.5 s allowed for the model reply that follows the last answer)
- PASS: the answered run saved by-hand time less what it took, and the turned-down run saved nothing
- PASS: the weekly line says measured beside the estimate
### Learning
Rounds of questions: 1. Agent asked how long it takes by hand, per reply: [True, False].
### Run 1 (answered after 3.0 s)
Steps: ['Tool: read_file', 'Tool: chase-list', 'Tool: flag_decision', 'Tool: update_memory']
Wall clock 117.9 s; card time 3.0 s; cards 1.
### Run 2 (turned down)
Steps: ['Tool: list_dir', 'Tool: chase-list', 'Tool: read_file', 'Tool: read_file', 'Tool: flag_decision']
Wall clock 114.4 s; card time 0.0 s; cards 1.
### Weekly page
```
Ergon this week: 0 change(s) proposed, 0 adopted, 0 declined, 0 undone.
People said yes to 67% (3 answers) of Ergon's suggestions this week, against no data the week before.
Time saved, measured: 77 minutes over 3 runs (Erin 77), 2 approvals needed. Estimated from the by-hand times alone: 120.
Still rough: error: tool:build_tool (4 times).
Kept 1 new mistake(s) from this week as permanent tests, 1 in all.
```
Figures: {"approvals": 2, "by_hand_alone": 120.0, "minutes_saved": 76.8872375455, "people": [{"minutes_saved": 76.8872375455, "person_id": "erin", "runs": 3}], "runs": 3, "tasks": 1, "turned_down": 1, "with_ergon_secs": 301.16394357}
Before the two runs (the run that followed the yes): {"approvals": 0, "by_hand_alone": 40.0, "minutes_saved": 38.90269592735, "people": [{"minutes_saved": 38.90269592735, "person_id": "erin", "runs": 1}], "runs": 1, "tasks": 1, "turned_down": 0, "with_ergon_secs": 65.838244359}
## Run 2
- PASS: the agent asked how long it takes by hand
- PASS: it asked only once
- PASS: a Would-this-help card is waiting
- PASS: the yes put a tool in the library
- PASS: the by-hand time was kept for the new task
- PASS: run 1: it ran the learned tool and the list is right
- PASS: run 1: it raised a question for the employee
- PASS: run 2: it ran the learned tool and the list is right
- PASS: run 2: it raised a question for the employee
- PASS: both runs were recorded
- PASS: the by-hand estimate grew by 2 x 40
- PASS: clocked time is within 10% of the script's own clock (1.5 s allowed for the model reply that follows the last answer)
- PASS: the answered run saved by-hand time less what it took, and the turned-down run saved nothing
- PASS: the weekly line says measured beside the estimate
### Learning
Rounds of questions: 1. Agent asked how long it takes by hand, per reply: [True, False].
### Run 1 (answered after 3.0 s)
Steps: ['Tool: list_dir', 'Tool: read_file', 'Tool: browse_library', 'Tool: tool', 'Tool: improve_library_item', 'Tool: invoke_connector', 'Tool: late-delivery-chase-list', 'Tool: read_file', 'Tool: write_file', 'Tool: flag_decision', 'Tool: schedule_task']
Wall clock 278.1 s; card time 3.0 s; cards 1.
### Run 2 (turned down)
Steps: ['Tool: read_file', 'Tool: browse_library', 'Tool: late-delivery-chase-list', 'Tool: read_file', 'Tool: write_file', 'Tool: flag_decision']
Wall clock 88.7 s; card time 0.0 s; cards 1.
### Weekly page
```
Ergon this week: 0 change(s) proposed, 0 adopted, 0 declined, 0 undone.
People said yes to 67% (3 answers) of Ergon's suggestions this week, against no data the week before.
Time saved, measured: 35 minutes over 2 runs (Erin 35), 2 approvals needed. Estimated from the by-hand times alone: 80.
Still rough: error: tool:build_tool (2 times).
Still rough: error: tool:tool (1 times).
Still rough: error: tool:invoke_connector (1 times).
Kept 1 new mistake(s) from this week as permanent tests, 1 in all.
```
Figures: {"approvals": 2, "by_hand_alone": 80.0, "minutes_saved": 35.315074486, "people": [{"minutes_saved": 35.315074486, "person_id": "erin", "runs": 2}], "runs": 2, "tasks": 1, "turned_down": 1, "with_ergon_secs": 369.82974436699993}
Before the two runs (the run that followed the yes): {"approvals": 0, "by_hand_alone": 0.0, "minutes_saved": 0.0, "people": [], "runs": 0, "tasks": 1, "turned_down": 0, "with_ergon_secs": 0.0}
##[group]Run rm -f "$RUNNER_TEMP/model-key"
[36;1mrm -f "$RUNNER_TEMP/model-key"[0m
shell: /usr/bin/bash -e {0}
env:
  ERGON_NO_OPEN: 1
##[endgroup]
Post job cleanup.
[command]/usr/bin/git version
git version 2.56.1
Temporarily overriding HOME='/home/runner/work/_temp/ca73bf86-835e-46ad-b273-bb32b03c460f' before making global git config changes
Adding repository directory to the temporary git global config as a safe directory
[command]/usr/bin/git config --global --add safe.directory /home/runner/work/ergon/ergon
[command]/usr/bin/git config --local --name-only --get-regexp core\.sshCommand
[command]/usr/bin/git submodule foreach --recursive sh -c "git config --local --name-only --get-regexp 'core\.sshCommand' && git config --local --unset-all 'core.sshCommand' || :"
[command]/usr/bin/git config --local --name-only --get-regexp http\.https\:\/\/github\.com\/\.extraheader
[command]/usr/bin/git submodule foreach --recursive sh -c "git config --local --name-only --get-regexp 'http\.https\:\/\/github\.com\/\.extraheader' && git config --local --unset-all 'http.https://github.com/.extraheader' || :"
[command]/usr/bin/git config --local --name-only --get-regexp ^includeIf\.gitdir:
[command]/usr/bin/git submodule foreach --recursive git config --local --show-origin --name-only --get-regexp remote.origin.url
Cleaning up orphan processes
