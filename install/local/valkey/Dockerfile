# Do not lower this below install/standing/cache-data-compatibility.json.
FROM valkey/valkey:9.2-alpine@sha256:ae04a5023e8dcdcf6aee74542ca38e1e55769bad888e7b2fb99c232b6a63b21a

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle

EXPOSE 6379
COPY ./valkey.conf /usr/local/etc/valkey.conf
CMD ["valkey-server", "/usr/local/etc/valkey.conf"]
