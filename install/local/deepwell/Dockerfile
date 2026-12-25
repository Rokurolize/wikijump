#
# DEEPWELL build
#

# This image is modified for development, it retains the
# full rust container and rebuilds as needed, to ease
# iteration during development.

FROM rustlang/rust:nightly-trixie-2026-12-25@sha256:1b709a8fa40a85cbfe5092154506dfcd68ac86bec7ae23d9599b31872e19876c AS rust

ENV CARGO_BUILD_JOBS=2 \
    CARGO_INCREMENTAL=1

# Install system dependencies
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates libmagic-dev && \
    update-ca-certificates && \
    rm -rf /var/lib/apt/lists/*

# Install mold linker
ARG MOLD_VERSION=3.1.0
ARG MOLD_SHA256=9254744b9abdc64614d3a1fdd9b651344f5e41d2519e1a17dc41ff65a37bd76d
RUN curl -fsSL "https://github.com/rui314/mold/releases/download/v${MOLD_VERSION}/mold-${MOLD_VERSION}-x86_64-linux.tar.gz" -o /tmp/mold.tar.gz && \
    echo "${MOLD_SHA256}  /tmp/mold.tar.gz" | sha256sum -c - && \
    tar -xzf /tmp/mold.tar.gz -C /usr/local --strip-components=1 && \
    rm /tmp/mold.tar.gz && \
    mold --version
ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold"

# Install helpers
RUN cargo install cargo-watch --version 8.5.3 --locked && \
    cargo install sqlx-cli --version 0.9.0 --locked --no-default-features --features rustls,postgres

# Install files
COPY ./install/local/deepwell/config.toml /etc/deepwell.toml
COPY ./install/local/deepwell/deepwell-start /usr/local/bin/wikijump-deepwell-start
COPY ./install/local/deepwell/health-check.sh /usr/local/bin/wikijump-health-check

# /opt/locales is provided via docker-compose.dev.yaml

# Copy source
# Don't build until container execution (see cargo-watch)
RUN mkdir -p /src/.cargo
COPY .cargo/config.toml /src/.cargo/config.toml
COPY ./deepwell /src/deepwell
WORKDIR /src/deepwell

EXPOSE 2747
CMD ["/usr/local/bin/wikijump-deepwell-start"]
