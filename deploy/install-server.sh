#!/usr/bin/env bash
# One command to put Ergon on a fresh Linux server with automatic HTTPS.
#
#   curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/install-server.sh | sudo bash -s -- ergon.example.com
#
# Before running: point the domain's DNS "A" record at this server and keep ports 80 and 443 open.
# Installs Docker if it is missing, then runs Ergon and Caddy (which gets and renews the certificate)
# with a persistent data volume, a nightly backup and an update command. Safe to run again: it keeps
# the saved settings and password. Everything lives in /opt/ergon (change with --dir).
#
#   --tls-internal   Caddy's own private certificate instead of Let's Encrypt (tests, or no public DNS)
#   --image IMAGE    another Ergon image (default ghcr.io/cayleb-james2008/ergon:latest)
#   --dir DIR        install folder (default /opt/ergon)
#   --http-port N / --https-port N   host ports (default 80 / 443)
set -euo pipefail
{ # Read to the end before running anything, so a cut-off download never runs half a script.

DOMAIN="" DIR=/opt/ergon IMAGE=ghcr.io/cayleb-james2008/ergon:latest TLS="" HTTP_PORT=80 HTTPS_PORT=443
while [ $# -gt 0 ]; do
  case "$1" in
    --tls-internal) TLS="tls internal"; shift ;;
    --image|--dir|--http-port|--https-port)
      [ $# -ge 2 ] || { echo "error: $1 needs a value" >&2; exit 2; }
      case "$1" in --image) IMAGE="$2" ;; --dir) DIR="$2" ;; --http-port) HTTP_PORT="$2" ;; *) HTTPS_PORT="$2" ;; esac
      shift 2 ;;
    -*) echo "unknown option: $1" >&2; exit 2 ;;
    *) DOMAIN="$1"; shift ;;
  esac
done
[[ "$DOMAIN" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]] || { echo "usage: install-server.sh <domain> [--tls-internal] [--image IMAGE] [--dir DIR]" >&2; exit 2; }
[[ "$HTTP_PORT" =~ ^[0-9]{1,5}$ && "$HTTPS_PORT" =~ ^[0-9]{1,5}$ ]] || { echo "error: ports must be numbers" >&2; exit 2; }
[[ "$IMAGE" =~ ^[A-Za-z0-9./:@_-]+$ ]] || { echo "error: bad image name" >&2; exit 2; }
[ "$(id -u)" = 0 ] || { echo "error: run as root (sudo)" >&2; exit 1; }
[ "$(uname -s)" = Linux ] || { echo "error: Linux only" >&2; exit 1; }

if ! docker compose version >/dev/null 2>&1; then
  echo "Installing Docker..."
  curl -fsSL https://get.docker.com | sh
fi

mkdir -p "$DIR/backups"
chmod 700 "$DIR/backups"
cd "$DIR"

# Settings and the generated admin password. Written once; a re-run keeps them.
if [ ! -f ergon.conf ]; then
  umask 077
  cat > ergon.conf <<CONF
ERGON_IMAGE=$IMAGE
ERGON_DOMAIN=$DOMAIN
ERGON_TLS="$TLS"
HTTP_PORT=$HTTP_PORT
HTTPS_PORT=$HTTPS_PORT
HTTPS_SUFFIX=$([ "$HTTPS_PORT" = 443 ] || echo ":$HTTPS_PORT")
ERGON_SECRET_KEY=$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')
ERGON_ADMIN_USER=admin
ERGON_ADMIN_PASSWORD=$(head -c 256 /dev/urandom | tr -dc 'A-Za-z0-9' | head -c 24)
CONF
  umask 022
  NEW=1
fi
set -a; . ./ergon.conf; set +a

