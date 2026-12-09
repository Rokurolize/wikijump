#
# Framerail build
#

FROM node:26.15.0-alpine@sha256:38eba8855d314daed6a3d27f7070df4e4f9c6e2762a7c625f9212da9fa342f3a

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl
RUN npm install --global pnpm@12.26.0
WORKDIR /app
ENV PNPM_HOME=/pnpm \
    PNPM_STORE_DIR=/pnpm/store \
    PATH=/pnpm:$PATH

# Keep dependency installation in a manifest-only layer. Source edits are
# bind-mounted by docker-compose.dev.yaml and do not rebuild this layer.
COPY framerail/package.json framerail/pnpm-lock.yaml framerail/pnpm-workspace.yaml ./
# `pnpm-workspace.yaml` declares patchedDependencies; the manifest layer must
# contain the patch files or `pnpm install --frozen-lockfile` fails.
COPY framerail/patches ./patches
RUN pnpm config set store-dir /pnpm/store && \
    pnpm install --frozen-lockfile
COPY framerail ./
COPY assets ./src/assets

# Install files
COPY ./install/local/framerail/health-check.sh /usr/local/bin/wikijump-health-check
COPY ./install/local/framerail/framerail-start /usr/local/bin/framerail-start

EXPOSE 3393
ARG FRAMERAIL_ENV=local
ARG FRAMERAIL_CSRF_CHECK_ORIGIN=true
ENV FRAMERAIL_ENV=${FRAMERAIL_ENV}
ENV FRAMERAIL_CSRF_CHECK_ORIGIN=${FRAMERAIL_CSRF_CHECK_ORIGIN}
# 2 MiB form-body limit: a maximum-length (200,001 character) page
# source must fit; Deepwell enforces the source limit itself.
ENV BODY_SIZE_LIMIT=2097152
CMD ["framerail-start"]
