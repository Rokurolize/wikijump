# Do not lower this below install/standing/cache-data-compatibility.json.
FROM valkey/valkey:9.2.1-alpine3.24@sha256:ca8d8948b0cba1138480c813db24b6bdcad15d6e72a506c09905028d200a1ad0

RUN apk add --no-cache --upgrade ca-certificates ca-certificates-bundle

EXPOSE 6379
COPY ./valkey.conf /usr/local/etc/valkey.conf
CMD ["valkey-server", "/usr/local/etc/valkey.conf"]
