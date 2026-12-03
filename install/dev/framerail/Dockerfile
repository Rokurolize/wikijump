#
# Framerail build
#

FROM node:26.14.0-alpine@sha256:0b8e30cad39525bc7475b098af04fae90f37a981945a51bc129288087ec9129f

# Install dependencies
RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl && \
    npm install --global pnpm@12.26.0

# Copy sources
RUN mkdir /app
WORKDIR /app
COPY framerail/ ./
COPY assets ./src/assets

# Install app
RUN \
    pnpm install --frozen-lockfile && \
    pnpm build && \
    pnpm prune --prod && \
    rm -rf tests/

# Run command
USER node:node
ENV NODE_ENV=production
ENV FRAMERAIL_ENV=dev
# 2 MiB form-body limit: a maximum-length (200,001 character) page
# source must fit; Deepwell enforces the source limit itself.
ENV BODY_SIZE_LIMIT=2097152
ENV PORT=3393
EXPOSE 3393

CMD ["/usr/local/bin/node", "server.ts"]
