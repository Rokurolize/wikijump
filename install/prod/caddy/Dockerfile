# Set up DNS ACME challenge providers
# Go 1.27.3 rejects the compromised eMudhra intermediates. Caddy is compiled
# here with the official builder image so the runtime binary uses a patched Go.
FROM public.ecr.aws/docker/library/caddy:2.11.9-builder-alpine@sha256:29f98311e17e583811355fa62cc080f71d6f3aa19cf09a9e1494d30579f8bebf AS builder
ENV XCADDY_SETCAP=1
ARG PROVIDER=digitalocean

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle && \
    xcaddy build v2.11.9 --output /usr/bin/caddy --with github.com/caddy-dns/${PROVIDER}

FROM public.ecr.aws/docker/library/caddy:2.11.9-alpine@sha256:fc9cbc100585871d18d4e451cca7021785c90a7006087427ae5ceb3e4efe6424
COPY --from=builder /usr/bin/caddy /usr/bin/caddy

# Install dependencies
RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl jq

# Install files
COPY ./install/prod/caddy/Caddyfile /etc/caddy/Caddyfile
COPY ./install/prod/caddy/start.sh /usr/local/bin/wikijump-start-caddy
COPY --chmod=755 ./install/prod/caddy/startup-local.sh /usr/local/bin/wikijump-startup-local
COPY ./install/prod/caddy/startup.Caddyfile /etc/caddy/startup.Caddyfile
COPY ./install/prod/caddy/health-check.sh /usr/local/bin/wikijump-health-check
COPY ./install/prod/caddy/generate-caddyfile.sh /usr/local/bin/wikijump-generate-caddyfile
COPY ./install/prod/caddy/update-caddyfile.sh /usr/local/bin/wikijump-update-caddyfile
COPY ./install/prod/caddy/watch-caddyfile.sh /usr/local/bin/wikijump-watch-caddyfile
COPY ./install/prod/caddy/request.json /etc/caddy-request.json

# Set up provisional Caddyfile
# Ensure deploy host matches with request.json
RUN deploy_host="$(jq -er '.params.deploy_host | strings | select(test("^[A-Za-z0-9.-]+:[0-9]+$"))' /etc/caddy-request.json)" && \
    sed -i "s/<<DEPLOY_HOST>>/${deploy_host}/" /etc/caddy/Caddyfile && \
    ! grep -q '<<DEPLOY_HOST>>' /etc/caddy/Caddyfile && \
    caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile

# Set up cron
COPY ./install/prod/caddy/crontab /etc/caddy/crontab
RUN crontab -u daemon /etc/caddy/crontab && \
    rm /etc/caddy/crontab

# Run cron and caddy
CMD ["/usr/local/bin/wikijump-start-caddy"]
