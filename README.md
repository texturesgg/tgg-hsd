# tgg-hsd

Pure-Rust, zero-unsafe (`#![forbid(unsafe_code)]`) HAL HSD (`.dat`) archive parser, mutable `BlockGraph`, and deterministic relocator.

## Capabilities (v0.1 — raw archive layer)

- **Bounded `DatFile` parser (`raw`):** validates header extents, ordinary relocation sites, public root symbols, and external fixup chains with explicit resource limits.
- **Mutable `BlockGraph` & deterministic serializer:**
  - Lossless block splitting at all relocation targets and public roots (untouched/opaque structs survive byte-for-byte).
  - First-class external fixup chains (`ExternSymbol`) kept separate from ordinary relocations.
  - Per-block alignment (`1` on lossless import, `4`/`32` for new HSD structs and GX buffers) and contiguous-layout pinning.
  - Never silently drops orphan blocks.
  - Compiles for native targets and `wasm32-unknown-unknown`.

## Verification

```bash
direnv exec . cargo test
# Full vanilla NTSC 1.02 Melee ISO round-trip test (opt-in):
TGG_MELEE_ISO=~/Games/Slippi/'Super Smash Bros. Melee (USA) (En,Ja) (Rev 2).iso' \
  direnv exec . cargo test --release --test iso_roundtrip -- --ignored --nocapture
```

## License

MIT
