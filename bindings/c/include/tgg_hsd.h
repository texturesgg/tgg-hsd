/*
 * tgg_hsd.h - C99 ABI for tgg-hsd (libtgg_hsd)
 *
 * HAL HSD (.dat) archive engine and MEP-1 cosmetic-safety verifier.
 * Zero GPU dependencies; safe for embedding in C, C++, Zig, Swift, and C#.
 *
 * SPDX-License-Identifier: MIT
 */

#ifndef TGG_HSD_H
#define TGG_HSD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TGG_HSD_VERSION_MAJOR 0
#define TGG_HSD_VERSION_MINOR 1
#define TGG_HSD_VERSION_PATCH 0

#ifndef TGG_HSD_API
#if defined(_WIN32) && !defined(TGG_HSD_STATIC)
#if defined(TGG_HSD_EXPORTS)
#define TGG_HSD_API __declspec(dllexport)
#else
#define TGG_HSD_API __declspec(dllimport)
#endif
#else
#define TGG_HSD_API
#endif
#endif

/* Opaque mutable HSD archive handle (backed by BlockGraph). */
typedef struct TggHsdArchive TggHsdArchive;

/* Opaque clean-room MEP-1 gameplay fingerprint bundle (.mep1). */
typedef struct TggHsdFingerprintBundle TggHsdFingerprintBundle;

/* Heap buffer allocated by libtgg_hsd; release with tgg_hsd_buf_free(). */
typedef struct TggHsdBuf {
    uint8_t *ptr;
    size_t len;
} TggHsdBuf;

/* Status codes returned by tgg_hsd_* functions. 0 indicates success. */
typedef int32_t TggHsdStatus;
enum {
    TGG_HSD_OK = 0,
    TGG_HSD_ERR_NULL_POINTER = -1,
    TGG_HSD_ERR_INVALID_ARG = -2,
    TGG_HSD_ERR_PARSE = -3,
    TGG_HSD_ERR_SERIALIZE = -4,
    TGG_HSD_ERR_EDIT = -5,
    TGG_HSD_ERR_NOT_FOUND = -6,
    TGG_HSD_ERR_UNSUPPORTED = -7,
    TGG_HSD_ERR_INTERNAL = -8
};

/* MEP-1 cosmetic-safety classification. */
typedef uint32_t TggHsdSafetyVerdict;
enum {
    /* Every difference from the vanilla archive is strictly cosmetic. */
    TGG_HSD_SAFETY_COSMETIC = 0,
    /* The modded archive may affect gameplay, or could not be verified safely. */
    TGG_HSD_SAFETY_GAMEPLAY = 1,
    /* The vanilla archive is not applicable to the requested check tier. */
    TGG_HSD_SAFETY_NOT_APPLICABLE = 2
};

/* Detailed MEP-1 safety check result. All strings are NUL-terminated UTF-8. */
typedef struct TggHsdSafetyResult {
    TggHsdSafetyVerdict verdict;
    char reason[256];
    char path[256];
} TggHsdSafetyResult;

/* Summary of one named public root inside a TggHsdArchive.
 * `name` is NUL-terminated and borrowed from the archive until it is mutated or closed. */
typedef struct TggHsdRootInfo {
    const char *name;
    size_t block_index;
    uint32_t block_offset;
    uint32_t original_offset;
    bool has_original_offset;
} TggHsdRootInfo;

/* Returns the library version string (e.g. "0.1.0"). Static lifetime. */
TGG_HSD_API const char *tgg_hsd_version_string(void);

/* Returns a human-readable description for a TggHsdStatus code. Static lifetime. */
TGG_HSD_API const char *tgg_hsd_status_string(TggHsdStatus status);

/* Parses raw .dat bytes into a mutable TggHsdArchive handle.
 * On failure, writes a NUL-terminated message into err_buf (if non-NULL and err_cap > 0). */
TGG_HSD_API TggHsdStatus tgg_hsd_open(
    const uint8_t *bytes,
    size_t len,
    TggHsdArchive **out,
    char *err_buf,
    size_t err_cap
);

/* Serializes an archive back into a valid relocated .dat byte buffer.
 * Free *out with tgg_hsd_buf_free() when done. */
TGG_HSD_API TggHsdStatus tgg_hsd_save(
    const TggHsdArchive *arc,
    TggHsdBuf *out,
    char *err_buf,
    size_t err_cap
);

/* Closes and frees a TggHsdArchive handle. Safe to call with NULL. */
TGG_HSD_API void tgg_hsd_close(TggHsdArchive *arc);

/* Frees a buffer returned by tgg_hsd_save(). Safe to call with {NULL, 0}. */
TGG_HSD_API void tgg_hsd_buf_free(TggHsdBuf buf);

/* Returns the number of public root entries in the archive, or 0 if arc is NULL. */
TGG_HSD_API size_t tgg_hsd_root_count(const TggHsdArchive *arc);

/* Reads metadata for public root at `index`. */
TGG_HSD_API TggHsdStatus tgg_hsd_root_get(
    const TggHsdArchive *arc,
    size_t index,
    TggHsdRootInfo *out
);

/* Finds a public root by exact symbol name. Returns TGG_HSD_ERR_NOT_FOUND if absent. */
TGG_HSD_API TggHsdStatus tgg_hsd_root_find(
    const TggHsdArchive *arc,
    const char *name,
    TggHsdRootInfo *out
);

/* Returns the number of blocks in the archive's block graph, or 0 if arc is NULL. */
TGG_HSD_API size_t tgg_hsd_block_count(const TggHsdArchive *arc);

