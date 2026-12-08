# syntax=docker/dockerfile:1

# The screens are built from frontend/ here, as the release workflow does: a release is tagged before assets/ on main
# is rebuilt, so the committed copy can be one change behind the code.
FROM node:22-bookworm-slim AS screens
WORKDIR /src/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend ./
RUN npm run build

FROM rust:1-bookworm AS builder
WORKDIR /src

# Copy manifests and source (the screens and catalog/ embed directly at compile time).
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY --from=screens /src/assets ./assets
COPY catalog ./catalog

RUN cargo build --release --locked --bin ergon && strip /src/target/release/ergon

FROM debian:bookworm-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates git ffmpeg curl poppler-utils libgomp1 zbar-tools && \
    rm -rf /var/lib/apt/lists/* && \
    groupadd -g 10001 ergon && \
    useradd -u 10001 -g 10001 -m -d /home/ergon -s /usr/sbin/nologin ergon && \
    mkdir -p /data && \
    chown -R 10001:10001 /data

COPY --from=builder /src/target/release/ergon /usr/local/bin/ergon
# Optional, downloads nothing until run: reading scanned pages.
COPY --chmod=755 scripts/install-ocr.sh /usr/local/bin/ergon-install-ocr

ENV ERGON_HOST=0.0.0.0 \
    ERGON_PORT=8787 \
    ERGON_DATA_DIR=/data \
    ERGON_NO_OPEN=1 \
    ERGON_DISABLE_HOST_APP_SCAN=1 \
    ERGON_MODEL_BASE_URL=https://opencode.ai/inference/go/openai/v1 \
    ERGON_MODEL_ID=deepseek-v4.1-flash

VOLUME ["/data"]
EXPOSE 8787

USER 10001:10001

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD ["ergon", "healthcheck"]

ENTRYPOINT ["ergon"]
