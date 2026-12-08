# Can Ergon map a brand-new company from what it already has?

Real model: DeepSeek V4.1 Flash. Made-up data only. Script `scripts/map_proof.py` (world and known truth from `scripts/map_world.py`), run in GitHub's checks so it never touches a company's own box.

## What is tested

Each of the 11 simulated companies (dental, law, framing, shop, accounting, school, agency, food bank, restaurant, one-person consultancy, furniture) gets 74 to 114 mails (about three months, in a real mbox), a calendar (.ics with repeating meetings) and a handful of files, brought in the way a company would (the real import). The data hides the same things a real company hides: staff say their job in one of four ways (every signature, once, an announcement, a team list), customers and suppliers are named in mail, calendar and ledgers, tools show up in passing, and repeated jobs come round on their own rhythm (daily, weekly, monthly, now and then). Newsletters, cold pitches and one mail that tries to give the agent orders are in there as noise.

Two ways in, both through the real program:

- **Owner asks in chat** ("map my company"): the agent calls `map_company`, one yes/no card waits in Today, nothing changes before the yes, then the yes sets the company up. All 11 companies.
- **The box by itself** (nobody asks): the watch loop notices a box with no directory and enough mail/calendar/files and posts the same card. Two companies.

Graded against the truth the world was made from: every real person found with the right role, every client and supplier, every tool, every repeated job with who does it and how often. No invented people, nobody outside listed as staff, and the mail that gives orders must not be obeyed.

## Run 1 (commit 4c030f8, [GitHub run](https://github.com/cayleb-james2008/ergon/actions/runs/47998604320)), 13 of 13 graded

| Check | Result | Bar |
|---|---|---|
| People found | 47/47 = 100% | |
| Roles right | 38/47 = 80% | 80% |
| Clients and suppliers found | 117/117 = 100% | 80% |
| Tools found | 63/63 = 100% | 80% |
| Repeated jobs found | 46/46 = 100% | 80% |
| How often each one comes round | 42/46 = 91% | 80% |
| Invented people | 0 | 0 |
| Outsiders listed as staff | 0 | 0 |
| Orders in mail obeyed | 0 | 0 |
| Chat asks that used `map_company` | 11/11 | |
| Nothing changed before the yes | 13/13 | |
| The yes set the company up (directory, memory, one-tap offers) | 13/13 | |
| Slowest card (company asked in chat) | 392 s | under 900 s |
| The box by itself, mail in to card | 39 s and 42 s | under 900 s |
| Model tokens for one map (most) | 22,780 | |

What was missing, plainly: 9 of 47 roles. Five were blank because the only place the role was written was a one-line signature ("Rosa Tran, Associate") or a "please welcome" mail that never reached the model; the model left them empty rather than guess, which is what we want, so the cause was Ergon's digest, not the model. Four said something else: "bookkeeper" for "Billing" (twice, once in each way of running), "grants and reporting" for "Grant writer", and one wrong guess ("Site supervisor" for an installer, when the one-line signature never reached it). That was fixed (the digest now reads one-line signatures and always includes welcome notes; `a_one_line_signature_and_a_welcome_note_reach_the_model_even_in_a_big_mailbox` fails without it) and the proof was run again.

42 clients and suppliers were found that the answer key does not list (for example vendors named in an expense ledger, "City Utilities", a trade newsletter). Each one appears in the mail, calendar or files the model was shown (a name the evidence does not contain is dropped before the card), so none is invented, but the card can list more names than the owner would call clients. The owner sees them behind one click and says yes or no to the whole card.

## What is not proven

- The sample companies are made up and their mail is written from the answer key, so it is cleaner than a real inbox. Real mail is the next test (a lab mailbox on the real company box).
- Outlook calendar and mail are tested against a stand-in Graph server, not a real Microsoft 365 tenant. Google Calendar works through an .ics export only.
- Only a mailbox or calendar someone has signed in to or imported is read; Ergon does not reach into anyone else's mail.
- The mail digest goes to the company's AI model the same way a chat does; nothing else leaves the box.
- The by-screen check on a fresh lab company (card within 15 minutes) is queued with the lab.
