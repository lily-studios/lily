FROM rust:bookworm AS builder
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake libopus-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY . .
RUN cargo build --release --all-features

FROM debian:bookworm-slim AS runtime
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg libopus0 python3 yt-dlp \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 lily

COPY --from=builder /app/target/release/lily-v2 /usr/local/bin/lily-v2

USER lily
ENV RUST_LOG=lily_v2=info,serenity=warn,songbird=warn
ENTRYPOINT ["/usr/local/bin/lily-v2"]
