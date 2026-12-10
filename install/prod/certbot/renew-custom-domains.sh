#!/usr/bin/env bash
# Provision and renew Let's Encrypt certificates via Certbot for registered
# Wikijump custom domains fetched from Deepwell's `custom_domains_list` RPC.

set -euo pipefail

: "${DEEPWELL_URL:?DEEPWELL_URL must be set (e.g. http://deepwell:2747/jsonrpc)}"
: "${DEEPWELL_RPC_TOKEN:?DEEPWELL_RPC_TOKEN must be set}"
: "${CERTBOT_EMAIL:?CERTBOT_EMAIL must be set}"
: "${CERTBOT_WEBROOT:=/var/www/certbot}"

response="$(curl -fsSL -X POST "$DEEPWELL_URL" \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $DEEPWELL_RPC_TOKEN" \
  -d '{"jsonrpc":"2.0","id":1,"method":"custom_domains_list","params":{}}')"

mapfile -t domains < <(printf '%s' "$response" | jq -r '
  .result[] | .domain, (if .www_redirect then "www." + .domain else empty end)
' | sort -u)

if [ "${#domains[@]}" -eq 0 ]; then
  echo "No registered custom domains to provision."
  exit 0
fi

for domain in "${domains[@]}"; do
  if [[ ! "$domain" =~ ^[A-Za-z0-9.-]{1,253}$ ]]; then
    echo "Skipping invalid domain: $domain" >&2
    continue
  fi
  certbot certonly \
    --webroot -w "$CERTBOT_WEBROOT" \
    --non-interactive \
    --agree-tos \
    --keep-until-expiring \
    --email "$CERTBOT_EMAIL" \
    -d "$domain"
done
