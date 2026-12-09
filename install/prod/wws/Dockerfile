# syntax=docker/dockerfile:1

#
# WWS build
#

# Docker Hub has no dated nightly tag; this digest is the nightly-2026-12-09 image
FROM rustlang/rust:nightly@sha256:8fbe2885cc1e7177bbc1c5f5614d3f2134d0682c9276f4916ecb793f5c8105dd AS rust

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*

# Install files
COPY ./install/prod/wws/health-check.sh /usr/local/bin/wikijump-health-check

# Copy source
RUN mkdir /src
COPY ./wws /src/wws
WORKDIR /src/wws

# Build wws.  The registry and target directory are build caches, so a source
# change recompiles only what it affects; the binary is copied out of the
# cache because cache mounts are not part of the image.
ARG CARGO_BUILD_JOBS=
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/wws/target,id=wws-release-target,sharing=locked \
    CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(nproc)}" cargo build --release --locked \
    && install -D target/release/wws /out/wws

#
# Final image
#

# Match the pinned Rust builder's Debian 13/trixie libc family so the
# dynamically linked WWS binary runs on the immutable standing image.
FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

# Install dependencies.
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*

# Install files
COPY --from=rust /out/wws /usr/local/bin/wws
COPY ./install/prod/wws/health-check.sh /usr/local/bin/wikijump-health-check

USER daemon
EXPOSE 3466
CMD ["/usr/local/bin/wws"]
