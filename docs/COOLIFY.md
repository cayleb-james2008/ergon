# Self-Hosting Ergon on Coolify

Run Ergon for a whole team on one small VPS with Coolify. One container, one `/data` volume, no external database. Your only variable cost is model usage (for example one OpenCode Go plan per employee, or one company key).

## Which build do you deploy?

| You want | Deploy | Why |
|---|---|---|
| **The company hub**: employees sign in with their own accounts, the admin console (`/manage`) works, employee PCs can be paired | **Build from this repository** (`Dockerfile`, Option B below) | The root `Dockerfile` builds with the `management` feature. It contains the admin console, the pairing endpoints and the Windows installer hand-out. |
| Employees only, no console, no PC pairing | The public image `ghcr.io/cayleb-james2008/ergon` (Option A) | `Dockerfile.release` builds the public edition with `--no-default-features`: `/manage` and `/api/management/*` answer 404. |

For a company install you almost always want the first row. The public image can not be used to pair employee desktops.

> A container image for a given release exists only if the release workflow got as far as publishing it. Check `https://github.com/cayleb-james2008/ergon/pkgs/container/ergon` for the tag you want. Building from the repository (Option B) never depends on that.

## Option B (company hub): build from Git

1. In Coolify: **+ New Resource → Public/Private Repository**, repository `https://github.com/cayleb-james2008/ergon`, branch `main` (or a release tag).
2. **Build Pack: Dockerfile**, base directory `/`, Dockerfile `Dockerfile`. The first build compiles Rust and takes several minutes on a 2 vCPU VPS; later builds reuse the cache.
3. **Ports Exposes: `8787`** (this is the port the app listens on inside the container; do **not** map it to a host port).
4. **Domains:** `https://ergon.example.com` (your name). Coolify's proxy (Traefik) gets the Let's Encrypt certificate and forwards to port 8787.
5. **Storages:** add a persistent volume mounted at `/data`. Without it everything is lost on redeploy.
6. **Environment variables** (the full list is in the table below). Minimum:
   - `ERGON_PUBLIC_URL=https://ergon.example.com`
   - `ERGON_TRUST_PROXY=1` (set in `docker-compose.coolify.yml`; the image itself no longer believes forwarded addresses)
   - `ERGON_ADMIN_USER=<admin username>` and `ERGON_ADMIN_PASSWORD=<long random password>`: the administrator exists from the first second, so nobody else can claim it.
   - `ERGON_MGMT_ALLOW_IPS=<public address(es) of the admin's office or desktop box>`: who may open `/manage` (see "Admin console access").
   - Model: `ERGON_MODEL_BASE_URL`, `ERGON_MODEL_ID`, and either `ERGON_MODEL_API_KEY` (one company key) or leave the key empty and assign each employee their own key in the management app (**AI Keys**).
