#!/bin/sh
set -e

curl -f http://deepwell:2747/jsonrpc \
	-X POST \
	-H @/run/wikijump/deepwell-authorization-header \
	--json @/etc/caddy-request.json \
		> /tmp/deepwell.json

error="$(jq .error /tmp/deepwell.json)"
if [ "$error" != null ]; then
	cat /tmp/deepwell.json
	exit 1
fi

jq -r .result /tmp/deepwell.json > /tmp/Caddyfile.tmp
if [ ! -s /tmp/Caddyfile.tmp ]; then
	echo 'Generated Caddyfile is empty, refusing to install it' >&2
	rm -f /tmp/Caddyfile.tmp
	exit 1
fi
mv /tmp/Caddyfile.tmp /tmp/Caddyfile
rm /tmp/deepwell.json
