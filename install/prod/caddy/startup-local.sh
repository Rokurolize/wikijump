#!/bin/sh
set -eu

umask 077
caddy run --config /etc/caddy/startup.Caddyfile --adapter caddyfile &
server=$!
worker=
cleanup() {
    trap - TERM INT
    [ -z "$worker" ] || kill "$worker" 2>/dev/null || true
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
}
trap cleanup TERM INT EXIT

(
    delay=.05
    until curl -fsS --max-time 1 http://localhost:2019/config/ >/dev/null 2>&1; do
        sleep "$delay"
    done
    while :; do
        if curl -fsS --max-time 1 http://framerail:3393/-/startup-ready >/dev/null 2>&1 &&
           curl -fsS --max-time 1 http://wws:3466/-/health-check >/dev/null 2>&1 &&
           curl -fsS --max-time 1 http://deepwell:2747/jsonrpc -X POST \
             -H @/run/wikijump/deepwell-authorization-header \
             --json @/etc/caddy-request.json > /run/wikijump/startup-response.json 2>/dev/null &&
           jq -er '.result | strings | select(length > 0)' /run/wikijump/startup-response.json \
             > /run/wikijump/startup-routes.Caddyfile &&
           curl -fsS --max-time 2 http://localhost:2019/load -X POST \
             -H 'Content-Type: text/caddyfile' \
             --data-binary @/run/wikijump/startup-routes.Caddyfile >/dev/null 2>&1; then
            mv /run/wikijump/startup-routes.Caddyfile /etc/caddy/Caddyfile
            rm -f /run/wikijump/startup-response.json
            echo 'Startup routes loaded; starting periodic configuration refresh'
            crond
            su -s /bin/sh daemon -c /usr/local/bin/wikijump-watch-caddyfile &
            exit 0
        fi
        jitter=$(od -An -N1 -tu1 /dev/urandom | tr -d ' ')
        sleep "$delay"
        sleep "0.0$((jitter % 50 + 10))"
        case "$delay" in .05) delay=.1;; .1) delay=.2;; *) delay=.4;; esac
    done
) &
worker=$!
wait "$server"