cat > compose.yml <<'YML'
name: ergon
services:
  ergon:
    image: ${ERGON_RUN_IMAGE:-${ERGON_IMAGE}}
    restart: unless-stopped
    expose: ["8787"]
    security_opt: ["no-new-privileges:true"]
    cap_drop: [ALL]
    pids_limit: 1024
    environment:
      ERGON_HOST: 0.0.0.0
      ERGON_PORT: "8787"
      ERGON_DATA_DIR: /data
      ERGON_NO_OPEN: "1"
      ERGON_TRUST_PROXY: "1"
      ERGON_DISABLE_HOST_APP_SCAN: "1"
      ERGON_UPDATE_MODE: "off"
      ERGON_PUBLIC_URL: https://${ERGON_DOMAIN}${HTTPS_SUFFIX}
      ERGON_ALLOWED_HOSTS: ${ERGON_DOMAIN}
      ERGON_ADMIN_USER: ${ERGON_ADMIN_USER}
      ERGON_ADMIN_PASSWORD: ${ERGON_ADMIN_PASSWORD:-}
      # Kept out of the data volume, so backups never carry the key that unlocks their secrets.
      ERGON_SECRET_KEY: ${ERGON_SECRET_KEY:-}
    volumes: ["ergon_data:/data"]
  caddy:
    image: caddy:2-alpine
    restart: unless-stopped
    ports: ["${HTTP_PORT}:80", "${HTTPS_PORT}:443"]
    security_opt: ["no-new-privileges:true"]
    cap_drop: [ALL]
    cap_add: [NET_BIND_SERVICE]
    environment:
      ERGON_DOMAIN: ${ERGON_DOMAIN}
    volumes: ["./Caddyfile:/etc/caddy/Caddyfile:ro", "caddy_data:/data", "caddy_config:/config"]
    depends_on: [ergon]
volumes:
  ergon_data:
  caddy_data:
  caddy_config:
YML

printf '{$ERGON_DOMAIN} {\n\t%s\n\treverse_proxy ergon:8787\n}\n' "$ERGON_TLS" > Caddyfile

cat > backup.sh <<'SH'
#!/usr/bin/env bash
# Makes a backup with Ergon's own tool, copies it here, and keeps the newest 14 copies on this server.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
out=$(docker compose --env-file ergon.conf exec -T ergon ergon backup --json)
f=$(printf '%s' "$out" | sed -n 's/.*"path": *"\([^"]*\)".*/\1/p' | head -1)
[ -n "$f" ] || { echo "backup failed: $out" >&2; exit 1; }
docker compose --env-file ergon.conf cp "ergon:$f" "backups/$(date +%Y%m%d-%H%M%S)-$(basename "$f")"
chmod 600 backups/[0-9]*
ls -1t backups/[0-9]* | tail -n +15 | xargs -r rm -f
echo "backup saved in $PWD/backups"
SH

cat > verify-image.sh <<'SH'
#!/usr/bin/env bash
# Pulls an Ergon image and checks it was built and signed by Ergon's own release workflow (Sigstore,
# no keys to keep). Prints the exact image (by digest) to run. Other images are only pulled.
set -euo pipefail
ref=$1
case "$ref" in
  ghcr.io/cayleb-james2008/ergon[:@]*) docker pull -q "$ref" >/dev/null ;;
  *) docker pull -q "$ref" >/dev/null 2>&1 || docker image inspect "$ref" >/dev/null ;; # a locally built image is fine
esac
pinned=$(docker inspect --format '{{if .RepoDigests}}{{index .RepoDigests 0}}{{end}}' "$ref")
[ -n "$pinned" ] || pinned=$ref
case "$ref" in
  ghcr.io/cayleb-james2008/ergon:*|ghcr.io/cayleb-james2008/ergon@*)
    docker run --rm ghcr.io/sigstore/cosign/cosign:v3.1.6 verify "$pinned" \
      --certificate-identity-regexp '^https://github.com/cayleb-james2008/ergon/\.github/workflows/release\.yml@refs/' \
      --certificate-oidc-issuer https://token.actions.githubusercontent.com >/dev/null \
      || { echo "refused: $pinned is not signed by Ergon's release workflow" >&2; exit 1; } ;;
esac
echo "$pinned"
SH

cat > update.sh <<'SH'
#!/usr/bin/env bash
# Backs up, pulls and checks the newest Ergon, restarts it, and puts the old one back if the new one does not answer.
set -euo pipefail
cd "$(dirname "$0")"
dc() { docker compose --env-file ergon.conf "$@"; }
set_run() { sed -i '/^ERGON_RUN_IMAGE=/d' ergon.conf; echo "ERGON_RUN_IMAGE=$1" >> ergon.conf; }
img=$(sed -n 's/^ERGON_IMAGE=//p' ergon.conf)
old=$(docker inspect --format '{{.Image}}' "$(dc ps -q ergon)" 2>/dev/null || true)
[ -n "$old" ] || { echo "Ergon is not running; start it first: docker compose --env-file ergon.conf up -d" >&2; exit 1; }
new=$(./verify-image.sh "$img")
./backup.sh
set_run "$new"
dc up -d
for _ in $(seq 1 30); do
  if dc exec -T ergon ergon healthcheck >/dev/null 2>&1; then echo "Ergon is up to date and answering."; exit 0; fi
  sleep 2
