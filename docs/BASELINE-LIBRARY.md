# Baseline library

What every company starts with, and how it grows.

## Connections (management app, Connections page)

| App | Sign-in | Status | Proven how |
|---|---|---|---|
| Microsoft 365 (Outlook mail and calendar, OneDrive/SharePoint) | Microsoft OAuth (PKCE) | Built | Stand-in Microsoft service (`tests/plugin_oauth_cloud.rs`) |
| Microsoft Teams | Same Microsoft sign-in | Built | Same |
| Google Workspace (Gmail, Calendar, Drive) | Google OAuth (PKCE) | Built | Stand-in Google service |
| Email (IMAP/SMTP) | Mailbox password | Built; set-up form not in the screen yet | Stand-in mail servers |
| Web hook | Shared secret | Built; set-up form not in the screen yet | Stand-in servers |
| Slack | Slack app token | Not yet proven (listed only) | None |
| QuickBooks Online | Intuit sign-in | Not yet proven (listed only) | None |

Nothing has been tried on a real company account yet. Each company still approves each service once:

- **Microsoft:** register an app in Microsoft Entra, add the redirect address shown on the page, grant the listed Graph permissions (IT may need to click Grant admin consent, and Teams always does), paste the client ID, tenant and secret, then each employee signs in once.
- **Google:** create an OAuth client in Google Cloud Console, enable Gmail, Calendar and Drive, paste the client ID and secret, then each employee signs in once.

Every write (send, post, book, upload) waits for approval. An administrator can set an app to read-only: actions that write are refused, and Microsoft and Google ask for read permissions only the next time someone signs in.

## Skills, helpers and tasks (Library page)

Shipped in `src/baseline.rs`: the `invoice-follow-ups` skill, helpers (`inbox-triager`, `reply-drafter`, `estimator`, `scheduler`, `collections-clerk`, `meeting-briefer`) and one-tap tasks (triage inbox, draft a reply, summarize a thread, build an estimate, find a meeting time, chase unpaid invoices, prepare a meeting brief). Helpers only read and write drafts; sending goes through the main agent and approval.

IT desk set: helpers `it-onboarder`, `access-reviewer`, `help-desk`, `mail-security-reviewer`; tasks onboard an employee, offboard an employee, review who has access, check backups and updates (from a diagnostics export), triage a help request, review a suspicious email. The helpers write checklists and findings only. Joiner and leaver are real changes: the onboard and offboard tasks end by calling `request_it_change`, which parks one approval with a plain checklist for the administrator (set up a new person; shut a leaver down and hand their work to a named person; bring a leaver back within their window). **Built**: the change itself is run end to end by `tests/it_joiner_leaver.rs` over the real server with stand-ins and no model. **Not yet proven**: that a live model picks the right person, email and successor from a chat request, and the rest of the set (they lean on a live model).

Each item is marked **Built** (an automated test runs it; only the invoice skill so far) or **Not yet proven**, and **Baseline** (as shipped), **Improved** (shipped, then bettered in place by agents) or **Learned** (made by an agent).

## Standing duties (IT desk)

Run on a schedule by Ergon itself (`src/it_duties.rs`, `src/phish.rs`), not by a model, and speak up through the Today list only when a person must decide. **Built**, with tests (`tests/it_duties.rs`, unit tests in `src/phish.rs`):

- Weekly access review of Ergon's own accounts and access keys.
- Mail check on new mail in connected Outlook mailboxes: suspicious messages are held for a yes or no. Rule based, so it can miss a clever fake or hold a real message.
- Backups, restore test, updates, free disk and memory (Windows and Linux) and certificate expiry are watched by the box watch (`src/watch.rs`). A bad update is put back automatically; the Windows proof is `packaging/windows/vm-rollback-test.ps1`.

- Every PC with an Ergon node reports what is installed and what is waiting to be updated (Windows 11 and Debian or Ubuntu), plus low disk and certificates that run out within 30 days (`src/pc_inventory.rs`). A PC that is behind (a security update, or five or more updates, or an operating system that no longer gets fixes) gets one Today card with one yes, "update tonight" by default or "now" when asked. After the yes the PC installs only updates it listed itself, and Ergon checks afterwards, from a fresh scan, that they are gone from the list. A failure or a PC that never came on is told to the admin once. Tests: `tests/pc_patching.rs` (the real tunnel, and a real apt upgrade as root).

Not covered: the operating system's own end-of-life dates are a short list inside Ergon, held-back apt packages and Linux distributions other than Debian and Ubuntu are not seen, Windows scanning and updating is proven only where the VM report says so, the operating system under Ergon itself, accounts inside Microsoft, Google and other apps, and mail that never reaches a connected Outlook mailbox. Box Health lists these as Partly or Not covered.

## Updates

