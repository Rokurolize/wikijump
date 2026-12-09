# The server image's PostgreSQL plus the previous major's binaries, which
# pg_upgrade needs side by side. Both are the same Alpine release: the clusters
# use libc collations, so the C library must not change under their indexes.
FROM postgres:19.0-alpine3.24@sha256:10a21b9b9a2c810d9624be139ccf1cb597b5a3c502f535185dacc46c321bbb61

# Each major or pre-release a volume can hold. A release candidate's catalog can
# change before GA, which pg_upgrade handles within one major version.
COPY --from=postgres:17.12-alpine3.24@sha256:077a1443ef005d4b796aff69027438245e61d5eebc7901c1dd8cbad43b88438f /usr/local/ /opt/pg17/
COPY --from=postgres:19rc1-alpine3.24@sha256:0d25237976db472bb4064cccecdb4c9876501b163533c144098c4abcf7f2cebf /usr/local/ /opt/pg19rc1/
COPY --from=postgres:19rc2-alpine3.24@sha256:a7ce04c561f5df98fdb5cf73c76f53ee5fdaabb2157f8b31afb04b78c616b51f /usr/local/ /opt/pg19rc2/
COPY --from=postgres:19.0-alpine3.24@sha256:10a21b9b9a2c810d9624be139ccf1cb597b5a3c502f535185dacc46c321bbb61 /usr/local/ /opt/pg19/

RUN apk add --no-cache musl-locales

COPY ./install/common/postgres/upgrade/upgrade-cluster.sh /usr/local/bin/wikijump-upgrade-cluster
