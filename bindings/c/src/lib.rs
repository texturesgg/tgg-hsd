//! C99 ABI for [`tgg_hsd`].
//!
//! Exports `tgg_hsd_*` symbols matching `include/tgg_hsd.h`. All functions catch
//! panics at the FFI boundary and never unwind into C.

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;

use tgg_hsd::gx::{PaletteFormat, TextureFormat};
use tgg_hsd::hsd::{ImagePalette, replace_image};
use tgg_hsd::safety::{SafetyVerdict, check_archive, check_costume};
use tgg_hsd::{BlockGraph, DatFile};

/// Status codes matching `TggHsdStatus` in `tgg_hsd.h`.
pub type TggHsdStatus = i32;

const TGG_HSD_OK: TggHsdStatus = 0;
const TGG_HSD_ERR_NULL_POINTER: TggHsdStatus = -1;
const TGG_HSD_ERR_INVALID_ARG: TggHsdStatus = -2;
const TGG_HSD_ERR_PARSE: TggHsdStatus = -3;
const TGG_HSD_ERR_SERIALIZE: TggHsdStatus = -4;
const TGG_HSD_ERR_EDIT: TggHsdStatus = -5;
const TGG_HSD_ERR_NOT_FOUND: TggHsdStatus = -6;
const TGG_HSD_ERR_UNSUPPORTED: TggHsdStatus = -7;
const TGG_HSD_ERR_INTERNAL: TggHsdStatus = -8;

/// MEP-1 cosmetic-safety verdict matching `TggHsdSafetyVerdict` in `tgg_hsd.h`.
pub type TggHsdSafetyVerdict = u32;

const TGG_HSD_SAFETY_COSMETIC: TggHsdSafetyVerdict = 0;
const TGG_HSD_SAFETY_GAMEPLAY: TggHsdSafetyVerdict = 1;
const TGG_HSD_SAFETY_NOT_APPLICABLE: TggHsdSafetyVerdict = 2;

const VERSION_CSTR: &CStr = match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
    Ok(s) => s,
    Err(_) => unreachable!(),
};

/// Opaque mutable archive handle exposed to C callers.
pub struct TggHsdArchive {
    graph: BlockGraph,
    root_names: Vec<CString>,
}

impl TggHsdArchive {
    fn from_graph(graph: BlockGraph) -> Self {
        let root_names = build_root_cstrings(&graph);
        Self { graph, root_names }
    }

    fn refresh_root_names(&mut self) {
        self.root_names = build_root_cstrings(&self.graph);
    }
}

fn build_root_cstrings(graph: &BlockGraph) -> Vec<CString> {
    graph
        .roots
        .iter()
        .map(|r| {
            let clean: Vec<u8> = r.name.bytes().filter(|&b| b != 0).collect();
            CString::new(clean).unwrap_or_default()
        })
        .collect()
}

/// Heap-allocated byte buffer returned by `tgg_hsd_save`.
#[repr(C)]
pub struct TggHsdBuf {
    /// Pointer to buffer data (`NULL` when `len == 0`).
    pub ptr: *mut u8,
    /// Byte length of the buffer.
    pub len: usize,
}

/// Detailed MEP-1 safety check result.
#[repr(C)]
pub struct TggHsdSafetyResult {
    /// Classification verdict.
    pub verdict: TggHsdSafetyVerdict,
    /// NUL-terminated UTF-8 reason string (empty unless `GAMEPLAY`).
    pub reason: [c_char; 256],
    /// NUL-terminated UTF-8 path string (empty if unavailable).
    pub path: [c_char; 256],
}

/// Summary metadata for one public root in a [`TggHsdArchive`].
#[repr(C)]
pub struct TggHsdRootInfo {
    /// Borrowed NUL-terminated root symbol name.
    pub name: *const c_char,
    /// Index of the target block in the block graph.
    pub block_index: usize,
    /// Byte offset within the target block.
    pub block_offset: u32,
    /// Original data-section offset if imported from an existing DAT.
    pub original_offset: u32,
    /// `true` when `original_offset` is populated.
    pub has_original_offset: bool,
}

fn guard_status<F: FnOnce() -> TggHsdStatus>(f: F) -> TggHsdStatus {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(status) => status,
        Err(_) => TGG_HSD_ERR_INTERNAL,
    }
}

unsafe fn write_err(err_buf: *mut c_char, err_cap: usize, msg: &str) {
    if err_buf.is_null() || err_cap == 0 {
        return;
    }
    let bytes = msg.as_bytes();
    let copy_len = bytes.len().min(err_cap - 1);
    // Avoid slicing mid-UTF-8 codepoint when truncating.
    let mut safe_len = copy_len;
    while safe_len > 0 && !msg.is_char_boundary(safe_len) {
        safe_len -= 1;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), err_buf.cast::<u8>(), safe_len);
        *err_buf.add(safe_len) = 0;
    }
}

