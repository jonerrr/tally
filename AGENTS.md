# Repository Guidelines

## Project Structure

- `src/main.rs` starts the server binary and `src/server.rs` starts the two HTTP listeners. `src/tuner_http.rs` defines the tuner routes and `src/editor_api.rs` defines the editor API.
- `src/sources/` imports Xtream and XMLTV data. `src/catalog.rs` opens and queries the SQLite catalog. Standalone SQL files live in `src/sql/`.
- `src/lineup/unpublished.rs` handles the editable lineup, `src/lineup/publishing.rs` builds and refreshes publications, and `src/lineup/published.rs` reads the active publication. `src/stream.rs` handles playback.
- Rust test cases live in `src/tests/`, one file per module or feature. Declare unit test files with `#[cfg(test)]` and `#[path = "..."]` in the owning module so the tests can exercise private functions.
- `frontend/src/routes/` and `frontend/src/lib/` contain the SvelteKit editor. Shared styles live in `frontend/src/theme.css`. See `frontend/AGENTS.md` for frontend-specific guidance.
- `Containerfile` builds the server and editor.

## Build, Test, and Run

- `cargo build --locked` builds the server using the dependency versions recorded in `Cargo.lock`.
- `cargo run` starts the tuner on `127.0.0.1:5004` by default. Install FFmpeg and ffprobe for live playback.
- Use pnpm 12. Run `pnpm --dir frontend install --frozen-lockfile` to install dependencies, `pnpm --dir frontend check` for Svelte and TypeScript checks, and `pnpm --dir frontend build` to generate the static editor served by Rust.
- `podman build -t localhost/tally:test .` builds the container locally.

## Style and Testing

Use `cargo fmt --check` to verify Rust formatting. Follow Rust conventions with four-space indentation, `snake_case` functions and modules, and `PascalCase` types. In the frontend, match the surrounding two-space indentation and use `PascalCase.svelte` component names.

Run `cargo test` for the Rust suite. Give tests descriptive `snake_case` names that state the expected behavior. Use `#[test]` for synchronous cases and `#[tokio::test]` for async cases. Keep test data isolated from the local runtime directory.
