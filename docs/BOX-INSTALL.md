# The company box: one command

One small server runs everything for a company of about 25 people:

- **Coolify** hosts every app (Ergon, the company website, databases, anything an agent adds later).
- **Headscale** is the company's private network. Employees use the normal free Tailscale apps and sign in to `hs.<your domain>`.
- **Ergon** (the company hub, with the admin console) runs as a Coolify app.

Only the network's sign-in address is open to the internet. Ergon, Coolify, ssh and every other app answer only on the private network. A phone or computer that reaches the box's public address without joining the network gets a short page saying how to join (a tiny `ergon-offnet` container; if it cannot start the plain refusal stays).

## Install

Use a fresh server with Debian 12 or Ubuntu 24.04, at least 2 CPUs, 4 GB RAM and 40 GB disk (see "Sizing" below). Open its browser terminal (you are root there) and paste this one line:

```bash
curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/box/install-box.sh | sudo bash
```

With your own domain (set the `A` records of `hs.`, `ergon.` and `coolify.` to the server first; only `hs.` has to be public):

```bash
curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/box/install-box.sh | sudo bash -s -- company.example.com
```

Without a domain it uses `<server-ip-with-dashes>.sslip.io`, which works with no DNS setup. When it finishes it prints the Ergon address, the admin password, the Coolify login, the recovery code (write it down) and a pairing code for your own computer. It is safe to run again; it keeps the settings, passwords and apps.

Options for tests: `--ref TAG` (the Ergon version to build; default the newest release), `--cert FILE --key FILE [--ca FILE]` (your own wildcard certificate instead of Let's Encrypt).

## What the box does

| Rule | How |
|---|---|
| Only `hs.<domain>` is public | Traefik (Coolify's proxy) refuses every https request that does not come from a private-network address (`100.64.0.0/10`). Headscale is served by a TCP route, which that rule does not touch. Plain http only redirects to https. |
| Server ports closed | A firewall (`ergon-box-firewall`) lets the internet reach only 80, 443 and the network's UDP 41641. ssh (22), Coolify (8000) and all other ports answer only from the private network, the box itself and Docker. |
| New apps just work | Every minute `sync-dns.sh` reads the domains of all Coolify apps under your base domain and gives each one a private-network address. An app an agent creates tomorrow opens over the private network within about a minute, and nowhere else. |
| Access rules | Headscale user `admin` may reach everything; everyone else may reach only the box's web ports (80, 443). Change them with Ergon or Headscale's policy. |

ssh now works **only over the private network**: `ssh <user>@<the box's 100.64.x.x address>` from a joined computer. If you ever lose the network, use your hosting provider's web console; `sudo /opt/ergon-box/new-code.sh` there asks for Ergon's admin password and prints a new pairing code for your computer.

Settings and secrets are in `/opt/ergon-box/box.conf` (root only).

## Making one site public

Everything is private by default. To publish one site (for example the company website) give its Coolify app these **custom labels** (Coolify, the app, Configuration, "Custom Labels", with "Readonly labels" turned off), replacing `www.company.example.com`, the port and the name `site`. Point that name's public `A` record at the box. The app keeps no Coolify domain.

```
traefik.enable=true
traefik.tcp.routers.site.entrypoints=https
traefik.tcp.routers.site.rule=HostSNI(`www.company.example.com`)
traefik.tcp.routers.site.tls=true
traefik.tcp.routers.site.tls.certresolver=letsencrypt
traefik.tcp.routers.site.tls.options=http1@file
traefik.tcp.routers.site.service=site
traefik.tcp.services.site.loadbalancer.server.port=80
```

A TCP route is not subject to the private-network rule, so only this site is public; Ergon and Coolify stay private. Leave the company's email records alone; only the website's name moves.

## Sizing and notes

- Tested on 4 CPUs / 8 GB: whole install about 9 minutes, first Ergon build under 6 minutes, 7 GB of disk used, about 1.3 GB RAM idle. 2 CPUs / 4 GB also works; expect the first build to take 10 to 12 minutes.
- Debian 12 and Ubuntu 24.04 behave the same (Ubuntu uses the nf_tables flavour of iptables; its `ufw` is off by default and is not touched).
- Plain `http://` addresses only redirect to https. An app Coolify gives an automatic `http://...sslip.io` name is therefore not reachable from outside.

## Updating and backups

- Ergon: Coolify, the Ergon app, Redeploy (it rebuilds from the same version). To change version, change the branch or tag there.
- Everything of Ergon's is in the `ergon-data` volume, which Coolify keeps across redeploys. Keep the recovery code safe.
- Running the installer again after changes is safe.
- The box re-applies its front-door rules and the "not on the company network" page by itself once a day (`ergon-box-refresh.timer`), using the newest release's installer with `--refresh`. If the result doesn't check out, the previous files are put back. A box installed before this existed needs the installer run once more to get the timer; after that, updates carry the changes. Check the way back without a box with `deploy/box/refresh-test.sh`.

## Tests

`deploy/box/vm-proof.sh` checks a finished box from a computer on its private network (the outside checks use the public address with the private network bypassed).
