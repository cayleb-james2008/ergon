# Self-hosting Ergon for a company on Coolify

One small server runs everything: Ergon (one program), its data folder, HTTPS and backups. Your only running costs are the server (about $20 to $40 a month for 4 to 8 GB) and the AI seats (OpenCode Go Teams, $20 per member per month, 2-member minimum).

## Before you start

- A VPS with Coolify installed (4 GB RAM is enough for a team of 25), and a domain name pointed at it, for example `ergon.yourcompany.com`.
- An OpenCode account with a **Go Teams** workspace. In the OpenCode console, open **Settings > Privacy** and set **Regions** to **Global**. DeepSeek models are blocked until you do.
- Optional but recommended: a bucket on any S3-compatible storage (Backblaze B2, Wasabi, Cloudflare R2, AWS S3) for off-server backups.

## Deploy

1. In Coolify choose **+ New Resource > Docker Compose** and paste [docker-compose.coolify.yml](../docker-compose.coolify.yml).
2. Under the `ergon` service set the domain with the port, `https://ergon.yourcompany.com:8787`. The `:8787` tells the proxy which port the app listens on. Coolify then fills in `SERVICE_URL_ERGON_8787` and Ergon learns its public address on its own.
3. Under **Environment Variables** set:

   | Variable | What to put |
   |---|---|
   | `ERGON_SECRET_KEY` | **Required.** A long random value (for example the output of `openssl rand -hex 32`). Save it in your password manager. It encrypts saved logins and personal AI keys, and is kept out of the data folder so a copied backup cannot be opened. Losing it means re-entering those secrets. |
   | `ERGON_MODEL_API_KEY` | Optional company-wide fallback AI key. Leave empty if every employee uses their own seat key. |
   | `ERGON_SETUP_CODE` | Optional. A code you choose (8+ characters) for creating the first admin. If empty, Ergon prints a random one in the log. |
   | `ERGON_BACKUP_OFFSITE_KIND`, `ERGON_BACKUP_S3_ENDPOINT`, `ERGON_BACKUP_S3_BUCKET`, `ERGON_BACKUP_S3_REGION`, `ERGON_BACKUP_S3_ACCESS_KEY`, `ERGON_BACKUP_S3_SECRET_KEY` | Off-server backups. Set `ERGON_BACKUP_OFFSITE_KIND=s3` and the bucket details. |

   The model defaults need no changes: `ERGON_MODEL_BASE_URL=https://opencode.ai/inference/go/openai/v1` and `ERGON_MODEL_ID=deepseek-v4.1-flash`.
4. Click **Deploy**. Coolify waits for the health check and switches the domain to HTTPS.
5. Open the domain. The first screen asks for a **setup code** and the admin account details. Use `ERGON_SETUP_CODE`, or read the code from the container log (`ergon: first-time setup code: ...`). Only whoever has the code can create the first admin.
6. Add employees under **Settings > Users**.

The container's port is not published to the internet. Only Coolify's proxy can reach it, which is what keeps logins on HTTPS.

### If the image can't be pulled

The image comes from `ghcr.io/cayleb-james2008/ergon:latest`. If Coolify reports "denied", the package is still private. In GitHub, open the package settings for `ergon` and change visibility to **Public**, or add GitHub registry credentials in Coolify.

## Each employee's AI seat

Go Teams gives every member their own allowance. Each employee opens **Settings > Model connection > Personal AI seat key**, picks **OpenCode Go (DeepSeek v4.1 Flash)**, pastes their own key and saves. Keys are encrypted per person and fall back to the company key if cleared. Service accounts are not covered by Go Teams, so don't run shared automation on one shared key.

## Backups and restore

- Ergon makes a full backup every 24 hours (`ERGON_BACKUP_INTERVAL_HOURS`) and keeps the last 14. Local copies live in the data volume, which is the same disk as the data, so **set the S3 values** or they won't survive a lost server.
- Each backup is checked against a fingerprint list, so a damaged or tampered copy is refused on restore.
- To restore on a new server: deploy as above with the **same `ERGON_SECRET_KEY`**, stop the app in Coolify, then run once on the server:

  ```
  docker run --rm -v <volume-name>:/data ghcr.io/cayleb-james2008/ergon:latest \
    restore /data/backups/<backup-file>.zip --data /data --force
  ```

  Download the backup from your S3 bucket into the volume's `backups` folder first. Start the app again afterwards.
- The scheduled backup builds the archive in memory and refuses data above 512 MiB. If your data grows past that, tell us before it happens.

## Upgrades

In Coolify click **Redeploy** to pull the newest image. Data stays in the `ergon_data` volume. Take a manual backup first under **Settings > Backups**.

## Google Workspace and Microsoft 365 sign-in

Open **Connected apps > Setup sign-in**, copy the redirect address (`https://ergon.yourcompany.com/api/plugins/oauth/callback`), and register that exact address in Google Cloud Console or Microsoft Entra. Then everyone can connect with one click.

## Build from source instead

In Coolify add the repository with **Build Pack: Dockerfile**, mount a volume at `/data`, expose port `8787`, and set the same environment variables.