- Ergon's own baseline items update with Ergon releases (admin-approved app update with automatic swap-back).
- The app list can also fetch from the curated feed and the Official MCP Registry. Fetched curated changes are staged; an administrator approves them on the Connections page and can undo the last approval. A change that would let an app act without asking, or move its sign-in or traffic, is refused.
- Registry entries only add searchable apps. Installing one still waits for approval.

## Open source considered

- **Used:** the Official MCP Registry (read as data, nothing vendored) and the Model Context Protocol itself.
- **Not embedded:** Nango (Elastic License 2.0, and it would hold company tokens in a second place), n8n (Sustainable Use License, internal use only), Superglue (Functional Source License), Composio and Arcade (their servers that hold credentials are closed). Activepieces' core is MIT, but its embedding and white-label parts are a paid edition and its runtime is far larger than what is needed, so it is reference only.

## Bringing in older company data

`import_records` (agent tool, admin/pm/ae/office) puts a company's earlier data into the shared company database: a workspace file (`.csv`, `.tsv`, `.jsonl`, `.xlsx`, `.json`, `.mbox`, `.eml`, `.vcf`) or rows an agent read from anything else (another app, a database through an MCP server, a page, a video via `learn_task`). One dataset per source, stored a line per row and read a line at a time, so a source can hold up to 1,000,000 rows (2 GB); CSV and JSON-lines files stream, Excel and JSON files load whole (25 MB). Importing again replaces the source, and a failed import keeps the old copy. Agents find it with `query_company_db` tables `imports` (what is there) and `imported` (search the rows), and a line in shared company memory tells every agent it exists.

Administrators can save a source and have Ergon refresh it every N hours (`/api/import/sources`, or `every_hours` on a file import); a failed refresh keeps the old data and puts a note on the administrator's Today list. **Built**, proven over the real server and tools by `tests/import_records.rs`.

### Databases (administrator, `/api/import/sources`)

An administrator can connect a database the company used before. The connection text goes into the encrypted vault and is never shown again; the connection is tried before anything is saved. Without a query, every table comes in as its own dataset (`<source>-<table>`); with a query, only that one SELECT (anything else is refused). Ergon only reads: Postgres and MySQL sessions are set read-only, SQLite opens read-only. Use a read-only account on the old server anyway.

| Source | Status |
|---|---|
| SQLite file | **Built**, proven (`tests/import_databases.rs`) |
| PostgreSQL | **Built**, proven against a real PostgreSQL 16 (TLS checked against public roots; `sslmode=disable` for plain on-site servers) |
| MySQL / MariaDB | **Built**, proven against a real MariaDB 10.11 |
| SQL Server | **Built**, proven against a real SQL Server 2022 (Docker). No encryption: works with servers that allow unencrypted connections (typical for older on-site ones; one that forces encryption is refused). Dates in a custom query should be cast to text |
| Access (.mdb/.accdb) | Built, **not yet proven**. Needs `mdbtools` on the Ergon box; on a Windows PC export the tables to CSV |

`scripts/test-import-databases.sh` starts a throwaway PostgreSQL and MariaDB (and SQL Server when Docker is available) and runs the proofs.

### Mail history (Outlook / Microsoft 365)

An administrator can bring in their own Outlook mailbox (inbox, sent items, archive or all; optionally only the last N days) with read-only Microsoft Graph, one row per message (id, from, to, cc, date, subject, the text the message adds without the quoted thread, whether it has attachments; drafts skipped). After the first run only mail since the last good run is asked for, and rows merge by id, so a refresh is small and never duplicates. It always reads the signed-in person's own mailbox, so a company-wide copy of someone else's mail is never made without that person doing it themselves. **Built**, proven against the stand-in Microsoft service (`tests/plugin_oauth_cloud.rs`: two pages followed, drafts skipped, only GET requests reach the mailbox). **Not proven** on a real Microsoft 365 tenant.

### Updates by key, and documents

Give any import a `key` column (an id) and a re-import updates changed rows, adds new ones and removes nothing, instead of replacing the whole copy. PDF, text and Markdown files come in as rows of file, part and text (one row per PDF page, or per run of paragraphs). A scanned PDF page has no text layer, so it becomes a row saying so until the OCR step lands. `scripts/import_proof.py` is the real-model check that an agent maps unfamiliar exports (odd column names) and answers from them; it needs the model service, so it has not been run in the cloud.

### Business apps and web APIs

`rest` sources read any web address that answers with a JSON list, with a bearer token kept in the vault, following next-page links or page tokens (a link to another host is never followed, so the token cannot leave). Ready-made entries: HubSpot contacts, companies and deals. Airtable and other bearer-token APIs work through the API (`url`, `rows_path`, `next_path` or `next_token_path` + `next_token_param`). `googlesheet` reads a Google Sheet through the signed-in person's own Google account (read only). **Built**, proven against stand-in services (`tests/plugin_oauth_cloud.rs`); **not proven** against real HubSpot, Airtable or Google. **Not built:** QuickBooks (needs an Intuit developer app and its own sign-in; export reports to CSV meanwhile), and APIs that sign in with something other than a bearer token.
