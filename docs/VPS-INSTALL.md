# Install Ergon on a server with one command

You need a Linux server (Debian or Ubuntu are the usual choices) and a domain name whose `A` record points at it. Ports 80 and 443 must be open.

```bash
curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/install-server.sh | sudo bash -s -- ergon.example.com
```

It installs Docker if it is missing, starts Ergon and Caddy, and prints the address, the admin password and the recovery code. On a first install it asks you to type the last 4 characters of the recovery code to show you saved it (it asks 3 times at most, and skips the question when nobody is at a keyboard). Caddy gets the HTTPS certificate from Let's Encrypt by itself and renews it. Run it again any time: it keeps the saved settings and password.

Everything is in `/opt/ergon`:

| What | Where |
|---|---|
| Settings and the admin password | `ergon.conf` (only root can read it) |
| Company data | Docker volume `ergon_ergon_data` (survives updates and restarts) |
| Backups | `backups/`, made nightly at 03:15 with Ergon's own backup tool; the newest 14 are kept. Copy them off the server too. They do not contain the vault key (`ERGON_SECRET_KEY` in `ergon.conf`), so keep a copy of `ergon.conf` somewhere else: without it, restored connector passwords and sign-ins cannot be read. Only root can read the backups folder; a log of each nightly run is in `backups/backup.log` |
| Recovery code | `sudo /opt/ergon/recovery-code.sh` prints it again. It is `ERGON_SECRET_KEY` in 8 groups of 8, and it unlocks saved passwords and sign-ins when a backup is restored: put it back as `ERGON_SECRET_KEY` in `ergon.conf`, dashes and all. Keep it in a password manager. Box Health on the Company page stays amber until an admin presses "I've saved the recovery code", and turns amber again if the key changes |
| Update | `sudo /opt/ergon/update.sh`: pulls the newest Ergon, refuses it unless it is signed by Ergon's own release workflow (Sigstore), backs up, and puts the old one back if the new one does not answer. The first install checks the signature the same way |

Options: `--tls-internal` (Caddy's own private certificate, for tests or a server with no public name), `--image` (another Ergon image), `--dir`, `--http-port`, `--https-port`.

This installs the public employee edition (`ghcr.io/cayleb-james2008/ergon`). The company hub with the admin console is built from the repository: see [COOLIFY.md](COOLIFY.md), or pass `--image` with your own registry after `docker login`.

## What has been tested

On a clean Debian 12 virtual machine with no Docker, running the exact command above from GitHub with `--tls-internal`: Docker was installed, Ergon and Caddy came up on ports 80 and 443 (HTTP redirects to HTTPS), the admin signed in over HTTPS, a backup was made and copied to `backups/`, `update.sh` kept Ergon answering, and after a full reboot Ergon came back by itself with the same admin and data. Earlier, with podman and a deliberately bad image, a failed update put the old version back with data intact.

Dec 6, after the security changes, on a fresh Debian 12 VM: the unsigned 0.51.2 image was refused with nothing left running; the recovery code was shown and confirmed (and three wrong answers carried on with a reminder); `ergon.conf` is 600 and `backups/` 700; backups are 600 and hold no `.vault.key`; a deliberately broken update went back to the kept version; a reboot brought everything back. The signed 0.51.3 image passes the same `cosign verify` that `verify-image.sh` runs, and the 0.51.3 `SHA256SUMS` signature passes both `cosign verify-blob` and Ergon's own updater check.

Not tested: a real domain with a Let's Encrypt certificate (needs a public name), and the nightly 03:15 backup actually firing (the schedule entry is in place; the same script was run by hand).
