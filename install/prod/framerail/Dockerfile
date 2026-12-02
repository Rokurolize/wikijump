# syntax=docker/dockerfile:1

FROM node:24.22.1-alpine@sha256:6a1c190e17215d844926b0677f4bf87273ff7d5e54db06d3b5b5863ab0b09a3d AS prod-deps

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl && \
    npm install --global pnpm@11.10.0
RUN mkdir /app
WORKDIR /app
COPY framerail/package.json framerail/pnpm-lock.yaml framerail/pnpm-workspace.yaml framerail/.npmrc ./
COPY framerail/patches ./patches
RUN --mount=type=cache,target=/root/.local/share/pnpm/store,sharing=locked \
    pnpm install --frozen-lockfile --prod

FROM node:24.22.1-alpine@sha256:6a1c190e17215d844926b0677f4bf87273ff7d5e54db06d3b5b5863ab0b09a3d AS build

# SvelteKit materializes CSP and CSRF options while `pnpm build` runs; standing may pass `local` for CSP only.
ARG FRAMERAIL_ENV=prod
ARG FRAMERAIL_CSRF_CHECK_ORIGIN=true
ENV FRAMERAIL_ENV=${FRAMERAIL_ENV}
ENV FRAMERAIL_CSRF_CHECK_ORIGIN=${FRAMERAIL_CSRF_CHECK_ORIGIN}

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl && \
    npm install --global pnpm@11.10.0
RUN mkdir /app
WORKDIR /app
COPY framerail/package.json framerail/pnpm-lock.yaml framerail/pnpm-workspace.yaml framerail/.npmrc ./
COPY framerail/patches ./patches
RUN --mount=type=cache,target=/root/.local/share/pnpm/store,sharing=locked \
    pnpm install --frozen-lockfile

COPY assets ./src/assets
COPY framerail/static ./static
COPY --exclude=static framerail/ ./
RUN \
    PNPM_CONFIG_VERIFY_DEPS_BEFORE_RUN=false pnpm build && \
    mkdir /out && \
    mv build/server /out/server && \
    mv build/client/_app /out/client-app && \
    mv build/client /out/client-static && \
    mv build/handler.js build/index.js build/adapter-node.js /out/

FROM node:24.22.1-alpine@sha256:6a1c190e17215d844926b0677f4bf87273ff7d5e54db06d3b5b5863ab0b09a3d

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle
RUN apk add --no-cache curl
RUN mkdir /app
WORKDIR /app
COPY --from=prod-deps /app/node_modules ./node_modules
COPY --from=build /out/client-static ./build/client
COPY --from=build /out/client-app ./build/client/_app
COPY --from=build /out/server ./build/server
COPY --from=build /out/handler.js /out/index.js /out/adapter-node.js ./build/
COPY framerail/package.json ./
COPY framerail/server.ts framerail/startup-readiness.ts framerail/article-response-fast-path.ts ./
COPY framerail/src/lib ./src/lib
ARG WIKIJUMP_GIT_COMMIT=
RUN printf '%s' "${WIKIJUMP_GIT_COMMIT}" > /etc/wikijump-git-commit
ARG FRAMERAIL_ENV=prod
ARG FRAMERAIL_CSRF_CHECK_ORIGIN=true
ENV FRAMERAIL_ENV=${FRAMERAIL_ENV}
ENV FRAMERAIL_CSRF_CHECK_ORIGIN=${FRAMERAIL_CSRF_CHECK_ORIGIN}

USER node:node
ENV NODE_ENV=production
# 2 MiB form-body limit: a maximum-length (200,001 character) page
# source must fit; Deepwell enforces the source limit itself.
ENV BODY_SIZE_LIMIT=2097152
ENV PORT=3393
EXPOSE 3393

CMD ["/usr/local/bin/node", "server.ts"]
