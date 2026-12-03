# tgg-hsd

Pure-Rust, zero-unsafe (`#![forbid(unsafe_code)]`) HAL HSD (`.dat`) archive engine, GX mesh/animation codecs, and `MEP-1` cosmetic-safety verifier, with first-party C99, Python (Blender), and WebAssembly bindings.

## Capabilities

- **Archive & Relocator (`raw`):**
  - Bounded `DatFile` parser validating header extents, ordinary relocation sites, public roots, and external symbol fixup chains.
  - Mutable `BlockGraph` with lossless block splitting (opaque/`m-ex` structs survive byte-for-byte), first-class `ExternSymbol` fixup chains, per-block alignment (`4`/`32` bytes), contiguous-layout pinning (`pin_to_prev`), opt-in `gc_unreachable`, and opt-in exact-byte `deduplicate_buffers`.
- **Typed HSD Descriptors & Mutators (`hsd`):**
  - Scene graph: `JObj`, `DObj`, `MObj`, `Material`, `PEDesc`, `TObj`, `ImageDesc`, `TlutDesc`, `TObjTevDesc`, `PObj` (`GxAttribute`, skinning envelopes), `RObj`, `WObj`, `CObj`, `LObj`, `FogDesc`, `SceneDesc`/`DynamicModelDesc`, `MapHead`, and particle texture banks (`TexGraphicBank`/`TexGraphic`).
  - Typed mutators & builders: `replace_image`, `replace_images`, `point_image_desc`, `replace_palette`, `replace_tex_bank`, `set_material_colors`, `set_jobj_transform`, `add_material`, `add_pe_desc`, `add_image`, `add_tobj`, `add_mobj`, `add_dobj`, `add_jobj` (`TObjSpec`/`MObjSpec`/`DObjSpec`/`JObjSpec`).
- **GX Texture & Geometry Codecs (`gx`):**
  - Texture decode/encode/quantization via [`gx-texture`](https://github.com/texturesgg/gx-texture).
  - Bounded GX display-list parser (`decode_display_list`), triangulated vertex decoder (`decode_primitives`), and enveloped `PObj` mesh encoder (`build_pobj` / `build_pobj_chain` with lossless `GX_TRIANGLESTRIP` stripification and `TEX0..=TEX7` + `CLR0`/`CLR1`).
- **Animations & Fighter AJ Banks (`hsd::anim`):**
  - `AObj`, `FObj`, `AnimJoint`, `RObjAnimJoint`, `MatAnimJoint`/`MatAnim`/`TexAnim`, `ShapeAnimJoint`/`ShapeAnimDObj`/`ShapeAnim`, `FigaTree`/`FigaTrack`.
  - Packed `FObj` keyframe codec (`decode_keyframes`, cubic Hermite `evaluate_track`, auto-quantizing `encode_keyframes`), builders (`add_fobj`, `add_aobj`, `add_anim_joint`, `add_figa_tree`), and `PlXxAJ.dat` bank scanner/rebuilder (`FighterAjBank`).
- **`MEP-1` Cosmetic-Safety Verifier (`safety` feature):**
  - Tier A (`check_costume`) for fighter costume archives, Tier B (`check_archive`) for stages, effects, HUD, menus, and costumes, and clean-room offline `.mep1` SHA-256 fingerprint bundles (`FingerprintBundle`) — zero DWARF/ELF dependencies, fail-closed.

## Bindings

| Ecosystem | Directory | Package / Artifact |
| --- | --- | --- |
| **C99 / C++ / Zig / Swift / C#** | `bindings/c` | `libtgg_hsd` + `include/tgg_hsd.h` (`TggHsdConfig.cmake`, `tgg-hsd.pc.in`) |
| **Python 3.11+ (Blender)** | `bindings/python` | `tgg-hsd` (`abi3-py311` PyO3 wheel, `import tgg_hsd`) |
| **JavaScript / TypeScript (WASM)** | `bindings/wasm` | `@texturesgg/hsd` (`./web`, `./bundler`, `./nodejs`) |

Tagged releases (`v*`) build and attach prebuilt C99 archives (`x86_64-linux`, `aarch64-macos`, `x86_64-windows`), Python `abi3-py311` wheels, and the WASM package tarball to GitHub Releases alongside the crates.io publish.

## Features (Rust)

```bash
cargo add tgg-hsd
# or with MEP-1 cosmetic-safety verification:
cargo add tgg-hsd --features safety
```

- `safety` (off by default): enables the deterministic `MEP-1` cosmetic-safety verifier (`check_costume`, `check_archive`, `FingerprintBundle`).
- `parallel` (off by default): enables `rayon` multi-threaded GX texture encoding via `gx-texture/parallel`.
- `c-api` (off by default, implies `safety`): enables the C99/C++17 FFI module (`tgg_hsd::ffi`) and `tgg_hsd::export_c_api!()` macro for Rust-bundling staticlib hosts (paired with bundled `include/tgg_hsd.h` / `tgg_hsd::C_HEADER`).

## Verification

```bash
# Rust workspace (crate + C99 ABI)
direnv exec . cargo test --locked --workspace --all-features

# Full vanilla NTSC 1.02 Melee ISO corpus test (opt-in)
TGG_MELEE_ISO=~/Games/Slippi/'Super Smash Bros. Melee (USA) (En,Ja) (Rev 2).iso' \
  direnv exec . cargo test --release --all-features --test iso_roundtrip -- --ignored --nocapture

# Python wheel + pytest
(cd bindings/python && direnv exec ../.. maturin build --release --locked --out dist)

# WASM build + Node.js tests
(cd bindings/wasm && direnv exec ../.. ./build.sh && direnv exec ../.. node --test tests/smoke.mjs)
```

## License

MIT
