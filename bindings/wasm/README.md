# `@texturesgg/hsd` (WebAssembly / JS / TS)

WebAssembly bindings for [`tgg-hsd`](../../README.md), supporting browsers (`./web`), bundlers (`./bundler`), and Node.js (`./nodejs`).

## Build

```bash
./build.sh
node --test tests/smoke.mjs
```

## Example

```js
import * as hsd from "@texturesgg/hsd";

const verdict = hsd.checkCostume(vanillaBytes, moddedBytes);
console.log(verdict.isCosmetic, verdict.reason);
```
