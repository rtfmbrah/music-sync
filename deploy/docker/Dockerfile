# Music Sync with its web interface, yt-dlp, Deno, FFmpeg and fpcalc.
# Build from the repository root: docker build -f deploy/docker/Dockerfile -t music-sync .

FROM docker.io/library/node:24-trixie-slim AS web
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

FROM docker.io/library/rust:1.95-slim-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p music-sync

FROM docker.io/denoland/deno:bin-2.8.3 AS deno

FROM docker.io/library/debian:trixie-slim
ARG YT_DLP_VERSION=2026.11.23
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg libchromaprint-tools python3 python3-venv tini tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -m venv /opt/yt-dlp \
    && /opt/yt-dlp/bin/pip install --no-cache-dir "yt-dlp[default]==${YT_DLP_VERSION}" \
    && ln -s /opt/yt-dlp/bin/yt-dlp /usr/local/bin/yt-dlp
COPY --from=deno /deno /usr/local/bin/deno
COPY --from=build /src/target/release/music-sync /usr/local/bin/music-sync
COPY --from=web /src/frontend/dist /usr/share/music-sync/web

# The library is /data/Music; Navidrome mounts that folder read-only.
ENV MUSIC_SYNC_STATE_DIR=/data \
    MUSIC_SYNC_WEB_DIR=/usr/share/music-sync/web \
    MUSIC_SYNC_BIND=0.0.0.0 \
    HOME=/tmp
USER 1000:1000
WORKDIR /data
EXPOSE 17835
ENTRYPOINT ["tini", "--", "music-sync"]
CMD ["serve"]
