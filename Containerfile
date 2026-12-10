FROM ghcr.io/pnpm/pnpm:12@sha256:c1e1c5314d3d41c540c138073b33094f482ebbff3e8b6f80e3ad62157664377c AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY frontend/vite.config.ts frontend/tsconfig.json ./
COPY frontend/src/ ./src/
RUN pnpm exec svelte-kit sync && pnpm build

FROM docker.io/mwader/static-ffmpeg:9.1@sha256:dd09509d8c2152bfa601c8c20e3dd166bde906d37951b9f7e8bbd922267f5ac9 AS ffmpeg

FROM quay.io/hummingbird/rust:1.100-builder@sha256:a2d8beaa0372823708be71234af75b5b0f3187be5da5912520866d48a084d591 AS backend
WORKDIR /build/backend
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
RUN CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --release --locked \
    && install -d -m 0700 /empty-data

FROM quay.io/hummingbird/core-runtime:2.43@sha256:6e28c6b2a47f5198d1c53f0f0b20b6fd17cfa086e93644d76aeeb68fb06473e0
WORKDIR /app
COPY --from=ffmpeg /ffmpeg /usr/local/bin/ffmpeg
COPY --from=ffmpeg /ffprobe /usr/local/bin/ffprobe
COPY --from=backend /build/backend/target/release/tally /usr/local/bin/tally
COPY --from=backend --chown=65532:65532 /empty-data /data
COPY --from=frontend /build/frontend/build/ /app/admin/
ENV BIND_ADDR=0.0.0.0:5004 \
    DATA_DIR=/data \
    ADMIN_DIR=/app/admin
USER 65532:65532
EXPOSE 5004 8080
ENTRYPOINT ["/usr/local/bin/tally"]
