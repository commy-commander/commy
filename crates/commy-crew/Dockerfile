FROM rust:1.97-slim-trixie AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    find /src -path /src/target -prune -o -type f -exec touch {} + \
    && cargo build --release --locked -p commy-crew --bin commy-crew \
    && install -D target/release/commy-crew /out/commy-crew

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends wget ca-certificates && rm -rf /var/lib/apt/lists/* \
  && useradd --system --uid 10003 --create-home commy \
  && install -d -o commy -g commy /data
COPY --from=build /out/commy-crew /usr/local/bin/commy-crew
USER commy
ENV COMMY_CREW_DATA=/data
VOLUME /data
EXPOSE 47700
HEALTHCHECK --interval=15s --timeout=5s --start-period=20s --retries=5 \
  CMD wget -qO- http://127.0.0.1:47700/healthz || exit 1
CMD ["commy-crew", "serve", "--listen", "0.0.0.0:47700"]
