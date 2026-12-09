# Real-Mailbox Import Runbook (Microsoft 365 & Google Workspace)

Ergon sweeps a company's existing email and calendar **read-only** to discover staff roles, clients/suppliers, tools, repeated jobs, and multi-step workflows (`company_map`).

## Safe Read-Only Path

### 1. Microsoft 365 (Outlook Mail & Calendar)
- **OAuth2 sign-in:** Connect in **Settings -> Connections -> Sign in with Microsoft** (PKCE `S256` flow; refresh and access tokens are encrypted at rest in `0600` `secrets.enc.json`).
- **Least-privilege scopes:** Request read-only Graph scopes only (`Mail.Read`, `Calendars.Read`, `User.Read`, `offline_access`). Never request `Mail.Send` or `Mail.ReadWrite` for a sweep-only account.
- **Per-person isolation:** `src/import_mail.rs` calls `/me/mailFolders/{inbox|sentitems|archive}/messages` and `/me/events` for the signed-in person only (`$select` limited to headers/body, `isDraft == false` filter, incremental `receivedDateTime` watermark). Nothing is modified or sent.
- **Schedule:** Register a recurring source under **Settings -> Bring in old data** (`kind: "outlook"` / `"outlook_calendar"`, `every_hours: 24`).

### 2. Google Workspace (Gmail & Google Calendar)
- **OAuth2 sign-in:** Connect in **Settings -> Connections -> Sign in with Google** (PKCE `S256` flow, encrypted in `secrets.enc.json`).
- **Least-privilege scopes:** Request read-only scopes (`https://www.googleapis.com/auth/gmail.readonly`, `https://www.googleapis.com/auth/calendar.readonly`).
- **Offline export alternative (no OAuth2 required):** Export mailbox archives as `.mbox` (Google Takeout) and calendars as `.ics`, drop them into the administrator workspace, and run `POST /api/import/sources` with `kind: "file"`.

## Verification Status

- Loopback OAuth2 PKCE (`S256`), token encryption/refresh, and live Ethereal SMTP/IMAPS intake are proven (`MVP-05a`).
- Live sweep against an external production **Microsoft 365** or **Google Workspace** tenant (`DIGITAL-MAILBOX-REAL`) remains **`blocked-on-owner`** until owner tenant OAuth2 client IDs and dedicated test mailboxes are provisioned.