7. **Deploy.** Healthy means `GET /api/health` answers 200 (the image's own `ergon healthcheck` does this).
8. Open `https://ergon.example.com`, sign in as the admin, then **Settings → People & sign-in accounts** to create the employee accounts.

## Option A (employees only): prebuilt public image

Paste [docker-compose.coolify.yml](../docker-compose.coolify.yml) into a **Docker Compose** resource and set the domain to `https://ergon.example.com:8787` (the `:8787` tells Coolify which container port to route to). That file uses `expose:` and not `ports:`, so plain HTTP is never published on the VPS's public address.

## Environment variables

| Variable | What it does |
|---|---|
| `ERGON_PUBLIC_URL` | The public `https://` address. Needed for secure cookies, OAuth callbacks and links. |
| `ERGON_TRUST_PROXY=1` | Believe Coolify's proxy about the visitor's address and `https`. Sign-in is enforced whenever this or a public URL is set, even if the process listens on loopback. |
| `ERGON_ADMIN_USER` / `ERGON_ADMIN_PASSWORD` | Create the first administrator at startup. Recommended. Remove the password variable afterwards if you like; the account stays. |
| `ERGON_SETUP_CODE` | Optional. If no admin is pre-set, the first-run page asks for a one-time code. If this is empty, the server generates one, prints it in the container log and stores it in `/data/setup-code.txt`. It stops working once the administrator exists. |
| `ERGON_MGMT_ALLOW_IPS` | Comma list of addresses or CIDRs that may open the admin console through the proxy, e.g. `203.0.113.7,198.51.100.0/24`. Empty = nobody remotely. `*` = anyone who can sign in as an administrator (HTTPS and password only). A forwarded `127.0.0.1` is never accepted as local. |
| `ERGON_MODEL_BASE_URL`, `ERGON_MODEL_ID`, `ERGON_MODEL_API_KEY` | Company default model and key. |
| `ERGON_UPDATE_MODE=off` | A container is updated by redeploying, not by replacing its own binary. |
| `ERGON_SCAN_MODE=1` | Only while IT runs an authorised vulnerability scan. See [ENTERPRISE-SECURITY-REVIEW.md](ENTERPRISE-SECURITY-REVIEW.md). |
| `ERGON_SUPPORT_HUB_URL`, `ERGON_SUPPORT_HUB_SECRET` | Optional: send Help tickets to a support hub (HMAC-signed). |

The variables `ERGON_MODEL`, `ERGON_PROVIDER` and `ERGON_OPENCODE_GO_BASE_URL` are **not read by Ergon**. Use the `ERGON_MODEL_*` names above.

## Let agents deploy, create databases and publish the website (always behind a yes)

In Coolify create an API token (Keys & Tokens, API tokens) with the deploy and write permissions. Then, as the person who looks after the server, add two connectors in Ergon (Settings, Connections, Outbound; or `POST /api/connectors/outbound`). Both keep **require approval** on:

| Connector | Method and address | Header |
|---|---|---|
| Deploy an app | `POST https://<coolify>/api/v1/deploy?uuid=<the app's uuid>` | `Authorization: Bearer {{secret:coolify}}` |
| New Postgres database | `POST https://<coolify>/api/v1/databases/postgresql` | `Authorization: Bearer {{secret:coolify}}` |

Save the token as the secret named `coolify`. An agent then uses `invoke_connector`; a card waits on the person's Today list, and the call leaves only after the yes. For the database, the agent gives `name`, `server_uuid`, `project_uuid` and `environment_name` in the payload.

**Website.** Keep the site in a git folder called `website` in the person's files, with `origin` pointing at the repository Coolify builds from (use an address that carries a write-only deploy token, since nobody can type a password there; the company hub image includes git). When an agent edits pages there it calls `publish_website` (optionally with the id of the deploy connector). One card lists the changed pages. A yes commits and pushes them and runs the deploy connector; a no changes nothing. `tests/coolify_site.rs` proves this against a real git repository and a stand-in Coolify.

**Measuring a website change.** If the company keeps its visit numbers as a table (a spreadsheet in the person's files, or imported data: one row per page per day, dates written `YYYY-MM-DD`, a column each for visits and for the number that matters, such as form submits or call clicks), the agent adds a `watch` to `publish_website`: the table's columns, the pages it changed, the number the change is for and how many days (7 to 28, 14 by default). The same yes then also starts a test. When the days are up (checked hourly) Ergon compares each number with the days before, set against the rest of the site's visits so a slow season is not blamed on the page. A clear drop puts the old page back by itself (a new commit, pushed, deployed the same way it went out) and tells the person; a clear rise asks once whether to share it with the team; anything else leaves the page and says so. One measured change at a time. Only a change visitors can reach is measured: with Vercel set to preview only there is nothing to measure. A page edited again after the change cannot be put back by itself; the person is told. Proven in `tests/site_tests.rs` (a real git folder and bare origin, a stand-in deploy service, a real visit table; only the days are made up) and with the real model in `evidence/site/README.md`. Where the numbers come from in a real company (Plausible, Umami, Google Analytics, Vercel Analytics) is a connection to set up: any of them that can be brought in as a table works.

## Admin console access (`/manage`)

The console is deliberately closed to everyone except the machine it runs on. Behind Coolify the visitor's address reaches Ergon in the `X-Forwarded-For` header, so you open the console by listing the admin's public address in `ERGON_MGMT_ALLOW_IPS` and redeploying. If the admin's address changes often, either list the office network range, reach the VPS over a VPN and list the VPN address, or (knowingly) set `*`. The console always needs an administrator sign-in on top.

## Pairing employee computers

On a hub built as above, **Fleet & Nodes → Add employee workstation** produces one line starting with `ergonpair1.`. The employee downloads `Ergon-Setup.exe` from the GitHub release page, runs it, pastes that line into the single field and clicks Install. Details: `packaging/windows/INSTALL-AND-PAIRING.md`.

## Backups and updates

- **Everything is in `/data`** (accounts, per-person keys encrypted at rest, workspace files, logs). Back up that volume. Ergon also writes zip backups under **Settings → Backups & Recovery**; copy them off the VPS. Those zips leave out the vault key (`/data/.vault.key`, or `ERGON_SECRET_KEY` if you set one) on purpose; keep a copy of it separately, or restored secrets cannot be decrypted.
- **Update:** Coolify **Redeploy** (Option B pulls the latest commit or tag and rebuilds; Option A pulls the newest image). Take a Coolify volume snapshot or a Settings backup first.
- **Roll back:** in Coolify, redeploy the previous commit or tag (Option B) or pin the previous image tag (Option A). Restore the pre-update backup if a release changed the data format.

## Per-employee model seats

Leave `ERGON_MODEL_API_KEY` empty (or set a company-wide key) and an administrator assigns each employee's key in the management app under **AI Keys**; employees cannot set or change their own. Each page shows who has a key, its last four characters, and whether it works (Test). Keys are encrypted per person in `secrets.enc.json` (`0600`) and fall back to the company default if removed.

## Google Workspace and Microsoft 365 sign-in

Because Ergon uses `ERGON_PUBLIC_URL` with `ERGON_TRUST_PROXY=1`, callback URLs are `https://…`. In **Connected apps → Setup sign-in** copy the redirect URI and register that exact URL with Google Cloud or Microsoft Entra.