fn copy_c_fixed<const N: usize>(dst: &mut [c_char; N], src: &str) {
    dst.fill(0);
    if N <= 1 {
        return;
    }
    let bytes = src.as_bytes();
    let mut len = bytes.len().min(N - 1);
    while len > 0 && !src.is_char_boundary(len) {
        len -= 1;
    }
    for (slot, &b) in dst.iter_mut().zip(&bytes[..len]) {
        *slot = b as c_char;
    }
}

unsafe fn slice_from_raw<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8], TggHsdStatus> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(TGG_HSD_ERR_NULL_POINTER);
    }
    Ok(unsafe { slice::from_raw_parts(ptr, len) })
}

fn write_safety_verdict(out: &mut TggHsdSafetyResult, verdict: SafetyVerdict) {
    out.reason.fill(0);
    out.path.fill(0);
    match verdict {
        SafetyVerdict::Cosmetic => {
            out.verdict = TGG_HSD_SAFETY_COSMETIC;
        }
        SafetyVerdict::NotApplicable => {
            out.verdict = TGG_HSD_SAFETY_NOT_APPLICABLE;
        }
        SafetyVerdict::Gameplay { reason, path } => {
            out.verdict = TGG_HSD_SAFETY_GAMEPLAY;
            copy_c_fixed(&mut out.reason, &reason);
            if let Some(p) = path {
                copy_c_fixed(&mut out.path, &p);
            }
        }
    }
}

/// Returns the static library version string.
#[unsafe(no_mangle)]
pub extern "C" fn tgg_hsd_version_string() -> *const c_char {
    VERSION_CSTR.as_ptr()
}

/// Returns a static human-readable description for `status`.
#[unsafe(no_mangle)]
pub extern "C" fn tgg_hsd_status_string(status: TggHsdStatus) -> *const c_char {
    let s: &CStr = match status {
        TGG_HSD_OK => c"ok",
        TGG_HSD_ERR_NULL_POINTER => c"null pointer",
        TGG_HSD_ERR_INVALID_ARG => c"invalid argument",
        TGG_HSD_ERR_PARSE => c"parse error",
        TGG_HSD_ERR_SERIALIZE => c"serialize error",
        TGG_HSD_ERR_EDIT => c"edit error",
        TGG_HSD_ERR_NOT_FOUND => c"not found",
        TGG_HSD_ERR_UNSUPPORTED => c"unsupported format or feature",
        TGG_HSD_ERR_INTERNAL => c"internal error",
        _ => c"unknown status",
    };
    s.as_ptr()
}

/// Opens a `.dat` archive byte buffer into an opaque mutable handle.
///
/// # Safety
/// `bytes` must be valid for `len` bytes (when `len > 0`), `out` must be a valid
/// non-null pointer, and `err_buf` (if non-null) must be writable for `err_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_open(
    bytes: *const u8,
    len: usize,
    out: *mut *mut TggHsdArchive,
    err_buf: *mut c_char,
    err_cap: usize,
) -> TggHsdStatus {
    guard_status(|| {
        if out.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        unsafe {
            *out = ptr::null_mut();
        }
        let raw = match unsafe { slice_from_raw(bytes, len) } {
            Ok(s) => s,
            Err(code) => {
                unsafe { write_err(err_buf, err_cap, "bytes pointer is null") };
                return code;
            }
        };
        let dat = match DatFile::parse(raw) {
            Ok(d) => d,
            Err(e) => {
                unsafe { write_err(err_buf, err_cap, &e.to_string()) };
                return TGG_HSD_ERR_PARSE;
            }
        };
        let graph = match BlockGraph::from_dat(&dat) {
            Ok(g) => g,
            Err(e) => {
                unsafe { write_err(err_buf, err_cap, &e.to_string()) };
                return TGG_HSD_ERR_PARSE;
            }
        };
        let boxed = Box::new(TggHsdArchive::from_graph(graph));
        unsafe {
            *out = Box::into_raw(boxed);
        }
        TGG_HSD_OK
    })
}

/// Serializes `arc` into a heap-allocated `.dat` buffer owned by the caller.
///
/// # Safety
/// `arc` and `out` must be valid non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_save(
    arc: *const TggHsdArchive,
    out: *mut TggHsdBuf,
    err_buf: *mut c_char,
    err_cap: usize,
) -> TggHsdStatus {
    guard_status(|| {
        if arc.is_null() || out.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        unsafe {
            (*out).ptr = ptr::null_mut();
            (*out).len = 0;
        }
        let arc_ref = unsafe { &*arc };
        let bytes = match arc_ref.graph.to_bytes() {
            Ok(b) => b,
            Err(e) => {
                unsafe { write_err(err_buf, err_cap, &e.to_string()) };
                return TGG_HSD_ERR_SERIALIZE;
            }
        };
        if !bytes.is_empty() {
            let mut boxed = bytes.into_boxed_slice();
            let len = boxed.len();
            let ptr = boxed.as_mut_ptr();
            std::mem::forget(boxed);
            unsafe {
                (*out).ptr = ptr;
                (*out).len = len;
            }
        }
        TGG_HSD_OK
    })
}

