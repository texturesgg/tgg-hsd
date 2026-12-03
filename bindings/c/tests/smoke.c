/*
 * C99 integration test for libtgg_hsd and tgg_hsd.h.
 * Compiled with -std=c99 -Wall -Wextra -Werror -pedantic.
 */

#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "tgg_hsd.h"

/* Helper: write big-endian u32. */
static void put_be32(uint8_t *dst, uint32_t v) {
    dst[0] = (uint8_t)((v >> 24) & 0xFF);
    dst[1] = (uint8_t)((v >> 16) & 0xFF);
    dst[2] = (uint8_t)((v >> 8) & 0xFF);
    dst[3] = (uint8_t)(v & 0xFF);
}

/* Builds a minimal valid HSD .dat archive with one root "test_joint" pointing at a
 * 0x40-byte HSD_JObjDesc (identity scale 1,1,1) plus an unreferenced 0x20-byte orphan
 * and a 0x18-byte HSD_ImageDesc at offset 0x40 (pointing to a 32-byte I4 buffer at 0x60). */
static size_t build_sample_dat(uint8_t *buf, size_t cap) {
    /* Data section layout (total 0xA0 bytes):
     * 0x00..0x40: HSD_JObjDesc (root "test_joint")
     * 0x40..0x58: HSD_ImageDesc (8x8 I4, data_ptr -> 0x60)
     * 0x58..0x60: zero pad
     * 0x60..0x80: 32-byte I4 texel buffer
     * 0x80..0xA0: unreferenced 32-byte orphan block
     */
    const uint32_t data_size = 0xA0;
    const uint32_t reloc_count = 1;   /* ImageDesc.data_ptr at 0x40 -> 0x60 */
    const uint32_t root_count = 1;    /* "test_joint" -> 0x00 */
    const char *root_name = "test_joint";
    const size_t name_len = strlen(root_name) + 1;
    const uint32_t file_size = 0x20 + data_size + reloc_count * 4 + root_count * 8 + (uint32_t)name_len;
    assert(file_size <= cap);
    memset(buf, 0, file_size);

    /* Header */
    put_be32(buf + 0x00, file_size);
    put_be32(buf + 0x04, data_size);
    put_be32(buf + 0x08, reloc_count);
    put_be32(buf + 0x0C, root_count);

    uint8_t *data = buf + 0x20;
    /* JObj scale = (1.0f, 1.0f, 1.0f) at +0x20, +0x24, +0x28 */
    put_be32(data + 0x20, 0x3F800000u);
    put_be32(data + 0x24, 0x3F800000u);
    put_be32(data + 0x28, 0x3F800000u);

    /* ImageDesc at 0x40: data_ptr=0x60, width=8, height=8, format=0 (I4) */
    put_be32(data + 0x40, 0x60);
    data[0x44] = 0; data[0x45] = 8;
    data[0x46] = 0; data[0x47] = 8;
    put_be32(data + 0x48, 0);

    /* Reloc table: offset 0x40 */
    uint8_t *relocs = data + data_size;
    put_be32(relocs, 0x40);

    /* Root table: data_offset=0, string_offset=0 */
    uint8_t *roots = relocs + reloc_count * 4;
    put_be32(roots + 0, 0x00);
    put_be32(roots + 4, 0x00);

    /* String table */
    memcpy(roots + 8, root_name, name_len);
    return (size_t)file_size;
}

static void test_metadata(void) {
    assert(strcmp(tgg_hsd_version_string(), "0.1.1") == 0);
    assert(strcmp(tgg_hsd_status_string(TGG_HSD_OK), "ok") == 0);
    assert(tgg_hsd_root_count(NULL) == 0);
    assert(tgg_hsd_block_count(NULL) == 0);
    tgg_hsd_close(NULL);
    TggHsdBuf empty = {NULL, 0};
    tgg_hsd_buf_free(empty);
}

