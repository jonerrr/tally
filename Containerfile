FROM ghcr.io/pnpm/pnpm:12@sha256:c1e1c5314d3d41c540c138073b33094f482ebbff3e8b6f80e3ad62157664377c AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY frontend/vite.config.ts frontend/tsconfig.json ./
COPY frontend/src/ ./src/
RUN pnpm exec svelte-kit sync && pnpm build

FROM docker.io/mwader/static-ffmpeg:9.1@sha256:dd09509d8c2152bfa601c8c20e3dd166bde906d37951b9f7e8bbd922267f5ac9 AS ffmpeg

FROM quay.io/hummingbird/rust:1.100-builder@sha256:cb1b611ddec03a4441619031af69912ebf148e43af8469af27ab07eb968db160 AS backend
WORKDIR /build/backend
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
RUN CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --release --locked \
    && install -d -m 0700 /empty-data

FROM quay.io/hummingbird/core-runtime:2.43@sha256:b7819af70cb01a916d11ef82eacc435cfafeb567a074f2f6b2daa996672bcb68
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
