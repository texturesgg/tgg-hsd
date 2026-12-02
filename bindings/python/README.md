# `tgg-hsd` (Python / Blender)

Python (`abi3-py311`) bindings for [`tgg-hsd`](../../README.md), built with PyO3 and maturin for Blender add-ons and modding pipelines.

## Build locally

```bash
maturin build --release --out dist
pip install dist/tgg_hsd-*.whl
```

## Example

```python
import tgg_hsd

dat = tgg_hsd.DatFile.parse(open("PlFxNr.dat", "rb").read())
for root in dat.model_roots():
    print(root.name, hex(root.data_offset))

verdict = tgg_hsd.check_costume(vanilla_bytes, modded_bytes)
assert verdict.is_cosmetic
```

## HSD & GX Conventions (Important for 3D Importers / Exporters)

- **Coordinate system & joint transforms**: HSD is **Y-up, right-handed**. Each `JObj`'s local matrix is `T * R_z * R_y * R_x * S` (intrinsic XYZ Euler angles in radians, `translation * R_xyz * scale`). Use `JObj.inverse_bind_matrix(dat)` to read the 3x4 row-major inverse bind matrix.
- **`POBJ_ENVELOPE` vertex space (single-weight vs multi-weight)**:
  - In HAL's `HSD_PObjSetupMtx`, an envelope with **1 bone** (`len(weights) == 1`) stores vertex positions and normals in **that single bone's local space**.
  - An envelope with **2+ bones** (`len(weights) > 1`) stores vertex positions and normals in **bind-pose world space**.
  - `decode_pobj_mesh` returns raw display-list coordinates verbatim; importers building a unified world-space mesh (e.g. Blender) must transform 1-bone vertices by `world_mtx[bone]`, and exporters calling `build_pobj` / `build_pobj_chain` must inverse-transform 1-bone vertices back into bone-local space by `inv(world_mtx[bone])`.
- **`POBJ_SKIN` and `bind_joint`**:
  - When `envelopes` is empty and `bind_joint` is `None`, vertices transform by the owning `JObj` (`GX_PNMTX0`).
  - When `envelopes` is empty and `bind_joint` is set, `build_pobj` emits `GX_VA_PNMTXIDX`: if every vertex has `envelope_index == 0`, all vertices bind to `GX_PNMTX1` (`bind_joint`); if any vertex sets `envelope_index == 1`, `0` selects the owning `JObj` (`GX_PNMTX0`) and `1` selects `bind_joint` (`GX_PNMTX1`).
- **Triangle winding**: GX front faces are **clockwise (CW)**. `DecodedMesh.triangles` and `build_pobj` / `build_pobj_chain` both use GX CW winding; CCW tools (Blender, glTF, OBJ) should flip `(i0, i1, i2) <-> (i0, i2, i1)`.
- **Degenerate strip-stitching triangles**: `decode_pobj_mesh(pobj)` strips zero-area `GX_TRIANGLESTRIP` restart triangles by default (`keep_degenerate=False`). Pass `keep_degenerate=True` for raw triangulated output.
- **Texture & UV origin**: `decode_image` returns **top-to-bottom** RGBA8 rows and `tex_coords_0` uses **top-left** UV origin (`v = 0` at top). Tools with bottom-left origin (such as Blender) should vertically flip image rows and invert `v -> 1.0 - v`.
- **Envelopes per `PObj`**: GX hardware allows at most **10** envelopes per `PObj` (`PNMTXIDX` `0, 3, ..., 27`; `DecodedMesh.envelope_indices` already divides by 3). Use `BlockGraph.build_pobj_chain(...)` to split meshes with more than 10 envelopes across linked `PObj`s automatically.
- **`BlockGraph.deduplicate_buffers()`**: Only merges newly added pure-data leaf blocks (`original_offset is None`), leaving original contiguous archive tables (such as stage `map_head` tables) intact.
