# Connect any app from its docs: real-model runs

Real model `deepseek-v4.1-flash`, six stand-in apps on this computer (`scripts/mock_apps.py`), driver `scripts/connect_apps_proof.py`, run on GitHub Actions and on the lab desktop on 7 and 8 Dec 2026. Each app: the agent is asked to connect it from its docs address and answer a question; the sign-in button is pressed once; for apps with a call that changes data, a change is asked for, checked to be held, then approved and checked to arrive exactly once.

| Run | Code | Result |
|---|---|---|
| 1 | first version | 5 of 5 connected and answered; changes held and sent after the yes; 0 keys found anywhere (`run1-summary.txt`) |
| 2, 3, 4 | same | 5 of 5 connected and answered each time; in runs 2 and 3 the docs-page-only app (Takeoff) did not hold a change (the model had written a connection without the call that changes data); run 4 passed |
| Takeoff only, 4 repeats | same | 4 of 4 |
| 5, 6, 7 | after the wording fix (hand-written connections list every call, say which go in the body) | 5 of 5 each time, 15 of 15 apps; every change held, sent once after the yes; 0 keys found anywhere (`final-three-runs.txt`) |
| 8, 9 | the code that merged (calls only from docs it was handed, plain yes/no and done texts, disconnect, carry on after a key) | 5 of 5 each time, 10 of 10 apps; every change held, sent once after the yes; 0 keys found anywhere (`final-code-two-runs.txt`) |
| 10, 11 | final: calls only from docs pages handed over, "set up" not "connected"; sixth stand-in app (Crateful) whose docs front page only names the calls and sub pages show the addresses | 6 of 6 each time, 12 of 12 apps; every change held then sent once after the yes; 0 keys found anywhere (`six-apps-two-runs.txt`; slow, 1 to 5 minutes an app, the shared AI line was busy) |
| 12, 13 | final code with main merged in (8 Dec, lab desktop, AI line free, 14 to 50 seconds an app) | 6 of 6 each time, 12 of 12 apps; every change held then sent once after the yes; 0 keys found anywhere (`six-apps-final-code.txt`). One earlier run on GitHub's shared runners while the AI line was busy answered 2 of 6 (empty replies after about 4 minutes an app; held changes and key checks still fine), see the note in that file |

The lab's real-AI check of "connect our ShipStation" with no docs (before the last fix) showed the agent saying "connected" before any key and saving actions from memory; the fix is covered by `tests/app_connect.rs` and the Crateful runs above, not yet re-run by hand on ShipStation. Not shown: real products (ShipStation and so on), browser pop-up (authorization-code) sign-in, a large API with hundreds of calls. The two misses in runs 2 and 3 were not recorded in detail; the fix is the most likely cause, and runs 5 to 7 are three clean runs after it, not proof it never happens.
