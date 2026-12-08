#!/usr/bin/env bash
# One command to turn a fresh Debian 12 / Ubuntu 24.04 server into the company box:
# Coolify (hosts everything), Headscale (the private network) and the Ergon hub, with only the
# network's sign-in address open to the internet.
#
#   curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/box/install-box.sh | sudo bash
#
# An optional first argument is the base domain (default <public-ip-with-dashes>.sslip.io, which needs no DNS):
#   hs.<base> network sign-in   ergon.<base> Ergon   coolify.<base> Coolify
# Safe to run again: it keeps the saved settings, passwords and apps.
#
#   --ref REF                      git tag/branch Coolify builds Ergon from (default: newest release)
#   --cert F --key K [--ca CA]     your own wildcard certificate for *.<base> instead of Let's Encrypt (tests)
#   --ca CA                        on its own: also trust this authority for the certificate service (tests)
#   --refresh                      only re-apply the proxy rules and the off-network page (run daily by the box itself)
set -euo pipefail
{ # Read to the end before running anything, so a cut-off download never runs half a script.

BASE_ARG="" REF_ARG="" CERT="" KEY="" CA="" REFRESH=""
while [ $# -gt 0 ]; do
  case "$1" in
    --ref|--cert|--key|--ca)
      [ $# -ge 2 ] || { echo "error: $1 needs a value" >&2; exit 2; }
      case "$1" in --ref) REF_ARG="$2" ;; --cert) CERT="$(realpath "$2")" ;; --key) KEY="$(realpath "$2")" ;; *) CA="$(realpath "$2")" ;; esac
      shift 2 ;;
    --refresh) REFRESH=1; shift ;;
    -*) echo "unknown option: $1" >&2; exit 2 ;;
    *) BASE_ARG="$1"; shift ;;
  esac
done
[ "$(id -u)" = 0 ] || { echo "error: run as root (sudo)" >&2; exit 1; }
[ "$(uname -s)" = Linux ] || { echo "error: Linux only" >&2; exit 1; }
[ -z "$CERT$KEY" ] || { [ -f "$CERT" ] && [ -f "$KEY" ]; } || { echo "error: --cert and --key must both be files" >&2; exit 2; }

START=$(date +%s)
DIR=/opt/ergon-box CONF=/opt/ergon-box/box.conf
REPO=https://github.com/cayleb-james2008/ergon
API=http://127.0.0.1:8000/api/v1
step() { printf '\n== %s\n' "$*"; }
die() { echo "error: $*" >&2; exit 1; }
wait_for() { # wait_for SECONDS WHAT COMMAND...
  local t=$1 what=$2; shift 2
  for _ in $(seq 1 "$t"); do if "$@" >/dev/null 2>&1; then return 0; fi; sleep 1; done
  die "gave up waiting for $what"
}
rand() { head -c 256 /dev/urandom | tr -dc 'A-Za-z0-9' | head -c "$1"; }

step "Preparing"
export DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a
if [ -z "$REFRESH" ]; then
  apt-get update -qq
  apt-get install -y -qq curl jq openssl iptables ca-certificates >/dev/null
