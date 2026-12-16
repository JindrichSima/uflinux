FROM alpine:3.25@sha256:9a02d613f3a6d99870f9a9dd74a8cd2fe7cd1e61ff8d0b44381464e26b8b8d0d
RUN apk add --no-cache --upgrade apk-tools python3 openssl ca-certificates openssh-client
COPY apk /usr/local/bin/apk
ENTRYPOINT ["python3", "-B", "/src/repository/publish.py"]
