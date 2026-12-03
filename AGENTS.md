# AGENTS.md

Standalone MIT-licensed Rust crate (`texturesgg/tgg-hsd`) for HAL HSD (`.dat`)
archives, GX mesh/animation codecs, and `MEP-1` cosmetic-safety verification,
with first-party C99, Python, and WebAssembly bindings.

## Policy

- License: MIT (`Saavylab LLC`). Keep the crate standalone with no references to
  internal repositories or Nintendo assets.
- Changes land via branch + PR (agents may merge once CI is green) or direct
  commits to `main` after local checks pass.
- `v*` release tags and registry publishing are owner-only.

## Layout & conventions

- Root crate (`tgg-hsd`): `#![cfg_attr(not(feature = "c-api"), forbid(unsafe_code))]`
  with `#[forbid(unsafe_code)]` on every non-FFI module and `#![warn(missing_docs)]`.
  Keep default dependencies minimal (`gx-texture` + `thiserror`, with `safety`,
  `parallel`, and `c-api` opt-in features) so `wasm32-unknown-unknown` builds
  cleanly with zero `unsafe`.
- `bindings/c` (`tgg-hsd-c`, workspace member): thin `staticlib`/`cdylib`
  re-exporting `tgg_hsd::export_c_api!()` paired with root `include/tgg_hsd.h`.
- `bindings/python` (`tgg-hsd-py`, standalone mini-workspace): PyO3 `abi3-py311`
  wheel with `#![forbid(unsafe_code)]`, PEP 561 stubs, and `pytest` tests.
- `bindings/wasm` (`tgg-hsd-wasm`, standalone mini-workspace): `wasm-bindgen`
  package (`@texturesgg/hsd` for `web`, `bundler`, `nodejs`) with
  `#![forbid(unsafe_code)]` and `node --test` tests.
- `rustfmt.toml` sets `max_width = 120`.
- When bumping the version, update root `Cargo.toml`, `bindings/c/Cargo.toml`,
  `include/tgg_hsd.h`, `bindings/python/{Cargo.toml,pyproject.toml}`,
  and `bindings/wasm/{Cargo.toml,package.json}` together.

## Verification

```bash
# Rust core + C99 ABI
direnv exec . cargo fmt --all -- --check
direnv exec . cargo clippy --locked --workspace --all-targets -- -D warnings
direnv exec . cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
direnv exec . cargo clippy --locked --features safety --target wasm32-unknown-unknown -- -D warnings
direnv exec . cargo test --locked --workspace
direnv exec . cargo test --locked --workspace --all-features
RUSTDOCFLAGS="-D warnings" direnv exec . cargo doc --locked --all-features --no-deps

# Python wheel + pytest
(cd bindings/python && direnv exec ../.. cargo clippy --locked --all-targets --features extension-module -- -D warnings && direnv exec ../.. maturin build --release --locked --out dist)

# WASM + Node.js tests
(cd bindings/wasm && direnv exec ../.. cargo clippy --locked --target wasm32-unknown-unknown --all-targets -- -D warnings && direnv exec ../.. ./build.sh && direnv exec ../.. node --test tests/smoke.mjs)
```
