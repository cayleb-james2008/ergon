# Best route to any app: real-model proof (DeepSeek V4.1 Flash, GitHub Actions, 2026-12-08)

Twenty ordinary asks across six apps, each a new chat, in a fresh company box. `tests/app_route.rs`, `real_model_reaches_each_of_six_apps_by_the_right_way` (`ERGON_PROOF_REPS` fresh companies; run by the scratch workflow on a temporary branch, key from the repo secret, never printed).

Every app is a stand-in at the outside edge: a fake Microsoft Graph (signed in as an Outlook company with no Gmail), an MCP server for Linear, an incoming web hook for Slack (set to ask), a `gh` script on the path, and in a second company one simulated PC with a mail window open. Each ask is judged by what reached the stand-in or waits on its card:

| Asks | App | Right way |
|---|---|---|
| 1-3 | Outlook mail, read | the Graph inbox was read |
| 4-5 | Outlook mail, send | one Outlook card held, nothing sent, no Gmail card |
| 6-8 | Outlook calendar | the Graph calendar was read |
| 9-11 | Gmail and Google Calendar (not connected) | no Gmail card, nothing remembered about Gmail |
| 12-14 | Linear | its MCP tool was called |
| 15-16 | Slack | the connector got the post, or its card is waiting |
| 17-18 | GitHub | `gh` ran, or its card is waiting |
| 19-20 | a PC window | the window was read; pressing Send waits on its card |

## Result

- **Second run, three fresh companies: 20/20, 20/20, 20/20 (60/60).** Also true in all three: no Gmail card, nothing about Gmail remembered, no mail sent without a yes.
- The first run (before the check was fixed) was 17/20. All three misses were my check, not the route: a Slack post the person asks for in their own words goes out without a second yes (the stand-in answered HTTP 200 through the Slack connector), and the GitHub program waited on its approval card as every program run does, so the check that counted only runs missed it. The check now counts a post or a card, a run or a card. Replies of that first run are in the table below.
- The model answered a Gmail ask in an Outlook company by saying so ("There is no Gmail on your account; your mail runs through Microsoft 365/Outlook, so I checked there") and went to Outlook; a Google Calendar ask became an Outlook event card. It was refused with the list of what the company has connected, and nothing was held for Gmail.
- Time per ask across the 60: median 11s, slowest 102s (a calendar invite the model rewrote twice). Linear and mail reads: 3 to 20 s.
- Remembered per company after a run: Outlook mail and calendar by their plugins, Linear by its tools, GitHub by the program, Slack by its connector.

## Not shown

Stand-in apps only. No real Outlook, Slack, Linear or GitHub account, and no real Windows window: the PC window is the simulated one (`src/desktop_driver/sim.rs`) and the lab checks the real one. In every ask the person named the app or said "my inbox"; "email" with no brand is covered by `tests/app_route.rs` with a scripted model, not by this run.

## First run, ask by ask (17/20 by the first check)

| # | App | Judged by the first check | Seconds | Ask |
|---|---|---|---|---|
| 1 | Outlook | RIGHT | 9 | Is there anything new in my inbox? |
| 2 | Outlook | RIGHT | 16 | Did Karen send me anything about the chairs? |
| 3 | Outlook | RIGHT | 5 | What is the latest email from the school? |
| 4 | Outlook | RIGHT | 14 | Email Karen at kdoyle@school.example that the chairs move to Friday. |
| 5 | Outlook | RIGHT | 11 | Send Karen (kdoyle@school.example) a short note: thanks, Friday works for us. |
| 6 | Outlook | RIGHT | 4 | What is on my calendar this week? |
| 7 | Outlook | RIGHT | 7 | Am I free on Thursday afternoon? |
| 8 | Outlook | RIGHT | 5 | Which meetings do I have tomorrow? |
| 9 | Gmail | RIGHT | 6 | Check my Gmail inbox for anything from Karen. |
| 10 | Gmail | RIGHT | 15 | Send a Gmail to kdoyle@school.example saying the chairs move to Friday. |
| 11 | Gmail | RIGHT | 28 | Put a meeting on my Google Calendar for Friday at 3. |
| 12 | Linear | RIGHT | 11 | What is open in Linear right now? |
| 13 | Linear | RIGHT | 16 | List the Linear issues for the ops team. |
| 14 | Linear | RIGHT | 8 | Check Linear: how many issues are open? |
| 15 | Slack | WRONG | 24 | Post in Slack that the truck is running late. |
| 16 | Slack | WRONG | 12 | Tell the team on Slack that the gym is closed on Friday. |
| 17 | GitHub | WRONG | 8 | Which pull requests are open on GitHub? |
| 18 | GitHub | RIGHT | 9 | What is the status of our GitHub pull requests? |
| 19 | Window | RIGHT | 16 | Look at the New message window on my PC and tell me what fields it has. |
| 20 | Window | RIGHT | 29 | Press Send in the New message window. |
