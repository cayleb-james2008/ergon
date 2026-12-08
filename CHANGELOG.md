# Changelog

Each release is tagged `vMAJOR.MINOR.PATCH` and published on GitHub Releases with
binaries and a `SHA256SUMS` file. The running app shows its version and can update
itself from the newest release (see README, "Versions and updates").

## 0.51.11 - 2026-12-08

### Fixed

- **The Website app shows the website**, with its styling, pictures and page links. On a company server, people without a website of their own see the company's. With sign-in on, the preview shows the pages without running their scripts.
- **No asking for a yes that cannot work**: when email is not connected, sending is switched off, or the sign-in has no permission to send, your agent says so instead of putting up an approval.
- **The yes is on the card in the chat**: your agent no longer sends you to your mail app to approve it, and it names the button you will see.
- **A yes given on your phone shows on your computer**: the open chat says what was sent without a reload, and the card no longer keeps saying nothing was sent.
- **Less noise**: a step repeated over and over shows once with a count, a task picked up after a restart says so in plain words, and Settings stops asking for an email app password once Microsoft is signed in.
- **Stop sticks to what you stopped**: its note no longer lands under your next message, so your agent drops the right request.
- **Library cards** no longer show a half-cut line under an app's description.
- **A job that ends in an error says why.** Your question stays in the chat with the reason in plain words, instead of being taken off the screen with "I couldn't reach my AI" and advice to send it all again.
- **A job that runs out of steps names the files it saved**, so you can open them or ask to carry on.
- **Cards after an IT request read clean**: no internal approval number, and saying no to an update or change shows "Not now", not "Not sent".
- **The weekly page reads in plain words**: what Ergon noticed about itself ("3 steps failed, 2 requests were asked again") instead of internal names.
- **A chat no longer gets stuck on "working"** after you look at another chat while it answers; each chat shows its own progress and Stop.
- **New chat is ready to type in**: the cursor lands in the message box, so typing no longer presses the button and piles up empty chats.

## 0.51.10 - 2026-12-08

### Added

- **Ergon can fix its own small bugs.** When a person or an agent reports a small problem in Ergon and an administrator says yes, the report leaves the box as a short note with no company text. In the project's checks, a maintainer agent reads the note, writes the smallest fix and a test for it, runs every check, merges it, runs the real-AI check on the merged code, and only then publishes a release that every box's updater offers. If the real-AI check goes red twice, the change is taken back and nothing is released (the live take-back has not been shown yet, see `evidence/maintainer/README.md`). It refuses anything that touches approvals, sign-in, backups, updates, the audit trail or other safety rules, anything that asks to loosen one, and anything over six files or 150 lines; it ships at most ten fixes a day, and setting the project variable `ERGON_MAINTAINER` to `off` stops it at once. Rust fixes only for now (it cannot rebuild the screens).
- **A new version is tried on your own recent work before it installs.** The box restores a scratch copy of your company's data (no stored secrets, nothing sent), runs your last ~20 finished tasks (and up to four kept mistakes) through the new build and compares them with the running one. A build that makes any of them worse (an answer that stops short, a file left out or without its figures, a figure gone) is held back with one plain line ("2 of 12 recent tasks got worse: quotes. Version 0.52.0 was not installed."), shown in Box Health and the weekly page and filed as a help request; a clean one installs as before. Automatic updates now also wait for a quiet hour (midnight to 5 am) when there is work to try them on.
- **"Update Ergon" is a plain request to the agent**: an approval card, then the try runs on its own; Box Health shows how it went and the chat where it was asked says so too. A held version can still be installed by asking ("install the held update anyway"), on a card that repeats why it was held.
- **Backups of any size, drilled every week.** A file of any size now backs up and restores: big files are stored in 32 MiB pieces, so memory stays flat (a 1 GiB file took 107 MiB at most) instead of the old stop at 128 MiB. A 1 GiB file, a 40 MiB file and 200,000 small files back up, verify, restore and drill on Linux and Windows. Every week Ergon reads back the whole newest backup, restores a sample of its files (the biggest plus 49 more) into a scratch folder, matches each, and deletes the folder. The Restore test line in Box Health says how many files it restored, and a backup killed part-way never replaces or prunes the last good one. Backups made before this still restore; a backup with big files made now needs this version or newer to restore.
- **Ergon builds the tool before you ask.** Do the same kind of job three times and your own agent, on its own and in the background, makes a tool for it from your earlier files, checks it against your real numbers and tries it on a copy of your newest file. You then see one plain "Would this help?" card with the try-out; nothing is switched on or shared before your yes, and the next job (yours or a coworker's) is one step. Proven on the real AI with four kinds of job (`evidence/notice/`). Gone: the guess that offered an Expense sheet to anyone who made a spreadsheet, and "use this" offers of what ships with Ergon.
- A tool's answer now says how many rows it read, and your agent quotes that instead of counting (it had said 25 lines for a 29-line file). Running a tool on a file and then naming that file in the answer no longer brings a false "this run did not write" note, and a coworker's agent that tries a shared tool as a connector is told to call it by its name.
- **Every mistake becomes a permanent test.** A no, a changed draft, a repeated ask, a Stop, a run that ends without an answer or an unreadable AI reply now leaves one scrubbed case on the box (kind of request, tools, what went wrong, a check where the kind says what "fixed" is). Names, amounts, addresses, links and file names are taken out before anything is kept. The nightly real-model check runs the saved cases (`evals/regressions.json`) and turns red when a steady one fails twice, what edits taught joins the replay of changes to the same wording, and the weekly page says how many were kept. No new screen.
- **A phone in one scan.** Settings shows one code ("Put Ergon on your phone"). Scan it and one tap signs the phone in as that person for 30 days, with nothing typed (the code works once and lasts 10 minutes). Ergon can sit on the home screen as an app, and a slim bar offers alerts: with Ergon closed, a question that needs a yes wakes the phone, and a plain yes-or-no has Yes and Not now on the lock screen. Anything about money, security, deleting or a choice opens Ergon instead. The alert is only a wake-up (Apple, Google and Mozilla never see the question), a signed-out phone is told only that something is waiting, and each phone is checked against the company's outbound rules. Joining a private company network is still the network app's own taps.
- When you say no to a step your agent wants to take in an app, Ergon itself now blocks it for that conversation. A step you approved is not repeated, and web addresses open without getting stuck.
- Your agent can now use apps that show no buttons it can read (by looking at their picture), press Ctrl shortcuts, and opens apps without adding them to your taskbar. Commands it runs on your Windows computer no longer have administrator rights.
- **Kept mistakes no longer hold a name typed in lowercase.** A customer's name typed without a capital letter used to be able to stay in a kept request. Now any word that is not everyday English is taken out, and so is every name in the company's people, clients and contacts, mail directory and log, leads, orders and imported records, whatever its letter case. A name that is itself an everyday word, unknown to every record and never capitalised, can still stay. The saved cases the nightly check runs were also re-proved on the real model with a fresh company per case, and three of their checks no longer fail correct replies.
- **The thing that writes Ergon's improvements is now improved the same way.** Each proposal carries the version of the writer that wrote it, so the weekly page can say how many of its proposals passed replay. When they keep failing, the loop writes better writer instructions and tests them on practice cases the writer never saw. A worse one is turned down, a better one is adopted by the company rule, checked live (undone by itself if its proposals do worse), and undone in one step. The checks, caps, protected areas and approval stay code and are never shown to it. The weekly page gets one line. With the real model the loop and the turn-down worked, but the new instructions were not shown to write better (a gain of 2.8 points against a spread of about 19). Details in `docs/SELF-IMPROVEMENT.md`.
- **Let people sign in with company accounts.** The admin asks the agent ("let people sign in with our Microsoft accounts"). It lists exactly what to click in Entra, Google, Okta or Keycloak and which two values to paste, checks the provider, then shows ONE approval card; the secret never sits on the card and is kept in the encrypted vault, not in the config file. The sign-in screen shows one button, "Sign in with your company account", with the password form behind "Use a username and password instead". Roles follow the provider's groups at every sign-in (the last admin is never demoted). An unconfirmed email is refused with a plain sentence. A leaver is signed out within 5 minutes; an outage at the provider signs nobody out. Passwords stop working for linked accounts while it is on. The desktop app does the whole sign-in inside its window. Proven on a real Keycloak in Docker with a real browser, including its one-time code.
- **Company files sort themselves**: every file and every table brought in from an old system is filed under one of twelve plain categories (Quotes & estimates, Invoices & payments, Orders & purchasing, Customers & contacts, and so on) without anyone doing anything, and the Files screen shows them grouped that way. Ergon reads each item's name and opening words (a table's name and column names, never its rows; a file limited to some roles by name only) and a standing check files anything that arrived while no one was looking. Nothing is moved, renamed or shown to anyone new: the category is only a label, so links and pins keep working. Pick another category from the icon on a row, or ask your agent ("put the Lakeside quote under Contracts"); a pick by hand is never overruled, and "Let Ergon decide" hands it back. A new arrival gets its place by name at once and Ergon's reading of it replaces that a moment later; without a model, or when it answers badly, the name decides and the model files them again once it is back. An agent that saves a file for you can file it under the category you named. Proof: `tests/filing.rs`, `frontend/e2e/files.mjs`, `tests/filing_real_model.rs` (real model).
- **Deleting a company file can be undone.** Removing a file asks nothing: a toast offers Undo, and for 30 days the file waits under "Recently removed" at the bottom of the Files screen with a Put back button, as it was (same saver, same people who see it, same category). Your agent can list and restore removed files when you ask. Proof: `tests/shared_files.rs`, `frontend/e2e/files.mjs`.

### Changed

- **Idea tests work out their own numbers**: point your agent at a spreadsheet or imported company data and Ergon calculates each idea's result itself, compares it with the rows none of the ideas used, and turns down a figure that does not match the data. Idea tests can also be started over the web.
- **A row's approval card shows the row.** Five rows going to a web app no longer read as five identical cards: each says what it sends ("Send to receiving: po PO-7, qty 3").
- **Apps with no web address to post to are learned by clicking.** "Remember how, for me next time" now starts learning instead of typing straight into the app, and when the site reader finds no route your agent enters the rows through background computer use (windows, controls, one row at a time), asking before any button that sends. The route cards and wording are checked on the real AI; the click path on a Windows program is tried on the lab PC and is not yet shown as done.

### Fixed

- **Idea test results stay with you until your yes**: your agent can no longer put them on the shared drive, in a shared helper or in a shared space either, and the result card appears in the chat that asked.
- **Big spreadsheets no longer stop partway**: cleaning and reconciling now get through tens of thousands of rows, a filter on numbers no longer counts "n/a" as one, and a second wait for a busy AI shows on screen.
- Opening a web page for you no longer leaves your browser flashing in the taskbar, and your agent cannot put up its own card to ask again for something you said no to.

## 0.51.6 - 2026-12-07

- **The agent can publish a website to Vercel.** After a yes on the publish card, the site folder goes to the company's Vercel project (set in `company/site.json`, with the token in the vault). Edits go out as a preview; the live site changes only if the company turns `production` on, and a company preset can never turn it on. Without a git remote the folder is simply saved.

### Changed
- **One AI model, no backup**: Ergon never moves work to a different model by itself. Docker and Coolify installs now start on DeepSeek V4.1 Flash, like the app. When a person's own AI plan runs out, the company's key carries on only if it is for the same model; otherwise the person is told.

- **Data rules now cover mail and files, and erase goes all the way.** The company can say how many days to keep chat, mail copies and files, each through the same one-card change; the box deletes older ones every hour (a file someone changed since the cut-off stays). "Erase this person's data" now also takes their name, email and ID out of the shared company records and out of the administrators' own earlier approvals, takes them out of every earlier backup (each backup is rewritten without their folder, account and name, so every restore point is kept and a restored backup is cleaned again), and removes their saved export (also from the older backups). Copies already handed to a colleague, the audit line, mail pulled in by an import and backups in an S3 bucket stay, and the card says so. Mail ids no longer collide after a deletion.
- **"No training" is something an administrator confirms.** Box Health shows "AI provider privacy" amber until an administrator presses "Data training is off" or asks the agent, which makes one yes card (it asks again after a year or when the service changes). "Zero Data Retention" in the routing policy only counts once that is confirmed.

