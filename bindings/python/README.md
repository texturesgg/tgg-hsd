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
for root in dat.roots:
    print(root.name, hex(root.data_offset))

verdict = tgg_hsd.check_costume(vanilla_bytes, modded_bytes)
assert verdict.is_cosmetic
```