static void test_archive_roundtrip_and_edit(void) {
    uint8_t raw[512];
    size_t raw_len = build_sample_dat(raw, sizeof(raw));

    TggHsdArchive *arc = NULL;
    char err[256] = {0};
    assert(tgg_hsd_open(raw, raw_len, &arc, err, sizeof(err)) == TGG_HSD_OK);
    assert(arc != NULL);
    assert(tgg_hsd_root_count(arc) == 1);
    assert(tgg_hsd_block_count(arc) >= 2);

    TggHsdRootInfo info;
    assert(tgg_hsd_root_get(arc, 0, &info) == TGG_HSD_OK);
    assert(strcmp(info.name, "test_joint") == 0);
    assert(info.has_original_offset);
    assert(info.original_offset == 0);

    TggHsdRootInfo found;
    assert(tgg_hsd_root_find(arc, "test_joint", &found) == TGG_HSD_OK);
    assert(found.block_index == info.block_index);
    assert(tgg_hsd_root_find(arc, "nonexistent", &found) == TGG_HSD_ERR_NOT_FOUND);

    size_t blocks_before = tgg_hsd_block_count(arc);
    /* Replace the ImageDesc at 0x40 with a 4x4 RGBA8 texture (format = 6). */
    uint8_t rgba[4 * 4 * 4];
    memset(rgba, 0xFF, sizeof(rgba));
    assert(tgg_hsd_replace_image(
        arc, 0x40, rgba, sizeof(rgba), 4, 4, 6, false, 0, 0, err, sizeof(err)
    ) == TGG_HSD_OK);
    /* Exclusive texel leaf block is reused in-place (no leaked dead block). */
    assert(tgg_hsd_block_count(arc) == blocks_before);

    size_t removed = 0;
    assert(tgg_hsd_gc_unreachable(arc, &removed) == TGG_HSD_OK);
    assert(removed == 0);

    size_t deduped = 0;
    assert(tgg_hsd_deduplicate_buffers(arc, &deduped) == TGG_HSD_OK);

    TggHsdBuf saved = {NULL, 0};
    assert(tgg_hsd_save(arc, &saved, err, sizeof(err)) == TGG_HSD_OK);
    assert(saved.ptr != NULL && saved.len >= 0x20);

    /* Saved buffer must still verify as Cosmetic against original under MEP-1! */
    TggHsdSafetyResult res;
    assert(tgg_hsd_check_costume_safety(raw, raw_len, saved.ptr, saved.len, &res) == TGG_HSD_OK);
    assert(res.verdict == TGG_HSD_SAFETY_COSMETIC);
    assert(tgg_hsd_check_archive_safety(raw, raw_len, saved.ptr, saved.len, &res) == TGG_HSD_OK);
    assert(res.verdict == TGG_HSD_SAFETY_COSMETIC);

    /* Mutate JObj translation X (+0x2C) in raw copy -> must be flagged as GAMEPLAY. */
    uint8_t mutated[512];
    memcpy(mutated, raw, raw_len);
    put_be32(mutated + 0x20 + 0x2C, 0x40000000u); /* 2.0f */
    assert(tgg_hsd_check_costume_safety(raw, raw_len, mutated, raw_len, &res) == TGG_HSD_OK);
    assert(res.verdict == TGG_HSD_SAFETY_GAMEPLAY);
    assert(res.reason[0] != '\0');

    /* Clean-room MEP-1 FingerprintBundle: build, serialize, reload, verify by name & roots. */
    TggHsdFingerprintBundle *bundle = tgg_hsd_bundle_new();
    assert(bundle != NULL);
    assert(tgg_hsd_bundle_add_costume(bundle, "PlTest.dat", raw, raw_len, err, sizeof(err)) == TGG_HSD_OK);
    assert(tgg_hsd_bundle_entry_count(bundle) == 1);

    TggHsdBuf bundle_bytes = {NULL, 0};
    assert(tgg_hsd_bundle_to_bytes(bundle, &bundle_bytes, err, sizeof(err)) == TGG_HSD_OK);
    assert(bundle_bytes.ptr != NULL && bundle_bytes.len > 4);
    assert(memcmp(bundle_bytes.ptr, "MEP1", 4) == 0);
    tgg_hsd_bundle_free(bundle);

    TggHsdFingerprintBundle *loaded = NULL;
    assert(tgg_hsd_bundle_from_bytes(bundle_bytes.ptr, bundle_bytes.len, &loaded, err, sizeof(err)) == TGG_HSD_OK);
    assert(loaded != NULL && tgg_hsd_bundle_entry_count(loaded) == 1);

    assert(tgg_hsd_bundle_verify_file(loaded, "pltest.dat", saved.ptr, saved.len, &res) == TGG_HSD_OK);
    assert(res.verdict == TGG_HSD_SAFETY_COSMETIC);
    assert(tgg_hsd_bundle_verify_file(loaded, "pltest.dat", mutated, raw_len, &res) == TGG_HSD_OK);
    assert(res.verdict == TGG_HSD_SAFETY_GAMEPLAY);
    assert(strcmp(res.reason, "joint transforms") == 0);

    char stem[64] = {0};
    assert(tgg_hsd_bundle_verify_by_roots(loaded, saved.ptr, saved.len, stem, sizeof(stem), &res) == TGG_HSD_OK);
    assert(strcmp(stem, "pltest") == 0);
    assert(res.verdict == TGG_HSD_SAFETY_COSMETIC);

    tgg_hsd_bundle_free(loaded);
    tgg_hsd_bundle_free(NULL);
    tgg_hsd_buf_free(bundle_bytes);

    tgg_hsd_buf_free(saved);
    tgg_hsd_close(arc);
}

static void test_error_paths(void) {
    TggHsdArchive *arc = NULL;
    char err[128] = {0};
    uint8_t junk[4] = {1, 2, 3, 4};
    assert(tgg_hsd_open(junk, sizeof(junk), &arc, err, sizeof(err)) == TGG_HSD_ERR_PARSE);
    assert(arc == NULL);
    assert(err[0] != '\0');
    assert(tgg_hsd_open(junk, sizeof(junk), NULL, NULL, 0) == TGG_HSD_ERR_NULL_POINTER);
}

int main(void) {
    test_metadata();
    test_archive_roundtrip_and_edit();
    test_error_paths();
    puts("tgg_hsd C99 smoke test passed");
    return 0;
}
