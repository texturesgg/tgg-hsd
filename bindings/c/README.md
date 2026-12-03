# `libtgg_hsd` (C99 ABI)

C99 static and shared library bindings for [`tgg-hsd`](../../README.md), providing mutable HAL HSD (`.dat`) archive round-tripping, texture replacement, and `MEP-1` cosmetic-safety verification with zero GPU dependencies.

## Build

```bash
cargo build --release -p tgg-hsd-c
```

Outputs `libtgg_hsd.a` and `libtgg_hsd.so` / `.dylib` / `.dll` under `target/release/`, paired with root `include/tgg_hsd.h` (also bundled in the `tgg-hsd` crate tarball and exported as `tgg_hsd::C_HEADER`).

## Usage

```c
#include "tgg_hsd.h"

TggHsdSafetyResult res;
if (tgg_hsd_check_costume_safety(vanilla, vanilla_len, modded, modded_len, &res) == TGG_HSD_OK) {
    if (res.verdict == TGG_HSD_SAFETY_COSMETIC) {
        /* safe */
    }
}
```

CMake (`TggHsdConfig.cmake`) and pkg-config (`tgg-hsd.pc.in`) files are included for drop-in integration from C, C++, Zig (`@cImport`), Swift, and C# (P/Invoke).
