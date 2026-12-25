# syntax=docker/dockerfile:1

ARG DEEPWELL_DEPS_IMAGE=rust-base

FROM rustlang/rust:nightly-trixie-2026-12-25@sha256:1b709a8fa40a85cbfe5092154506dfcd68ac86bec7ae23d9599b31872e19876c AS rust-base

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*
RUN apt update
RUN apt install -y build-essential iproute2 libmagic-dev pkg-config socat
ARG MOLD_VERSION=3.1.0
ARG MOLD_SHA256=9254744b9abdc64614d3a1fdd9b651344f5e41d2519e1a17dc41ff65a37bd76d
RUN curl -fsSL "https://github.com/rui314/mold/releases/download/v${MOLD_VERSION}/mold-${MOLD_VERSION}-x86_64-linux.tar.gz" -o /tmp/mold.tar.gz && \
    echo "${MOLD_SHA256}  /tmp/mold.tar.gz" | sha256sum -c - && \
    tar -xzf /tmp/mold.tar.gz -C /usr/local --strip-components=1 && \
    rm /tmp/mold.tar.gz && \
    mold --version
ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold"
RUN mkdir -p /home/roku/.cargo
RUN --mount=type=cache,target=/home/roku/.cargo/registry,sharing=locked \
    --mount=type=cache,target=/home/roku/.cargo/git,sharing=locked \
    --mount=type=cache,target=/tmp/sqlx-target,sharing=locked \
    CARGO_HOME=/home/roku/.cargo CARGO_TARGET_DIR=/tmp/sqlx-target \
    cargo install sqlx-cli --version 0.9.0 --locked \
    --root /tmp/sqlx-root \
    --no-default-features --features rustls,postgres

FROM rust-base AS wikijump-sccache

RUN cp /bin/true /sccache

FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0 AS deepwell-artifact

RUN mkdir -p /artifact

FROM rust-base AS deepwell-deps

COPY --from=wikijump-sccache /sccache /usr/local/bin/sccache
ARG CARGO_PROFILE=release
ARG CARGO_BUILD_JOBS=
WORKDIR /src/deepwell
RUN mkdir -p src shell/src relation-impl-derive/src deepwell-models/src deepwell-render/src ftml-wasm/src migrations
COPY ./deepwell/Cargo.toml ./deepwell/Cargo.lock ./
COPY ./deepwell/shell/Cargo.toml ./deepwell/shell/build.rs ./shell/
COPY ./deepwell/relation-impl-derive/Cargo.toml ./relation-impl-derive/Cargo.toml
COPY ./deepwell/deepwell-models/Cargo.toml ./deepwell-models/Cargo.toml
COPY ./deepwell/deepwell-render/Cargo.toml ./deepwell-render/Cargo.toml
COPY ./deepwell/ftml-wasm/Cargo.toml ./ftml-wasm/Cargo.toml
ARG SCCACHE_BRIDGE_PORT=
RUN --mount=type=cache,target=/home/roku/.cargo/registry,sharing=locked \
    --mount=type=cache,target=/home/roku/.cargo/git,sharing=locked \
    printf '\n' > src/lib.rs; \
    printf '\n' > shell/src/lib.rs; \
    printf 'fn main() {}\n' > shell/src/main.rs; \
    touch relation-impl-derive/src/lib.rs deepwell-models/src/lib.rs deepwell-render/src/lib.rs ftml-wasm/src/lib.rs; \
    proxy_pid=""; \
    if [ -n "${SCCACHE_BRIDGE_PORT}" ]; then \
        gateway="$(ip route | awk '$1 == "default" {print $3; exit}')"; \
        socat TCP-LISTEN:4226,bind=127.0.0.1,reuseaddr,fork "TCP:${gateway}:${SCCACHE_BRIDGE_PORT}" & \
        proxy_pid="$!"; \
    fi; \
    if [ -n "${proxy_pid}" ]; then \
        export RUSTC_WRAPPER=/usr/local/bin/sccache SCCACHE_SERVER_PORT=4226 SCCACHE_CLIENT_SIDE=1; \
    fi; \
    status=0; \
    CARGO_HOME=/home/roku/.cargo CARGO_INCREMENTAL=0 BUILT_OVERRIDE_deepwell_BUILT_TIME_UTC="Thu, 01 Jan 1970 00:00:00 GMT" BUILT_OVERRIDE_deepwell_NUM_JOBS=1 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(nproc)}" cargo build --profile "${CARGO_PROFILE}" --locked --package deepwell --bin deepwell --features mailjet || status="$?"; \
    if [ -n "${proxy_pid}" ]; then kill "${proxy_pid}" 2>/dev/null || true; fi; \
    exit "${status}"