/// Closes and frees an archive handle returned by [`tgg_hsd_open`].
///
/// # Safety
/// `arc` must either be `NULL` or a pointer returned by [`tgg_hsd_open`] not yet closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_close(arc: *mut TggHsdArchive) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !arc.is_null() {
            unsafe {
                drop(Box::from_raw(arc));
            }
        }
    }));
}

/// Frees a buffer returned by [`tgg_hsd_save`].
///
/// # Safety
/// `buf` must be a buffer returned by [`tgg_hsd_save`] (or `{NULL, 0}`) not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_buf_free(buf: TggHsdBuf) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !buf.ptr.is_null() && buf.len > 0 {
            unsafe {
                let slice_ptr = ptr::slice_from_raw_parts_mut(buf.ptr, buf.len);
                drop(Box::from_raw(slice_ptr));
            }
        }
    }));
}

/// Returns the number of public root entries in `arc`, or `0` if `arc` is `NULL`.
///
/// # Safety
/// `arc` must be `NULL` or a valid archive handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_root_count(arc: *const TggHsdArchive) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        if arc.is_null() {
            0
        } else {
            unsafe { &*arc }.graph.roots.len()
        }
    }))
    .unwrap_or(0)
}

fn fill_root_info(arc: &TggHsdArchive, idx: usize) -> Option<TggHsdRootInfo> {
    let root = arc.graph.roots.get(idx)?;
    let cname = arc.root_names.get(idx)?;
    let orig = arc.graph.block(root.block).and_then(|b| b.original_offset);
    Some(TggHsdRootInfo {
        name: cname.as_ptr(),
        block_index: root.block.0,
        block_offset: root.offset,
        original_offset: orig.unwrap_or(0),
        has_original_offset: orig.is_some(),
    })
}

/// Reads metadata for the public root at `index`.
///
/// # Safety
/// `arc` and `out` must be valid non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_root_get(
    arc: *const TggHsdArchive,
    index: usize,
    out: *mut TggHsdRootInfo,
) -> TggHsdStatus {
    guard_status(|| {
        if arc.is_null() || out.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let arc_ref = unsafe { &*arc };
        match fill_root_info(arc_ref, index) {
            Some(info) => {
                unsafe { *out = info };
                TGG_HSD_OK
            }
            None => TGG_HSD_ERR_NOT_FOUND,
        }
    })
}

/// Finds a public root by exact symbol name.
///
/// # Safety
/// `arc`, `name`, and `out` must be valid non-null pointers; `name` must be NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_root_find(
    arc: *const TggHsdArchive,
    name: *const c_char,
    out: *mut TggHsdRootInfo,
) -> TggHsdStatus {
    guard_status(|| {
        if arc.is_null() || name.is_null() || out.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let arc_ref = unsafe { &*arc };
        let Ok(needle) = unsafe { CStr::from_ptr(name) }.to_str() else {
            return TGG_HSD_ERR_INVALID_ARG;
        };
        let Some(idx) = arc_ref.graph.roots.iter().position(|r| r.name == needle) else {
            return TGG_HSD_ERR_NOT_FOUND;
        };
        match fill_root_info(arc_ref, idx) {
            Some(info) => {
                unsafe { *out = info };
                TGG_HSD_OK
            }
            None => TGG_HSD_ERR_NOT_FOUND,
        }
    })
}

/// Returns the number of blocks in `arc`, or `0` if `arc` is `NULL`.
///
/// # Safety
/// `arc` must be `NULL` or a valid archive handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_block_count(arc: *const TggHsdArchive) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        if arc.is_null() {
            0
        } else {
            unsafe { &*arc }.graph.blocks.len()
        }
    }))
    .unwrap_or(0)
}

/// Removes blocks unreachable from public roots and extern fixup chains.
///
/// # Safety
/// `arc` must be a valid non-null archive handle; `out_removed` may be `NULL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_gc_unreachable(arc: *mut TggHsdArchive, out_removed: *mut usize) -> TggHsdStatus {
    guard_status(|| {
        if arc.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let arc_mut = unsafe { &mut *arc };
        let removed = arc_mut.graph.gc_unreachable();
        arc_mut.refresh_root_names();
        if !out_removed.is_null() {
            unsafe { *out_removed = removed };
        }
        TGG_HSD_OK
    })
}

