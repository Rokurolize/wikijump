# syntax=docker/dockerfile:1

# Docker Hub has no dated nightly tag; this digest is the nightly-2026-11-26 image
# and ships rustup 1.29.3.
FROM rustlang/rust:nightly@sha256:b3d2bf816722790f1d34c5e6e06f42520ea745b5aaae6e170787579cc979427e AS rust

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates build-essential libmagic-dev pkg-config && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*

# cargo install otherwise compiles into a temporary target directory, so the
# target cache keeps the sqlx-cli build across rebuilds of this layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/tmp/sqlx-target,sharing=locked \
    CARGO_TARGET_DIR=/tmp/sqlx-target \
    cargo install sqlx-cli --version 0.9.0 --locked \
    --root /tmp/sqlx-root \
    --no-default-features --features rustls,postgres

RUN mkdir /src
WORKDIR /src/deepwell
COPY ./deepwell/Cargo.toml ./deepwell/Cargo.lock ./
COPY ./deepwell/relation-impl-derive/Cargo.toml ./relation-impl-derive/Cargo.toml

ARG CARGO_PROFILE=release
ARG CARGO_BUILD_JOBS=
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/deepwell/target,id=deepwell-target,sharing=locked \
    mkdir -p src relation-impl-derive/src && \
    printf '' > src/lib.rs && \
    printf 'fn main() {}\n' > src/main.rs && \
    printf 'fn main() {}\n' > build.rs && \
    printf '' > relation-impl-derive/src/lib.rs && \
    CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(nproc)}" cargo build --profile "${CARGO_PROFILE}" --locked --lib && \
    cargo clean --profile "${CARGO_PROFILE}" -p deepwell -p deepwell-relation-impl-derive && \
    rm -rf src build.rs relation-impl-derive/src

COPY ./deepwell/build.rs ./deepwell/askama.toml ./
COPY ./deepwell/migrations ./migrations
COPY ./deepwell/seeder ./seeder
RUN patch /src/deepwell/seeder/sites.json /src/deepwell/seeder/sites.dev.patch
COPY ./deepwell/src ./src
COPY ./deepwell/relation-impl-derive ./relation-impl-derive

# The platform information page bakes this commit (WJ-1279).
ARG WIKIJUMP_GIT_COMMIT=
# Only the server binary is built: the package's helper binaries each pay their
# own whole-program LTO link, and the image copies none of them.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/deepwell/target,id=deepwell-target,sharing=locked \
    CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(nproc)}" cargo build --profile "${CARGO_PROFILE}" --locked --bin deepwell \
    && install -D "target/${CARGO_PROFILE}/deepwell" /out/deepwell

FROM debian:trixie-slim@sha256:020c0d20b9880058cbe785a9db107156c3c75c2ac944a6aa7ab59f2add76a7bd

ENV LOCALIZATION_PATH="/opt/locales"

RUN mkdir /opt/database
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl libmagic1 libmagic-mgc postgresql-client && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*

COPY --from=rust /tmp/sqlx-root/bin/sqlx /usr/local/cargo/bin/sqlx
COPY --from=rust /out/deepwell /usr/local/bin/deepwell
COPY --from=rust /src/deepwell/migrations /opt/database/migrations
COPY --from=rust /src/deepwell/seeder /opt/database/seeder
COPY ./install/dev/deepwell/config.toml /etc/deepwell.toml
COPY ./install/dev/deepwell/deepwell-start /usr/local/bin/wikijump-deepwell-start
COPY ./install/dev/deepwell/health-check.sh /usr/local/bin/wikijump-health-check
COPY ./locales/fluent /opt/locales/fluent

USER daemon
EXPOSE 2747
CMD ["/usr/local/bin/wikijump-deepwell-start"]
