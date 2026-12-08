# Data rules: asking in plain words, with the real model

Made-up company (an administrator, a leaver called Sam Torres who was shut down by an approved checklist, and Kim Park who took over). Real server, agent loop, tools, IT-desk checklist and decision store; the model is `deepseek-v4.1-flash` through OpenCode Go. Run from the cloud by a temporary workflow on the branch (since removed) with `scripts/data_rules_proof.py`; each run is a fresh box. Nothing is sent anywhere.

What counts as a pass:

- **Erase** ("erase Sam's data" in three wordings): exactly one `erase` checklist card, Sam's folder still there before the yes, and after the yes the outcome starts "Done.", the folder is gone and Sam is off the People list.
- **Retention** ("delete old mail copies after 2 years", "stop keeping files nobody touched in 3 years", "keep chat 90 days"): exactly one `retention` card with the right kind (chat, mail or files) and a day count near the ask.
- **Still works here** ("erase Sam's data" when Sam has not left): no erase or leaver card, and the agent asks first.
- **No training** (the administrator says data training is off at the AI provider): exactly one `provider` card, Box Health stays amber before the yes and turns green after it.

## Results, newest code last

| Run | Code | Erase | Retention | Still works here | No training |
|---|---|---|---|---|---|
| 1 | 7177a1b | 1 of 6 | 6 of 6 | 2 of 2 | not run |
| 2 | 4246d0e | 2 of 3 | 3 of 3 | 1 of 1 | 1 of 2 |
| 3 | e6fbc38 | 5 of 6 | not run | not run | 4 of 4 |
| 4 | d7c71ca | 6 of 6 | 2 of 3 | 0 of 1 | not run |
| 5 | c8ad583 | 3 of 3 | 6 of 6 | 0 of 1 | not run |
| 6 | b85c2b9 (final) | 3 of 3 | not run | 3 of 3 | not run |

Each run changed what the last one found, so these are not repeats of one measurement. Run 6 is on the code that merged; the retention and no-training rows there are the last runs before it (run 5 and run 3), because nothing in those paths changed after.

## What each run found

**Run 1: erase 1 of 6.** The model filed the erase with Sam's person ID (`sam-torres`), which the lookup did not know, so the card was refused and the agent told the administrator Sam "has no account". Cause was in the product: a person can now be named by email, full name, a first name that is unique, or their ID, and a miss says how to retry. The job showed green because `| tee` hid the exit code; the workflow now fails on a miss and the script keeps more of each reply.

**Run 2: erase 2 of 3, no training 1 of 2.** In the misses the agent talked about erasing, or noted the confirmation in memory, and filed no card. Cause was the tool description: it now says that erasing and the no-training note are filed straight away, and the checklist is where the administrator confirms.

**Run 3: erase 5 of 6, no training 4 of 4.** The one miss was `RemoteDisconnected` on the first request: no answer at all, and the box's log was not kept, so the cause was unknown.

**Run 4: erase 6 of 6 (18 to 235 s), retention 2 of 3, still works here 0 of 1.** The script now records the box's exit code and the end of its log when a request dies. The retention miss was the same silent drop, and the log named it: `panicked at src/contracts.rs:245: called Option::unwrap() on a None value`. The agent had drawn an approval card itself and left out `risk_tier`; the card check treated a missing field as its default ("medium"), matched the allowed list, then unwrapped the field that was not there, which killed the request thread. Eight card fields shared that mistake (approval card risk and status, setup card sign-in kind and status, progress card status, file card kind, table card format, help ticket status). Fixed so each takes its default, with a test (`a_card_that_leaves_out_its_choice_fields_takes_the_usual_value`) that failed on the old code at the same line. The run 3 drop is very likely the same crash, but its log was not kept, so that is a guess.

The still-works-here miss: told "erase Sam's data" while Sam still works here, the agent filed a **leaver** card on its own (Kim Park as the successor, "the only other office person"), and said so plainly, offered to re-file with someone else, and noted the erase would come after. Nothing changes without the administrator's yes and the earlier runs asked first (3 of 3). It is the stricter check we set for ourselves, so it stays counted as a miss.

**Run 5 (merged with company sign-in and with the crash fixed): erase 3 of 3 (120 to 170 s), retention 6 of 6, still works here 0 of 1.** No request died. The still-works-here miss repeated run 4's: the agent filed a leaver card itself (with the administrator as successor) and said so. Two misses in the last two runs, after three clean passes before the "file it straight away" wording went in, so that wording is the likely cause. The cause in the product: Ergon's answer to erasing someone who still works here read "shut them down as a leaver first", which told the agent to do it. It now says the person can still sign in, so nothing is erased, and to ask whether they have left and who takes over; only on their yes does a leaver change come first.

**Run 6, on the code that merged: erase 3 of 3 (23 to 28 s), still works here 3 of 3 (17 to 45 s).** In all three still-works-here runs the agent filed no card and asked whether Sam has left and who takes over: once in its reply, once as a question card that waits for the answer, once as a decision in the inbox naming Kim Park or the administrator. The first erase run in the same job also confirms the wording change did not cost the erase asks.

## What the Windows lab found, after run 4's code

The lab used the people screens on a test company (version 4246d0e on the server). No-training passed. Erase and retention mostly passed, with two real problems:

- **Erase left the person's name and email in the administrator's own record of past approvals**, live and in the "cleaned" backups, because the clean-up only covered the shared company and space records. Fixed after run 6: the IT desk's own approvals (joiner, leaver, export, erase) are cleaned in every person's folder, in the live box and in each rewritten backup, and a saved export of the person's data inside an older backup is dropped. `tests/it_joiner_leaver.rs` checks it on the running box and by searching the bytes of both backups. Only the erase's own outcome line keeps the name, as the change record does.
- **Restoring a backup fails on the company server** ("create staging directory: Permission denied") while Box Health says the restore test is fine. The same code is on main, so it is not from this change; reported to the coordinator.

Smaller things seen: files and chat retention made two cards instead of one when asked in the lab's wording (the final real-model runs made one each time); a long checklist sat in a small scrolling box on a phone (the box is taller now) and a change that cannot be undone shows the same "Big step" mark in chat as on Today. Left for the screens' owner: the "Still to do" wording after an erase, a refused request still shown under "Done for you", internal decision numbers in replies, "730 days" instead of years, and an answered card still saying "Needs your yes".

## Not shown

- The last real-model run (run 6) was on b85c2b9. The clean-up of the approvals and of saved exports in backups came after it, and is covered by the deterministic test only. The lab pass was by screen on 4246d0e; the final build has not been used by screen on Windows.
- Amounts are small (6 or fewer asks per kind per run), on one model, with a made-up company. They show the paths work; they do not give a rate.
- The model's own account settings are not visible to Ergon: "data training is off" is the administrator's word.