/// Deduplicates identical non-root leaf blocks by exact byte equality.
///
/// # Safety
/// `arc` must be a valid non-null archive handle; `out_deduped` may be `NULL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_deduplicate_buffers(arc: *mut TggHsdArchive, out_deduped: *mut usize) -> TggHsdStatus {
    guard_status(|| {
        if arc.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let arc_mut = unsafe { &mut *arc };
        let deduped = arc_mut.graph.deduplicate_buffers();
        arc_mut.refresh_root_names();
        if !out_deduped.is_null() {
            unsafe { *out_deduped = deduped };
        }
        TGG_HSD_OK
    })
}

/// Replaces an `ImageDesc` texel buffer (and optional `TlutDesc` palette) with RGBA8 pixels.
///
/// # Safety
/// `arc` must be a valid non-null handle, `rgba` valid for `rgba_len` bytes, and `err_buf`
/// (if non-null) writable for `err_cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_replace_image(
    arc: *mut TggHsdArchive,
    image_desc_offset: u32,
    rgba: *const u8,
    rgba_len: usize,
    width: u16,
    height: u16,
    gx_tex_format: u32,
    has_tlut: bool,
    tlut_desc_offset: u32,
    gx_tlut_format: u32,
    err_buf: *mut c_char,
    err_cap: usize,
) -> TggHsdStatus {
    guard_status(|| {
        if arc.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let pixels = match unsafe { slice_from_raw(rgba, rgba_len) } {
            Ok(s) => s,
            Err(code) => {
                unsafe { write_err(err_buf, err_cap, "rgba pointer is null") };
                return code;
            }
        };
        let Ok(tex_fmt) = TextureFormat::try_from(gx_tex_format) else {
            unsafe { write_err(err_buf, err_cap, "unsupported GX texture format") };
            return TGG_HSD_ERR_UNSUPPORTED;
        };
        let palette = if has_tlut {
            let Ok(pal_fmt) = PaletteFormat::try_from(gx_tlut_format) else {
                unsafe { write_err(err_buf, err_cap, "unsupported GX palette format") };
                return TGG_HSD_ERR_UNSUPPORTED;
            };
            ImagePalette::Rebuild {
                tlut_desc_offset,
                format: pal_fmt,
                max_colors: None,
            }
        } else {
            ImagePalette::None
        };
        let arc_mut = unsafe { &mut *arc };
        match replace_image(
            &mut arc_mut.graph,
            image_desc_offset,
            pixels,
            width,
            height,
            tex_fmt,
            palette,
        ) {
            Ok(_) => TGG_HSD_OK,
            Err(e) => {
                unsafe { write_err(err_buf, err_cap, &e.to_string()) };
                TGG_HSD_ERR_EDIT
            }
        }
    })
}

/// Runs the MEP-1 Tier A fighter costume cosmetic-safety check.
///
/// # Safety
/// `vanilla`/`modded` must be valid for their respective lengths, and `out` must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_check_costume_safety(
    vanilla: *const u8,
    vanilla_len: usize,
    modded: *const u8,
    modded_len: usize,
    out: *mut TggHsdSafetyResult,
) -> TggHsdStatus {
    guard_status(|| {
        if out.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let Ok(v) = (unsafe { slice_from_raw(vanilla, vanilla_len) }) else {
            return TGG_HSD_ERR_NULL_POINTER;
        };
        let Ok(m) = (unsafe { slice_from_raw(modded, modded_len) }) else {
            return TGG_HSD_ERR_NULL_POINTER;
        };
        let verdict = check_costume(v, m);
        write_safety_verdict(unsafe { &mut *out }, verdict);
        TGG_HSD_OK
    })
}

/// Runs the MEP-1 Tier B general archive cosmetic-safety check.
///
/// # Safety
/// `vanilla`/`modded` must be valid for their respective lengths, and `out` must be non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tgg_hsd_check_archive_safety(
    vanilla: *const u8,
    vanilla_len: usize,
    modded: *const u8,
    modded_len: usize,
    out: *mut TggHsdSafetyResult,
) -> TggHsdStatus {
    guard_status(|| {
        if out.is_null() {
            return TGG_HSD_ERR_NULL_POINTER;
        }
        let Ok(v) = (unsafe { slice_from_raw(vanilla, vanilla_len) }) else {
            return TGG_HSD_ERR_NULL_POINTER;
        };
        let Ok(m) = (unsafe { slice_from_raw(modded, modded_len) }) else {
            return TGG_HSD_ERR_NULL_POINTER;
        };
        let verdict = check_archive(v, m);
        write_safety_verdict(unsafe { &mut *out }, verdict);
        TGG_HSD_OK
    })
}
