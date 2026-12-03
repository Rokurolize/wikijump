# Go 1.27.3 rejects the compromised eMudhra intermediates. Caddy is compiled
# here with the official builder image so the runtime binary uses a patched Go.
FROM caddy:2.11.9-builder-alpine@sha256:29f98311e17e583811355fa62cc080f71d6f3aa19cf09a9e1494d30579f8bebf AS builder
ENV XCADDY_SETCAP=1

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle && \
    xcaddy build v2.11.9 --output /usr/bin/caddy

FROM caddy:2.11.9-alpine@sha256:fc9cbc100585871d18d4e451cca7021785c90a7006087427ae5ceb3e4efe6424
COPY --from=builder /usr/bin/caddy /usr/bin/caddy

# Install dependencies
RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl jq

# Install files
COPY ./install/local/caddy/Caddyfile /etc/caddy/Caddyfile
COPY ./install/local/caddy/start.sh /usr/local/bin/wikijump-start-caddy
COPY ./install/local/caddy/health-check.sh /usr/local/bin/wikijump-health-check
COPY ./install/local/caddy/generate-caddyfile.sh /usr/local/bin/wikijump-generate-caddyfile
COPY ./install/local/caddy/update-caddyfile.sh /usr/local/bin/wikijump-update-caddyfile
COPY ./install/local/caddy/watch-caddyfile.sh /usr/local/bin/wikijump-watch-caddyfile
COPY ./install/local/caddy/request.json /etc/caddy-request.json

# Set up cron
COPY ./install/local/caddy/crontab /etc/caddy/crontab
RUN crontab -u daemon /etc/caddy/crontab && \
    rm /etc/caddy/crontab

# Run cron and caddy
CMD ["/usr/local/bin/wikijump-start-caddy"]
