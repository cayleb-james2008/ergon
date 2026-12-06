# Install Ergon on a server with one command

You need a Linux server (Debian or Ubuntu are the usual choices) and a domain name whose `A` record points at it. Ports 80 and 443 must be open.

```bash
curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/install-server.sh | sudo bash -s -- ergon.example.com
```

It installs Docker if it is missing, starts Ergon and Caddy, and prints the address and the admin password. Caddy gets the HTTPS certificate from Let's Encrypt by itself and renews it. Run it again any time: it keeps the saved settings and password.

Everything is in `/opt/ergon`:

| What | Where |
|---|---|
| Settings and the admin password | `ergon.conf` (only root can read it) |
| Company data | Docker volume `ergon_ergon_data` (survives updates and restarts) |
| Backups | `backups/`, made nightly at 03:15 with Ergon's own backup tool; the newest 14 are kept. Copy them off the server too |
| Update | `sudo /opt/ergon/update.sh`: backs up, pulls the newest Ergon, and puts the old one back if the new one does not answer |

Options: `--tls-internal` (Caddy's own private certificate, for tests or a server with no public name), `--image` (another Ergon image), `--dir`, `--http-port`, `--https-port`.

This installs the public employee edition (`ghcr.io/cayleb-james2008/ergon`). The company hub with the admin console is built from the repository: see [COOLIFY.md](COOLIFY.md), or pass `--image` with your own registry after `docker login`.

## What has been tested

Run with rootless podman as the Docker engine, the real public image (v0.51.2) and `--tls-internal`: sign-in over HTTPS through Caddy (HTTP/2) works and a wrong password is refused, a backup is made and copied out, an update pulls and keeps Ergon answering, a bad image is detected and the old one comes back with the data and admin intact, and plain HTTP is redirected to HTTPS.

Not tested: installing Docker on a clean machine, a real domain with a Let's Encrypt certificate, ports 80 and 443 (tests used 18480 and 18443), and the nightly cron entry. The update's pull step was not run together with the bad-image case (the bad image was local only).
