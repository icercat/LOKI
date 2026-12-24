FROM rust:1.93-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p loki-server

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 10001 --create-home loki \
 && install -d -o loki -g loki /data
COPY --from=build /src/target/release/loki-server /usr/local/bin/loki-server
USER loki
ENV LOKI_DATA_DIR=/data LOKI_LISTEN=0.0.0.0:25654
VOLUME /data
EXPOSE 25654
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s CMD curl -fsS http://127.0.0.1:25654/health
ENTRYPOINT ["loki-server"]
CMD ["run"]
