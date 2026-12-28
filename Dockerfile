FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc make
WORKDIR /src
COPY . .
# The desktop app is not part of a server.
RUN sed -i 's/, "desktop"//' Cargo.toml && cargo build --release -p harfnevis

FROM alpine:3
RUN adduser -D -u 1000 harfnevis && mkdir /data && chown harfnevis /data
COPY --from=build /src/target/release/harfnevis /usr/local/bin/
USER harfnevis
ENV HARFNEVIS_DATA=/data HARFNEVIS_HOST=0.0.0.0 HARFNEVIS_PORT=8178
VOLUME /data
EXPOSE 8178
HEALTHCHECK CMD wget -qO- http://127.0.0.1:8178/health || exit 1
CMD ["harfnevis", "serve"]
