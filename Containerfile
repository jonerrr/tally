FROM ghcr.io/pnpm/pnpm:12@sha256:3124aecab7198bf53e203bad0cb9bb21e07840bffaad6482737bc7ec28c4a448 AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY frontend/vite.config.ts frontend/tsconfig.json ./
COPY frontend/src/ ./src/
RUN pnpm exec svelte-kit sync && pnpm build

FROM docker.io/mwader/static-ffmpeg:9.1@sha256:dd09509d8c2152bfa601c8c20e3dd166bde906d37951b9f7e8bbd922267f5ac9 AS ffmpeg

FROM quay.io/hummingbird/rust:1.100-builder@sha256:ae82138ebd2d3f9eaed003ecb7f21e2ce851b1b493b0baadefe0342d35d66f9a AS backend
WORKDIR /build/backend
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
RUN CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --release --locked \
    && install -d -m 0700 /empty-data

FROM quay.io/hummingbird/core-runtime:2.43@sha256:0f784c962efe617084b41960851e6b897c07579e87234e4580954fc48da591a9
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