FROM ${DEEPWELL_DEPS_IMAGE} AS rust

COPY ./deepwell /src/deepwell
WORKDIR /src/deepwell
COPY --from=deepwell-artifact /artifact /prebuilt-artifact

ARG CARGO_PROFILE=release
ARG DEEPWELL_ARTIFACT_KEY=
ARG CARGO_BUILD_JOBS=
ARG SCCACHE_BRIDGE_PORT=
RUN --mount=type=cache,target=/home/roku/.cargo/registry,sharing=locked \
    --mount=type=cache,target=/home/roku/.cargo/git,sharing=locked \
    proxy_pid=""; \
    if [ -n "${SCCACHE_BRIDGE_PORT}" ]; then \
        gateway="$(ip route | awk '$1 == "default" {print $3; exit}')"; \
        socat TCP-LISTEN:4226,bind=127.0.0.1,reuseaddr,fork "TCP:${gateway}:${SCCACHE_BRIDGE_PORT}" & \
        proxy_pid="$!"; \
    fi; \
    if [ -n "${proxy_pid}" ]; then \
        export RUSTC_WRAPPER=/usr/local/bin/sccache SCCACHE_SERVER_PORT=4226 SCCACHE_CLIENT_SIDE=1; \
    fi; \
    status=0; \
    if [ -f /prebuilt-artifact/deepwell ]; then \
        if [ ! -f /prebuilt-artifact/key ] || [ "$(cat /prebuilt-artifact/key)" != "${DEEPWELL_ARTIFACT_KEY}" ]; then \
            echo "deepwell artifact key mismatch" >&2; \
            status=1; \
        else \
            install -D /prebuilt-artifact/deepwell /out/deepwell || status="$?"; \
        fi; \
    else \
        (CARGO_HOME=/home/roku/.cargo cargo clean --profile "${CARGO_PROFILE}" --package deepwell --package deepwell-core --package deepwell-relation-impl-derive --package deepwell-render --package deepwell-models \
        && CARGO_HOME=/home/roku/.cargo CARGO_INCREMENTAL=0 BUILT_OVERRIDE_deepwell_BUILT_TIME_UTC="Thu, 01 Jan 1970 00:00:00 GMT" BUILT_OVERRIDE_deepwell_NUM_JOBS=1 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(nproc)}" cargo build --profile "${CARGO_PROFILE}" --locked --package deepwell --bin deepwell --features mailjet \
        && install -D "target/${CARGO_PROFILE}/deepwell" /out/deepwell) || status="$?"; \
    fi; \
    if [ -n "${proxy_pid}" ]; then kill "${proxy_pid}" 2>/dev/null || true; fi; \
    exit "${status}"

FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

ENV LOCALIZATION_PATH="/opt/locales"

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl libmagic1 libmagic-mgc && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*
COPY --from=rust /tmp/sqlx-root/bin/sqlx /usr/local/bin/sqlx
COPY ./deepwell/migrations /opt/deepwell/migrations
COPY ./deepwell/seeder /opt/deepwell/seeder
COPY ./install/prod/deepwell/deepwell-start /usr/local/bin/wikijump-deepwell-start
COPY ./install/prod/deepwell/health-check.sh /bin/wikijump-health-check
COPY ./install/prod/deepwell/config.toml /etc/deepwell.toml
COPY ./locales/fluent /opt/locales/fluent
COPY --from=rust /out/deepwell /usr/local/bin/deepwell
ARG WIKIJUMP_GIT_COMMIT=
ARG CARGO_BUILD_JOBS=
RUN printf '%s' "${WIKIJUMP_GIT_COMMIT}" > /etc/wikijump-git-commit && \
    date -u '+%Y-%m-%dT%H:%M:%SZ' > /etc/wikijump-build-time && \
    printf '%s' "${CARGO_BUILD_JOBS:-$(nproc)}" > /etc/wikijump-build-jobs

USER daemon
ENV PORT=2747
EXPOSE 2747
CMD ["/usr/local/bin/wikijump-deepwell-start"]
