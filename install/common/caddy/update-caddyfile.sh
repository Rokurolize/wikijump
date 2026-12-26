#!/bin/sh
set -e

wikijump-generate-caddyfile

curl -f http://localhost:2019/load \
	-X POST \
	-H 'Content-Type: text/caddyfile' \
	--data-binary @/tmp/Caddyfile

rm -f /tmp/Caddyfile
