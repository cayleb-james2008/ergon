# Ergon UI checks

`npm run check:ui`, run from `frontend/`, builds the frontend and the binary. It then starts Ergon on free ports against the seeded data in `fixtures/data` and a stub model (`fixtures/stub-model.mjs` replays `fixtures/replies.json`), and runs three scripts:

- `gate.mjs`: 49 checks of the shipped screens (chat, Live View, the Settings, Inspector, Identity, Help and Voice sheets, the command menu and the Management console).
- `accounts.mjs`: 11 checks of real per-person sign-in, on its own server with accounts turned on.
- `workday.mjs`: 13 checks of a first week at a made-up furniture dealer, on its own fresh company box with a scripted model (`fixtures/workday-model.mjs`): the owner creates the admin, sets the team up and hands out an AI key; an account exec asks for a quote and approves it on the phone in dark mode, asks IT for help and sees the answer; the owner solves it and sees an installer out. Screenshots go to `e2e/.out/workday`.
- `fieldday.mjs`: 10 checks of a second day with a different mix, sharing `company.mjs` with `workday.mjs`: the owner does everything from a phone (creates the box, sets up four installers and an office estimator, sets up the office desk from scratch with a price list, who handles installs and a customer job, solves a help request); a change email is priced and a site question is passed on to the installer who handles installs; installers log work, read their own mail and use Need help and Settings from the phone menu without it lingering. Screenshots go to `e2e/.out/fieldday`.
- `groups.mjs`: 6 checks of rows going to a web app: five rows queued by the agent wait as ONE card in the chat (nothing sent, the rows one click behind), one is skipped, one yes sends the other four in order and the card settles into one line; the same five from a side chat wait as one card on the phone's Today (inside the screen, counted as one thing that needs you) and one tap sends them. Own server, a stand-in web app and a scripted model (`fixtures/groups-model.mjs`); with `E2E_MODEL_KEY_FILE` set the real AI queues the rows instead.
- `officeday.mjs`: 9 checks of a third day, all on desktop, with account execs and an office manager: the owner sets up the team and the office desk (price list pasted from a spreadsheet, who handles billing and new business, a customer job); an account exec reads a brief and approves a quote that the chat asks for in plain words; a change request is priced for the office manager and an invoice question sent to the wrong person reaches her; she adds a customer job herself; the owner audits company mail. Screenshots go to `e2e/.out/officeday`.

The seed's timestamps are moved up to the moment of the run, so the brief's 48-hour window always holds them. The check fails unless every check passes and each script ran its full count. It stops everything it started, also when interrupted.

Setup, once:

- `npm ci` in `frontend/`. Playwright is the frontend's own `playwright-core` devDependency.
- A Rust toolchain with this crate's dependencies already fetched (`cargo build --offline` must work).
- Chrome for Testing 151 at `~/.cache/ms-playwright/chromium-1234/chrome-linux64/chrome` (what `npx playwright@1.62.0 install chromium` puts there). To use another Chromium build, set `E2E_CHROME` to its path.

Flags, after `--` (`npm run check:ui -- --skip-build`):

- `--skip-build` reuses the last build.
- `--shots` adds screenshots at 1440 and 390, light and dark, on fresh data.
- `--lints` runs optional external UI lint hooks configured via env vars (`lints.sh`). They only report and never fail the check.

Screenshots, `result.json` files, logs and the run's data go to `e2e/.out/`, which git ignores. To bring the fixture up by hand, run `node e2e/fixture.mjs start` (it prints the URL); stop it with `node e2e/fixture.mjs stop`.
