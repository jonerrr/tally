# Repository Guidelines

## Project Structure

- `src/main.rs` starts the server binary and `src/server.rs` starts the two HTTP listeners. `src/tuner_http.rs` defines the tuner routes and `src/editor_api.rs` defines the editor API.
- `src/sources/` imports Xtream and XMLTV data. `src/catalog.rs` opens and queries the SQLite catalog. Standalone SQL files live in `src/sql/`.
- `src/lineup/unpublished.rs` handles the editable lineup, `src/lineup/publishing.rs` builds and refreshes publications, and `src/lineup/published.rs` reads the active publication. `src/stream.rs` handles playback.
- Rust test cases live in `src/tests/`, one file per module or feature. Declare unit test files with `#[cfg(test)]` and `#[path = "..."]` in the owning module so the tests can exercise private functions.
- `frontend/src/routes/` and `frontend/src/lib/` contain the SvelteKit editor. Shared styles live in `frontend/src/theme.css`. Frontend E2E specs live in `frontend/e2e/`. See `frontend/AGENTS.md` for frontend-specific guidance.
- `Containerfile` builds the server and editor.
- `mise.toml` and `mise.lock` manage toolchains and project tasks; `hk.pkl` configures pre-commit hooks, linting, and CI checks.

## Build, Test, and Run

- `mise install --locked` installs pinned toolchains (Rust, Node, pnpm, `hk`, `actionlint`).
- `mise run check` runs `hk` checks on changed files; `mise run check:all` runs the full CI check suite (`hk check --all --slow`); `mise run fix` applies `hk` fixes without staging.
- `cargo build --locked` builds the server using the dependency versions recorded in `Cargo.lock`.
- `cargo run` (or `mise run dev:backend`) starts the tuner on `127.0.0.1:5004` by default. Install FFmpeg and ffprobe for live playback.
- Use pnpm 12 (`mise run frontend:install`). From `frontend/`: `pnpm check` runs Svelte and TypeScript checks, `pnpm lint` runs Prettier and ESLint, `pnpm format` formats files, `pnpm build` generates the static editor served by Rust, `pnpm test:unit` runs Node Vitest unit tests, `pnpm test:component` runs Chromium Vitest browser component tests, and `pnpm test:e2e` runs Playwright E2E tests against the built preview server.
- `mise run test` runs both backend tests and frontend unit/component tests; `mise run test:frontend:e2e` runs Playwright E2E tests.
- `podman build -t localhost/tally:test .` builds the container locally.

## Style and Testing

Use `cargo fmt --check` to verify Rust formatting. Follow Rust conventions with four-space indentation, `snake_case` functions and modules, and `PascalCase` types. In `frontend/`, use Prettier's official SvelteKit defaults (tabs, single quotes, no trailing commas, `printWidth: 100`), ESLint (`eslint-plugin-svelte` + `typescript-eslint`), and `PascalCase.svelte` component names.

Run `cargo test` for the Rust suite. Give tests descriptive `snake_case` names that state the expected behavior. Use `#[test]` for synchronous cases and `#[tokio::test]` for async cases. Keep test data isolated from the local runtime directory.

For the frontend, colocate Vitest unit tests as `*.test.ts` and browser component tests (using `vitest-browser-svelte`) as `*.svelte.test.ts` next to their modules under `frontend/src/`, and place Playwright specs as `*.e2e.ts` under `frontend/e2e/`.

## hk

- Before changing files, inspect the project with `hk mcp` (configured in `.codex/config.toml` and `.mcp.json`) or `hk run check --safe --format json`.
- Scope checks to the files you changed (`hk run check --unstaged --safe --format jsonl`, or write a NUL-delimited list and pass `--files0-from`). Use `--cd` instead of changing `hk`'s process-wide directory.
- Inspect each planned command's effect (`hk check --plan --json`). Prefer `--safe`; never run an unknown or destructive command without explicit user approval.
- Consume normalized diagnostics from JSON/JSONL, preserve raw tool output for debugging, and review the resulting diff after running fixes.
- Use `hk run check --safe --format jsonl` for streaming lifecycle events; a final summary is emitted even when a step fails.
