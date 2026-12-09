#
# Framerail build
#

FROM node:26.15.0-alpine@sha256:38eba8855d314daed6a3d27f7070df4e4f9c6e2762a7c625f9212da9fa342f3a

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