/* Opt-in garbage collection: removes blocks unreachable from roots and extern chains.
 * If out_removed is non-NULL, receives the number of removed blocks. */
TGG_HSD_API TggHsdStatus tgg_hsd_gc_unreachable(
    TggHsdArchive *arc,
    size_t *out_removed
);

/* Opt-in exact-byte deduplication of identical leaf data blocks.
 * If out_deduped is non-NULL, receives the number of collapsed duplicate blocks. */
TGG_HSD_API TggHsdStatus tgg_hsd_deduplicate_buffers(
    TggHsdArchive *arc,
    size_t *out_deduped
);

/* Replaces an HSD_ImageDesc texel buffer (and optional HSD_TlutDesc palette) with newly
 * encoded RGBA8 pixels (width * height * 4 bytes).
 * gx_tex_format is a raw GXTexFmt value (e.g. 6 = RGBA8, 9 = CI8, 14 = CMPR).
 * When has_tlut is true, gx_tlut_format is a raw GXTlutFmt (0 = IA8, 1 = RGB565, 2 = RGB5A3). */
TGG_HSD_API TggHsdStatus tgg_hsd_replace_image(
    TggHsdArchive *arc,
    uint32_t image_desc_offset,
    const uint8_t *rgba,
    size_t rgba_len,
    uint16_t width,
    uint16_t height,
    uint32_t gx_tex_format,
    bool has_tlut,
    uint32_t tlut_desc_offset,
    uint32_t gx_tlut_format,
    char *err_buf,
    size_t err_cap
);

/* Runs the MEP-1 Tier A fighter costume cosmetic-safety check. */
TGG_HSD_API TggHsdStatus tgg_hsd_check_costume_safety(
    const uint8_t *vanilla,
    size_t vanilla_len,
    const uint8_t *modded,
    size_t modded_len,
    TggHsdSafetyResult *out
);

/* Runs the MEP-1 Tier B general archive cosmetic-safety check (stages, effects, HUD, costumes). */
TGG_HSD_API TggHsdStatus tgg_hsd_check_archive_safety(
    const uint8_t *vanilla,
    size_t vanilla_len,
    const uint8_t *modded,
    size_t modded_len,
    TggHsdSafetyResult *out
);

/* Creates an empty clean-room MEP-1 fingerprint bundle. Free with tgg_hsd_bundle_free(). */
TGG_HSD_API TggHsdFingerprintBundle *tgg_hsd_bundle_new(void);

/* Decodes a serialized .mep1 binary fingerprint bundle. Free *out with tgg_hsd_bundle_free(). */
TGG_HSD_API TggHsdStatus tgg_hsd_bundle_from_bytes(
    const uint8_t *bytes,
    size_t len,
    TggHsdFingerprintBundle **out,
    char *err_buf,
    size_t err_cap
);

/* Serializes a fingerprint bundle into canonical .mep1 bytes. Free *out with tgg_hsd_buf_free(). */
TGG_HSD_API TggHsdStatus tgg_hsd_bundle_to_bytes(
    const TggHsdFingerprintBundle *bundle,
    TggHsdBuf *out,
    char *err_buf,
    size_t err_cap
);

/* Frees a TggHsdFingerprintBundle handle. Safe to call with NULL. */
TGG_HSD_API void tgg_hsd_bundle_free(TggHsdFingerprintBundle *bundle);

/* Returns the number of vanilla disc stems registered in the bundle, or 0 if bundle is NULL. */
TGG_HSD_API size_t tgg_hsd_bundle_entry_count(const TggHsdFingerprintBundle *bundle);

/* Computes and inserts a Tier A costume fingerprint for `file_name` from vanilla .dat bytes. */
TGG_HSD_API TggHsdStatus tgg_hsd_bundle_add_costume(
    TggHsdFingerprintBundle *bundle,
    const char *file_name,
    const uint8_t *vanilla,
    size_t vanilla_len,
    char *err_buf,
    size_t err_cap
);

/* Computes and inserts a Tier B general archive fingerprint for `file_name` from vanilla .dat bytes. */
TGG_HSD_API TggHsdStatus tgg_hsd_bundle_add_archive(
    TggHsdFingerprintBundle *bundle,
    const char *file_name,
    const uint8_t *vanilla,
    size_t vanilla_len,
    char *err_buf,
    size_t err_cap
);

/* Verifies modded .dat bytes against the vanilla fingerprint registered for `file_name`. */
TGG_HSD_API TggHsdStatus tgg_hsd_bundle_verify_file(
    const TggHsdFingerprintBundle *bundle,
    const char *file_name,
    const uint8_t *modded,
    size_t modded_len,
    TggHsdSafetyResult *out
);

/* Identifies a renamed .dat by its sorted public roots and verifies it against the bundle.
 * On match, writes the matched canonical stem into stem_buf (if non-NULL and stem_cap > 0)
 * and populates *out. If unmatched or ambiguous, clears stem_buf and sets
 * out->verdict = TGG_HSD_SAFETY_NOT_APPLICABLE. */
TGG_HSD_API TggHsdStatus tgg_hsd_bundle_verify_by_roots(
    const TggHsdFingerprintBundle *bundle,
    const uint8_t *modded,
    size_t modded_len,
    char *stem_buf,
    size_t stem_cap,
    TggHsdSafetyResult *out
);

#ifdef __cplusplus
}
#endif

#endif /* TGG_HSD_H */
