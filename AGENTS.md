# AGENTS.md

Standalone MIT-licensed Rust crate (`texturesgg/tgg-hsd`) for HAL HSD (`.dat`) archives.

## Policy
- License: MIT (`Saavylab LLC`). Keep the crate standalone with no references to internal repositories or Nintendo assets.
- Commits: land via branch + PR (agents may merge once CI is green) or direct commits to `main` after local checks pass.
- `v*` release tags and crates.io publishing are owner-only.

## Conventions
- `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]`.
- `rustfmt.toml` sets `max_width = 120`.
- Keep default dependencies minimal (`thiserror` only in the `raw` layer) so `wasm32-unknown-unknown` builds cleanly by default.

## Verification
```bash
direnv exec . cargo fmt --all -- --check
direnv exec . cargo clippy --all-targets -- -D warnings
direnv exec . cargo check --target wasm32-unknown-unknown
direnv exec . cargo test
```
