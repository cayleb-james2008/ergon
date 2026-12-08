#!/usr/bin/env bash
# Company sign-in against a REAL Keycloak in Docker: the same server, realm and people every run.
# Builds nothing: point ERGON_BIN at a built `ergon` (default target/debug/ergon). Writes evidence/company-sign-in/.
set -euo pipefail
cd "$(dirname "$0")/../.."
docker rm -f ergon-kc >/dev/null 2>&1 || true
trap 'docker rm -f ergon-kc >/dev/null 2>&1 || true' EXIT
# Host networking so the browser, Ergon and Keycloak all reach each other on 127.0.0.1.
docker run -d --name ergon-kc --network host -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=admin \
  -v "$PWD/scripts/sso-proof/keycloak-realm.json:/opt/keycloak/data/import/realm.json:ro" \
  docker.io/keycloak/keycloak:26.4 start-dev --import-realm --http-port=8081 --hostname-strict=false >/dev/null
for _ in $(seq 1 90); do curl -sf http://127.0.0.1:8081/realms/acme/.well-known/openid-configuration >/dev/null && break; sleep 2; done
export NODE_PATH="${NODE_PATH:-$(npm root -g)}"
node scripts/sso-proof/driver.mjs
# Set SSO_CHAT_ARGS (for example "--key-file PATH --reps 3") to also have the real AI set it up by chat.
if [ -n "${SSO_CHAT_ARGS:-}" ]; then node scripts/sso-proof/chat.mjs $SSO_CHAT_ARGS; fi
