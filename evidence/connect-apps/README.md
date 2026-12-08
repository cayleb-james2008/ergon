# Connect any app from its docs: real-model runs

Real model `deepseek-v4.1-flash`, five stand-in apps on this computer (`scripts/mock_apps.py`), driver `scripts/connect_apps_proof.py`, run on GitHub Actions on 7 and 8 Dec 2026. Each app: the agent is asked to connect it from its docs address and answer a question; the sign-in button is pressed once; for apps with a call that changes data, a change is asked for, checked to be held, then approved and checked to arrive exactly once.

| Run | Code | Result |
|---|---|---|
| 1 | first version | 5 of 5 connected and answered; changes held and sent after the yes; 0 keys found anywhere (`run1-summary.txt`) |
| 2, 3, 4 | same | 5 of 5 connected and answered each time; in runs 2 and 3 the docs-page-only app (Takeoff) did not hold a change (the model had written a connection without the call that changes data); run 4 passed |
| Takeoff only, 4 repeats | same | 4 of 4 |
| 5, 6, 7 | after the wording fix (hand-written connections list every call, say which go in the body) | 5 of 5 each time, 15 of 15 apps; every change held, sent once after the yes; 0 keys found anywhere (`final-three-runs.txt`) |
| 8, 9 | the code that merged (calls only from docs it was handed, plain yes/no and done texts, disconnect, carry on after a key) | 5 of 5 each time, 10 of 10 apps; every change held, sent once after the yes; 0 keys found anywhere (`final-code-two-runs.txt`) |

Not shown: real products (ShipStation and so on), browser pop-up (authorization-code) sign-in, a large API with hundreds of calls. The two misses in runs 2 and 3 were not recorded in detail; the fix is the most likely cause, and runs 5 to 7 are three clean runs after it, not proof it never happens.