fi
mkdir -p "$DIR/headscale"; chmod 700 "$DIR"
if [ -f "$CONF" ]; then NEW=""; else NEW=1; fi
touch "$CONF"; chmod 600 "$CONF"
save() { sed -i "/^$1=/d" "$CONF"; printf '%s=%q\n' "$1" "$2" >> "$CONF"; }
# shellcheck disable=SC1090
. "$CONF"
BASE=${BASE_ARG:-${BASE:-}}
if [ -z "$BASE" ]; then
  ip=$(curl -4fsS --max-time 10 https://api.ipify.org || true)
  [[ "$ip" =~ ^[0-9]+(\.[0-9]+){3}$ ]] || ip=$(ip -4 route get 1.1.1.1 | sed -n 's/.* src \([0-9.]*\).*/\1/p')
  BASE="${ip//./-}.sslip.io"
fi
[[ "$BASE" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]] || die "bad base domain: $BASE"
save BASE "$BASE"
REF=${REF_ARG:-${REF_SAVED:-}}
if [ -z "$REF" ]; then
  REF=$(git ls-remote --tags --sort=-v:refname "$REPO" 'v*' 2>/dev/null | sed -n 's|.*refs/tags/\(v[0-9.]*\)$|\1|p' | head -1)
  [ -n "$REF" ] || die "could not find the newest Ergon release"
fi
save REF_SAVED "$REF"
HS_HOST=hs.$BASE ERGON_HOST=ergon.$BASE COOLIFY_HOST=coolify.$BASE
[ -n "${COOLIFY_PASSWORD:-}" ] || save COOLIFY_PASSWORD "$(rand 20)-7aZ"  # Coolify insists on a symbol, a digit and both cases
[ -n "${ERGON_ADMIN_PASSWORD:-}" ] || save ERGON_ADMIN_PASSWORD "$(rand 24)"
[ -n "${ERGON_SECRET_KEY:-}" ] || save ERGON_SECRET_KEY "$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
. "$CONF"
COOLIFY_EMAIL=admin@$BASE

if [ -n "$CA" ]; then
  cp "$CA" /usr/local/share/ca-certificates/ergon-box-ca.crt
  update-ca-certificates >/dev/null
fi

core_setup() {
# ---- 1. Coolify -------------------------------------------------------------------------------
step "Coolify"
if ! docker ps -a --format '{{.Names}}' 2>/dev/null | grep -qx coolify; then
  ROOT_USERNAME=admin ROOT_USER_EMAIL=$COOLIFY_EMAIL ROOT_USER_PASSWORD=$COOLIFY_PASSWORD AUTOUPDATE=false \
    bash -c 'curl -fsSL https://cdn.coollabs.io/coolify/install.sh | bash'
fi
wait_for 300 "Coolify" bash -c '[ "$(docker inspect -f "{{.State.Health.Status}}" coolify)" = healthy ]'
tinker() { docker exec coolify php artisan tinker --execute="$1" 2>&1; }
# Coolify creates the first account a little after it reports healthy.
wait_for 300 "Coolify's admin account" bash -c 'docker exec coolify php artisan tinker --execute="echo \App\Models\User::count();" 2>&1 | grep -qx "[1-9][0-9]*"'

# ---- 2. API token, instance address -----------------------------------------------------------
step "Coolify access for Ergon and the box"
mint() { # mint NAME ABILITIES -> prints the token
  tinker '$u=\App\Models\User::where("email","'"$COOLIFY_EMAIL"'")->first(); $t=$u->createToken("'"$1"'",'"$2"',null,$u->teams()->first()->id); echo "TOKEN:".$t->plainTextToken;' | sed -n 's/^TOKEN://p'
}
if [ -z "${COOLIFY_TOKEN:-}" ]; then
  tinker '$s=\App\Models\InstanceSettings::get(); $s->is_api_enabled=true; $s->is_registration_enabled=false; $s->save();' >/dev/null
  save COOLIFY_TOKEN "$(mint ergon-box '["read","write","deploy"]')"
  save COOLIFY_READ_TOKEN "$(mint ergon-box-dns '["read"]')"
  . "$CONF"
fi
[ -n "$COOLIFY_TOKEN" ] && [ -n "$COOLIFY_READ_TOKEN" ] || die "could not create the Coolify API tokens"
api() { local m=$1 p=$2; shift 2; curl -sS --fail-with-body -X "$m" -H "Authorization: Bearer $COOLIFY_TOKEN" -H 'Content-Type: application/json' "$API$p" "$@"; }
wait_for 180 "the Coolify API" api GET /version

# Starts Coolify's proxy (Traefik) the way its own setup page does.
SERVER=$(api GET /servers | jq -r '.[0].uuid')
if ! docker ps --format '{{.Names}}' | grep -qx coolify-proxy; then
  api POST "/servers/$SERVER/validate" >/dev/null
  wait_for 240 "the proxy" bash -c 'docker ps --format "{{.Names}}" | grep -qx coolify-proxy'
fi

# ---- 3. Headscale and Ergon in Coolify --------------------------------------------------------
step "Headscale (the private network)"
cat > "$DIR/headscale/config.yaml" <<YML
server_url: https://$HS_HOST
listen_addr: 0.0.0.0:8080
metrics_listen_addr: 127.0.0.1:9090
grpc_listen_addr: 127.0.0.1:50443
noise:
  private_key_path: /var/lib/headscale/noise_private.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
derp:
  server:
    enabled: false
  urls:
    - https://controlplane.tailscale.com/derpmap/default
database:
  type: sqlite
  sqlite:
    path: /var/lib/headscale/db.sqlite
policy:
  mode: database
dns:
  magic_dns: true
  base_domain: net.$BASE
  # Only the box's own names go through the private network: everything else keeps using the office's
  # own name server, so its file servers and printers are still found.
  override_local_dns: false
  nameservers:
    global: []
    split:
      $BASE: [1.1.1.1, 9.9.9.9]
  extra_records_path: /etc/headscale/extra-records.json
unix_socket: /var/run/headscale/headscale.sock
logtail:
  enabled: false
YML
[ -f "$DIR/headscale/extra-records.json" ] || echo '[]' > "$DIR/headscale/extra-records.json"
chmod 644 "$DIR/headscale/extra-records.json"

if [ -z "${PROJECT:-}" ]; then
  save PROJECT "$(api POST /projects -d '{"name":"Company box"}' | jq -r .uuid)"; . "$CONF"
fi
HS_COMPOSE=$(cat <<YML
services:
  headscale:
    image: headscale/headscale:v0.29.7
    command: serve
    restart: unless-stopped
    volumes:
      - $DIR/headscale:/etc/headscale
      - headscale-data:/var/lib/headscale
volumes:
  headscale-data:
YML
)
if [ -z "${HS_SERVICE:-}" ]; then
  body=$(jq -n --arg p "$PROJECT" --arg s "$SERVER" --arg c "$(printf '%s' "$HS_COMPOSE" | base64 -w0)" \
    '{name:"headscale",project_uuid:$p,server_uuid:$s,environment_name:"production",docker_compose_raw:$c,connect_to_docker_network:true,instant_deploy:true}')
  save HS_SERVICE "$(api POST /services -d "$body" | jq -r .uuid)"; . "$CONF"
else
  api POST "/services/$HS_SERVICE/start" >/dev/null || true
fi
hs_name() { docker ps --format '{{.Names}} {{.Image}}' | sed -n 's|^\(.*\) headscale/headscale:v0.29.7$|\1|p' | head -1; }
wait_for 300 "Headscale" bash -c 'n=$(docker ps --format "{{.Names}} {{.Image}}" | sed -n "s|^\(.*\) headscale/headscale:v0.29.7\$|\1|p" | head -1); [ -n "$n" ] && docker exec "$n" headscale users list'
HS=$(hs_name)
hs() { docker exec "$HS" headscale "$@"; }
}

# True when the proxy that is running really refuses addresses outside the private network.
rules_live() {
  docker inspect coolify-proxy --format '{{.Config.Cmd}}' | grep -q 'https.http.middlewares=tailnet-only' &&
    [ "$(curl -sk -o /dev/null -m 10 -w '%{http_code}' --resolve "$COOLIFY_HOST:443:127.0.0.1" "https://$COOLIFY_HOST/")" = 403 ]
}
proxy_setup() {
# ---- 4. Proxy: private network only, Headscale public -----------------------------------------
step "Proxy rules"
PROXY=/data/coolify/proxy
if [ -n "$CERT" ]; then
  mkdir -p "$PROXY/certs"; cp "$CERT" "$PROXY/certs/fullchain.pem"; cp "$KEY" "$PROXY/certs/key.pem"; chmod 600 "$PROXY/certs/key.pem"
  TLS_CERTS='  certificates:
    - certFile: /traefik/certs/fullchain.pem
      keyFile: /traefik/certs/key.pem'
  HS_TLS='{ options: http1 }'
else
  [ -z "$CA" ] || cp "$CA" "$PROXY/acme-ca.pem"
  TLS_CERTS=""
  HS_TLS='{ certResolver: letsencrypt, options: http1 }'
fi
# A phone that has not joined the private network is told so in plain words (still a 403), not a bare "Forbidden".
# The page is a tiny static server; if it cannot start, the plain 403 stays and nothing else changes.
mkdir -p "$PROXY/offnet" "$PROXY/dynamic"
cat > "$PROXY/offnet/index.html" <<HTML
<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Ergon: join the company network</title>
<style>body{font:16px/1.5 system-ui,sans-serif;margin:0;padding:24px;background:#f6f7f9;color:#13151a}main{max-width:30rem;margin:8vh auto 0;background:#fff;border:1px solid #e3e5ea;border-radius:14px;padding:22px}h1{font-size:20px;font-weight:500;margin:0 0 6px}p,li{color:#4f5668;margin:6px 0}code{background:#eef0f4;border-radius:6px;padding:1px 6px;color:#13151a;overflow-wrap:anywhere}</style></head>
<body><main><h1>This phone is not on the company network yet</h1>
<p>Ergon is private to your company, so a phone has to join the company network first. It takes a minute, once.</p>
<ol><li>Install the <b>Tailscale</b> app on this phone.</li>
<li>In its settings, choose the alternate server <code>https://$HS_HOST</code>.</li>
<li>Ask your administrator to approve the phone (or, on your computer, ask Ergon: &ldquo;add my phone&rdquo;).</li>
<li>Scan the code again.</li></ol></main></body></html>
HTML
OFFNET_MW="" OFFNET_REJECT="" OFFNET_MW_YML="" OFFNET_SVC_YML=""
docker rm -f ergon-offnet >/dev/null 2>&1 || true
if docker run -d --name ergon-offnet --restart unless-stopped --network coolify -v "$PROXY/offnet:/www:ro" busybox:stable httpd -f -p 80 -h /www >/dev/null 2>&1; then
  # The refusal is sent as 418 so only it is replaced by the page (Ergon's own 403 answers pass through), then shown as 403.
  OFFNET_MW="offnet-page, "
  OFFNET_REJECT='        rejectStatusCode: 418'
  OFFNET_MW_YML='    offnet-page:
      errors:
        status: ["418"]
        statusRewrites:
          "418": 403
        service: offnet
        query: "/"'
  OFFNET_SVC_YML='  services:
    offnet:
      loadBalancer:
        servers:
          - url: "http://ergon-offnet:80"'
fi
# Headscale speaks plain HTTP/1.1 behind the TCP router, so only that is offered (no HTTP/2).
cat > "$PROXY/dynamic/ergon-box.yaml" <<YML
http:
  middlewares:
    tailnet-ips:
      ipAllowList:
        sourceRange: ["100.64.0.0/10", "fd7a:115c:a1e0::/48"]
$OFFNET_REJECT
    tailnet-only:
      chain:
        middlewares: [${OFFNET_MW}tailnet-ips]
$OFFNET_MW_YML
$OFFNET_SVC_YML
tcp:
  routers:
    headscale:
      entryPoints: [https]
      rule: HostSNI(\`$HS_HOST\`)
      tls: $HS_TLS
      service: headscale
  services:
    headscale:
      loadBalancer:
        servers:
          - address: "$HS:8080"
tls:
  options:
    http1:
      alpnProtocols: [http/1.1]
$TLS_CERTS
YML
# Plain http only ever redirects to https (where the rule above applies); Let's Encrypt's own checks still get through.
# Coolify keeps the proxy settings itself; saving them through Coolify keeps this change across restarts.
ACME_CA=""
[ ! -f "$PROXY/acme-ca.pem" ] || ACME_CA='      - \x27--certificatesresolvers.letsencrypt.acme.cacertificates=/traefik/acme-ca.pem\x27\n'
proxy_rules() {
  tinker '
$s=\App\Models\InstanceSettings::get(); $s->fqdn="https://'"$COOLIFY_HOST"'"; $s->save();
$server=\App\Models\Server::where("name","localhost")->first();
$server->setupDynamicProxyConfiguration();
$c=\App\Actions\Proxy\GetProxyConfiguration::run($server);
$n=preg_replace("/^.*(tailnet-only|http\.redirections|acme\.cacertificates).*\n/m","",$c);
$n=str_replace("      - \x27--entrypoints.https.address=:443\x27\n","      - \x27--entrypoints.https.address=:443\x27\n      - \x27--entrypoints.https.http.middlewares=tailnet-only@file\x27\n      - \x27--entrypoints.http.http.redirections.entrypoint.to=https\x27\n      - \x27--entrypoints.http.http.redirections.entrypoint.scheme=https\x27\n'"$ACME_CA"'",$n);
if ($n !== $c) { \App\Actions\Proxy\SaveProxyConfiguration::run($server,$n); \App\Actions\Proxy\StartProxy::run($server,false,true,true); }' >/dev/null
  wait_for 60 "the proxy" bash -c '[ "$(docker inspect -f "{{.State.Health.Status}}" coolify-proxy)" = healthy ]'
}
# Coolify's own first proxy start can still be finishing and overwrite the change, so check and repeat.
for try in 1 2 3 4; do
  proxy_rules; sleep 10
  rules_live && break
  [ "$try" != 4 ] || die "could not add the private-network rule to Coolify's proxy"
done
}

# ---- --refresh: only re-apply the proxy rules and the off-network page, with a way back ---------
# Run by ergon-box-refresh.timer with the newest release's installer, so a box picks up changes to this part
# without anyone running the whole installer again. If the result does not check out, the old files go back.
refresh_main() {
  [ -f "$CONF" ] && [ -n "${COOLIFY_TOKEN:-}" ] || die "this is not an installed box"
  tinker() { docker exec coolify php artisan tinker --execute="$1" 2>&1; }
  hs_name() { docker ps --format '{{.Names}} {{.Image}}' | sed -n 's|^\(.*\) headscale/headscale:v0.29.7$|\1|p' | head -1; }
  HS=$(hs_name); [ -n "$HS" ] || die "Headscale is not running"
  PROXY=/data/coolify/proxy
  keep=$(mktemp -d)
  [ ! -d "$PROXY/dynamic" ] || cp -a "$PROXY/dynamic" "$keep/dynamic"
  [ ! -d "$PROXY/offnet" ] || cp -a "$PROXY/offnet" "$keep/offnet"
  had=$(docker ps -a -q -f name='^ergon-offnet$')
  healthy() { rules_live && [ "$(curl -sk -o /dev/null -m 10 -w '%{http_code}' --resolve "$HS_HOST:443:127.0.0.1" "https://$HS_HOST/health")" = 200 ]; }
  if ( proxy_setup ) && healthy; then
    echo "refresh: proxy rules and off-network page are current"
  else
    echo "refresh: the check failed, putting the previous files back" >&2
    [ ! -d "$keep/dynamic" ] || cp -a "$keep/dynamic/." "$PROXY/dynamic/"
    [ ! -d "$keep/offnet" ] || cp -a "$keep/offnet/." "$PROXY/offnet/"
    docker rm -f ergon-offnet >/dev/null 2>&1 || true
    [ -z "$had" ] || docker run -d --name ergon-offnet --restart unless-stopped --network coolify -v "$PROXY/offnet:/www:ro" busybox:stable httpd -f -p 80 -h /www >/dev/null 2>&1 || true
    rm -rf "$keep"; exit 1
  fi
  rm -rf "$keep"
}

if [ -n "$REFRESH" ]; then refresh_main; exit 0; fi
core_setup
proxy_setup

# ---- Headscale users, API key, first policy -----------------------------------------------------
step "Private network accounts"
hs_user() { # prints the numeric id, creating the user if needed
  hs users list -o json | jq -e -r --arg n "$1" '.[]|select(.name==$n)|.id' 2>/dev/null || { hs users create "$1" >/dev/null; hs users list -o json | jq -r --arg n "$1" '.[]|select(.name==$n)|.id'; }
}
hs_user admin >/dev/null
BOX_ID=$(hs_user box)
if [ -z "${HS_API_KEY:-}" ]; then save HS_API_KEY "$(hs apikeys create --expiration 3650d | tail -1)"; . "$CONF"; fi
hsapi() { local m=$1 p=$2; shift 2; curl -sS --fail-with-body --resolve "$HS_HOST:443:127.0.0.1" -X "$m" -H "Authorization: Bearer $HS_API_KEY" -H 'Content-Type: application/json' "https://$HS_HOST/api/v1$p" "$@"; }
wait_for 120 "https://$HS_HOST" hsapi GET /user
POLICY='{
  "groups": {"group:admins": ["admin@"]},
  "acls": [
    {"action": "accept", "src": ["group:admins"], "dst": ["*:*"]},
    {"action": "accept", "src": ["*"], "dst": ["box@:80,443"]}
  ]
}'
hsapi PUT /policy -d "$(jq -n --arg p "$POLICY" '{policy:$p}')" >/dev/null

# ---- 6. The box joins its own network ---------------------------------------------------------
step "Tailscale on the box"
command -v tailscale >/dev/null || curl -fsSL https://tailscale.com/install.sh | sh
systemctl enable --now tailscaled >/dev/null 2>&1
if ! tailscale status >/dev/null 2>&1; then
  KEYJOIN=$(hs preauthkeys create --user "$BOX_ID" --expiration 1h | tail -1)
  tailscale up --login-server "https://$HS_HOST" --auth-key "$KEYJOIN" --hostname ergon --accept-dns=false --netfilter-mode=off
fi
wait_for 60 "the box's network address" bash -c 'tailscale ip -4 | grep -q .'
TS_IP=$(tailscale ip -4 | head -1)

# ---- DNS for the private network --------------------------------------------------------------
cat > "$DIR/sync-dns.sh" <<'SH'
#!/usr/bin/env bash
# Every minute: makes each address Coolify serves under the base domain resolve to this box on the private network.
set -euo pipefail
. /opt/ergon-box/box.conf
ip=$(tailscale ip -4 | head -1)
get() { curl -fsS -H "Authorization: Bearer $COOLIFY_READ_TOKEN" "http://127.0.0.1:8000/api/v1$1"; }
names=$( { echo "ergon.$BASE"; echo "coolify.$BASE"
  get /applications | jq -r '.[].fqdn // empty'
  for s in $(get /services | jq -r '.[].uuid'); do get "/services/$s" | jq -r '.applications[]?.fqdn // empty'; done
} | tr ',' '\n' | sed -E 's|^[a-z]+://||; s|[:/].*$||' | grep -E "(^|\.)${BASE//./\\.}\$" | grep -vx "hs.$BASE" | sort -u)
new=$(printf '%s\n' "$names" | jq -R -s --arg ip "$ip" 'split("\n")|map(select(length>0))|map({name:.,type:"A",value:$ip})')
[ "$new" = "$(cat /opt/ergon-box/headscale/extra-records.json)" ] || printf '%s\n' "$new" > /opt/ergon-box/headscale/extra-records.json
SH
chmod 700 "$DIR/sync-dns.sh"
cat > /etc/systemd/system/ergon-box-dns.service <<UNIT
[Unit]
Description=Ergon box: private-network names for Coolify apps
[Service]
Type=oneshot
ExecStart=$DIR/sync-dns.sh
UNIT
cat > /etc/systemd/system/ergon-box-dns.timer <<UNIT
[Unit]
Description=Ergon box: private-network names, every minute
[Timer]
OnBootSec=1min
OnUnitActiveSec=1min
[Install]
WantedBy=timers.target
UNIT
systemctl daemon-reload
systemctl enable --now ergon-box-dns.timer >/dev/null 2>&1
"$DIR/sync-dns.sh"

# Daily: the newest release's installer re-applies the proxy rules and the off-network page (--refresh), and puts the
# old files back if the result does not check out. Only a release tag is ever fetched.
cat > "$DIR/refresh.sh" <<SH
#!/usr/bin/env bash
set -euo pipefail
ref=\$(git ls-remote --tags --sort=-v:refname $REPO 'v*' 2>/dev/null | sed -n 's|.*refs/tags/\(v[0-9.]*\)\$|\1|p' | head -1)
[ -n "\$ref" ] || exit 0
tmp=\$(mktemp); trap 'rm -f "\$tmp"' EXIT
curl -fsSL --max-time 60 "https://raw.githubusercontent.com/cayleb-james2008/ergon/\$ref/deploy/box/install-box.sh" -o "\$tmp"
bash -n "\$tmp" && grep -q -- '--refresh' "\$tmp" || exit 0
bash "\$tmp" --refresh
SH
chmod 700 "$DIR/refresh.sh"
cat > /etc/systemd/system/ergon-box-refresh.service <<UNIT
[Unit]
Description=Ergon box: re-apply the proxy rules and the off-network page
[Service]
Type=oneshot
ExecStart=$DIR/refresh.sh
UNIT
cat > /etc/systemd/system/ergon-box-refresh.timer <<UNIT
[Unit]
Description=Ergon box: proxy rules and off-network page, daily
[Timer]
OnBootSec=15min
OnUnitActiveSec=1d
RandomizedDelaySec=1h
[Install]
WantedBy=timers.target
UNIT
systemctl daemon-reload
systemctl enable --now ergon-box-refresh.timer >/dev/null 2>&1

# ---- 3b. Ergon -----------------------------------------------------------------------------------
step "Ergon (first build takes several minutes)"
# Coolify's own health check needs curl inside the image; Ergon's image has its own check (ergon healthcheck), which Coolify then uses.
if [ -z "${ERGON_APP:-}" ]; then
  body=$(jq -n --arg p "$PROJECT" --arg s "$SERVER" --arg r "$REPO" --arg b "$REF" --arg d "https://$ERGON_HOST" \
    '{name:"ergon",project_uuid:$p,server_uuid:$s,environment_name:"production",git_repository:$r,git_branch:$b,build_pack:"dockerfile",
      ports_exposes:"8787",domains:$d,health_check_enabled:false,instant_deploy:false}')
  save ERGON_APP "$(api POST /applications/public -d "$body" | jq -r .uuid)"; . "$CONF"
  api POST "/applications/$ERGON_APP/storages" -d '{"type":"persistent","name":"ergon-data","mount_path":"/data"}' >/dev/null
  [ -z "$CA" ] || { jq -n --rawfile c "$CA" '{type:"file",mount_path:"/etc/ergon-ca.pem",content:$c}' | api POST "/applications/$ERGON_APP/storages" -d @- >/dev/null; save ERGON_CA 1; . "$CONF"; }
fi
envs=$(jq -n \
  --arg url "https://$ERGON_HOST" --arg host "$ERGON_HOST" --arg pw "$ERGON_ADMIN_PASSWORD" --arg sk "$ERGON_SECRET_KEY" \
  --arg ct "$COOLIFY_TOKEN" --arg hsu "http://$HS:8080" --arg hsk "$HS_API_KEY" --arg hspub "https://$HS_HOST" --arg ca "${ERGON_CA:+/etc/ergon-ca.pem}" \
  '[["ERGON_PUBLIC_URL",$url],["ERGON_ALLOWED_HOSTS",$host],["ERGON_TRUST_PROXY","1"],["ERGON_UPDATE_MODE","off"],["ERGON_NO_OPEN","1"],
    ["ERGON_ADMIN_USER","admin"],["ERGON_ADMIN_PASSWORD",$pw],["ERGON_SECRET_KEY",$sk],
    ["ERGON_MGMT_ALLOW_IPS","100.64.0.0/10,fd7a:115c:a1e0::/48"],
    ["ERGON_COOLIFY_URL","http://coolify:8080"],["ERGON_COOLIFY_TOKEN",$ct],
    ["ERGON_HEADSCALE_URL",$hsu],["ERGON_HEADSCALE_KEY",$hsk],["ERGON_HEADSCALE_PUBLIC_URL",$hspub]]
   + (if $ca == "" then [] else [["ERGON_CA_CERT",$ca]] end)
   | {data: map({key:.[0],value:.[1],is_buildtime:false,is_preview:false})}')
api PATCH "/applications/$ERGON_APP/envs/bulk" -d "$envs" >/dev/null
BUILD_START=$(date +%s)
api POST "/deploy?uuid=$ERGON_APP&force=false" >/dev/null
ergon_up() { [ "$(api GET "/applications/$ERGON_APP" | jq -r .status)" = "running:healthy" ]; }
wait_for 3600 "the Ergon build to finish and start" ergon_up
BUILD_SECS=$(( $(date +%s) - BUILD_START ))

# ---- 5. Firewall (last, once the private network is proven to work) ----------------------------
step "Firewall"
rules_live || die "the private-network rule is not active; not opening anything"
cat > "$DIR/firewall.sh" <<'SH'
#!/bin/sh
# Tailscale's own firewall rules are off (they would hide visitors' addresses from the proxy), so this does it all.
# Public side: only web (80/443, where Headscale answers) and the network's direct-connect port.
# Everything else (ssh, Coolify, databases...) answers only on this box, the private network and Docker's own bridges.
set -e
for ipt in iptables ip6tables; do
  # Nothing may claim a private-network address unless it really came in over the private network.
  if [ $ipt = iptables ]; then NET=100.64.0.0/10; else NET=fd7a:115c:a1e0::/48; fi
  $ipt -N ERGON-BOX 2>/dev/null || $ipt -F ERGON-BOX
  $ipt -A ERGON-BOX -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT
  $ipt -A ERGON-BOX -i lo -j ACCEPT
  $ipt -A ERGON-BOX ! -i tailscale0 -s $NET -j DROP
  for i in tailscale0 docker0 br-+; do $ipt -A ERGON-BOX -i $i -j ACCEPT; done
  $ipt -A ERGON-BOX -p tcp -m multiport --dports 80,443 -j ACCEPT
  $ipt -A ERGON-BOX -p udp --dport 41641 -j ACCEPT
  if [ $ipt = iptables ]; then
    $ipt -A ERGON-BOX -p icmp -j ACCEPT
    $ipt -A ERGON-BOX -p udp --dport 68 -j ACCEPT
  else
    $ipt -A ERGON-BOX -p ipv6-icmp -j ACCEPT
    $ipt -A ERGON-BOX -p udp --dport 546 -j ACCEPT
  fi
  $ipt -A ERGON-BOX -j DROP
  $ipt -C INPUT -j ERGON-BOX 2>/dev/null || $ipt -I INPUT 1 -j ERGON-BOX

  # Published container ports: judged by the port the visitor asked for, before Docker's own rules.
  $ipt -N DOCKER-USER 2>/dev/null || true
  $ipt -N ERGON-BOX-DOCKER 2>/dev/null || $ipt -F ERGON-BOX-DOCKER
  $ipt -A ERGON-BOX-DOCKER -m conntrack --ctstate RELATED,ESTABLISHED -j RETURN
  $ipt -A ERGON-BOX-DOCKER ! -i tailscale0 -s $NET -j DROP
  for i in lo tailscale0 docker0 br-+; do $ipt -A ERGON-BOX-DOCKER -i $i -j RETURN; done
  $ipt -A ERGON-BOX-DOCKER -p tcp -m conntrack --ctorigdstport 80 -j RETURN
  $ipt -A ERGON-BOX-DOCKER -p tcp -m conntrack --ctorigdstport 443 -j RETURN
  $ipt -A ERGON-BOX-DOCKER -j DROP
  $ipt -C DOCKER-USER -j ERGON-BOX-DOCKER 2>/dev/null || $ipt -I DOCKER-USER 1 -j ERGON-BOX-DOCKER
done
SH
chmod 700 "$DIR/firewall.sh"
cat > /etc/systemd/system/ergon-box-firewall.service <<UNIT
[Unit]
Description=Ergon box firewall
After=docker.service tailscaled.service network-online.target
Wants=network-online.target
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=$DIR/firewall.sh
[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable ergon-box-firewall.service >/dev/null 2>&1
systemctl restart ergon-box-firewall.service

# ---- 7. Summary --------------------------------------------------------------------------------
code=$(printf '%s' "$ERGON_SECRET_KEY" | tr a-f A-F | sed 's/.\{8\}/&-/g; s/-$//')
cat > "$DIR/new-code.sh" <<'SH'
#!/usr/bin/env bash
# Prints a new pairing code for the administrator's computer: the way back in when no computer is on the private network.
set -euo pipefail
. /opt/ergon-box/box.conf
# From the box itself, inside Ergon's own network, which Ergon treats as local (the public address would refuse it).
pid=$(docker inspect -f '{{.State.Pid}}' "$(docker ps --format '{{.Names}}' | grep "^$ERGON_APP" | head -1)")
call() { nsenter -t "$pid" -n curl -fsS -H "Host: ergon.$BASE" -H 'Content-Type: application/json' "$@"; }
read -rsp "${ASK:-Ergon admin password: }" pw; [ -n "${ASK+x}" ] || echo >&2
tok=$(jq -n --arg p "$pw" '{username:"admin",password:$p}' | call -d @- http://127.0.0.1:8787/api/auth/login | jq -r '.token // empty')
[ -n "$tok" ] || { echo "Ergon did not accept that password." >&2; exit 1; }
call -H "Authorization: Bearer $tok" -d '{"label":"admin-pc"}' http://127.0.0.1:8787/api/management/installer/token | jq -er .pairing_code
SH
chmod 700 "$DIR/new-code.sh"
PAIR=""
[ -z "$NEW" ] || PAIR=$(printf '%s\n' "$ERGON_ADMIN_PASSWORD" | ASK="" "$DIR/new-code.sh" || true)
MINS=$(( ($(date +%s) - START) / 60 ))
cat <<MSG

======================================================================
  The company box is ready (took $MINS minutes; the Ergon build took $((BUILD_SECS / 60)) of them).

  Ergon:    https://$ERGON_HOST   (answers only on your private network)
            sign in as admin, password: $ERGON_ADMIN_PASSWORD
  Coolify:  https://$COOLIFY_HOST  (same rule)
            sign in with $COOLIFY_EMAIL, password: $COOLIFY_PASSWORD

  RECOVERY CODE - write this down or keep it in a password manager.
  Without it, a backup cannot unlock saved passwords:
      $code

  Closed to the internet: ssh and everything else now answers only on the
  private network. Only https://$HS_HOST (the network's sign-in) is public.
  To log in over ssh from a computer on the network: ssh <user>@$TS_IP

  Everything is saved in $CONF (readable by root only).
MSG
if [ -n "$PAIR" ]; then
  cat <<MSG

  Pairing code for your own computer (valid 24 hours, one use). Install Ergon
  on that computer, paste this into its single field, and it joins the network:

      $PAIR

  If you need another one later: sudo $DIR/new-code.sh
MSG
elif [ -n "$NEW" ]; then
  echo
  echo "  (Could not make a pairing code just now. Try: sudo $DIR/new-code.sh)"
fi
echo "======================================================================"
}