done
echo "The new version did not answer; going back to the previous one." >&2
docker tag "$old" ergon-previous:kept
set_run ergon-previous:kept
dc up -d
exit 1
SH
chmod +x backup.sh update.sh verify-image.sh

cat > recovery-code.sh <<'SH'
#!/usr/bin/env bash
# Prints the recovery code: the key that unlocks saved passwords when a backup is restored.
set -euo pipefail
cd "$(dirname "$0")"
k=$(sed -n 's/^ERGON_SECRET_KEY=//p' ergon.conf)
[ -n "$k" ] || { echo "no ERGON_SECRET_KEY in $PWD/ergon.conf" >&2; exit 1; }
# 64 hex characters in 8 groups of 8; Ergon takes it back as ERGON_SECRET_KEY with or without the dashes.
if [[ "$k" =~ ^[0-9a-fA-F]{64}$ ]]; then printf '%s\n' "$k" | tr a-f A-F | sed 's/.\{8\}/&-/g; s/-$//'; else printf '%s\n' "$k"; fi
SH
chmod 700 recovery-code.sh
printf '15 3 * * * root %s/backup.sh >>%s/backups/backup.log 2>&1\n' "$DIR" "$DIR" > /etc/cron.d/ergon-backup || echo "note: could not schedule the nightly backup" >&2

# A fresh install (or a re-run with no pinned version yet) starts from a checked, signed image.
if ! grep -q '^ERGON_RUN_IMAGE=' ergon.conf; then
  run=$(./verify-image.sh "$ERGON_IMAGE")
  echo "ERGON_RUN_IMAGE=$run" >> ergon.conf
  export ERGON_RUN_IMAGE=$run
fi
docker compose --env-file ergon.conf up -d

echo "Waiting for Ergon..."
for _ in $(seq 1 60); do
  if curl -ksf --resolve "$ERGON_DOMAIN:$HTTPS_PORT:127.0.0.1" "https://$ERGON_DOMAIN:$HTTPS_PORT/api/health" >/dev/null; then ok=1; break; fi
  sleep 2
done
[ "${ok:-}" = 1 ] || { echo "Ergon did not answer yet. Check: cd $DIR && docker compose logs" >&2; exit 1; }

# The first run that gets this far shows the password and recovery code, even if an earlier run stopped early.
[ -f .first-start-done ] || NEW=1
touch .first-start-done

echo
echo "Ergon is running: https://$ERGON_DOMAIN$HTTPS_SUFFIX"
if [ "${NEW:-}" = 1 ]; then echo "Sign in as admin. Password (also saved in $DIR/ergon.conf): $ERGON_ADMIN_PASSWORD"; fi
echo "Update: sudo $DIR/update.sh     Backup now: sudo $DIR/backup.sh (runs nightly at 03:15)"
echo "Recovery code: sudo $DIR/recovery-code.sh"

if [ "${NEW:-}" = 1 ]; then
  code=$(./recovery-code.sh)
  cat <<MSG

======================================================================
  RECOVERY CODE - write this down or store it in a password manager.
  Without it, a backup cannot unlock saved passwords.

      $code

  Show it again any time: sudo $DIR/recovery-code.sh
======================================================================

MSG
  # Ask only when someone is at a keyboard (with curl | bash, stdin is the script, so use the terminal).
  if ( exec </dev/tty ) 2>/dev/null; then
    saved=""
    for _ in 1 2 3; do
      printf 'Type the last 4 characters of the code to confirm you saved it: ' >/dev/tty
      read -r -t 600 ans </dev/tty || break
      if [ "$(printf '%s' "$ans" | tr a-z A-Z)" = "${code: -4}" ]; then saved=1; break; fi
      echo "That does not match the end of the code above." >/dev/tty
    done
    if [ -n "$saved" ]; then echo "Thank you. Keep it somewhere safe."
    else echo "Not confirmed. Box Health in Ergon will keep reminding admins until the code is marked saved." >&2; fi
  fi
fi
}
