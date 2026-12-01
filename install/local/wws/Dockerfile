#
# WWS build
#

# This image is modified for development, it retains the
# full rust container and rebuilds as needed, to ease
# iteration during development.

# Docker Hub has no dated nightly tag; this digest is the nightly-2026-11-30 image
# and ships rustup 1.29.3.
FROM rustlang/rust:nightly@sha256:15b90685d4a55da035d8177aea091b6c85cbb1a7a1a7d08f922e88aca40854c0 AS rust

ENV CARGO_BUILD_JOBS=2 \
    CARGO_INCREMENTAL=1

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*

# Install helpers
RUN cargo install cargo-watch --version 8.5.3 --locked

# Install files
COPY ./install/local/wws/wws-start /usr/local/bin/wikijump-wws-start
COPY ./install/local/wws/health-check.sh /usr/local/bin/wikijump-health-check

# Copy source
# Don't build until container execution (see cargo-watch)
RUN mkdir -p /src/.cargo
COPY .cargo/config.toml /src/.cargo/config.toml
COPY ./wws /src/wws
WORKDIR /src/wws

EXPOSE 3466
CMD ["/usr/local/bin/wikijump-wws-start"]
