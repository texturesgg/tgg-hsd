import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";

const require = createRequire(import.meta.url);
const hsd = require("../pkg/nodejs/tgg_hsd.js");

function putBe32(view, off, val) {
  view.setUint32(off, val, false);
}

/** Builds a minimal valid HSD .dat archive with one root "test_joint" + ImageDesc at 0x40. */
function buildSampleDat() {
  const dataSize = 0xa0;
  const relocCount = 1;
  const rootCount = 1;
  const name = new TextEncoder().encode("test_joint\0");
  const fileSize = 0x20 + dataSize + relocCount * 4 + rootCount * 8 + name.length;
  const buf = new Uint8Array(fileSize);
  const view = new DataView(buf.buffer);

  putBe32(view, 0x00, fileSize);
  putBe32(view, 0x04, dataSize);
  putBe32(view, 0x08, relocCount);
  putBe32(view, 0x0c, rootCount);

  // JObj scale = (1, 1, 1)
  putBe32(view, 0x20 + 0x20, 0x3f800000);
  putBe32(view, 0x20 + 0x24, 0x3f800000);
  putBe32(view, 0x20 + 0x28, 0x3f800000);

  // ImageDesc at 0x40: 8x8 I4 pointing to 0x60
  putBe32(view, 0x20 + 0x40, 0x60);
  view.setUint16(0x20 + 0x44, 8, false);
  view.setUint16(0x20 + 0x46, 8, false);
  putBe32(view, 0x20 + 0x48, 0);

  // Reloc table
  const relocOff = 0x20 + dataSize;
  putBe32(view, relocOff, 0x40);

  // Root table
  const rootOff = relocOff + 4;
  putBe32(view, rootOff, 0);
  putBe32(view, rootOff + 4, 0);

  // String table
  buf.set(name, rootOff + 8);
  return buf;
}

test("DatFile parse, BlockGraph edit, GC, and MEP-1 cosmetic safety", () => {
  const raw = buildSampleDat();
  const dat = hsd.DatFile.parse(raw);
  assert.equal(dat.rootCount, 1);
  assert.equal(dat.rootName(0), "test_joint");
  assert.equal(dat.findRootOffset("test_joint"), 0);

  const jobj = dat.parseJObj(0);
  assert.deepEqual(Array.from(jobj.scale), [1, 1, 1]);

  const decoded = dat.decodeImage(0x40);
  assert.equal(decoded.length, 8 * 8 * 4);

  const graph = dat.toBlockGraph();
  const blocksBefore = graph.blockCount;
  const rgba = new Uint8Array(4 * 4 * 4).fill(0xff);
  graph.replaceImage(0x40, rgba, 4, 4, hsd.TextureFormat.Rgba8);
  assert.equal(graph.blockCount, blocksBefore);
  assert.equal(graph.gcUnreachable(), 0);
  graph.deduplicateBuffers();
  const modded = graph.toBytes();

  const cosmetic = hsd.checkCostume(raw, modded);
  assert.equal(cosmetic.isCosmetic, true);
  assert.equal(cosmetic.kind, hsd.SafetyVerdictKind.Cosmetic);

  const archCosmetic = hsd.checkArchive(raw, modded);
  assert.equal(archCosmetic.isCosmetic, true);

  // Move JObj translation -> must fail MEP-1 as Gameplay
  const badGraph = hsd.BlockGraph.fromBytes(raw);
  badGraph.setJObjTransform(0, new Float32Array([0, 0, 0]), new Float32Array([1, 1, 1]), new Float32Array([5, 0, 0]));
  const badBytes = badGraph.toBytes();
  const badVerdict = hsd.checkCostume(raw, badBytes);
  assert.equal(badVerdict.isCosmetic, false);
  assert.equal(badVerdict.kind, hsd.SafetyVerdictKind.Gameplay);
  assert.ok(badVerdict.reason && badVerdict.reason.length > 0);

  // Clean-room MEP-1 FingerprintBundle round-trip and offline verification
  const bundle = new hsd.FingerprintBundle();
  bundle.addCostume("PlTest.dat", raw);
  assert.equal(bundle.entryCount, 1);
  const encoded = bundle.toBytes();
  const loaded = hsd.FingerprintBundle.fromBytes(encoded);
  assert.equal(loaded.entryCount, 1);
  assert.equal(loaded.verifyFile("pltest.dat", modded).isCosmetic, true);
  const badOffline = loaded.verifyFile("pltest.dat", badBytes);
  assert.equal(badOffline.kind, hsd.SafetyVerdictKind.Gameplay);
  assert.equal(badOffline.reason, "joint transforms");
  const byRoots = loaded.verifyByRoots(modded);
  assert.equal(byRoots.isCosmetic, true);
  assert.equal(byRoots.matchedStem, "pltest");
});

test("parse errors throw", () => {
  assert.throws(() => hsd.DatFile.parse(new Uint8Array([1, 2, 3])));
});
