FROM ghcr.io/pnpm/pnpm:12 AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY frontend/vite.config.ts frontend/tsconfig.json ./
COPY frontend/src/ ./src/
RUN pnpm exec svelte-kit sync && pnpm build

FROM docker.io/library/rust:1.100-bookworm AS backend
WORKDIR /build/backend
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
RUN CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --release --locked

FROM docker.io/library/debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 1000 -g 1000 -m 0700 /data
WORKDIR /app
COPY --from=backend /build/backend/target/release/tally /usr/local/bin/tally
COPY --from=frontend /build/frontend/build/ /app/admin/
ENV BIND_ADDR=0.0.0.0:5004 \
    DATA_DIR=/data \
    ADMIN_DIR=/app/admin
USER 1000:1000
EXPOSE 5004 8080
ENTRYPOINT ["/usr/local/bin/tally"]