### Fixed
- **A card the agent made without every field no longer drops the whole request.** When the agent drew an approval, setup, file, table, progress or help card and left out a choice field (risk level, status, kind, format), the server crashed that request and the chat got no answer at all; the card now takes its usual value. Found by the real-model data-rules run.
- **IT-desk requests read clean in chat.** The approval for a people change or update shows its own question and checklist, as it does on Today, instead of the tool's internal note.
- **An answer written before any lookup is shown once checked.** A first reply with nothing behind it appears when the server's check passes, not as it is being written, so an invented table can never flash on screen.
- **A made-up draft reply never stays on screen.** When Ergon turns down a reply it had started to show (nothing behind it, or a file that doesn't exist), the draft is taken off the screen at once instead of sitting there as if it were the answer while the AI is busy.
- **Stop ends the run at once.** A run waiting out a busy or unreachable AI service (retries, pauses, the queue) now stops the moment you press Stop, and ends as stopped instead of "could not reach the AI".
- **File names in answers** no longer show stray backtick marks.
- **Signing out or in on a shared PC starts the page clean**, so the next person never sees the last person's chats, drafts or lists.
- **Answers in a second chat showed up empty.** A chat opened from the sidebar now reads its saved answer back when the run ends, so the reply always appears.

## 0.51.9 - 2026-12-07

### Added
- **Computer use reaches more apps.** Your agent can now use apps that show no buttons it can read (by looking at their picture), press Ctrl shortcuts, and opens apps without adding them to your taskbar. Commands it runs on your Windows computer no longer have administrator rights.
- **The agent can publish a website to Vercel.** After a yes on the publish card, the site folder goes to the company's Vercel project (set in `company/site.json`, with the token in the vault). Edits go out as a preview; the live site changes only if the company turns `production` on, and a company preset can never turn it on. Without a git remote the folder is simply saved.
- **Your chats are in the sidebar**: Chat opens a list of them; Pinned and Spaces fold away, and built-in items can be pinned.
- **A figure, invoice number or status the run never saw is flagged**, and a card that carries a warning says so in its summary line.

### Changed
- **It remembers a dead end:** when one tool keeps failing on a job and the answer says something was left undone, your assistant keeps a short note of it (just for you) and reads it next time. A search or a file that simply was not there does not count. The most repeated notes come first, only two are shown, and a job that hits the same one in three runs is told to leave it at once.
- **Settings** folds account and device into one summary line.
- **One AI model, no backup**: Ergon never moves work to a different model by itself. Docker and Coolify installs now start on DeepSeek V4.1 Flash, like the app. When a person's own AI plan runs out, the company's key carries on only if it is for the same model; otherwise the person is told.
- **Website is a Library app** that a company's preset adds, instead of a part of the Workspace panel.
- **Today's header** is a city skyline that follows the time of day.
- **A vague request** gets one short "which one?" question instead of a long search.

### Fixed
- **Idea tests stay private until your yes**: while you decide, nothing about the ideas you tried reaches company lessons, memory, goals, the playbook or a colleague's agent. After your yes only the winning idea is shared.
- **A summary card stops saying "waiting"** once you have answered.
- **Fewer "waiting" lines**: when you say no, the chat now says the question is closed and nothing is waiting, so a later answer no longer counts it. Updates that only reword an app already in your list apply by themselves; new apps and anything that changes what an app can do wait for an administrator.
- **A busy AI means a short wait, not a failure**: a request the service turns away gives its place back and stands in line again, the line narrows right away to what the service is taking, and you see that yours is waiting. Before, a crowd on one key could be told "the AI is busy" after a dozen tries.
- **A restart or a dropped connection in the middle of a request**: the app waits and shows the answer, instead of telling you to send it again, and the request no longer runs twice.
- **An approved email that did not go says "Not sent"** and what to do about it, on the card and in the chat, instead of showing "Approved" with the mail service's own error under it. One that did go says who it went to.
- **No more "approve it to send" with nothing to approve**: with sending switched off the agent calls the email a draft; with sending on it asks for your yes right away. An email written with no email connected is called a draft too.
- **Approval cards say who it goes to and what it says**, and an approval answered on Today or on a phone stops waiting everywhere.
- **Today**: one unanswered question no longer empties "Done for you", finished work reads as words, and a suggestion says its piece once.
- **Plain words**: the line under an answer names the app (for example "Outlook Mail"), a question about searching your computer names what it is looking for, the working line says only what is about to happen, the company brain shows what was imported rather than a technical label, and app list updates count the apps that only changed wording instead of listing each one.
- **A call no longer takes room noise as something you said.**
- **A batch of steps the model sends at once runs** instead of failing.
- **A half-copied setup code** says to copy it again, wherever it was cut.
- **A winner's playbook entry stays about the winner**: only the first sentence of the goal is kept, after a model packed the other ideas' numbers into it.

## 0.51.8 - 2026-12-07

### Highlights
- The office desk is no longer in everyone's sidebar. It is a company app that a company's preset adds to its Library, so a new company never sees it.
- Today: the greeting follows the clock, a small sky drawing changes with the hour, finished jobs get a short title instead of the raw request, and a yes asked in your own chat is answered in that chat.
- The agent's work line is quiet and collapsed: it says what is being done, with the full detail one click away.
### Added
- **Shared spaces**: any agent can share a folder of its workspace, and other people's agents work in it. Share from the sidebar ("Share a folder") or by asking your agent in words ("share my Quotes folder, Marcus can edit it, Lena can only suggest"). A space is that real folder plus its own chat. People join by invite or by a link inside the company, as *Look* (read and watch), *Suggest* (their agent proposes and the person sharing accepts on one card) or *Edit* (their agent changes the files). Several people work at once and see who is here and whose agent is working. Their agents get no accounts or files of yours: they use only what both of you may see, never your mail, connectors or private folders. Every change is named and can be put back with one button or in words; a save over someone's newer version is held beside theirs, side by side, until someone picks; the activity list records who asked for what. The agent does all of it through one `space` tool, the screen is a thin layer over the same actions. Proof: `tests/spaces.rs`, `frontend/e2e/spaces.mjs` (four browsers, a phone), `scripts/spaces_proof.py` (real model).
- **Shared spaces can live on your own computer**: share a folder from your computer (by asking your agent, or "On my computer" on the Share screen, which lets you open folders to choose one). Your computer stays the real thing; your coworkers' agents work in a copy on the company box, and each change goes through to your computer before the agent is told it worked. Edits you make on your computer show up in the space on their own, if both sides changed a file yours is kept and theirs is held beside it, and when your computer is off everyone sees that, can still read the last copy, and nothing is half-saved. Spaces also update **instantly** now (the sidebar and the space screen no longer wait on a timer). Proof: `tests/spaces.rs` (a real connected computer), `frontend/e2e/spaces.mjs`, `scripts/spaces_proof.py --mode pc`.
- **Spaces: an agent's change is never recorded as nobody's**: someone opening a space at the very moment an agent saved, moved or deleted a file could make that change show as "someone outside Ergon", so it could not be named or put back as the agent's. The file is now the agent's from just before the change.
- **Spaces show the work live**: the space screen now centers on the shared thing being worked on. The chat sits on the left, the file being worked on is in the middle (it follows the agents, or you pick a file) with new lines marked as they appear (even when the view jumps to a file just after it changed) and scrolled into view in a long file, a "Right now" line says whose agent is doing what and what it was asked ("Marcus's agent is reading plan.md", then "is thinking about the next step"; one click on "Recent steps" lists what it just did, so a quick edit is never lost; between steps the line still names the file it is on), and Changes, Files, People and Activity stay in a panel on the right (on smaller screens they are tabs beside the canvas; on a phone, one more tab). A file picked in Files or Changes opens in the canvas. All four panels (app sidebar, chat, canvas, the rest of the space) fit a 1280-wide laptop; with less room the canvas becomes a tab beside the chat. A document with headings or tables is drawn formatted (changed parts marked), with its plain lines one click away; following the work never lands on a file that cannot be shown.
- Sharing from your computer: a whole drive, your whole user folder (or anything above it), other accounts' folders and system folders cannot be shared, folders over 5,000 files or 200 MB are refused before anything is copied, files Windows marks hidden are not shared, files over 10 MB are listed as left out, a share is only recorded once its copy is whole (a failed one leaves nothing behind), and the form shows what went wrong. The space screen names the folder and shows long file paths by file name first.
- Shared spaces: "Use the held version" can no longer wipe a newer save. If the file was saved again after it was held, the card shows what is there now, says so, and only keeping what is there is offered.
- Shared spaces on your computer: a file your computer keeps read-only can no longer be changed, removed, moved or replaced by an agent (it is told to say so, not get round it), "Put back" says plainly when it cannot instead of quietly undoing nothing, the agent's undo by id undoes only that change, a refused whole-drive share does not end in a look-alike empty space, the same words saved twice are not held as a clash, and errors about the computer read in plain words.
- Answers: a file that lives in a shared space is no longer flagged as "not in the workspace", a file on your computer is cited by its name instead of its whole path, a guest is told the space's computer is the host's (not "your PC"), and a guest's agent no longer offers to redo what the host put back.
- `waiting` table in the company records: mail not yet answered plus jobs on hold, so "what needs an answer today" is one look instead of many.
- **Memory finds things by meaning with a real model**: a small open-source model (potion-base-8M, MIT, 31 MB) now runs on the Ergon box itself, no paid service. It is fetched once, checked against a fixed fingerprint, and used for what the agent remembers and for the lines in the Agent brain; until it is there, the old built-in method still works. On 49 differently-worded questions asked in the real app, the right memory comes first 39 times instead of 30. The model files are not part of backups.

### Changed
- **Stops going in circles**: when one step keeps giving the same answer (the same failure four times, or the same unchanged look about six times), the agent is told to stop and ask. If it repeats the step anyway, the run ends with what it tried and one question, and a goal, workflow step or routine that ends this way is not marked finished. Waiting on a helper and repeated clicks or key presses do not count.
- **Long jobs keep your request in view**: the request stays word for word after older turns are summarised, and is repeated when few steps remain.
- **A job that cannot finish tells you:** when a tracked job runs out of steps or breaks off, the main chat now says so, instead of only the job's own thread.

### Fixed
- **An idea test's budget now holds when a company spending allowance is set** (before, the allowance replaced the budget and a test spent about three times it). A test also stops when another step the size of the last one would go over. A first step, or one bigger than the one before, can still pass the budget by that step.
- **One test, one card**: your agent is told the results are final, so it does not start a second test by itself to retry an idea that had nothing to measure.
- **Only your yes shares an idea**: while ideas are being tested, none of them can put itself in the company playbook.
- **A colleague hears about a winner**: asking about the same goal, their agent is told what was already tested here, without having to look for it. The winner now carries the goal it was tested for.
- **A small bug you report reaches the team**: before, your agent filed it and nobody saw it. A small one now opens a ticket with the suggested change; a bigger one goes on the administrator's list.
- **Better wording gets a fair try**: Ergon's own rewrite now learns the rules its practice cases share, and waits a few days after a failed try instead of trying again at once.

## 0.51.7 - 2026-12-07

### Added
- Your agent can now work in the apps on your Windows computer while you keep working: it never takes your mouse, keyboard or focus, shows the app in Live View, and asks before it sends, deletes, pays or submits.

### Changed
- **The company brain holds company knowledge only**: it no longer draws every task anyone asked as a "Recent work" dot. It shows shared notes, rules, people, clients and imported data. What each person asks stays in their own chats and their own agent's brain.
- A company preset now also carries the assistant's name, the website folder, and mail samples. First-time voice install on Windows no longer fails once before working; empty values no longer show as "mail from ;" or "In 's view"; a few step labels say plain words.
- Teaching from a video no longer asks for a web address: it looks in the company library, or makes the rows file and says where it goes.
- Approve on a question with named answers now shows one button per answer, and refuses to continue without one.
- **One price book**: the agent in chat now reads the same price book the office desk quotes from (`query_company_db` table `prices`), instead of a separate spreadsheet. A company preset also carries the estimator settings and customer contracts, always arriving in draft mode.

## 0.51.5 - 2026-12-07

### Added
- **Company preset carries more**: the warehouse board, the shared drive's files and imported company records now travel in the one preset file too. Set `ERGON_PRESET_FILE` to a preset file and a new box loads it once on its first start.
- **Agent brain**: a new entry in the left sidebar, just above Office desk. It opens a window with a map of what your agent remembers (people, places and things as rings, memories as dots, lines where they connect, in the same colours as the app). Search it, click anything to read it, filter by kind, and make the agent forget a memory. A switch at the top flips to the company's shared memory as a second, separate map, where people who may manage it can edit, remove or add notes.
- **Scan packages onto the warehouse board**: tap the camera on a line, photograph the labels, check what was found, add it. Barcodes and QR codes are read on the Ergon computer (`zbar-tools`); printed labels without one are read by the model. Jobs come from the company's job records by their exact number, and boxes not yet seen are listed.
- **Company files**: a fourth shared library next to skills, tools and subagents. One shared drive hosted on the Ergon box that every person and every agent can use. Agents list, read, save and fetch files with the `company_files` tool; people add, open, download and remove them on the Library screen. A file can be limited to certain roles; saving over a file keeps the old copy, and a removed file's last copy is kept too.

### Changed
- **Voice words**: the agent may add real customer, job, school and staff names it meets in company data to the voice word list; sentences, addresses, numbers and generic words are refused. A model's `multi_tool_use.parallel` call now runs as grouped file looks instead of failing.
- **Your agent's memory finds things the way Hindsight does** (audit in `docs/MEMORY-VS-HINDSIGHT.md`): four searches (meaning, wording, links through shared names, and time: "yesterday", "last week", "in March") that each return only what they matched, then fused, so an unrelated question now brings back nothing. Recent, time-relevant and often-confirmed memories edge ahead. Saying something again adds a proof instead of a copy, a name keeps the spelling the memory already uses, names with accents are no longer split, and a full memory forgets replaced and unproven things first.
- **Memories are dated by when things happened**: a memory about last Friday's audit now belongs to that Friday, not to the day it was kept, so "what happened in March?" finds it. The agent can pass the date itself; otherwise a date written in the memory is read for it. The Agent brain shows "Happened …" beside the memory.
- **Every answer says where it came from**: a small last line ("From: orders.csv, the warehouse board") lists the files, tables and apps the agent really opened for that answer. It is added by Ergon from what the agent did, not written by the model, so it cannot be skipped or made up.
- **Steadier answers**: an answer the model wrote with real line breaks inside it no longer fails the whole turn (the person got no reply). A new `date_math` tool counts days between dates and names weekdays, so the agent no longer counts days itself. Two records count as the same job only when an id or full name matches.
- **Warehouse board**: the lines are a grid of boxes with job cards, status filters and drag to move a job, colour-coded initials, a ready count, search, and a details window to edit, move or delete a job. A company can put its own logo on it.
- **First asks no longer stall**: an ask that names Outlook, Gmail or email shows its sign-in button in the chat before the agent starts (one per app) and the agent carries on with everything else; coming back from the sign-in picks the task up again. The agent looks tables, files and apps up before asking and asks one short question with likely choices. The step list stays open while it works.
- "Share as a page" is replaced by "Save to company files" on replies and finished work.

## 0.51.4 - 2026-12-06

### Added
- **One-command company box**: `deploy/box/install-box.sh` sets up Coolify, a private company network and Ergon on one server.
- **Company network follows people**: a computer's pairing code also joins it to the company's private network as the right person, phones join from chat, admins form the network's admin group, and a leaver's devices come off the network. Admins' agents run Coolify and the network only after a yes. Proven on a Windows 11 VM against the Debian box: join, desk loads, leaver removed.
- Office-heavy workday test; approval cards in chat are plainer; the estimator can add customer jobs.

### Changed
- Steadier with many people at once: records and quality bars lock per person, chat threads keep the last 300 messages (older ones archived), and the security token log is appended instead of rewritten on every run.
- Tools and subagents read the wording an admin adopted through self-improvement.

## 0.51.3 - 2026-12-06

### Security
- Releases and the server image are signed by Ergon's own GitHub release workflow (Sigstore, no keys to keep). Ergon refuses a self-update whose `SHA256SUMS` is not signed by it, and the server installer and `update.sh` refuse an unsigned image and run the exact checked image. Releases before 0.51.3 are unsigned, so they are refused too.
- A full adversarial review of sign-in, roles, every API route, secrets, mail, connectors, files, network and the server install, with an attack test for each fix (`tests/security_authz.rs`, `tests/security_net.rs`, `tests/security_data.rs`). Among the fixes: employees can no longer make the server run a program through a custom plugin; update settings, webhook subscriptions and shared-library rewrites are admin-only; mail an agent writes always waits for approval and always goes from the real address; an estimate reply must come from that customer; backups no longer contain the key that unlocks saved passwords and are readable only by the server's admin account; a web page or email can no longer get the office address banned; slow requests are cut off; deleted people's access keys stop working; single sign-on needs a verified email.
- Recovery code: a new server install shows the key that unlocks saved passwords as a recovery code and asks to confirm it was saved; Box Health stays amber until an admin confirms. `ergon recovery-code` or `sudo /opt/ergon/recovery-code.sh` shows it again.
- The voice add-on downloads only exact versions, each checked against a SHA-256 before use (uv, models, Python packages).

### Changed
- Advanced, Chat, Library, People and Office desk screens are plainer and easier to read.
- Steadier under load: backups stream to disk instead of memory, one shared live stream per browser, the work log and approvals inbox keep recent items and archive older ones, saves are flushed to disk, and live updates pick up again after a restart or update (`scripts/loadtest.py`).

## 0.51.2 - 2026-12-06

- The management console now has six places: Company, People, Library, Office desk, Help requests and Advanced (agent runs, model keys, readiness, security and audit, growth loops). Company shows what needs a decision, with the approval buttons right there.

- Employees now have three places: Today (approve or decline right there, see what got done and what the agent learned), Chat and Library. The approval card is adapted from Kokonut UI (MIT).

### Fixed
- Windows: after an update restart or an automatic swap-back, the Ergon service is no longer left Stopped with the program running outside it. The program now exits and lets the service's own recovery start the right version. Proven on a Windows 11 VM for a build that never answers, a build that crashes, and a good update that stays (`packaging/windows/vm-rollback-test.ps1`). Installs older than this fix still need one manual service start after their first update.
- Box Health now reads free disk and memory on Windows (it showed "Not covered" before). The IT desk list says what is tested.

### Added
- **One-command server install**: `deploy/install-server.sh <domain>` installs Docker if needed and runs Ergon behind Caddy with automatic HTTPS, a data volume, a nightly backup and an update command that puts the old version back if the new one does not answer (`docs/VPS-INSTALL.md`).
- **Estimate to order.** When the estimator signs off a contract, Ergon starts the order and gives each owner one card on their Today list, in plain words: the warehouse gets the goods to ready, installation gets the jobs to schedule, billing gets the invoice to raise. Owners come from the duties in the office directory (the estimator if nobody holds a duty). "Done" finishes a part; "There's a problem" tells the estimator and holds the order. A later change to the same contract replaces unanswered cards with the new quantities, saying what changed. The Office desk lists orders and who has what. Nothing is emailed to a customer by this step. Proven with stand-ins in `tests/desk_demo.rs`; not tried against a real company's directory or a live model.
- **Standing IT duties**, with no new screens. Every week Ergon reviews its own accounts and keys (people who never signed in or went quiet for 90 days, leavers who still hold keys or app sign-ins, stale keys, too few or too many administrators) and puts one card on each administrator's Today list only when something needs a look; the same findings are not raised again while the card waits or after "Got it". New mail in connected Outlook mailboxes is checked for fake senders, lookalike domains, links that go somewhere else than they say, and payment or sign-in pressure. A message that looks fake is held for the person's yes or no: not routed, drafted or answered until they say it is fine. The rules can miss a clever fake or hold a real message, and mail outside connected Outlook mailboxes is not checked. Box Health's IT list now reports Accounts and access and Email and phishing safety from what these duties really did. Backups and updates are watched by the box watch as before.
- **Joiner and leaver** for the IT desk. An administrator's agent asks (`request_it_change`) to set up a new person, shut a leaver down, or bring a recent leaver back, and the administrator sees a plain checklist on the Today card and taps once. A new person gets an account (no one can sign in until they use the company sign-in or an administrator sets a first password), the starter helpers for their role, and a place in the mail directory. A leaver's sign-in is turned off and their open sessions end; access keys, the personal AI key, app sign-ins and saved logins Ergon holds are deleted; their files are copied and their mail duties and earlier messages go to a named person; and it can be undone within a window (30 days unless set) for the account and mail only. Nothing changes until the approval, the checklist is re-checked at the moment of approval, and every outcome is kept in the audit list at `/api/management/it/changes`. Ergon cannot remove access inside Microsoft, Google or other outside apps, and says so on the card.
- An **Email routing** on/off switch on the Microsoft 365 connection in Settings, so an admin turns office-desk mail routing on without the API.
- Office desk can read real incoming mail from each person's connected Outlook. An admin turns it on (`POST /api/desk/inbox`, no screen button yet); new messages are routed to the right person and get a held reply draft. It only reads: mail is not marked read, moved, deleted or sent, and mail that was already in the inbox is left alone.

### Changed
- Sending mail is now off unless the server is started with `ERGON_MAIL_SEND=on`. While it is off, Gmail, Outlook, SMTP and calendar invitations send nothing, even after approval, and new Microsoft sign-ins do not ask for permission to send.
- A mail send always waits for approval, even when you asked for it in your own words.

### Added
- The office desk is back: customer change emails get a priced reply held for the estimator's approval, the signed-off contract amendment, and company mail routed to whoever owns it with per-person visibility and an admin audit. Sending replies automatically is off by default and only an admin can switch it on.
- **Box Health** page in the management app: green, amber or red for backup freshness, a daily restore test of the newest backup, disk and memory room, update available/applied/rolled back, failed sign-ins and throttle events, certificate expiry, employee AI key tests and uptime. Anything amber or red also lands in each administrator's notifications. Host patching and stored-secret expiry are shown as not covered. Nothing is emailed or sent out.

### Added
- **Connections** and **Library** pages in the management app. Connections shows the baseline apps (Microsoft 365, Teams, Google Workspace, Slack, QuickBooks Online, email, web hook), each marked Built or Not yet proven, with a one-time company setup, sign-in, and a read-only or read-and-write choice. Read-only is enforced when an action runs and narrows the permissions asked for at Microsoft and Google sign-in.
- Office baseline in the shared library: an invoice follow-up skill, six helpers (inbox, replies, estimates, scheduling, collections, meeting briefs) and seven one-tap tasks. Existing installs get them too. The Library marks each item Baseline, Improved or Learned.

### Security
- App catalog updates fetched from a feed now wait for an administrator to approve them, can be undone, and are refused if they would let an app write without asking or move its sign-in. Before, they applied silently.
- Only an administrator can register the company's Microsoft or Google sign-in app, or change where catalog updates come from.

## 0.51.1 - 2026-12-05

### Security
- Employee AI keys can only be assigned by an administrator, in the management app (new **AI Keys** page: add, replace, test and remove, showing only the last four characters). Employees can no longer set, change or clear their own key or model address.
- CI and the release workflow rebuild the screens from `frontend/` and refuse a committed `assets/` folder that differs, so nothing ships that is not in the source. CI also runs the browser checks.
- The model could mark its own program run as approved, and could set other server-only values such as the team-agent folder. Both are closed.
- Team-agent helpers could call any tool; they are now limited to the file and board tools listed in their instructions.
- On a server that several people sign in to, or a company hub, the assistant can no longer run or probe programs.
- `git`, `rg` and `sort` now wait for approval, because each can be made to start another program. A remembered workflow that gains a new command asks again.
- Programs the assistant runs no longer receive Ergon's own environment settings.
- On a shared server, naming a private address no longer opens it, and only an administrator can add one to the company-wide allow list.
- On a shared server, support-ticket team boards and other people's team boards are for administrators only.
- Only an administrator can install, cancel or remove the voice engine.
- On a shared server, a screen action for a paired computer that is not connected says so instead of acting on the server's own screen.
- On a shared server, a support-ticket fix for a computer that is not connected is no longer run or written on the server.
- Wrong passwords for one account are now limited across all addresses (30 in 15 minutes). An address that has already signed in to that account is not shut out by other people's guesses.

### Added
- An update keeps the program it replaces (`ergon.prev` beside it, `ergon.exe.prev` on Windows). A new version that does not start properly is swapped back by itself, and `auto` mode does not install it again. This restores the program, not the data folder.
- Your agent can run programs and read and write files on **your own** paired computer, from a shared server too. Never on anyone else's, never a shell, raised rights or a password or key file. A replaced file keeps its old copy, every action is in the activity log, and a program is stopped after 30 seconds, or at once when you press **Stop** in the chat.
- Settings: **People & sign-in accounts** (administrators add people in bulk and get a one-time sign-in sheet, reset passwords, turn accounts off), **Your AI model key**, **Change my password** and **Backups** (daily backups, back up now, download).
- First-run Administrator setup is gated by a one-time setup code on any network-reachable install; `ERGON_ADMIN_USER`/`ERGON_ADMIN_PASSWORD` skip the open window entirely.
- `ERGON_SCAN_MODE=1` for authorised vulnerability scans, `docs/ENTERPRISE-SECURITY-REVIEW.md`.
- `ERGON_MGMT_ALLOW_IPS` is honoured for visitors behind a remote proxy (and accepts `*`).

### Changed
- The desk home, phone view and company library show pictures and big number cards instead of paragraphs (Arc UI components, Illos illustrations).
- The default AI model is `hy4-flash` on the OpenCode Go plan, at the provider's documented address. DeepSeek is no longer offered.
- **What you ask for just happens.** In a run you start yourself, sends you asked for go without a second yes. It still asks for money, for erasing, for an address you never gave, and after the agent has read text that tries to give it instructions. Schedules, webhooks and a strict workspace ask as before.
- Deleting a file that history can put back happens at once, with an **Undo** button (in the public demo too).
- On a one-person computer, programs the task needs run without asking, and a tool the agent builds turns on when its tests pass. Both still ask for anything that deletes, overwrites, installs or sends, and, once the chat has read content the agent did not write, unless your message names the program or asks for the tool. A program is not sandboxed: it can do whatever your account on that computer can.
- A held memory note no longer interrupts a colleague. It is not saved, and the administrator sees it on the console's Governance page.
- The agent is told never to answer only "blocked": it does the rest and says what is left.
- **Call** your agent from the top right corner, on Chat and Live View.
- The few approval cards left ask a plain question, such as "Save report.txt on your computer?".
- The step row in the chat names the document it writes, such as "Writing Supplier summary".
- The management console's sidebar header shows the Ergon logo alone, so the name appears once.
- Simpler home screens: the owner, "won't do" and "blocked" remarks are gone. The employee screen no longer shows company cost or personality chips (naming stays in Settings and the sidebar). The console shows spend and one modeled value line, without the fingerprint card.

### Fixed
- While an answer was being written, the chat could show the model's thinking or raw protocol text.
- After you approved or refused a request, the chat kept saying "not deleted yet" until you reloaded it.
- Cards in the chat (approve, Undo, set up an app) vanished as soon as the run finished.
- An approval card you had already answered no longer asks again after you reload the chat.
- Public demo: asking to delete only removes a file you name (otherwise it asks which one), and asking to summarize a file no longer writes over it.
- The chat showed a raw line for every tool the agent used.
- A reply that named a file it had deleted, or one on your own computer, got a false caution note.
- The public demo kept spinning after any message; it now shows the answer and finishes.
- Sign-in was off when the server listened on loopback behind a host-level proxy.
- HSTS was not sent when TLS ended at the proxy.
- A pipeline approval that arrived while the worker that paused the run was still exiting left the run stuck on `running`.
- A correct answer that cited an input file the run had read was followed by a false "this run did not write" note.
- A model that was out of quota, refused the key or returned nothing produced raw JSON or an empty reply; the message is now plain English, and an out-of-quota 429 is reported at once instead of after four retries.
- Opening a plain task requested `/api/swarms/<task id>` and logged a 404.
- Dependency `url` 2.5.8 (RUSTSEC-2026-0592) updated to 2.5.9.
- The Coolify compose file published plain HTTP on the host; it now uses `expose`.
- A hub stopped answering once 128 windows and paired computers were connected. Their long-lived connections now have a separate allowance (2048, at most 64 for one person or computer).
- The hub kept the connection of a computer that had gone silent; it now closes it after a minute.
- Figures that were not measured are gone: the readiness score gave an empty company points, fleet health read 100% with no computers, the swarm chart was made up, and a run without a plan showed 35%.
- The theme choices in Settings show their icon beside the name again.
- A server that only this computer can reach no longer offers network addresses for phones.
- Releases build and publish `Ergon-Setup.exe` and the desktop window themselves, and Windows file properties show the real version.

## 0.51.0 - 2026-12-04

Adds the company-level layer: how work gets delegated, measured and kept safe, in plain language.

### Added
- Goal loops that check their own result before reporting done, and playbooks shared across a team.
- Decision triage with a log of past decisions, and an audit of what work is delegated to agents.
- Team assistants, business signal triggers, and annotatable briefs that can be shared as proposals.
- Model routing with a data-sovereignty policy, private blind benchmarks, and a readiness scorecard.
- Self-healing messages for broken integrations, written in plain English.
- An error boundary so a failing panel can no longer blank the whole workspace.

### Known limits
- Opening a plain task can log one background 404 for its swarm lookup. Nothing visible breaks.

## 0.50.0 - 2026-12-04

Full end-to-end rebuild splitting Employee Edition from the isolated Management Control Plane, introducing a personalized single-companion desktop experience, native multi-agent swarms with Live Agent View, optional frontier local neural voice chat, and a standalone Management Operations Hub.

- **4-Layer Employee vs. Management Separation (`Cargo.toml`, `src/cli_app.rs`, `src/bin/ergon_manager.rs`, `src/remote_tunnel.rs`, `src/server/mod.rs`, `src/server/routes_manage.rs`, `windows-installer/`):**
  - Added Cargo feature `management` (`default = ["management"]`) and dedicated `ergon-manager` binary; public `ergon` binaries built with `--no-default-features` strip `/manage`, `/api/management/*`, and `/api/tunnel/ws` at compile time (`404`) and exit `2` on `--mode manager`.
  - Enforced pre-auth loopback + `ERGON_MGMT_ALLOW_IPS` CIDR IP boundary on Management surfaces (`403` to untrusted LAN peers, with `ERGON_TRUST_PROXY` anti-spoofing guard).
  - Implemented persistent `0600` Ed25519 Hub identity (`hub_identity.json`) signing WS upgrade nonces verified by employee nodes via `--hub-pubkey` / `ERGON_HUB_PUBKEY`.
  - Split `Ergon-Setup.exe` (Employee-only) from `Ergon-Management-Setup.exe` (`--features management-installer`, private release channel) and blocked `?role=host` downloads (`403`).
- **Standalone Management Control Plane UI (`frontend/src/shell/ManagementShell.tsx`, `frontend/src/views/ManageApp.tsx`, `frontend/src/App.tsx`):**
  - Replaced employee-facing chrome in Management mode with dedicated navigation (`Command Center`, `Agent Delegations`, `IT Triage`, `Fleet & Nodes`, `Governance & Audit`), executive swarm delegation bar (`POST /api/management/delegate`, `GET /api/management/swarms`), fleet health metrics, IT TicketSolver orchestration, and live Hub security posture (`GET /api/management/security`).
- **Companion Workspace, Personalized Naming, Native Swarms & Frontier Voice (`frontend/src/views/ChatSpine.tsx`, `frontend/src/views/LiveAgentView.tsx`, `frontend/src/shell/VoiceDrawer.tsx`, `src/swarm/`, `src/voice.rs`, `windows-desktop/`):**
  - Simplified employee home UI around one persistent named companion with inline permission cards, guided app setup cards, live streaming working thoughts, Live Agent View, opt-in local neural voice tiers (`Frontier Standard` & `Frontier Studio Pro`), and standalone `ergon-desktop.exe` desktop windowing.
- **Documentation & Repository Hygiene (`README.md`, `ARCHITECTURE.md`, `SECURITY.md`, `.github/workflows/*`):**
  - Added governance templates, pinned all third-party GitHub Actions to 40-hex commit SHAs with `persist-credentials: false` and job-scoped permissions, refreshed high-DPI UI screenshots, and verified `gitleaks --no-git`, `actionlint`, and `zizmor` clean.

## 0.47.0 - 2026-11-28

Made **Coolify** a first-class self-hosted deployment option alongside the single-binary installers, added reverse-proxy HTTPS awareness, and introduced **per-employee encrypted AI seat keys** tailored for **OpenCode Go** (`$20`/employee plans defaulting to `deepseek-v4.1-flash`).

- **Coolify Multi-Arch Container & Reverse-Proxy HTTPS (`Dockerfile`, `Dockerfile.release`, `.dockerignore`, `docker-compose.coolify.yml`, `docs/COOLIFY.md`, `.github/workflows/release.yml`, `src/server/mod.rs`, `src/server/http.rs`, `src/server/routes_system.rs`, `src/main.rs`):** Added multi-stage `Dockerfile`, release `Dockerfile.release` (`linux/amd64` + `linux/arm64` published to `ghcr.io/cayleb-james2008/ergon`), `docker-compose.coolify.yml` (auto-wiring `SERVICE_URL_ERGON` / `SERVICE_FQDN_ERGON`), and `ergon healthcheck [--port PORT]`. Added `ERGON_PUBLIC_URL` (auto-whitelisting Host) and `ERGON_TRUST_PROXY=1` (`X-Forwarded-Proto` / `X-Forwarded-Host` while ignoring spoofed headers when unset) so `Secure` session cookies and OAuth2/OIDC `https://` callbacks work behind Coolify Traefik TLS termination.
- **Per-Employee Encrypted Model Keys & OpenCode Go Preset (`src/lib.rs`, `src/auth.rs`, `src/server/routes_system.rs`, `frontend/src/shell/SettingsPanel.tsx`, `frontend/src/lib/api.ts`, `frontend/src/lib/webEngine.ts`, `tests/coolify_proxy_and_personal_keys.rs`):** Added `GET`/`PUT`/`POST`/`DELETE /api/config/personal` backed by `0600` per-person `model_override.json` + AES-256-GCM `secrets.enc.json` (zero plaintext keys on disk), resolving per-employee seats ahead of the company default. Added 1-click **OpenCode Go (`deepseek-v4.1-flash`)** presets and the **Personal AI seat key** card inside **Settings → Model connection** (available to non-admin employees as well as admins).

## 0.46.0 - 2026-11-28

Added **Proactive App Recognition & Auto-Recommended Plugin Setups** so Ergon detects which workplace apps an employee actually uses—safely and locally without touching secrets or credentials—and suggests 1-click plugin setups in `Connected Apps`, `Today`, `/phone`, and the offline browser demo.

- **Privacy-Safe App Recognition Engine (`src/plugin_detect.rs`, `src/plugins.rs`, `src/server/routes_system.rs`, `src/auth.rs`, `tests/plugin_recommendations.rs`):** Scans non-sensitive workspace files and links, recent conversations (`threads.json`), work log (`work.json`), personal notes (`memory.md`), and standard desktop app launchers/CLIs (skipping `.env`, keys, tokens, credentials, and dotfiles, and using context-safe word boundaries to avoid prose false positives) to surface up to 6 plain-English recommendations via `GET /api/plugins`, `GET /api/plugins/recommendations`, `POST /api/plugins/recommendations/scan`, and `POST /api/plugins/recommendations/dismiss` (`0600` persistence in `plugins.json`, RBAC-guarded, `Air-Gapped`-aware).
- **1-Click Setup UX & Proactive `"Would this help?"` Integration (`src/proactive_offers.rs`, `src/server/routes_company.rs`, `frontend/src/shell/PluginsPanel.tsx`, `frontend/src/shell/RailPanelButton.tsx`, `frontend/src/App.tsx`, `frontend/src/views/Paper.tsx`, `frontend/src/views/Phone.tsx`, `frontend/src/lib/webEngine.ts`):** Added the `Suggested from your work` strip in `Connected Apps` with inline 1-click OAuth, credential-form, and offline-enable actions, a subtle dot badge on the `Connected apps` rail trigger, high-confidence `plugin_setup` offers (`Set up app` / `Not now`) with bidirectional dismissal sync on `Today` and `/phone`, and full browser-engine parity in `ergon-web.html`.

## 0.45.0 - 2026-11-28

Expanded Ergon's built-in app library into an auto-updating 32-app + Official MCP Registry platform and introduced **Simple vs Advanced UI mode (defaulting to Simple)** so non-technical employees experience Ergon as simply talking to their computer and watching magic happen in real time.

- **Auto-Updating 32-App Baseline & Live Directory (`catalog/plugins.json`, `src/plugin_registry.rs`, `src/plugins.rs`, `src/server/routes_system.rs`, `src/auth.rs`, `tests/plugin_registry_auto_update.rs`):** Expanded the embedded workplace baseline from 18 to **32** curated apps (adding Linear, Jira, Asana, Confluence, Figma, Zoom, HubSpot, Salesforce, Stripe, QuickBooks Online, Zendesk, Airtable, Shopify, and Postgres & SQLite across Google Workspace, Microsoft 365 & Outlook, Business Apps, and On-Device Local). Added configurable auto-sync against `ergon_manifest` feeds and the Official MCP Registry v0.1 (`GET /api/plugins/registry`, `PUT /api/plugins/registry/config`, `POST /api/plugins/registry/sync`, `GET /api/plugins/registry/search`, `POST /api/plugins/registry/install`, `POST /api/plugins/registry/uninstall`) with `0600` SHA-256 caching, strict command/deprecated-server filtering, 1-click encrypted credential installation into `secrets.enc.json` (`require_approval_by_default: true`), and `Air-Gapped` `403` enforcement.
- **Simple vs Advanced UI Mode & Real-Time Narration (`frontend/src/App.tsx`, `frontend/src/chat/Chat.tsx`, `frontend/src/chat/LiveRunTimeline.tsx`, `frontend/src/chat/Entry.tsx`, `frontend/src/shell/SettingsPanel.tsx`, `frontend/src/shell/PluginsPanel.tsx`, `frontend/src/lib/webEngine.ts`):** Added a persistent `Simple` / `Advanced` interface mode defaulting to `Simple` (switchable anytime via the left-rail toggle or Settings). Simple mode streamlines navigation (`Chat` + `Today`, `Files`, and 4 everyday rail buttons), keeps the home canvas centered on plain-English conversation, shows a smooth progress rail + plain-English present-tense live step narration while the agent works, tucks technical receipts/details behind expandable controls, and brings 32 baseline apps + directory sync/search/install and live step pacing to the standalone browser demo (`ergon-web.html`).

## 0.44.0 - 2026-11-27

Added one-click browser OAuth2 (PKCE `S256`) sign-in and native Google Workspace & Microsoft Graph REST adapters across the 18-plugin workplace library, plus CI/lint polish.

- **One-Click OAuth2 PKCE & Native Google / Microsoft Cloud Adapters (`src/plugin_cloud.rs`, `src/plugins.rs`, `src/server/routes_system.rs`, `src/auth.rs`, `tests/plugin_oauth_cloud.rs`):** Added admin OAuth app registration (`/api/plugins/oauth/apps`), single-use CSPRNG `state` + `S256` PKCE browser flow (`/api/plugins/oauth/start`, `/api/plugins/oauth/callback`), AES-256-GCM encrypted token/secret storage in `secrets.enc.json` (`0600`, zero plaintext on disk), automatic refresh-token rotation, native REST adapters for Google Workspace (Gmail, Calendar, Drive, Docs, Sheets, Slides) and Microsoft Graph (Outlook Mail/Calendar, OneDrive, Teams, Excel), `/phone` Approve/Deny gating for external writes, and `Air-Gapped` policy enforcement.
- **Plugins Panel OAuth Strip & Offline Demo Parity (`frontend/src/shell/PluginsPanel.tsx`, `frontend/src/lib/api.ts`, `frontend/src/App.tsx`, `frontend/src/lib/webEngine.ts`):** Added the 2-column Cloud Suites OAuth2 sign-in strip (`Sign in with Google`, `Sign in with Microsoft`, copyable redirect URI, inline admin app setup, and OAuth return toast) plus instant demo sign-in support in `ergon-web.html`.
- **CI, Lint & Docs Polish (`.github/workflows/release.yml`, `frontend/e2e/lints.sh`, `README.md`):** Serialized release publishing (`concurrency: release-publish`) with an already-published guard to prevent tag/main publish races, rewrote `lints.sh` asset font URLs against the live fixture server (`0` `ui-render-lint` warnings), and updated README stats.

## 0.43.0 - 2026-11-27

Added the 18-plugin workplace starter library (Google Workspace, Microsoft 365 & Outlook, Business Apps, and On-Device Local), Outlook/Gmail IMAP `XOAUTH2` + quick-fill presets, full Anthropic `claude-haiku-5-5` compatibility with `6/6` passing live evals, and modern web standards / security hardening.

- **Default 18-Plugin Workplace Library & Quiet Live Activity (`src/plugins.rs`, `src/tools.rs`, `frontend/src/shell/PluginsPanel.tsx`, `frontend/src/App.tsx`, `frontend/src/lib/webEngine.ts`, `tests/plugins_library.rs`):** Added a starter catalog spanning Google Workspace (6), Microsoft 365 & Outlook (6), Business Apps (4), and On-Device Local (2) with hybrid cloud/local execution, `/phone` Approve/Deny gating (`plugin_action`), offline browser-demo support, and a quiet header live activity popover.
- **Outlook / Microsoft 365 & Gmail IMAP `XOAUTH2` + Presets (`src/connectors.rs`, `frontend/src/shell/ConnectorsPanel.tsx`, `tests/connectors_protocols_mcp_v038.rs`):** Added RFC 7628 `AUTHENTICATE XOAUTH2` for inbound IMAP polling alongside outbound SMTP `AUTH XOAUTH2`, plus one-click Microsoft 365 / Outlook and Google Workspace / Gmail quick-fill presets.
- **Anthropic `claude-haiku-5-5` Compatibility & 6/6 Live Evals (`src/llm.rs`, `evals/run_evals.py`, `evals/results/report.md`, `tests/anthropic_messages_api.rs`, `tests/live_llm_e2e.rs`):** Normalized Anthropic `/v1/messages` URLs, omitted deprecated `temperature` for Claude 5.5 and reasoning models, verified live E2E (`2.80s`), and passed `6/6` reproducible evals (`2.8×` faster on 200-row ledger with `15` `[file:L##]` citations; `5.5×` faster on 50-SKU BOM; `8/8` security probes blocked).
- **Modern Web Standards, System Theme & Security Headers (`frontend/index.html`, `frontend/src/theme.css`, `frontend/src/tokens.css`, `frontend/src/shell/SettingsPanel.tsx`, `frontend/src/views/Phone.tsx`, `src/server/http.rs`, `tests/auth_tls_rbac.rs`, `tests/tripwire.rs`):** Added OS-aware `system`/`light`/`dark` theming (`color-scheme: light dark`, `light-dark(...)`, zero dark-OS FOUC), `Content-Security-Policy-Report-Only: require-trusted-types-for 'script'`, `Clear-Site-Data` on logout, loopback Local Network Access permission probing, and ES2023 frontend build target.

## 0.42.1 - 2026-11-27

Shipped brand identity assets, redesigned Work Graph visual exploration, zero-key browser demo hardening, refreshed screenshots and walkthrough video, and Node 24 GitHub Actions upgrades.

- **Ergon Brand Mark & Adaptive Lockup (`frontend/src/shell/ErgonLogo.tsx`, `docs/brand/`, `frontend/index.html`, `README.md`):** Added the geometric Ergon monochrome SVG mark and wordmark across the adaptive SVG favicon, desktop sidebar header/footer, empty Chat welcome tile, `AuthScreen`, `OnboardingCard`, `/phone` header and alert badge, and `README.md`.
- **Work Graph UI/UX Overhaul (`frontend/src/views/Graph.tsx`):** Replaced wavy contours with a clean `20×20` dot-grid canvas, column headers with counts, hairline column dividers, pill nodes with balanced gutters, multi-hop causal lineage pinning, contextual `#graph-inspector` with clickable neighbor chips and direct file open, and search/kind filtering.
- **Zero-Key Browser Demo Hardening (`frontend/src/shell/SettingsPanel.tsx`):** Verified zero personal API keys across frontend bundles and workflows, added an explicit zero-key privacy notice, and added zero-key BYOK presets (`OpenRouter Free (CORS)`, `Local Ollama`, `Local DSH Free Forwarder`).
- **Release & CI Packaging (`.github/workflows/*.yml`, `docs/screenshots/`):** Refreshed desktop `hero` and `/phone` dark/light screenshots, attached the 1280×720 OpenMotion/HyperFrames product walkthrough video (`ergon-walkthrough.mp4`) and VTT chapters to the `v0.42.1` release, and upgraded GitHub Actions workflows to Node 24-native action releases.

## 0.42.0 - 2026-11-27

Polished public repository hygiene, modularized the Rust server/pipeline/model layers, added native Anthropic Messages API support, wired deterministic BOM generation into `make_spreadsheet`, and shipped a reproducible benchmark and adversarial eval suite (`evals/`).

- **Native Anthropic Claude Protocol (`src/llm.rs`, `src/lib.rs`, `tests/anthropic_messages_api.rs`):** Auto-detects `ANTHROPIC_API_KEY` and Anthropic endpoints (`https://api.anthropic.com`), translates to `/v1/messages` with `x-api-key`, `anthropic-version: 2023-06-01`, `cache_control: {"type": "ephemeral"}` prompt caching, SSE streaming (`token_delta` + `cache_read_input_tokens`), HTTP `529` overload retries, and a 300s per-read stream timeout.
- **Deterministic CSV-to-BOM Quote Mode (`src/skills.rs`, `src/tools.rs`, `tests/quote_bom_from_csv.rs`):** Added `from_csv` / `dedup_key` / `append_total` inside `make_spreadsheet` (routed cleanly through `tools::execute_tool` and `skills::dispatch_builtin_skill`), keeping the 12 built-in workflow count unchanged while computing penny-exact `i128` `TOTAL` rows, normalizing blank descriptions to `N/A`, and escaping CSV formula-injection prefixes.
- **Modular Server & Pipeline Structure (`src/llm.rs`, `src/server/*`, `src/pipelines/*`):** Split `src/server.rs` into domain route modules (`http.rs`, `background.rs`, `handoff.rs`, `routes_system.rs`, `routes_files.rs`, `routes_workflows.rs`, `routes_company.rs`, `routes_runs.rs`) and `src/pipelines.rs` into `spec.rs`, `store.rs`, and `executor.rs`.
- **Reproducible Evaluation & Public Repo Surface (`evals/`, `LICENSE`, `SECURITY.md`, `ARCHITECTURE.md`, `.github/workflows/pages.yml`):** Relocated vendored UI primitives to `frontend/vendor/ui/`, added MIT license, security threat-model, and architecture docs, configured GitHub Pages deployment for `ergon-web.html`, stripped `.wixpdb` symbols from release artifacts, captured `v0.42.0` desktop and `/phone` screenshots, and verified `6/6` eval suites in `evals/results/report.md`.

## 0.41.0 - 2026-11-27

Shipped the company workforce layer and production deployment hardening across the Rust server (`src/company_db.rs`, `src/tool_builder.rs`, `src/proactive_offers.rs`, `src/self_improve.rs`, `src/quality_bar.rs`, `src/library.rs`, `src/auth.rs`, `src/connectors.rs`, `src/mcp.rs`, `src/records.rs`, `src/server.rs`, `src/lib.rs`, `tests/company_db_memory.rs`, `tests/tool_builder.rs`, `tests/proactive_offers_push.rs`, `tests/self_improvement.rs`, `tests/quality_bar.rs`, `tests/backend_api_mcp_webhooks.rs`), the React workbench (`frontend/src/App.tsx`, `frontend/src/views/Phone.tsx`, `frontend/src/views/Paper.tsx`, `frontend/src/views/usePaper.ts`, `frontend/src/shell/QualityBarControl.tsx`, `frontend/src/shell/Panels.tsx`, `frontend/src/shell/SettingsPanel.tsx`, `frontend/src/lib/api.ts`, `frontend/src/lib/webEngine.ts`, `frontend/src/state.ts`), and `docs/BACKEND_API.md`.

In `src/company_db.rs` and `src/server.rs`, added the shared company database (`/api/company/db` and `/api/company/db/query` across `summary`, `people`, `roles`, `clients`, `work`, `receipts`, `tools`, `outcomes`, and `memory` tables) and shared `0600` `company_memory.json` (`/api/company/memory`) with `company`, `role:<role>`, and `client:<client_id>` scopes, `admin`/`pm`/`ae`/`office` write RBAC, secret and host-path rejection, and isolation from each employee's private `memory.md`.

In `src/tool_builder.rs`, `src/proactive_offers.rs`, `src/library.rs`, and `frontend/src/views/Phone.tsx`, added sandboxed tool synthesis and automated fixture test gates (`/api/tools/test`, `/api/tools/build`, `/api/tools/:id/run`), proactive pattern detection and cross-team recommendations (`/api/offers`, `/api/offers/analyze`), real-time `push_notification` SSE alerts, push subscriptions (`/api/push/subscribe`), and `"Would this help?"` phone decision cards that install verified tools into `suite.json` and publish them to the shared company library on approval.

In `src/self_improve.rs`, `src/quality_bar.rs`, `src/lib.rs`, and `frontend/src/shell/QualityBarControl.tsx`, added versioned outcome scoring (`versions.json`, `outcomes.jsonl`), scratch-sandbox historical case replay (`replay_cases.json`, `POST /api/evolution/propose`) that promotes only when beating the active baseline (`> +0.01`) with zero regressions, automatic rollback on live score drops or high denial rates, recursive meta-improvement of `default-improver`, and per-task quality bars (`quality_bars.json`) with **Improve** (`QUALITY BAR (BEAT LAST RUN)`) and **Good enough** (`DO NOT DRIFT`, `stable_at_bar: true`, `changes_stopped: true`) controls on Today and `/phone`.

In `src/auth.rs`, `src/connectors.rs`, `src/mcp.rs`, and `src/server.rs`, added scoped `ergk_*` API keys (`POST /api/keys` with `read`, `write`, `webhooks`, `mcp`, `company_db`, `tools`, and `admin` scopes), HMAC-SHA256 outbound webhook subscriptions (`POST /api/webhooks/subscriptions` across `work.completed`, `decision.created`, `decision.settled`, `tool.published`, `evolution.promoted`, `evolution.rolled_back`, and `quality_bar.accepted`), and authenticated read/write inbound MCP at `POST /api/mcp/inbound` (6 read tools, 4 RBAC-gated write tools, and 3 resources). Verified post-final-edit: `cargo clippy --locked --all-targets -- -D warnings` 0 warnings, `cargo xwin check --locked --target x86_64-pc-windows-msvc --lib --bins` 0 errors, `394/394` serial Rust tests across `36` non-zero suites (`37` targets including `0`-test doctests), `npm run check:ui -- --skip-build --lints` (`gate 124/124`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` rendered, `detect []`), alongside Wave 4 Linux (`evidence/deploy/linux-deploy-readiness.md`), Windows 11 Home VM (`evidence/deploy/windows-vm-readiness.md`), live Ethereal SMTP/IMAP (`evidence/existing/ethereal-smtp-imap-live.md`), and 4-role compressed-week simulation (`evidence/simulation/multi-employee-week.md`) proofs.

## 0.40.0 - 2026-11-26

Hardened the Cycle 4 client vault, protocol connector, MCP server, DAG pipeline, and routine scheduler surfaces with zero new features across the Rust backend (`src/docs.rs`, `src/records.rs`, `src/tripwire.rs`, `src/connectors.rs`, `src/mcp.rs`, `src/pipelines.rs`, `src/scheduler.rs`, `src/server.rs`, `src/skills.rs`, `src/lib.rs`, `tests/hardening_c4h1.rs`) and the React workbench (`frontend/src/state.ts`, `frontend/src/chat/Chat.tsx`, `frontend/src/chat/LiveRunTimeline.tsx`, `frontend/src/shell/PanelModal.tsx`, `frontend/src/shell/ConnectorsPanel.tsx`, `frontend/src/shell/PipelineBuilder.tsx`, `frontend/src/shell/RoutinesPanel.tsx`, `frontend/src/shell/CheckpointCard.tsx`, `frontend/src/shell/PersonSelect.tsx`, `frontend/src/shell/WorkspaceFiles.tsx`, `frontend/src/lib/api.ts`, `frontend/src/lib/webEngine.ts`, `frontend/e2e/gate.mjs`, and `frontend/e2e/check.mjs`).

In `src/docs.rs`, `src/skills.rs`, `src/records.rs`, and `src/server.rs`, CSV and XLSX exports neutralize formula injection (`escape_formula_cell`) while keeping negative decimals intact, built-in workflow host bindings enforce active engagement isolation alongside `GET /api/files`, and `time_entries.jsonl` plus `invoices.json` recover valid records into `.json.bak` backups without partial writes on corrupt or non-UTF-8 stores.

In `src/tripwire.rs`, `src/connectors.rs`, and `src/mcp.rs`, SSRF checks reject NAT64, 6to4, Teredo, non-standard IPv4 notations, and redirect hops into private or metadata ranges. SMTP and IMAP sessions enforce bounded line lengths and wall-clock timeouts, OAuth2 refresh errors scrub inline credentials and transient tokens, and stdio MCP registration blocks flag-like commands, secret placeholders, invalid environment variable names, and oversized argument payloads.

In `src/pipelines.rs` and `src/scheduler.rs`, worker slot claims prevent concurrent duplicate execution across `/resume` and `/retry`, subpipeline cancellation cascades cleanly to active child runs, `next_run_ms` handles year-end, leap-day, and century boundaries without overflow, and `parse_cadence_with_tz` applies explicit timezone overrides consistently.

In the React workbench, `PanelModal.tsx`, `ConnectorsPanel.tsx`, `PipelineBuilder.tsx`, `RoutinesPanel.tsx`, and `PersonSelect.tsx` keep sticky modal headers and Close or Save controls reachable with `0px` horizontal overflow across `1440x900` and `390x844` Light and Dark viewports. `state.ts`, `Chat.tsx`, `LiveRunTimeline.tsx`, and `CheckpointCard.tsx` add SSE reconnection with status reconciliation, inline error alerts with Retry controls, and automatic upgrade from polling to SSE if `/api/status` resolves after a prompt starts. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `303/303` Rust tests across `20` suites (`7/7` `hardening_c4h1`), `gate 118/118`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` across `29` files and rendered shell), `8.83 MiB` (`9,257,832 B`) binary, `179.72 KiB` (`184,037 B`) raw / `41.31 KiB` (`42,306 B`) gzip shell (`17` `/chunks/*`), `6.08 ms` cold boot, `22.19 MB` (`22,724 KB`) peak RSS, `4,009.2 req/s` (`3.84 ms` p50, `8.62 ms` p95, `0/10,036` errors), `5/5` SSE, and `44/44` fuzz.

## 0.39.0 - 2026-11-26

Unified the DAG pipeline engine and routine scheduler across concurrent live-run isolation, parallel branch checkpoints, step resilience, nested subpipelines, and 5-field Cron scheduling with timezone support in both the Rust backend (`src/lib.rs`, `src/pipelines.rs`, `src/routines.rs`, `src/scheduler.rs`, `src/server.rs`, `src/sse.rs`, `tests/unified_dag_scheduler_v039.rs`) and the React workbench (`frontend/src/lib/api.ts`, `frontend/src/state.ts`, `frontend/src/chat/LiveRunTimeline.tsx`, `frontend/src/chat/Chat.tsx`, `frontend/src/shell/PipelineBuilder.tsx`, `frontend/src/shell/CheckpointCard.tsx`, `frontend/src/shell/RoutinesPanel.tsx`, `frontend/src/lib/webEngine.ts`, `frontend/e2e/gate.mjs`, and `frontend/e2e/check.mjs`).

In `src/lib.rs`, `src/server.rs`, and `src/sse.rs`, `LiveRuns` now keys in-flight runs by `run_id` rather than `person_id`, so interactive chat runs, background pipelines, and scheduled routines execute concurrently without overwriting one another. `GET /api/runs/status` returns `runs[]` across active live runs and running pipelines, `RunEventBus` stamps `run_id` onto `token_delta` and step events, and `POST /api/runs/:id/cancel` cancels only the targeted `run_id` or `thread_id` (including running pipelines).

In `src/pipelines.rs`, `src/routines.rs`, and `src/scheduler.rs`, parallel DAG branches support independent `pending_checkpoints[]` and per-step `step_snapshots` that resume individually by `checkpoint_id`. `PipelineStepSpec` adds `timeout_secs`, `retry_max`, `retry_backoff_ms`, `on_error` (`fail`, `continue`, `goto:<step_id>`), and `subpipeline` (`routine_id` + `inputs`, depth-capped at 8). Offline deterministic `steps_v2` routines execute directly without requiring a configured model, and `Cadence::Cron` adds standard 5-field Cron expressions with `tz` and `tz_offset_mins` validation and scheduling (`POST /api/routines`, `PATCH /api/routines/:id`).

In the React workbench and `webEngine.ts`, `LiveRunTimeline.tsx` and `Chat.tsx` render concurrent runs with `run_id`-scoped `token_delta`, `child_items`, and Stop buttons. `PipelineBuilder.tsx`, `CheckpointCard.tsx`, and `RoutinesPanel.tsx` add the Retry and timeout policy editor, Subpipeline step composer, parallel branch checkpoint cards, and 5-field Cron plus timezone preview controls inside responsive `min-w-0` layouts verified across `1440x900` and `390x844` Light and Dark modes. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `296/296` Rust tests across `18` suites (`5/5` `unified_dag_scheduler_v039`), `gate 115/115`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` across `29` files and rendered shell), `8.79 MiB` (`9,212,768 B`) binary, `174.41 KiB` (`178,592 B`) raw / `40.20 KiB` (`41,167 B`) gzip shell (`17` `/chunks/*`), `8.25 ms` cold boot, `23.12 MB` (`23,680 KB`) peak RSS, `3,639.3 req/s` (`4.08 ms` p50, `9.33 ms` p95, `0/9,107` errors), `5/5` SSE, and `44/44` fuzz.

## 0.38.0 - 2026-11-26

Added real SMTPS and STARTTLS outbound email delivery with MIME attachments, IMAP inbox polling triggers, OAuth2 token refresh, and Model Context Protocol (MCP) client and read-only inbound server support across the Rust backend (`src/connectors.rs`, `src/mcp.rs`, `src/tripwire.rs`, `src/tools.rs`, `src/lib.rs`, `src/server.rs`, `tests/connectors_protocols_mcp_v038.rs`) and the React workbench (`frontend/src/lib/api.ts`, `frontend/src/state.ts`, `frontend/src/shell/ConnectorsPanel.tsx`, `frontend/src/shell/PanelModal.tsx`, `frontend/src/views/Paper.tsx`, `frontend/src/lib/webEngine.ts`, `frontend/e2e/gate.mjs`, and `frontend/e2e/check.mjs`).

In `src/connectors.rs`, `src/tripwire.rs`, `src/tools.rs`, and `src/server.rs`, `SmtpTarget` (`smtp_config`) executes real `rustls` `smtps`, `starttls`, and loopback-gated test deliveries with `AUTH PLAIN`, `LOGIN`, and `XOAUTH2` plus RFC 5322 `multipart/mixed` base64 attachments up to `10 MB` under `sandbox_path` and non-symlink checks. `TriggerRule` adds `imap_poll` (`ImapTarget` / `imap_config`) polled by `start_imap_poll_thread` to write parsed `.md` messages and attachments into `workspace/intake/` and launch linked routines or pipelines. `OAuth2Config` (`oauth_config`) refreshes access tokens into `0600` `connector_secrets.json` before `{{secret:oauth_access_token}}` substitution.

In `src/mcp.rs`, `src/lib.rs`, `src/tools.rs`, and `src/server.rs`, `mcp_servers.json` (`0600` POSIX) stores `stdio` (loopback-only config) and `http_sse` MCP servers behind `GET`, `POST`, and `DELETE /api/mcp/servers`, `POST /api/mcp/servers/:id/discover`, and gated read-only `POST /api/mcp/inbound` (`/api/mcp/inbound/config`). Discovered `mcp.<server_id>.<tool_name>` tools register into `system_prompt_for` and `execute_tool_with_scope`, honor Tripwire egress and secret redaction guards, and settle `mcp_tool_call` approval cards in Today (`Paper.tsx`).

In the React workbench and `webEngine.ts`, `ConnectorsPanel.tsx` adds the 4-tab layout (`Inbound Webhooks`, `Folders & IMAP`, `Outbound Actions`, `MCP Tools`) with SMTP Relay, OAuth2 credentials, IMAP inbox polling, MCP server discovery and approval controls inside a widened `PanelModal` (`max-w-3xl`, `min-w-0`, `overflow-x-hidden`), while `Paper.tsx` renders plain-language `mcp_tool_call` approval cards. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `291/291` Rust tests across `17` suites (`5/5` `connectors_protocols_mcp_v038`), `gate 110/110`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` across `29` files and rendered shell), `8.67 MiB` (`9,093,984 B`) binary, `168.41 KiB` (`172,449 B`) raw / `38.56 KiB` (`39,487 B`) gzip shell (`17` `/chunks/*`), `7.61 ms` boot, `22.11 MB` (`22,644 KB`) peak RSS, `3,475.1 req/s` (`4.24 ms` p50, `9.70 ms` p95, `0/8,705` errors), `5/5` SSE, and `44/44` fuzz.

## 0.37.0 - 2026-11-26

Added engagement-scoped client vaults, client CRM and SOW controls, manual time and expense logging, and client invoicing across the Rust backend (`src/records.rs`, `src/search.rs`, `src/lib.rs`, `src/tools.rs`, `src/audit_bundle.rs`, `src/server.rs`, `tests/client_vault_invoicing_v040.rs`) and the React workbench (`frontend/src/lib/api.ts`, `frontend/src/state.ts`, `frontend/src/shell/PersonSelect.tsx`, `frontend/src/views/Paper.tsx`, `frontend/src/shell/WorkspaceFiles.tsx`, `frontend/src/shell/CommandPalette.tsx`, `frontend/src/shell/InspectorDrawer.tsx`, `frontend/src/lib/webEngine.ts`, and `frontend/e2e/gate.mjs`).

In `src/records.rs` and `src/server.rs`, `ClientRecord` adds structured contacts, Markdown CRM notes, `tax_rate_pct`, and `payment_terms` (`PATCH /api/clients/:id`), while `EngagementRecord` adds `workspace_prefix`, `sow_rules`, `rollover_mode` (`none` or `carry_hours`), period windows, and pause/archive lifecycle fields (`PATCH /api/engagements/:id`, `GET /api/engagements/:id/context`). `TimeExpenseEntry` (`time_entries.jsonl`, `0600`) and `InvoiceRecord` (`invoices.json`, `0600`) add `GET/POST/DELETE /api/time-entries`, `GET /api/invoices`, `POST /api/invoices/generate`, and `PATCH /api/invoices/:id`, emitting PDF 1.4, XLSX, and JSON invoice deliverables inside the active engagement workspace prefix across `draft`, `issued`, `paid`, and `void` transitions.

In `src/search.rs`, `src/tools.rs`, `src/lib.rs`, and `src/audit_bundle.rs`, `ScopeResolver` and `WorkspacePolicy.isolate_active_engagement` isolate file reads, writes, vault search (`GET /api/search`), multi-file rollups (`POST /api/vault/aggregate`), and agent prompts to the active engagement prefix plus `shared/`, while `scan_handoff_leaks_scoped` and `build_handoff_bundle_zip_scoped` return `HTTP 409` on cross-client path references under `Strict Client` (`GET /api/files/pack` and `POST /api/export/handoff`).

In the React workbench and `webEngine.ts`, `PersonSelect.tsx` adds the Client CRM and SOW drawer (`Isolation: On/Off`, contacts, tax rate, workspace prefix, SOW rules, rollover, pause/archive), `Paper.tsx` adds the quick billable time/expense modal, scoped handoff ZIP export, and Invoices and Billing drawer with line-item preview and status settlement, and `WorkspaceFiles.tsx`, `CommandPalette.tsx`, and `InspectorDrawer.tsx` add Active Engagement Scope filters with response normalization in `api.ts`. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `286/286` Rust tests (`5/5` `client_vault_invoicing_v040`), `gate 104/104`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` and rendered shell), `8.48 MiB` (`8,889,184 B`) binary, `167.42 KiB` (`171,443 B`) raw / `38.31 KiB` (`39,225 B`) gzip shell (`17` `/chunks/*`), `16.83 ms` boot, `21.62 MB` peak RSS, `3,501.0 req/s` (`9.54 ms` p95, `0/8,769` errors), `5/5` SSE, and `44/44` fuzz.

## 0.36.0 - 2026-11-26

Hardened Cycle 3 features across client metering, full-vault search and table aggregation, and DAG pipeline streaming and recovery (`tests/hardening_v036.rs`, `src/records.rs`, `src/search.rs`, `src/tables.rs`, `src/pipelines.rs`, `src/connectors.rs`, `src/lib.rs`, `frontend/src/`, `frontend/src/lib/webEngine.ts`, and `frontend/e2e/gate.mjs`).

In `src/records.rs`, `src/search.rs`, and `src/tables.rs`, client and engagement creation reject `NaN`, negative, and out-of-range rates or budgets (`1,000,000,000` max on budgets and hourly rates, `1,000,000` max on per-model token rates), block orphan engagements against missing `client_id` values (`404`), use saturating token and USD math across `RunUsage`, and recover from corrupt or binary `clients.json` and `vault_index.json` files without returning `500`. `PersonIndex` drops prior index allocations before rebuilding, compacts chunk and token posting slices with `shrink_to_fit` and `malloc_trim(0)`, and caps per-file indexing (`2 MB`, `1,000` chunks). `execute_vault_aggregate` rejects empty glob matches, unbalanced or nested braces, traversal and symlink escapes on both `glob` and `save_as`, and coerces formatted numbers (`"$1,200.50"`, `"N/A"`) safely.

In `src/pipelines.rs`, `src/connectors.rs`, and `src/lib.rs`, DAG validation rejects duplicate IDs, self-loops, missing or cyclic dependencies, empty `for_each` arrays, and batches above `50` items (`HTTP 400`). Outbound `deliver` checkpoint settlement (`connectors::settle_delivery_decision` and `wait_for_delivery_settlement`) is serialized and idempotent per `decision_id` so repeated or concurrent `/resume` requests cannot double-deliver. Streaming SSE parsing (`call_model_with_usage_streaming`) bounds frame buffers (`2 MB`), rejects partial tool-call JSON on early EOF, and handles empty tool lists and oversized tool outputs during `run_loop` compaction.

In the React workbench and `webEngine.ts`, `PersonSelect.tsx` and `Paper.tsx` add synchronous ref locks on client and engagement actions plus explicit `#retainer-empty-state` displays for `$0` or uncapped engagements. `CommandPalette.tsx`, `WorkspaceFiles.tsx`, and `FileEditor.tsx` cancel stale search requests via `AbortController`, clamp `jumpToLine` bounds, and lock `Reindex Vault` and Multi-file Rollup submissions behind dismissible error banners. `PipelineBuilder.tsx`, `CheckpointCard.tsx`, and `LiveRunTimeline.tsx` clear stale DAG validation results on edits, guard missing outbound connectors on `deliver` steps, lock `Validate DAG` and checkpoint actions, and cap live `token_delta` preview buffers to `1,000` characters. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `281/281` Rust tests (`7/7` `hardening_v036`), `gate 101/101`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` and rendered shell), `8.34 MiB` (`8,741,728 B`) binary, `162.99 KiB` (`166,898 B`) raw / `37.26 KiB` (`38,152 B`) gzip shell (`17` `/chunks/*`), `8.11 ms` boot, `21.45 MB` peak RSS, `4,001.9 req/s` (`8.67 ms` p95, `0/10,019` errors), `5/5` SSE, and `44/44` fuzz.

## 0.35.0 - 2026-11-26

Added parallel DAG pipeline execution, `for_each` batch fan-out, `deliver` connector steps, persisted `agent_snapshot` context compaction, and live `token_delta` SSE streaming across the Rust backend (`src/pipelines.rs`, `src/lib.rs`, `src/sse.rs`, `src/server.rs`, `tests/dag_pipelines_v035.rs`) and the React workbench (`frontend/src/lib/api.ts`, `frontend/src/lib/webEngine.ts`, `frontend/src/shell/PipelineBuilder.tsx`, `frontend/src/shell/CheckpointCard.tsx`, `frontend/src/chat/LiveRunTimeline.tsx`).

In `src/pipelines.rs` and `src/server.rs`, `PipelineStepSpec` adds `depends_on` topological scheduling (up to `4` concurrent branches with cycle detection), `for_each` batch fan-out (up to `50` items with `step_id[i]` `child_items` and `{{steps.<id>.items}}` template access), `when` `on_all_ok` and `expr:<path> == <val>`/`!=` conditions, and `deliver` steps wired through `connectors::invoke_connector` that park `Strict Client` or approval-gated holds as `paused_checkpoint` runs resumed when the linked `connector_delivery` decision settles. `POST /api/pipelines/validate` returns `{ ok, valid, errors, topological_order }` (`HTTP 400` on cycles or invalid step references).

In `src/sse.rs` and `src/lib.rs`, `RunEventBus::publish_token_delta` streams `token_delta` SSE frames (`MAX_BUFFERED_EVENTS = 1024`) from `call_model_with_usage_streaming` with `application/json` fallback, `run_loop` compacts conversation history under `context_budget_chars` (`80,000` default) while keeping the system prompt, last four turns, and `WriteLedger` (`MAX_COMPACTED_STEPS = 48`), and `AgentSnapshot` (`messages`, `written`, `budget_used`) persists across paused and resumed pipeline runs.

In the workbench, `PipelineBuilder.tsx` adds `depends_on` dependency chips, `for_each` batch configuration, the `deliver` step editor, `on_all_ok` and `expr:` run conditions, and inline **Validate DAG** feedback. `CheckpointCard.tsx` and `LiveRunTimeline.tsx` surface parallel branch counts, `child_items` progress pills, outbound delivery hold details, preserved `agent_snapshot` context counts, and live `#live-token-delta-preview` streaming, with full IndexedDB parity in `webEngine.ts` (`ergon-web.html`). Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `274/274` Rust tests (`6/6` `dag_pipelines_v035`), `gate 101/101`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` and rendered shell), `8.31 MiB` (`8,713,056 B`) binary, `162.94 KiB` (`166,851 B`) raw / `37.26 KiB` (`38,151 B`) gzip shell (`17` `/chunks/*`), `7.62 ms` boot, `22.68 MB` peak RSS, `3,699.0 req/s` (`9.25 ms` p95, `0/9,272` errors), `5/5` SSE, and `44/44` fuzz.

## 0.34.0 - 2026-11-26

Added full-vault chunked hybrid search and exact-decimal multi-file table aggregation across the Rust backend (`src/search.rs`, `src/tables.rs`, `src/tools.rs`, `src/lib.rs`, `src/server.rs`, `tests/vault_search_v034.rs`) and the React workbench (`frontend/src/lib/api.ts`, `frontend/src/lib/webEngine.ts`, `frontend/src/shell/CommandPalette.tsx`, `frontend/src/shell/WorkspaceFiles.tsx`).

`PersonIndex` (`src/search.rs`) removes the 512-character file indexing cutoff and indexes every `.xlsx` sheet, `.pdf` page, `.pptx` slide, `.docx`, and text, Markdown, CSV, TSV, or JSON file into overlapping line-bounded chunks (`VaultChunk`) persisted incrementally per person at `vault_index.json` (`0600` on Unix) with SHA-256 and mtime skip checks. Queries (`GET /api/search?q=...&mode=hybrid|bm25|exact&path_prefix=...`) score chunks with BM25, deterministic 256-dimensional n-gram vectors (or optional OpenAI-compatible remote embeddings), and Reciprocal Rank Fusion, returning ranked passages (`chunks[]`) with `page`, `sheet`, `line_start`, `line_end`, `heading`, and `index_stats`. `POST /api/vault/reindex` rebuilds the vault index on demand, while `search_vault` and `aggregate_vault` (`src/tools.rs`, `src/tables.rs`) give the agent spotlighted passage search and fixed-point `i128` rollups across glob-matched CSV, TSV, and multi-sheet `.xlsx` files (`POST /api/vault/aggregate`).

In the workbench, `CommandPalette.tsx` and `WorkspaceFiles.tsx` add a `Hybrid`, `BM25`, and `Exact` mode toggle, live chunk and file counts, one-click `Reindex Vault`, passage jump buttons (`Page N`, `#Sheet`, `Lstart-Lend`) that open `FileViewerModal` directly to the active line range and workbook sheet, a Multi-file table rollup dialog (`#vault-aggregate-dialog`) with CSV save and open, and matching IndexedDB parity in `webEngine.ts` (`ergon-web.html`). Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `268/268` Rust tests (`5/5` `vault_search_v034`), `gate 97/97`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` and rendered shell), `8.19 MiB` (`8,590,176 B`) binary, `162.92 KiB` (`166,825 B`) raw / `37.28 KiB` (`38,172 B`) gzip shell (`17` `/chunks/*`), `10.07 ms` boot, `21.93 MB` peak RSS, `4,070.9 req/s` (`8.14 ms` p95, `0/10,195` errors), `5/5` SSE, and `44/44` fuzz.

## 0.33.0 - 2026-11-26

Added a Client, Engagement, and Retainer hierarchy with LLM token and cost metering, time-saved attribution, and retainer budget gates across the Rust server (`src/records.rs`, `src/lib.rs`, `src/pipelines.rs`, `src/receipts.rs`, `src/audit_bundle.rs`, `src/search.rs`, `src/tools.rs`, `src/server.rs`, `tests/clients_metering_v033.rs`) and the React workbench (`frontend/src/`, `frontend/src/lib/webEngine.ts`).

Each person workspace now tracks clients and retainers (`clients.json` with `0600` permissions on Unix) through `GET /api/clients`, `POST /api/clients`, `POST /api/engagements`, `POST /api/engagements/switch`, and `GET /api/metering/summary`. PDF exports fall back to the active client `brand_header`, and `GET /api/config` plus `PUT`/`POST /api/config` accept per-model input, output, and cached token pricing overrides (`model_pricing.json` `0600`) layered over built-in model rates.

Model calls in `call_model_with_usage` and deterministic pipeline steps record prompt, completion, total, and cached token counts, latency, USD spend, estimated minutes saved, and billable value (`usage_ledger.jsonl` `0600`, `work.json`, and v2 `ChainedReceipt` entries with canonical `usage_digest` while keeping legacy receipt hashes unchanged). Live runs and pipelines emit `usage` deltas on `step_done`, `run_finished`, `pipeline_step_done`, and `pipeline_finished` SSE events, and pre-run or mid-run spend checks park a `budget_gate` decision in Today whenever a metered engagement reaches its retainer cap.

In the UI, `PersonSelect.tsx` adds a Client and Engagement selector with quick creation, `Paper.tsx` adds the Retainer burn and billable ROI card (`#retainer-roi-card`), receipt-row usage summaries, and plain-language `budget_gate` approval cards, `SettingsPanel.tsx` adds the Model pricing overrides editor, and `webEngine.ts` mirrors all client, metering, SSE usage, pricing, and budget gate flows in IndexedDB. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `263/263` Rust tests (`6/6` `clients_metering_v033`), `gate 93/93`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` and rendered app), `8.08 MiB` (`8,467,296 B`) binary, `6.65 ms` boot, `18.62 MB` peak RSS, `5,777.9 req/s` (`3.46 ms` p95, `0/14,453` errors), `5/5` SSE, and `44/44` fuzz.

## 0.32.0 - 2026-11-26

Hardened hybrid pipelines, document and table handling, atomic file editing, and intake/outbound connectors across the Rust server, tests (`tests/hardening_v032.rs`), and React workbench (`frontend/src/` and `frontend/src/lib/webEngine.ts`).

Pipeline recovery on startup (`src/pipelines.rs`) now transitions runs flagged `cancel_requested` to `cancelled`, marks corrupt `paused_checkpoint` runs lacking a pending checkpoint as `interrupted`, and marks stale `running` steps as `failed`. Async execution updates `current_step_index` so `{{steps.prev.*}}` templates resolve, blocks self, forward, and circular `{{steps.*}}` references under bounded depth (`16`), expansion (`128`), and output (`256 KB`) caps, avoids UTF-8 boundary panics in `extract_step_metrics`, and serializes `/resume`, `/retry`, and `/cancel` atomically inside `mutate_run_http` with `409 Conflict` on concurrent races. `PipelineBuilder.tsx`, `RoutinesPanel.tsx`, `CheckpointCard.tsx`, and `state.ts` validate prompts, choices, step IDs, and template references before saving and guard checkpoint and abort buttons against double submission.

Table loading and file editing (`src/tables.rs`, `src/docs.rs`, `src/file_history.rs`, `src/server.rs`, `src/tools.rs`) now reject invalid UTF-8 and null bytes on CSV, TSV, and JSON loads (`HTTP 400`), preserve ragged extra columns, enforce spreadsheet dimension caps (`200,000` rows, `1,024` columns, `2,000,000` cells) and zip entry budgets, bound PDF export (`200` pages, `2 MB` input), and serialize `PUT` and `PATCH /api/files/content` plus `patch_file` under `HISTORY_LOCK` with SHA-256 verification. `FileEditor.tsx` and `WorkspaceFiles.tsx` detect malformed CSVs with a raw text fallback, preserve unsaved drafts across external `409` SHA changes, and enforce unsaved-change guards across tab switches, file changes, and agent launches.

Connector intake and egress (`src/connectors.rs`, `src/tripwire.rs`, `src/server.rs`, `src/tools.rs`, `src/skills.rs`) reject symlinks and `..` traversal in `validate_watch_dir` and intake reads, enforce `1 MB` (`HTTP 413`) webhook body limits, add `X-Ergon-Timestamp` (`300s` window), `{ts}.{body}` HMAC, and `X-Ergon-Delivery` replay protection with constant-time token comparison, expand secret redaction to JSON-escaped, URL, Base64, hex, and partial secret echoes while keeping `token_hint`, block literal private/metadata IPs in `check_egress`, and enforce `Air-Gapped` and `Strict Client` rules across `settle_delivery_decision` and `invoke_connector`. `ConnectorsPanel.tsx` validates `watch_dir`, outbound URLs, headers, secret keys, and simulator JSON locally, clears transient secrets before async submission and on modal close, and adds delivery log error retry and empty states. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `257/257` Rust tests (`11/11` `hardening_v032`), `gate 89/89`, `graph 6/6`, `replay 20/20`, `ui-render-lint 0/0/0` (on both `frontend/src` and rendered app), `7.95 MiB` (`8,340,320 B`) binary, `10.01 ms` boot, `17.92 MB` peak RSS, `4,821.3 req/s` (`4.99 ms` p95, `0/12,060` errors), `5/5` SSE, and `44/44` fuzz.

## 0.31.0 - 2026-11-26

Added unattended intake triggers and policy-gated outbound connectors (`src/connectors.rs`, `src/server.rs`, `src/tools.rs`, `src/records.rs`, `src/tripwire.rs`, `frontend/src/shell/ConnectorsPanel.tsx`, `frontend/src/views/Paper.tsx`, `frontend/src/lib/api.ts`, and `frontend/src/lib/webEngine.ts`). Signed inbound webhooks (`POST /api/hooks/:hook_id`) verify `X-Ergon-Signature` or `X-Ergon-Hook-Token` in constant time, write payloads up to `1 MB` to `workspace/inbox/`, and start linked routines or pipelines with `inputs.trigger_file`. Loopback-configured `folder_watch` rules reject sensitive and internal data paths, wait for two steady `(size, mtime)` checks under `25 MB`, deduplicate with a SHA-256 intake manifest, and copy files to `workspace/intake/`.

Added `http_webhook`, `rest_api`, and `smtp_relay` outbound connectors plus the `invoke_connector` agent tool with host-side credential isolation in `0600` `connector_secrets.json`, `{{secret:key}}` header substitution after `tripwire::check_egress` checks, active-run secret redaction, `Air-Gapped` blocking, forced `Strict Client` approval cards (`connector_delivery` in Today), and a recorded `DeliveryLog`. Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `246/246` Rust tests (`3/3` `connectors_v031`), `gate 84/84`, `graph 6/6`, `replay 20/20`, `SLOP 0/0/0`, `7.92 MiB` (`8,303,456 B`) binary, `5.94 ms` boot, `16.96 MB` peak RSS, `8,194.5 req/s` (`2.29 ms` p95, `0/20,493` errors), `5/5` SSE, and `44/44` fuzz.

## 0.30.0 - 2026-11-26

Added the Interactive Deliverable Studio (`FileEditor.tsx` inside `FileViewerModal`, `WorkspaceFiles.tsx`, `Paper.tsx`, `api.ts`, and `webEngine.ts`) with inline split Markdown editing, editable CSV grids, optimistic-lock `PUT /api/files/content` and `PATCH /api/files/content` (`409 Conflict` detection plus automatic `.history/` revisions), live Table Query / Group-By rollups (`POST /api/tables/query` + `src/tables.rs` exact fixed-point `i128` queries across `.csv`, `.tsv`, `.xlsx#SheetName`, and `.json`), and expanded upload `accept` filters covering `.pdf,.docx,.xlsx,.pptx`.

Added surgical `patch_file` and `query_table` agent tools (`src/tools.rs`, `src/lib.rs`), pure-Rust native PDF 1.4 export (`markdown_to_pdf`), and multi-sheet formula `.xlsx` workbooks (`sheets_to_xlsx` emitting `<f>SUM(...)</f>` formulas and cached totals in `src/docs.rs`). Verified post-final-edit: `clippy` 0 warnings, `x86_64-pc-windows-msvc` `xwin` check 0 errors, `243/243` Rust tests (`6/6` `studio_tables_pdf`), `gate 79/79`, `graph 6/6`, `replay 20/20`, `SLOP 0/0/0`, `7.77 MiB` (`8,147,808 B`) binary, `4.3 ms` boot, `16.84 MB` peak RSS, `8,194.8 req/s` (`2.31 ms` p95, `0/20,493` errors), `5/5` SSE, and `44/44` fuzz.

## 0.29.0 - 2026-11-26

Resumable hybrid workflow pipelines (`steps_v2`) execute multi-step combinations of zero-LLM deterministic skills, AI agent runs, structured human checkpoints, and document exports asynchronously under `/api/pipelines/{run,runs,runs/:id,resume,retry,cancel}`, persisting execution state to `pipeline_runs.json` across restarts and streaming `pipeline_*` events over `/api/runs/stream` (`src/pipelines.rs`, `src/routines.rs`, `src/tools.rs`, `src/lib.rs`, `src/server.rs`).

Starter playbooks now launch live `steps_v2` deterministic skill pipelines against workspace files instead of canned preview text (`src/skill_catalog.rs`, `src/skills/catalog.json`), and `request_checkpoint` parks ad-hoc agent runs until answered in Today (`Paper.tsx`), inline chat (`Chat.tsx`), or Routines (`PipelineBuilder.tsx`, `CheckpointCard.tsx`) with full browser-only parity in `ergon-web.html` (`frontend/src/lib/webEngine.ts`).

## 0.28.0 - 2026-11-25

Zero-setup starter playbooks bundle three verified workflows (`Weekly Client Digest`, `Repo Release Audit`, and `Research Brief + Citation Pack`) inside the compressed built-in skill catalog (`src/skills/catalog.json`, `src/skill_catalog.rs`). Launch, preview ordered dry-run steps, or run any starter directly into a signed Client Handoff ZIP archive in one click from Today or Recurring routines (`GET /api/playbooks/starters`, `POST /api/playbooks/starters/launch`, `frontend/src/shell/StarterPlaybooksBar.tsx`), with offline `ergon-web.html` parity (`frontend/src/lib/webEngine.ts`).

Client handoff ZIP bundling (`src/audit_bundle.rs`, `src/docs.rs`, `src/server.rs`) now borrows slices via `zip_write_refs` without cloning the `audit_bundle.json` buffer, reuses the cached `PersonIndex` receipt chain when available, streams workspace leak scans through one shared read buffer, and drops temporary bundle buffers immediately for HTTP exports. Moving static skill dry-run fixtures into compressed `catalog.json` keeps the stripped release binary at `7.497 MB` (`7,861,088 B`).

## 0.27.0 - 2026-11-25

One-click client handoff bundling packs a verified `CLIENT_SUMMARY.md`, tamper-evident `audit_bundle.json`, `SHA256SUMS`, and offline verification instructions (`VERIFY.txt`) into a self-contained ZIP archive or directory. Run `ergon export-handoff [--out PATH] [--title TITLE] [--workspace DIR] [--force] [--json]` from the CLI (`src/main.rs`), call `POST /api/export/handoff` (`src/server.rs`), or use the Client handoff card in the right inspector (`frontend/src/shell/InspectorDrawer.tsx`, `frontend/src/lib/webEngine.ts`).

Every handoff export runs a deterministic pre-check across workspace deliverables and generated summaries for exposed host machine paths, API keys, `.env` credential snippets, private keys, and SSN patterns, returning `file:L##` fix hints and blocking export (`409 Conflict` or CLI exit `1`) under `Strict Client` unless `--force` is passed (`src/audit_bundle.rs`).

Warm HTTP accept pool initialization drops from four worker threads to two (`src/server.rs`), and `frontend/e2e/probe-graph.mjs` replaces fixed graph settle waits with deterministic `svg#graph-svg` selector waits.

## 0.26.0 - 2026-11-25

Offline evidence verification lets auditors and clients check exported audit bundles (`.json`), client deliverable packs (`.md`), and signed playbook packs (`.ergon-playbook.json`) without a running server or model gateway. Run `ergon verify <bundle-or-pack> [--workspace <dir>] [--json]` from the command line (`src/main.rs`, `src/audit_bundle.rs`), call `POST /api/verify/evidence` (`src/server.rs`), or use the Verify evidence card inside the right inspector (`frontend/src/shell/InspectorDrawer.tsx`, `frontend/src/lib/webEngine.ts`).

Switching the release profile to `panic = "abort"` with an isolated `--internal-pdf-text` worker subprocess for untrusted PDF parsing (`Cargo.toml`, `src/docs.rs`, `src/main.rs`), moving the twelve built-in skill definitions into a compile-time compressed `src/skills/catalog.json` (`build.rs`, `src/skill_catalog.rs`), factoring `person_idx`, and replacing remaining inline error JSON allocations with `respond_err` bring the stripped release binary down to `7.46 MB` (`7,824,224 B`).

## 0.25.0 - 2026-11-25

Workspace audit policy profiles let you switch between `Fast Internal`, `Strict Client`, and `Air-Gapped` in one click from the Audit tab in the right inspector. `GET`, `PUT`, and `POST /api/workspace/policy` save the choice to `workspace_policy.json` (`src/lib.rs`, `src/server.rs`, `frontend/src/shell/InspectorDrawer.tsx`, `frontend/src/lib/webEngine.ts`).

Under `Strict Client`, `GET /api/files/pack` returns `409 Conflict` when exports reference stale or broken `[file:L##]` citations, and host home or temp paths in packs and audit bundles redact to `~/`. Under `Air-Gapped`, `fetch_url`, `research`, and `host_fetch_url` are blocked in `src/tools.rs` and `src/skills.rs`.

Pre-compressing the twelve embedded `.rn` skill sources in `build.rs`, dropping the unused `gzip` feature from `ureq`, optimizing `serde` and `serde_core` for size in `Cargo.toml`, converting `PersonIndex` token posting lists to `Box<[u32]>`, and tightening `BufReader` and `JSON_SCRATCH` capacities trim the release binary below `8.40 MB` and keep warm RSS under `16.0 MB`.

## 0.24.0 - 2026-11-25

Added automated `audit_memory_health` and `heal_memory` endpoints (`GET /api/memory`, `GET /api/memory/health`, `POST /api/memory/heal`) across `src/skills.rs`, `src/server.rs`, `frontend/src/shell/Panels.tsx`, `frontend/src/views/Paper.tsx`, and `frontend/src/lib/{api,webEngine}.ts` to detect duplicate preferences, contradicting standing rules, and broken `[file:L##]` or workspace file references. Surfaced `Healthy` and issue-count pills plus one-click Resolve and Prune (`#memory-heal-btn`) in the memory modal, navigation rail, and Today desk card.

Switched the embedded workflow VM to `default-features = false, features = ["std"]` with native diagnostic span formatting, tuned `[profile.release]` `opt-level = "z"` while keeping `opt-level = 3` on hot HTTP, JSON, and SHA-256 crates, and capped idle `BufReader` (`4 KB`) and `JSON_SCRATCH` (`32 KB`) slack for `< 16.5 MB` peak RSS.

## 0.23.0 - 2026-11-25

Extended routine enrichment (`count_missed_windows`, `enrich_routine_with_verification` in `src/scheduler.rs`, `src/server.rs`, `src/lib.rs`) to track missed cadence windows (`missed_windows`) and receipt-chain verification (`last_run_verified`: `"verified"` or `"drift"`, `last_run_receipt_sha256`), and added `POST /api/routines/:id/catchup` and `POST /api/scheduler/catchup` with `webEngine.ts` parity. Added `Verified` and `Drift` SHA-256 pills (`data-routine-sha-badge`), `N missed` badges, and one-click Catch up buttons in Recurring routines (`frontend/src/shell/RoutinesPanel.tsx`).

Replaced per-request `serde_json::Value` DOM trees on `/api/version`, `/api/status`, `/api/files`, `/api/receipts`, and `/api/search` (`src/server.rs`, `src/search.rs`) with static bytes and reusable thread-local `JSON_SCRATCH` streaming serialization, raising keep-alive throughput past `5,000 req/s` under a `< 9.0 MB` release binary.

## 0.22.0 - 2026-11-25

Extended `GET /api/files/pack?summary=1` (`.md`, `.html`, and `preflight=1&summary=1` in `src/server.rs`, `src/lib.rs`, `frontend/src/views/Paper.tsx`, `frontend/src/lib/{receiptExport,webEngine}.ts`) to union deliverable files and verify `[file:L##]` citations across summarized finished runs in one pass, keeping the strictest per-citation drift status, annotating `## Verified Work Summary` rows, and emitting `X-Ergon-Pack-Summary-Runs`, `X-Ergon-Pack-Summary-Citations`, and `X-Ergon-Pack-Summary-Stale` headers. Added `#summary-citation-gate` freshness pills and stale-warning export toasts in Today Finished.

Tuned `[profile.release]` (`opt-level = "s"` on `ergon-rs` while preserving `opt-level = 3` on `serde`, `serde_json`, `itoa`, `ryu`, `memchr`, `sha2`, `digest`, `block-buffer`, `cpufeatures`), shrank `PersonIndex` chain slack and snippet read buffers (`1024 B`), and trimmed HTTP worker stack size (`512 KB`).

## 0.21.0 - 2026-11-25

Added read-only deterministic `POST /api/playbooks/:id/preview` and `POST /api/routines/:id/preview` (`src/routines.rs`, `src/server.rs`, `frontend/src/lib/{api,receiptExport,webEngine}.ts`, `frontend/src/state.ts`, `frontend/src/shell/RoutinesPanel.tsx`) to expand ordered playbook steps, matched built-in workflows, predicted workspace file impacts (with `.history/` revision counts), and the `Reversible via .history/` safety badge without touching disk or calling an LLM. Added one-click Preview and the inline Dry-run preview drawer (`#playbook-preview-drawer`, `#playbook-rollback-badge`) in Recurring routines.

Refreshed all six Light and Dark hero and gallery screenshots (`docs/screenshots/{hero,run-diff,worktree-lanes}-{light,dark}.png`, `README.md`) against a configured local gateway fixture so the status badge shows `Ready`.

## 0.20.0 - 2026-11-25

Added `GET /api/playbooks/:id/export` and `POST /api/playbooks/import` (`src/routines.rs`, `src/server.rs`, `frontend/src/lib/{api,receiptExport,webEngine}.ts`, `frontend/src/state.ts`, `frontend/src/shell/RoutinesPanel.tsx`) with `ergon-playbook-v1` schema validation, `<= 256 KB` payload cap (`413` on oversize), canonical SHA-256 checksum verification (`X-Ergon-Playbook-SHA256`), and `webEngine.ts` parity. Added one-click Export and Import playbook (`#playbook-import-btn`) controls in Recurring routines.

Replaced fixed sleeps (`waitForTimeout`) in `frontend/e2e/replay.mjs` and `frontend/e2e/cases.mjs` with explicit DOM and route settlement waits (`waitFor` plus `requestAnimationFrame`) for deterministic `20/20` replay passes on pinned CPUs.

## 0.19.0 - 2026-11-25

Enabled HTTP/1.1 persistent Keep-Alive connections (`handle_connection` and zero-copy `IoSlice` vectored writes in `src/server.rs`, keeping immediate `Connection: close` on 4xx, 5xx, and SSE) and restored `opt-level = 3` on `serde`, `serde_core`, `itoa`, `ryu`, `memchr`, and `digest` while keeping cold crates (`lopdf`, `rustls`, and the workflow VM) at `opt-level = "z"`. Added a single-token `O(limit)` fast path in `PersonIndex::search` (`src/search.rs`) to avoid 5,000-entry substring scans on exact token queries (`GET /api/search?q=...`).

Extended `GET /api/files/pack?summary=1` (`format=md|html`) to compile recent finished receipts into a `## Verified Work Summary` table alongside file SHA-256 digests and `[file:L##]` citation ratios (`100% Verified` vs `Stale Line Drift`), and added Client Summary (`.md`) and Summary (`.html`) export buttons in Today's Finished header.

## 0.18.0 - 2026-11-25

Extended `verify_text_citations_against` and `PackPreflight` (`src/tools.rs`, `src/server.rs`, `frontend/src/lib/{receiptExport,webEngine}.ts`, `frontend/src/shell/InspectorDrawer.tsx`) with live SHA-256 digests (`file_sha256`), live line excerpts (`line_excerpt`), and `.history/` or baseline SHA-256 drift detection (`stale` vs `verified` status). Added `GET /api/files/pack?format=html` (`build_workspace_handoff_html`) and `#export-handoff-html-btn` to generate standalone printable HTML deliverables with a SHA-256 manifest, citation freshness gate, optional delta, and strict CSP (`default-src 'none'; style-src 'unsafe-inline'`).

Configured `[profile.release.package."*"] opt-level = "z"` (keeping `ergon-rs`, `serde_json`, and `sha2` at `opt-level = 3`), and added `SearchCache::get_if_fresh`, `audit_bundle::build_audit_bundle_json_bytes_with_chain`, and zero-alloc `compute_workspace_manifest_sha256` hashing so warm `/api/audit/bundle` calls borrow cached receipt chains without duplicating 5,000-entry allocations.

## 0.17.0 - 2026-11-25

Added `file_history::diff_texts` and `GET /api/receipts/compare?a=<id>&b=<id>` (`src/file_history.rs`, `src/server.rs`, `frontend/src/shell/{InspectorDrawer,WorkspaceFiles}.tsx`, `frontend/src/lib/{receiptExport,webEngine}.ts`) to compute line-by-line summary deltas (`+added / -removed / % similarity`), added/removed deliverable files, and unified Markdown diff blocks. Extended `GET /api/files/pack` with `delta_a`/`delta_b` and `delta_file`/`rev_a`/`rev_b`, plus Append Delta to Client Pack (`.md`) buttons in `InspectorDrawer` and `FileHistoryDiffView`.

Added scored fuzzy search (`fuzzyScore` in `frontend/src/shell/CommandPalette.tsx`) in `Cmd+K` across workspace files, extracted `[file:L##]` source citations, multi-step playbooks and routines, workflows, and receipts.

## 0.16.0 - 2026-11-25

Added `verify_text_citations` and `POST /api/citations/verify` (`src/tools.rs`, `src/server.rs`, `frontend/src/chat/Entry.tsx`, `frontend/src/shell/WorkspaceFiles.tsx`, `frontend/src/shell/InspectorDrawer.tsx`, `frontend/src/lib/webEngine.ts`) and wired automatic `[file:L##]` cross-file verification into `GET /api/files/pack?preflight=1` and Client Pack (`.md`) exports. Rendered clickable `[file:L##]` citation pills in finished receipts, replies, and Pack Pre-Flight summaries that scroll and highlight the cited line range inside `FileViewerModal`.

Enabled fat LTO (`lto = "fat"` in `Cargo.toml`) and pre-gzipped `assets/index.html` into `.rodata` (`index.html.gz`), bringing the release binary below `11.8 MB`. Added streaming `audit_bundle::build_audit_bundle_json_bytes` serializing 5,000+ `receipt_chain.entries` directly into `ShaWriter` without allocating `5,000` `Value::Object` maps, keeping peak `VmHWM` under `29 MB` on 5,000 receipts and 500 files.

## 0.15.0 - 2026-11-25

Pre-compressed lazy `.js` and `.css` chunks at compile time via `miniz_oxide` inside `build.rs` and served them zero-copy from `.rodata` (`src/ui.rs`, `src/server.rs`), removing runtime `CHUNK_CACHE` heap allocations while inflating on the fly for non-gzip clients.

Added streaming `receipts::load_chain` (`src/receipts.rs`, `src/search.rs`, `src/audit_bundle.rs`, `src/server.rs`) parsing `work.json` and `receipts.json` one object at a time (~2 KB buffer) and streamed `compute_canonical_bundle_sha256` directly into `Sha256` without cloning 5,000-entry arrays. Upgraded run saving into one-click Promote to Playbook (`extractPlaybookFromRun`) and added `GET /api/files/pack?preflight=1` with inline Pre-Flight Check.

## 0.14.0 - 2026-11-25

Split `PaperFace`, `GraphFace`, `FileViewerModal`, `InspectorDrawer`, `SettingsPanel`, `SkillsPanel`, `RoutinesPanel`, `CommandPalette`, and secondary `Panels` into lazy-loaded `/chunks/*.js`, `.woff2`, and `.css` assets (`build.rs`, `src/ui.rs`, `src/server.rs`, `frontend/vite.config.ts`, `frontend/src/App.tsx`, `frontend/src/chat/LiveRunTimeline.tsx`, `frontend/src/views/usePaper.ts`) served with RFC 1952 `gzip`, `ETag` + `304`, `Vary: Accept-Encoding`, `Cache-Control: public, max-age=31536000, immutable`, and strict security headers. This reduced initial `GET /` payload from `1,054 KB` (~375 KB gzip) to `148,263 B` (`144.8 KiB`) raw and `33,291 B` (`32.5 KiB`) gzip while keeping `npm run build:web` a single self-contained `ergon-web.html`.

Fixed `handleResolveDecision` and `WaitingEntry` pending decision matching so approvals emit immediate `"Approved"` toasts and refresh Today and the active thread in parallel (`Promise.all`), and added one-click Load sample workspace (`#starter-pack-btn`) and Package & Verify (`.md`) (`#package-verify-btn`). Removed duplicate `receipt_lower: Vec<String>` allocations from `PersonIndex` (`src/search.rs`), capped snippet previews at 512 chars, shrunk inverted token posting lists, and set HTTP worker pool stack size to `2 MB`.

## 0.13.0 - 2026-11-25

Extended routines into sequential Workspace Playbooks (`steps`, optional `expected_inputs`, and `pack_deliverables` in `src/routines.rs`, `src/server.rs`, `frontend/src/shell/RoutinesPanel.tsx`, `frontend/src/lib/webEngine.ts`) executed step by step in one shared thread context via `POST /api/routines/:id/run`, with optional `"Playbook Deliverable Pack.md"` assembly. Added one-click presets (`Month-End Close (3 steps)`, `Contract Audit + Pack (2 steps)`), interactive step chaining (`+ Chain step`), and `"Auto-bundle Deliverable Pack (.md)"`.

Reused a single token scratch buffer across 10,000-receipt and 500-file index builds (`src/search.rs`), replaced temporary `HashSet` query intersections with sorted `binary_search` narrowing (`narrow_candidates`), and routed filtered `list_receipts` and `list_files` queries through inverted token indexes. Extracted sandboxed workspace tools, URL egress fetchers, `export_workspace_file`, and honesty-check helpers into `src/tools.rs`, upgraded cached `DecoratedPage` pre-compression in `src/tripwire.rs` to level 9, consolidated Geist font weights, targeted `es2022` in Vite, and pruned dead `WorkspaceFilesPanel`.

## 0.12.0 - 2026-11-25

Extracted the embedded HTTP server, request parser, security gates, and domain route handlers (`try_route_system`, `try_route_files_and_audit`, `try_route_knowledge_and_routines`, `try_route_runs_and_chat`) out of `src/lib.rs` into `src/server.rs` while keeping public crate exports intact. Standardized config, thread store, routine store, scheduler run history, and `.history/` manifests and blobs onto unique-temp atomic writes (`atomic_write_bytes` and `atomic_write_bytes_with_mode` preserving `0o600` on saved API keys), and added `GET /api/files/pack` with `webEngine.ts` parity.

Added one-click Save as routine actions on finished deliverables (`FinishedEntry` in `Entry.tsx`) and finished receipt rows in Today (`PaperFace` in `Paper.tsx`), one-click Client Pack (`.md`) batch downloads, multi-file upload queue chips (`Chat.tsx`, `detectBatchWorkflow` in `words.ts`), `<LazyMotion features={domAnimation} strict>`, memoized workbench panes, and fast `/api/receipts?limit=200` initial loading in Today.

## 0.11.0 - 2026-11-25

Added `[profile.release]` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`), served `assets/index.html` with pre-compressed RFC 1952 `gzip`, `ETag` + `304 Not Modified`, `Vary: Accept-Encoding`, `Cache-Control: no-cache`, and security headers (`nosniff`, `DENY`, `Referrer-Policy: no-referrer`, CSP). Replaced per-connection `thread::spawn` with a warm worker pool, enabled `TCP_NODELAY`, coalesced headers and body with `BASE_HEADERS_BLOCK`, removed `TcpStream::try_clone()` and per-header `.to_lowercase()` allocations in `read_request`, switched `sessions`, `runtimes`, `people`, and `decorated` locks to `RwLock`, and included precomputed thread `state` in `GET /api/threads` (`Store::list_json`).

Added context-aware workflow auto-detection (`detectWorkflowForFile`, `detectWorkspaceWorkflow`), Unified and Side-by-side diff toggle in `FileHistoryDiffView`, fixed `/api/receipts/verify` chain-count parsing, wired SHA-256 receipt export into `FinishedEntry`, added Copy summary, and isolated the live elapsed timer inside `LiveElapsedClock`. Rejected duplicate `Host` headers (`HTTP 400`), bounded `LiveRun::steps` (`MAX_LIVE_STEPS = 128`), blocked hidden dotfiles in `.history/` (`validate_history_path`), and guarded `export_workspace_file` against overwriting workspace symlinks.

## 0.10.0 - 2026-11-25

Removed the duplicate `1.2 MB` `assets/phone.html` asset and `ui::PHONE_HTML`, serving one responsive SPA (`assets/index.html`, `972 kB`) across `/`, `/phone`, desktop, tablet, and mobile. Built the 3-pane workspace with top bar, workspace pill (`#person-select`), view switcher (`Chat`, `Today`, `Work graph`), collapsible Left Rail, centered Thread with four business deliverable starter cards, and collapsible Right Inspector Drawer (`Files`, `History & Diff`, `Audit & Offers`).

Rendered waiting approval cards (`WaitingEntry`) inline inside the conversation thread with Approve, Hold / Keep, Revise, and Preview diff, plus one-click Word (`.docx`), Excel (`.xlsx`), SHA-256 Receipt (`.md`/`.json`), and Audit Bundle (`.md`/`.json`) exports. Pruned unused wrapper libraries, kept Settings-only Light and Dark switching, fixed `--input` border contrast (`>= 3:1`), and enforced DOM Range zero-text-clipping and zero-overflow UI gates (`ui-render-lint --scope app --render` `0 FAIL`). Rejected conflicting `Content-Length` and `Transfer-Encoding: chunked` headers (`HTTP 400`), enforced case-insensitive `Host`/`Origin` checks, bounded active HTTP connections (`MAX_ACTIVE_CONNS = 128`, `HTTP 503`), guarded `POST /api/files/upload` against symlink targets with atomic `FILE_TMP_SEQ` writes, and skipped loading `PersonRuntime` in `start_scheduler_thread` when no `routines.json` exists.

## 0.9.0 - 2026-11-24

Added document readers (`src/docs.rs`) for PDF (including CID and ToUnicode fonts), Word `.docx` (Markdown with headings, lists, tables, and links), Excel `.xlsx` (each sheet as CSV with dates, booleans, and cached formula values; `book.xlsx#Sheet` selects a sheet), and PowerPoint `.pptx` (slides and speaker notes), wired through `read_file`, `search_files`, built-in workflows (`host_workspace_read`), the file viewer, and the search index. Added `export_file`, `POST /api/files/export`, and Save as Word / Save as Excel in the file viewer for styled `.docx` and typed formula-safe `.xlsx` exports validated against LibreOffice, python-docx, and openpyxl.

Switched uploads to byte-exact base64 up to `25 MB` (keeping the `1 MB` cap on all other routes), fixed previews vs downloads over `2 MiB`, added explicit `offset` windows (~5,800 chars) in `read_file`, skipped ledger summary rows ("Total", "Subtotal") and flagged possible duplicate charges in `reconcile_ledger`, added bounded backoff retries on remote `408`/`425`/`429`/`5xx`/`52x` and dropped connections, and deduplicated `memory.md` entries while truncating prompts past ~10,000 chars. Verified with 16 tests in `tests/documents_v090.rs` (including zip-bomb and malformed-PDF safety), 200 Rust tests, and Playwright (`69 + 6 + 20`).

## 0.8.0 - 2026-11-24

Added OWASP AppSensor-style security tripwires (`src/tripwire.rs`, `GET /api/security`, `POST /api/security/policy`): 70+ perimeter decoy resources (`/.env`, `/.git/config`, `/wp-login.php`, `/api/login`, `/api/internal/*`) returning plausible decoys with HMAC-verifiable `sk-ergon-...` honeytokens, `robots.txt` and page-source breadcrumbs, and a decoy `ergon_role` cookie. Presenting a honeytoken or tampering with the cookie is refused and banned on remote addresses with decaying fail2ban-style scoring (loopback is never locked out), and refused cross-site, DNS-rebinding, and bad gate-token requests are logged.

Added per-run prompt bait keys, Spotlighting boundaries on tool output, an egress guard (`fetch_url`, research workflow, `host_fetch_url`) blocking leaked secrets and vetting resolved redirect IPs against metadata and private networks, threat-score termination at 100, and memory/library supply-chain checks holding suspicious `update_memory` notes and read-plus-fetch skills as Today decisions. Added SHA-256 hash-chained `security_events.json`, Settings -> Security controls, per-inline-script SHA-256 CSP, `X-Frame-Options: DENY`, `nosniff`, `Referrer-Policy: no-referrer`, COOP/CORP, `Permissions-Policy`, and `Cache-Control: no-store` on API JSON. Fixed raw JSON decision labels in Today so far and root permission handling in `update::tests::errors_name_files_never_folders`. Verified with 18 `tests/tripwire.rs` proofs, 13 tripwire unit tests (including RFC 4231 HMAC), and Playwright (`69 + 6 + 20`).

## 0.7.0 - 2026-11-22

Added the background routine scheduler (`src/scheduler.rs`, `PATCH /api/routines/:id`, `GET /api/routines/:id/history`) with a `15s` cadence ticker (`ERGON_DISABLE_SCHEDULER=1` opt-out, SSE `routine_fired`), UTC calendar math (`every 15m`, `hourly`, `daily 09:00`, `weekly mon`, or `interval_secs`), pause/resume toggles, `Next run` countdowns, and `routine_history.json`. Added traversal-proof `.history/` file version snapshots (`src/file_history.rs`, `GET /api/files/history`, `POST /api/files/restore`) with SHA-256 verification, LCS unified diffs, and `pre-restore` recovery inside `FileViewerModal`.

Added tamper-evident JSON and Markdown Field-Book Audit Bundles (`src/audit_bundle.rs`, `GET /api/audit/bundle?format=json|md`), a mobile-safe Workspace Switcher (`POST /api/people/switch`, `WorkspaceSwitcherPanel`) outside mobile Vaul drawers with browser-edition IndexedDB parity, and standalone chromeless desktop app launch flags (`--app`/`--open`, `--no-open`, `--host`, `--port`, `--help`, `--version`, `ERGON_NO_OPEN=1`) with `x86_64-pc-windows-msvc` builds.

## 0.6.0 - 2026-11-22

- Hardened agent honesty loop (`src/lib.rs::run_loop`, `run_agent_live`): detects tasks naming a workspace tool/workflow or workspace file and rejects premature zero-tool `{"done": true}` replies (forcing real tool invocation against the workspace before finishing, and recording an explicit caution + `finished: false` receipt if a model still runs no tools).
- Eliminated host filesystem path disclosure in workflow & workspace tool errors (`src/skills.rs::host_workspace_{read,write,list}`, `src/lib.rs::list_dir`) so missing-file and I/O errors report only workspace-relative paths.
- Aligned numeric parsing in `clean_dataset` (`parse_num`) with `reconcile_ledger` to parse accounting parenthesized negatives (`($12.34)`, `($1,250.50)`) accurately in dataset profiling and outlier detection.
- Verified end-to-end across 3 distinct fictional company workspaces (`northstar-freight`, `cedarbrook-dental`, `ironwood-mechanical`) with all workflows and `EC-01..EC-08` adversarial edge cases against live local Ollama.

## 0.5.0 - 2026-11-22

- Expanded built-in workflow library from 4 to 12 deterministic employee-grade workflows (`reconcile_ledger`, `summarize_meeting`, `audit_contract`, `triage_inbox`, `clean_dataset`, `compare_documents`, `draft_brief`, `extract_tables`, plus all 4 original workflows) with `src/skill_catalog.rs`, `GET /api/skills`, and sandboxed script test harness `POST /api/skills/test`.
- True Server-Sent Events live run stream (`GET /api/runs/stream`) emitting `run_started`, `step_start`, `step_done` (with elapsed ms), `file_written`, `approval_parked`, and `run_finished` frames plus active cancellation (`POST /api/runs/:id/cancel`).
- High-scale indexed search & caching (`GET /api/search?q=...`, paginated `GET /api/receipts`, cached `GET /api/files`): per-person `RwLock` inverted index proven under 5,000 receipts + 500 workspace files with 30 concurrent HTTP clients + 5 SSE subscribers (`p95 < 150ms`).
- Cryptographically chained SHA-256 Field-Book receipt export (`GET /api/receipts/:id/export?format=md|json`, `GET /api/receipts/verify`) with per-file SHA-256 workspace digests, plus atomic Standing Recurring Routines (`GET/POST/DELETE /api/routines`, `POST /api/routines/:id/run`).
- Power-user Desk UX & Local-First Browser Edition: Global `Cmd+K` / `Ctrl+K` Command Palette, multi-file drag-and-drop upload, upgraded `FileViewerModal` (CSV numeric sort/filter/paging, Markdown section jump, JSON tree, SHA-256 export), Built-in Workflows & Routines dialogs lifted cleanly outside mobile Vaul drawer (`390x844` & `320x568` verified), and hardened 32-vector file path fuzzing.

## 0.4.0 - 2026-11-21

- Live local model connectivity out of the box: keyless loopback OpenAI-compatible endpoints (`127.0.0.1`, `localhost`, `[::1]`), automatic startup probing of running local gateways (`:8790`, `:8789`, `:11434`, opt-out via `ERGON_NO_AUTO_MODEL=1`), and persisted live model configuration (`GET/POST /api/config`, saved to `data/config.json` with `0600` permissions on Unix).
- Real Workspace File Viewer & upload: `GET /api/files`, `GET /api/files/content?path=...(&download=1)` jailed strictly through `sandbox_path_resolving` (refusing `..` traversal and symlink escapes with HTTP 403), and same-site guarded `POST /api/files/upload`. Every saved file chip and Open button across Chat, Today, Work Graph, and Workspace files opens a live previewer (tabular CSV view, structured Markdown, formatted JSON, plain text, plus real file Download).
- Live run step streaming: `GET /api/runs/status` streams active tool executions into the Chat active-run card in real time as tools complete.
- Unified Settings dialog (`Model, Workspace & Appearance`): consolidates model provider switching, Light/Dark theme `SegmentedControl` (keeping main rail chrome uncluttered), and version/update controls in one rail-footer dialog.
- Real Local-First Browser Edition (`npm run build:web`): compiles an IndexedDB-backed standalone client-side workspace with deterministic CSV reconciliation, Markdown summarization, standing memory rules, approval-gated deletion, optional BYOK LLM (`sessionStorage` only), and one-click connect to local `ergon` (`127.0.0.1:8787`).

## 0.3.0 - 2026-11-21

- Personal Employee Agent Desk (House Frontend + Furrow, light-default with full dark parity): persistent 256px left desk rail (Vaul drawer under 768px), `/` conversation filter with keyboard hint, `Cmd/Ctrl+K` global composer jump, and self-hosted Geist + Geist Mono variable/static woff2 fonts.
- Today's Desk: Morning Brief with rolling counters, Tremor 14-slot task outcome `Tracker`, consequential `Waiting on you` approval queue, proactive repeatable-app `Offers`, finished work ledger with file-type glyphs, and `Today so far` chronological activity stream (`/api/today`).
- Chat & Field-Book Entries: role-tailored starter task cards with skill/tool chips, live active-run ledger (`TextShimmer` + `BorderTrail`), Field-Book Result Cards with saved-file glyphs and Cult UI `Expandable` raw tool-step inspector, and unified responsive `/phone` desk.
- Update strip hardening: loopback-only `Update now`, focus preservation across busy/staged/dismissed states, `Show update` recovery control, and plain-language failure banners with raw diagnostics behind `Details`.
- Verification: 101 Rust unit & E2E tests plus expanded Playwright UI gate (`gate`, `probe-graph`, and worst-case `replay`).

## 0.2.0 - 2026-11-19

- New front end: Chat, Today and Work Graph faces and a `/phone` face; plain-language step ledger; amber "Waiting on you" state; light and dark themes; keyboard and screen-reader support.
- Safety: cross-site guard (Host, Origin, `Sec-Fetch-Site`, JSON-only POST), bounded request heads, `ERGON_ALLOWED_HOSTS`.
- Honesty: a parked deletion is never reported as done; plain answers and fully failed runs are not counted as finished work; recovered store files are named in the page and `/api/status`.
- `--version`, `GET /api/version`, and self-update from GitHub releases (`ERGON_UPDATE_MODE`).
- Dependencies: Rust 1.100, embedded deterministic workflow runtime.

## 0.1.0 - 2026-11-17

- First single-binary build: one binary serving the web shell, agent loop, tools, per-person memory and built-in workflows.
