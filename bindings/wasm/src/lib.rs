//! WebAssembly / JavaScript / TypeScript bindings for [`tgg_hsd`].

use wasm_bindgen::prelude::*;

use tgg_hsd::gx::display_list::decode_display_list;
use tgg_hsd::gx::texture::decode_image as rust_decode_image;
use tgg_hsd::gx::vertex::decode_primitives;
use tgg_hsd::hsd::anim::{
    FigaTree as RustFigaTree, FighterAjBank as RustFighterAjBank, decode_keyframes as rust_decode_keyframes,
};
use tgg_hsd::hsd::edit::{
    ImagePalette, replace_image as rust_replace_image, set_jobj_transform as rust_set_jobj_transform,
    set_material_colors as rust_set_material_colors,
};
use tgg_hsd::hsd::{
    DObj as RustDObj, ImageDesc, JObj as RustJObj, MObj as RustMObj, MapHead, Material, PObj as RustPObj,
    TObj as RustTObj, TexGraphicBank as RustTexGraphicBank, TlutDesc,
};
use tgg_hsd::safety::{
    FingerprintBundle as RustFingerprintBundle, GameplayFingerprint, SafetyVerdict as RustSafetyVerdict,
    check_archive as rust_check_archive, check_costume as rust_check_costume,
    fingerprint_archive as rust_fingerprint_archive, fingerprint_costume as rust_fingerprint_costume,
};
use tgg_hsd::{BlockGraph as RustBlockGraph, DatFile as RustDatFile};

fn js_err<E: std::fmt::Display>(err: E) -> JsError {
    JsError::new(&err.to_string())
}

/// Raw `GXTexFmt` texture format.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFormat {
    /// 4-bit intensity (`GX_TF_I4`).
    I4 = 0,
    /// 8-bit intensity (`GX_TF_I8`).
    I8 = 1,
    /// 4-bit intensity + 4-bit alpha (`GX_TF_IA4`).
    Ia4 = 2,
    /// 8-bit intensity + 8-bit alpha (`GX_TF_IA8`).
    Ia8 = 3,
    /// 16-bit RGB565 (`GX_TF_RGB565`).
    Rgb565 = 4,
    /// 16-bit RGB5A3 (`GX_TF_RGB5A3`).
    Rgb5a3 = 5,
    /// 32-bit RGBA8 (`GX_TF_RGBA8`).
    Rgba8 = 6,
    /// 4-bit color-indexed (`GX_TF_C4`).
    Ci4 = 8,
    /// 8-bit color-indexed (`GX_TF_C8`).
    Ci8 = 9,
    /// 14-bit color-indexed (`GX_TF_C14X2`).
    Ci14x2 = 10,
    /// GameCube DXT1 (`GX_TF_CMPR`).
    Cmpr = 14,
}

impl From<TextureFormat> for tgg_hsd::gx::TextureFormat {
    fn from(value: TextureFormat) -> Self {
        match value {
            TextureFormat::I4 => Self::I4,
            TextureFormat::I8 => Self::I8,
            TextureFormat::Ia4 => Self::Ia4,
            TextureFormat::Ia8 => Self::Ia8,
            TextureFormat::Rgb565 => Self::Rgb565,
            TextureFormat::Rgb5a3 => Self::Rgb5a3,
            TextureFormat::Rgba8 => Self::Rgba8,
            TextureFormat::Ci4 => Self::Ci4,
            TextureFormat::Ci8 => Self::Ci8,
            TextureFormat::Ci14x2 => Self::Ci14x2,
            TextureFormat::Cmpr => Self::Cmpr,
        }
    }
}

/// Raw `GXTlutFmt` palette format.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteFormat {
    /// 8-bit intensity + 8-bit alpha (`GX_TL_IA8`).
    Ia8 = 0,
    /// 16-bit RGB565 (`GX_TL_RGB565`).
    Rgb565 = 1,
    /// 16-bit RGB5A3 (`GX_TL_RGB5A3`).
    Rgb5a3 = 2,
}

impl From<PaletteFormat> for tgg_hsd::gx::PaletteFormat {
    fn from(value: PaletteFormat) -> Self {
        match value {
            PaletteFormat::Ia8 => Self::Ia8,
            PaletteFormat::Rgb565 => Self::Rgb565,
            PaletteFormat::Rgb5a3 => Self::Rgb5a3,
        }
    }
}

/// MEP-1 cosmetic-safety verdict classification.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafetyVerdictKind {
    /// Every difference from vanilla is strictly cosmetic.
    Cosmetic = 0,
    /// Modded archive may affect gameplay or could not be safely verified.
    Gameplay = 1,
    /// Archive is not applicable to this check tier.
    NotApplicable = 2,
}

/// Detailed result of an MEP-1 cosmetic-safety check.
#[wasm_bindgen]
pub struct SafetyVerdict {
    kind: SafetyVerdictKind,
    reason: Option<String>,
    path: Option<String>,
    matched_stem: Option<String>,
}

#[wasm_bindgen]
impl SafetyVerdict {
    /// Verdict classification.
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> SafetyVerdictKind {
        self.kind
    }

    /// Returns `true` if the verdict is `Cosmetic`.
    #[wasm_bindgen(getter, js_name = isCosmetic)]
    pub fn is_cosmetic(&self) -> bool {
        self.kind == SafetyVerdictKind::Cosmetic
    }

    /// Short failure reason when `kind === SafetyVerdictKind.Gameplay`.
    #[wasm_bindgen(getter)]
    pub fn reason(&self) -> Option<String> {
        self.reason.clone()
    }

    /// Optional offending root or node path.
    #[wasm_bindgen(getter)]
    pub fn path(&self) -> Option<String> {
        self.path.clone()
    }

    /// Matched canonical vanilla stem when produced by `FingerprintBundle.verifyByRoots`.
    #[wasm_bindgen(getter, js_name = matchedStem)]
    pub fn matched_stem(&self) -> Option<String> {
        self.matched_stem.clone()
    }
}

impl From<RustSafetyVerdict> for SafetyVerdict {
    fn from(v: RustSafetyVerdict) -> Self {
        match v {
            RustSafetyVerdict::Cosmetic => Self {
                kind: SafetyVerdictKind::Cosmetic,
                reason: None,
                path: None,
                matched_stem: None,
            },
            RustSafetyVerdict::NotApplicable => Self {
                kind: SafetyVerdictKind::NotApplicable,
                reason: None,
                path: None,
                matched_stem: None,
            },
            RustSafetyVerdict::Gameplay { reason, path } => Self {
                kind: SafetyVerdictKind::Gameplay,
                reason: Some(reason),
                path,
                matched_stem: None,
            },
        }
    }
}

/// Runs the MEP-1 Tier A fighter costume cosmetic-safety check.
#[wasm_bindgen(js_name = checkCostume)]
pub fn check_costume(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    rust_check_costume(vanilla, modded).into()
}

/// Runs the MEP-1 Tier B general archive cosmetic-safety check.
#[wasm_bindgen(js_name = checkArchive)]
pub fn check_archive(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    rust_check_archive(vanilla, modded).into()
}

/// Clean-room MEP-1 fingerprint bundle for verifying modded `.dat` archives without vanilla bytes.
#[wasm_bindgen]
pub struct FingerprintBundle {
    inner: RustFingerprintBundle,
}

#[wasm_bindgen]
impl FingerprintBundle {
    /// Creates an empty clean-room MEP-1 fingerprint bundle.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            inner: RustFingerprintBundle::new(),
        }
    }

    /// Loads a serialized `MEP1` binary fingerprint bundle.
    #[wasm_bindgen(js_name = fromBytes)]
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, JsError> {
        RustFingerprintBundle::from_bytes(bytes)
            .map(|inner| Self { inner })
            .map_err(js_err)
    }

    /// Serializes this bundle into canonical `.mep1` binary bytes.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.inner.to_bytes()
    }

    /// Number of vanilla filenames registered in this bundle.
    #[wasm_bindgen(getter, js_name = entryCount)]
    pub fn entry_count(&self) -> usize {
        self.inner.entries.len()
    }

    /// Computes and inserts a Tier A costume fingerprint for `fileName` from vanilla `.dat` bytes.
    #[wasm_bindgen(js_name = addCostume)]
    pub fn add_costume(&mut self, file_name: &str, vanilla: &[u8]) -> Result<(), JsError> {
        let fp = rust_fingerprint_costume(vanilla).map_err(js_err)?;
        self.inner.insert(file_name, GameplayFingerprint::Costume(fp));
        Ok(())
    }

    /// Computes and inserts a Tier B general archive fingerprint for `fileName` from vanilla `.dat` bytes.
    #[wasm_bindgen(js_name = addArchive)]
    pub fn add_archive(&mut self, file_name: &str, vanilla: &[u8]) -> Result<(), JsError> {
        let fp = rust_fingerprint_archive(vanilla).map_err(js_err)?;
        self.inner.insert(file_name, GameplayFingerprint::Archive(fp));
        Ok(())
    }

    /// Verifies `modded` bytes against the vanilla fingerprint registered for `fileName`.
    #[wasm_bindgen(js_name = verifyFile)]
    pub fn verify_file(&self, file_name: &str, modded: &[u8]) -> SafetyVerdict {
        self.inner.verify_file(file_name, modded).into()
    }

    /// Attempts to identify and verify a renamed `.dat` by matching its sorted public root symbols.
    /// Populates `verdict.matchedStem` on a unique match, or returns `NotApplicable` if unmatched/ambiguous.
    #[wasm_bindgen(js_name = verifyByRoots)]
    pub fn verify_by_roots(&self, modded: &[u8]) -> SafetyVerdict {
        match self.inner.verify_by_roots(modded) {
            Some((stem, v)) => {
                let mut out: SafetyVerdict = v.into();
                out.matched_stem = Some(stem);
                out
            }
            None => RustSafetyVerdict::NotApplicable.into(),
        }
    }
}

impl Default for FingerprintBundle {
    fn default() -> Self {
        Self::new()
    }
}

/// Parsed `HSD_JObjDesc` summary.
#[wasm_bindgen]
pub struct JObj {
    offset: u32,
    flags: u32,
    child_ptr: Option<u32>,
    next_ptr: Option<u32>,
    dobj_ptr: Option<u32>,
    rotation: [f32; 3],
    scale: [f32; 3],
    translation: [f32; 3],
}

#[wasm_bindgen]
impl JObj {
    /// Data-section offset.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Joint flags.
    #[wasm_bindgen(getter)]
    pub fn flags(&self) -> u32 {
        self.flags
    }
    /// First child `JObj` offset.
    #[wasm_bindgen(getter, js_name = childPtr)]
    pub fn child_ptr(&self) -> Option<u32> {
        self.child_ptr
    }
    /// Next sibling `JObj` offset.
    #[wasm_bindgen(getter, js_name = nextPtr)]
    pub fn next_ptr(&self) -> Option<u32> {
        self.next_ptr
    }
    /// Attached `DObj` offset.
    #[wasm_bindgen(getter, js_name = dobjPtr)]
    pub fn dobj_ptr(&self) -> Option<u32> {
        self.dobj_ptr
    }
    /// Local Euler XYZ rotation `[rx, ry, rz]`.
    #[wasm_bindgen(getter)]
    pub fn rotation(&self) -> Vec<f32> {
        self.rotation.to_vec()
    }
    /// Local scale `[sx, sy, sz]`.
    #[wasm_bindgen(getter)]
    pub fn scale(&self) -> Vec<f32> {
        self.scale.to_vec()
    }
    /// Local translation `[tx, ty, tz]`.
    #[wasm_bindgen(getter)]
    pub fn translation(&self) -> Vec<f32> {
        self.translation.to_vec()
    }
}

/// Parsed `HSD_DObjDesc` summary.
#[wasm_bindgen]
pub struct DObj {
    offset: u32,
    next_ptr: Option<u32>,
    mobj_ptr: Option<u32>,
    pobj_ptr: Option<u32>,
}

#[wasm_bindgen]
impl DObj {
    /// Data-section offset.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Next sibling `DObj` offset.
    #[wasm_bindgen(getter, js_name = nextPtr)]
    pub fn next_ptr(&self) -> Option<u32> {
        self.next_ptr
    }
    /// `MObj` offset.
    #[wasm_bindgen(getter, js_name = mobjPtr)]
    pub fn mobj_ptr(&self) -> Option<u32> {
        self.mobj_ptr
    }
    /// First `PObj` offset.
    #[wasm_bindgen(getter, js_name = pobjPtr)]
    pub fn pobj_ptr(&self) -> Option<u32> {
        self.pobj_ptr
    }
}

/// Parsed `HSD_MObjDesc` summary.
#[wasm_bindgen]
pub struct MObj {
    offset: u32,
    render_flags: u32,
    tobj_ptr: Option<u32>,
    material_ptr: Option<u32>,
    pe_desc_ptr: Option<u32>,
}

#[wasm_bindgen]
impl MObj {
    /// Data-section offset.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Render flags.
    #[wasm_bindgen(getter, js_name = renderFlags)]
    pub fn render_flags(&self) -> u32 {
        self.render_flags
    }
    /// First `TObj` offset.
    #[wasm_bindgen(getter, js_name = tobjPtr)]
    pub fn tobj_ptr(&self) -> Option<u32> {
        self.tobj_ptr
    }
    /// `Material` offset.
    #[wasm_bindgen(getter, js_name = materialPtr)]
    pub fn material_ptr(&self) -> Option<u32> {
        self.material_ptr
    }
    /// `PEDesc` offset.
    #[wasm_bindgen(getter, js_name = peDescPtr)]
    pub fn pe_desc_ptr(&self) -> Option<u32> {
        self.pe_desc_ptr
    }
}

/// Parsed `HSD_TObjDesc` summary.
#[wasm_bindgen]
pub struct TObj {
    offset: u32,
    next_ptr: Option<u32>,
    flags: u32,
    blending: f32,
    image_ptr: Option<u32>,
    tlut_ptr: Option<u32>,
    width: Option<u16>,
    height: Option<u16>,
    format: Option<u32>,
}

#[wasm_bindgen]
impl TObj {
    /// Data-section offset.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Next sibling `TObj` offset.
    #[wasm_bindgen(getter, js_name = nextPtr)]
    pub fn next_ptr(&self) -> Option<u32> {
        self.next_ptr
    }
    /// Blend/combiner flags.
    #[wasm_bindgen(getter)]
    pub fn flags(&self) -> u32 {
        self.flags
    }
    /// Blend factor.
    #[wasm_bindgen(getter)]
    pub fn blending(&self) -> f32 {
        self.blending
    }
    /// `ImageDesc` offset.
    #[wasm_bindgen(getter, js_name = imagePtr)]
    pub fn image_ptr(&self) -> Option<u32> {
        self.image_ptr
    }
    /// `TlutDesc` offset.
    #[wasm_bindgen(getter, js_name = tlutPtr)]
    pub fn tlut_ptr(&self) -> Option<u32> {
        self.tlut_ptr
    }
    /// Image width if `ImageDesc` is present.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> Option<u16> {
        self.width
    }
    /// Image height if `ImageDesc` is present.
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> Option<u16> {
        self.height
    }
    /// Raw `GXTexFmt` if `ImageDesc` is present.
    #[wasm_bindgen(getter)]
    pub fn format(&self) -> Option<u32> {
        self.format
    }
}

/// Parsed `HSD_PObjDesc` summary.
#[wasm_bindgen]
pub struct PObj {
    offset: u32,
    next_ptr: Option<u32>,
    flags: u16,
    n_display: u16,
    display_list_offset: Option<u32>,
    union_ptr: Option<u32>,
}

#[wasm_bindgen]
impl PObj {
    /// Data-section offset.
    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> u32 {
        self.offset
    }
    /// Next sibling `PObj` offset.
    #[wasm_bindgen(getter, js_name = nextPtr)]
    pub fn next_ptr(&self) -> Option<u32> {
        self.next_ptr
    }
    /// `PObj` flags.
    #[wasm_bindgen(getter)]
    pub fn flags(&self) -> u16 {
        self.flags
    }
    /// Display list size in 32-byte units.
    #[wasm_bindgen(getter, js_name = nDisplay)]
    pub fn n_display(&self) -> u16 {
        self.n_display
    }
    /// Display list data-section offset.
    #[wasm_bindgen(getter, js_name = displayListOffset)]
    pub fn display_list_offset(&self) -> Option<u32> {
        self.display_list_offset
    }
    /// Union pointer (`SKIN` joint, `SHAPEANIM` set, or `ENVELOPE` array).
    #[wasm_bindgen(getter, js_name = unionPtr)]
    pub fn union_ptr(&self) -> Option<u32> {
        self.union_ptr
    }
}

/// Triangulated mesh buffers decoded from a `PObj` (flat typed arrays for WebGL/WebGPU).
#[wasm_bindgen]
pub struct DecodedMesh {
    positions: Vec<f32>,
    normals: Vec<f32>,
    tex_coords_0: Vec<f32>,
    colors_0: Vec<f32>,
    pn_mtx_indices: Vec<u16>,
    triangles: Vec<u32>,
}

#[wasm_bindgen]
impl DecodedMesh {
    /// Flat vertex positions `[x0, y0, z0, ...]`.
    #[wasm_bindgen(getter)]
    pub fn positions(&self) -> Vec<f32> {
        self.positions.clone()
    }
    /// Flat vertex normals `[nx0, ny0, nz0, ...]`.
    #[wasm_bindgen(getter)]
    pub fn normals(&self) -> Vec<f32> {
        self.normals.clone()
    }
    /// Flat primary UVs `[u0, v0, ...]`.
    #[wasm_bindgen(getter, js_name = texCoords0)]
    pub fn tex_coords_0(&self) -> Vec<f32> {
        self.tex_coords_0.clone()
    }
    /// Flat vertex colors `[r0, g0, b0, a0, ...]` in `0.0..=1.0`.
    #[wasm_bindgen(getter, js_name = colors0)]
    pub fn colors_0(&self) -> Vec<f32> {
        self.colors_0.clone()
    }
    /// Per-vertex GX `PNMTXIDX` values (divide by 3 for envelope index).
    #[wasm_bindgen(getter, js_name = pnMtxIndices)]
    pub fn pn_mtx_indices(&self) -> Vec<u16> {
        self.pn_mtx_indices.clone()
    }
    /// Flat triangle indices `[i0, i1, i2, ...]`.
    #[wasm_bindgen(getter)]
    pub fn triangles(&self) -> Vec<u32> {
        self.triangles.clone()
    }
}

/// Parsed `HSD_FigaTree` summary.
#[wasm_bindgen]
pub struct FigaTree {
    inner: RustFigaTree,
}

#[wasm_bindgen]
impl FigaTree {
    /// End frame.
    #[wasm_bindgen(getter, js_name = endFrame)]
    pub fn end_frame(&self) -> f32 {
        self.inner.end_frame
    }
    /// Per-joint track counts in DFS order.
    #[wasm_bindgen(getter, js_name = trackCounts)]
    pub fn track_counts(&self) -> Vec<u8> {
        self.inner.track_counts.clone()
    }
    /// Total number of tracks.
    #[wasm_bindgen(getter, js_name = trackCount)]
    pub fn track_count(&self) -> usize {
        self.inner.tracks.len()
    }
    /// Decodes track `index` into a flat `Float32Array` of `[frame, value, slope, interpolation, ...]`.
    #[wasm_bindgen(js_name = decodeTrackKeyframes)]
    pub fn decode_track_keyframes(&self, dat: &DatFile, index: usize) -> Result<Vec<f32>, JsError> {
        let track = self
            .inner
            .tracks
            .get(index)
            .ok_or_else(|| JsError::new("track index out of bounds"))?;
        let keys = track.decode_keyframes(&dat.inner).map_err(js_err)?;
        let mut flat = Vec::with_capacity(keys.len() * 4);
        for k in keys {
            flat.push(k.frame);
            flat.push(k.value);
            flat.push(k.slope);
            flat.push(f32::from(k.interpolation as u8));
        }
        Ok(flat)
    }
}

/// Decodes a packed `HSD_FObj` keyframe stream into `[frame, value, slope, interpolation, ...]`.
#[wasm_bindgen(js_name = decodeKeyframes)]
pub fn decode_keyframes(bytes: &[u8], frac_value: u8, frac_slope: u8, start_frame: f32) -> Result<Vec<f32>, JsError> {
    let keys = rust_decode_keyframes(bytes, frac_value, frac_slope, start_frame).map_err(js_err)?;
    let mut flat = Vec::with_capacity(keys.len() * 4);
    for k in keys {
        flat.push(k.frame);
        flat.push(k.value);
        flat.push(k.slope);
        flat.push(f32::from(k.interpolation as u8));
    }
    Ok(flat)
}

/// Particle texture graphic bank (`map_texg` / `EffectDataTable::tex_bank`).
#[wasm_bindgen]
pub struct TexGraphicBank {
    inner: RustTexGraphicBank,
}

#[wasm_bindgen]
impl TexGraphicBank {
    /// Parses a `TexGraphicBank` from raw bytes.
    pub fn parse(data: &[u8]) -> Result<TexGraphicBank, JsError> {
        Ok(Self {
            inner: RustTexGraphicBank::parse(data).map_err(js_err)?,
        })
    }

    /// Number of slots in the bank (including null slots).
    #[wasm_bindgen(getter, js_name = groupCount)]
    pub fn group_count(&self) -> usize {
        self.inner.groups.len()
    }

    /// Decodes frame `frameIndex` of group `groupIndex` into RGBA8 bytes.
    #[wasm_bindgen(js_name = decodeFrame)]
    pub fn decode_frame(&self, group_index: usize, frame_index: usize) -> Result<Vec<u8>, JsError> {
        let group = self
            .inner
            .groups
            .get(group_index)
            .and_then(Option::as_ref)
            .ok_or_else(|| JsError::new("invalid or null texture group"))?;
        group.decode_rgba(frame_index).map_err(js_err)
    }

    /// Replaces frame `frameIndex` of group `groupIndex` with RGBA8 bytes.
    #[wasm_bindgen(js_name = replaceFrame)]
    pub fn replace_frame(&mut self, group_index: usize, frame_index: usize, rgba: &[u8]) -> Result<(), JsError> {
        let group = self
            .inner
            .groups
            .get_mut(group_index)
            .and_then(Option::as_mut)
            .ok_or_else(|| JsError::new("invalid or null texture group"))?;
        group.replace_frame_rgba(frame_index, rgba).map_err(js_err)
    }

    /// Serializes the bank back into bytes.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.inner.to_bytes()
    }
}

/// Fighter Animation Archive (`PlXxAJ.dat`) bank scanner and rebuilder.
#[wasm_bindgen]
pub struct FighterAjBank {
    inner: RustFighterAjBank,
}

#[wasm_bindgen]
impl FighterAjBank {
    /// Parses a `PlXxAJ.dat` animation bank.
    pub fn parse(data: &[u8]) -> Result<FighterAjBank, JsError> {
        Ok(Self {
            inner: RustFighterAjBank::parse(data).map_err(js_err)?,
        })
    }

    /// Number of embedded animation DAT entries.
    #[wasm_bindgen(getter, js_name = entryCount)]
    pub fn entry_count(&self) -> usize {
        self.inner.entries.len()
    }

    /// Returns the symbol name of entry `index`.
    #[wasm_bindgen(js_name = symbolAt)]
    pub fn symbol_at(&self, index: usize) -> Option<String> {
        self.inner.entries.get(index).map(|e| e.symbol.clone())
    }

    /// Returns raw `.dat` bytes for `symbol`, if present.
    #[wasm_bindgen(js_name = getBytes)]
    pub fn get_bytes(&self, symbol: &str) -> Option<Vec<u8>> {
        self.inner.get(symbol).map(|e| e.data.clone())
    }

    /// Replaces or appends an animation entry by symbol.
    pub fn set(&mut self, symbol: &str, data: &[u8]) {
        self.inner.set(symbol, data.to_vec());
    }

    /// Removes an entry by symbol; returns `true` if removed.
    pub fn remove(&mut self, symbol: &str) -> bool {
        self.inner.remove(symbol)
    }

    /// Serializes the bank back into a 32-byte-aligned `PlXxAJ.dat` byte buffer.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.inner.to_bytes().0
    }
}

/// Bounded read-only HAL HSD `.dat` archive parser.
#[wasm_bindgen]
pub struct DatFile {
    inner: RustDatFile,
}

#[wasm_bindgen]
impl DatFile {
    /// Parses raw `.dat` bytes.
    pub fn parse(data: &[u8]) -> Result<DatFile, JsError> {
        Ok(Self {
            inner: RustDatFile::parse(data).map_err(js_err)?,
        })
    }

    /// Byte length of the archive's data section.
    #[wasm_bindgen(getter, js_name = dataLen)]
    pub fn data_len(&self) -> usize {
        self.inner.data.len()
    }

    /// Number of public roots.
    #[wasm_bindgen(getter, js_name = rootCount)]
    pub fn root_count(&self) -> usize {
        self.inner.roots.len()
    }

    /// Number of external symbol roots.
    #[wasm_bindgen(getter, js_name = externRootCount)]
    pub fn extern_root_count(&self) -> usize {
        self.inner.externs.len()
    }

    /// Returns the name of public root `index`.
    #[wasm_bindgen(js_name = rootName)]
    pub fn root_name(&self, index: usize) -> Option<String> {
        self.inner.roots.get(index).map(|r| r.name.clone())
    }

    /// Returns the data-section offset of public root `index`.
    #[wasm_bindgen(js_name = rootOffset)]
    pub fn root_offset(&self, index: usize) -> Option<u32> {
        self.inner.roots.get(index).map(|r| r.data_offset)
    }

    /// Finds a public root's data-section offset by exact symbol name.
    #[wasm_bindgen(js_name = findRootOffset)]
    pub fn find_root_offset(&self, name: &str) -> Option<u32> {
        self.inner.roots.iter().find(|r| r.name == name).map(|r| r.data_offset)
    }

    /// Parses a `JObj` at `offset`.
    #[wasm_bindgen(js_name = parseJObj)]
    pub fn parse_jobj(&self, offset: u32) -> Result<JObj, JsError> {
        let j = RustJObj::parse(&self.inner, offset).map_err(js_err)?;
        Ok(JObj {
            offset: j.offset,
            flags: j.flags,
            child_ptr: j.child_ptr,
            next_ptr: j.next_ptr,
            dobj_ptr: j.dobj_ptr,
            rotation: j.rotation,
            scale: j.scale,
            translation: j.translation,
        })
    }

    /// Parses a `DObj` at `offset`.
    #[wasm_bindgen(js_name = parseDObj)]
    pub fn parse_dobj(&self, offset: u32) -> Result<DObj, JsError> {
        let d = RustDObj::parse(&self.inner, offset).map_err(js_err)?;
        Ok(DObj {
            offset: d.offset,
            next_ptr: d.next_ptr,
            mobj_ptr: d.mobj_ptr,
            pobj_ptr: d.pobj_ptr,
        })
    }

    /// Parses an `MObj` at `offset`.
    #[wasm_bindgen(js_name = parseMObj)]
    pub fn parse_mobj(&self, offset: u32) -> Result<MObj, JsError> {
        let m = RustMObj::parse(&self.inner, offset).map_err(js_err)?;
        Ok(MObj {
            offset: m.offset,
            render_flags: m.render_flags,
            tobj_ptr: m.tobj_ptr,
            material_ptr: m.material_ptr,
            pe_desc_ptr: m.pe_desc_ptr,
        })
    }

    /// Parses a `TObj` at `offset`.
    #[wasm_bindgen(js_name = parseTObj)]
    pub fn parse_tobj(&self, offset: u32) -> Result<TObj, JsError> {
        let t = RustTObj::parse(&self.inner, offset).map_err(js_err)?;
        Ok(TObj {
            offset: t.offset,
            next_ptr: t.next_ptr,
            flags: t.flags,
            blending: t.blending,
            image_ptr: t.image_ptr,
            tlut_ptr: t.tlut_ptr,
            width: t.image.as_ref().map(|i| i.width),
            height: t.image.as_ref().map(|i| i.height),
            format: t.image.as_ref().map(|i| i.format),
        })
    }

    /// Parses a `PObj` at `offset`.
    #[wasm_bindgen(js_name = parsePObj)]
    pub fn parse_pobj(&self, offset: u32) -> Result<PObj, JsError> {
        let p = RustPObj::parse(&self.inner, offset).map_err(js_err)?;
        Ok(PObj {
            offset: p.offset,
            next_ptr: p.next_ptr,
            flags: p.flags,
            n_display: p.n_display,
            display_list_offset: p.display_list_offset,
            union_ptr: p.union_ptr,
        })
    }

    /// Parses a `FigaTree` at `offset`.
    #[wasm_bindgen(js_name = parseFigaTree)]
    pub fn parse_figa_tree(&self, offset: u32) -> Result<FigaTree, JsError> {
        Ok(FigaTree {
            inner: RustFigaTree::parse(&self.inner, offset).map_err(js_err)?,
        })
    }

    /// Returns `map_head` model-group root `JObj` offsets, if present.
    #[wasm_bindgen(js_name = mapHeadJObjOffsets)]
    pub fn map_head_jobj_offsets(&self) -> Result<Vec<u32>, JsError> {
        let Some(head) = MapHead::find(&self.inner) else {
            return Ok(Vec::new());
        };
        let groups = head.model_groups().map_err(js_err)?;
        let mut out = Vec::new();
        for g in groups {
            if let Some(off) = g.root().map_err(js_err)? {
                out.push(off);
            }
        }
        Ok(out)
    }

    /// Decodes an `ImageDesc` at `imageDescOffset` (and optional `TlutDesc` at `tlutDescOffset`) to RGBA8.
    #[wasm_bindgen(js_name = decodeImage)]
    pub fn decode_image(&self, image_desc_offset: u32, tlut_desc_offset: Option<u32>) -> Result<Vec<u8>, JsError> {
        let img = ImageDesc::parse(&self.inner, image_desc_offset).map_err(js_err)?;
        let tlut = tlut_desc_offset
            .map(|off| TlutDesc::parse(&self.inner, off))
            .transpose()
            .map_err(js_err)?;
        rust_decode_image(&self.inner, &img, tlut.as_ref()).map_err(js_err)
    }

    /// Decodes and triangulates the `PObj` at `pobjOffset` into flat typed arrays.
    #[wasm_bindgen(js_name = decodePObjMesh)]
    pub fn decode_pobj_mesh(&self, pobj_offset: u32) -> Result<DecodedMesh, JsError> {
        let pobj = RustPObj::parse(&self.inner, pobj_offset).map_err(js_err)?;
        let Some(dl_off) = pobj.display_list_offset else {
            return Ok(DecodedMesh {
                positions: Vec::new(),
                normals: Vec::new(),
                tex_coords_0: Vec::new(),
                colors_0: Vec::new(),
                pn_mtx_indices: Vec::new(),
                triangles: Vec::new(),
            });
        };
        let byte_len = usize::from(pobj.n_display) * 32;
        let groups = decode_display_list(&self.inner, dl_off, byte_len, &pobj.attributes).map_err(js_err)?;
        let decoded = decode_primitives(&self.inner, &pobj.attributes, &groups);
        let mut positions = Vec::with_capacity(decoded.vertices.len() * 3);
        let mut normals = Vec::with_capacity(decoded.vertices.len() * 3);
        let mut tex_coords_0 = Vec::with_capacity(decoded.vertices.len() * 2);
        let mut colors_0 = Vec::with_capacity(decoded.vertices.len() * 4);
        let mut pn_mtx_indices = Vec::with_capacity(decoded.vertices.len());
        for v in decoded.vertices {
            positions.extend_from_slice(&v.position);
            normals.extend_from_slice(&v.normal);
            tex_coords_0.extend_from_slice(&v.tex_coords[0]);
            colors_0.extend_from_slice(&v.color0);
            pn_mtx_indices.push(v.pn_mtx_idx);
        }
        let mut triangles = Vec::with_capacity(decoded.triangles.len() * 3);
        for t in decoded.triangles {
            triangles.push(t[0] as u32);
            triangles.push(t[1] as u32);
            triangles.push(t[2] as u32);
        }
        Ok(DecodedMesh {
            positions,
            normals,
            tex_coords_0,
            colors_0,
            pn_mtx_indices,
            triangles,
        })
    }

    /// Converts this parsed archive into a mutable [`BlockGraph`].
    #[wasm_bindgen(js_name = toBlockGraph)]
    pub fn to_block_graph(&self) -> Result<BlockGraph, JsError> {
        Ok(BlockGraph {
            inner: RustBlockGraph::from_dat(&self.inner).map_err(js_err)?,
        })
    }
}

/// Mutable HSD `.dat` block graph and deterministic relocator.
#[wasm_bindgen]
pub struct BlockGraph {
    inner: RustBlockGraph,
}

#[wasm_bindgen]
impl BlockGraph {
    /// Parses raw `.dat` bytes into a mutable `BlockGraph`.
    #[wasm_bindgen(js_name = fromBytes)]
    pub fn from_bytes(data: &[u8]) -> Result<BlockGraph, JsError> {
        let dat = RustDatFile::parse(data).map_err(js_err)?;
        Ok(Self {
            inner: RustBlockGraph::from_dat(&dat).map_err(js_err)?,
        })
    }

    /// Serializes the graph back into a valid relocated `.dat` archive.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Result<Vec<u8>, JsError> {
        self.inner.to_bytes().map_err(js_err)
    }

    /// Number of blocks in the graph.
    #[wasm_bindgen(getter, js_name = blockCount)]
    pub fn block_count(&self) -> usize {
        self.inner.blocks.len()
    }

    /// Number of public roots.
    #[wasm_bindgen(getter, js_name = rootCount)]
    pub fn root_count(&self) -> usize {
        self.inner.roots.len()
    }

    /// Returns the name of public root `index`.
    #[wasm_bindgen(js_name = rootName)]
    pub fn root_name(&self, index: usize) -> Option<String> {
        self.inner.roots.get(index).map(|r| r.name.clone())
    }

    /// Opt-in garbage collection of unreachable blocks.
    #[wasm_bindgen(js_name = gcUnreachable)]
    pub fn gc_unreachable(&mut self) -> usize {
        self.inner.gc_unreachable()
    }

    /// Opt-in exact-byte deduplication of identical leaf data blocks.
    #[wasm_bindgen(js_name = deduplicateBuffers)]
    pub fn deduplicate_buffers(&mut self) -> usize {
        self.inner.deduplicate_buffers()
    }

    /// Replaces an `ImageDesc` texel buffer (and optional `TlutDesc` palette) with RGBA8 pixels.
    #[wasm_bindgen(js_name = replaceImage)]
    #[allow(clippy::too_many_arguments)]
    pub fn replace_image(
        &mut self,
        image_desc_offset: u32,
        rgba: &[u8],
        width: u16,
        height: u16,
        format: TextureFormat,
        tlut_desc_offset: Option<u32>,
        palette_format: Option<PaletteFormat>,
    ) -> Result<usize, JsError> {
        let pal = match (tlut_desc_offset, palette_format) {
            (Some(off), Some(fmt)) => ImagePalette::Rebuild {
                tlut_desc_offset: off,
                format: fmt.into(),
                max_colors: None,
            },
            (None, None) => ImagePalette::None,
            _ => {
                return Err(JsError::new(
                    "tlutDescOffset and paletteFormat must both be supplied or both omitted",
                ));
            }
        };
        let res = rust_replace_image(
            &mut self.inner,
            image_desc_offset,
            rgba,
            width,
            height,
            format.into(),
            pal,
        )
        .map_err(js_err)?;
        Ok(res.texel_block.0)
    }

    /// Updates a `JObj`'s rest transform (`rotation`, `scale`, `translation` as 3-element arrays).
    #[wasm_bindgen(js_name = setJObjTransform)]
    pub fn set_jobj_transform(
        &mut self,
        jobj_offset: u32,
        rotation: &[f32],
        scale: &[f32],
        translation: &[f32],
    ) -> Result<(), JsError> {
        if rotation.len() != 3 || scale.len() != 3 || translation.len() != 3 {
            return Err(JsError::new("rotation, scale, and translation must have 3 floats each"));
        }
        rust_set_jobj_transform(
            &mut self.inner,
            jobj_offset,
            [rotation[0], rotation[1], rotation[2]],
            [scale[0], scale[1], scale[2]],
            [translation[0], translation[1], translation[2]],
        )
        .map_err(js_err)
    }

    /// Updates an `HSD_Material`'s colors (`ambient`, `diffuse`, `specular` as 4-byte RGBA), `alpha`, and `shininess`.
    #[wasm_bindgen(js_name = setMaterialColors)]
    pub fn set_material_colors(
        &mut self,
        material_offset: u32,
        ambient: &[u8],
        diffuse: &[u8],
        specular: &[u8],
        alpha: f32,
        shininess: f32,
    ) -> Result<(), JsError> {
        if ambient.len() != 4 || diffuse.len() != 4 || specular.len() != 4 {
            return Err(JsError::new("ambient, diffuse, and specular must be 4 RGBA bytes"));
        }
        let mat = Material {
            ambient: [ambient[0], ambient[1], ambient[2], ambient[3]],
            diffuse: [diffuse[0], diffuse[1], diffuse[2], diffuse[3]],
            specular: [specular[0], specular[1], specular[2], specular[3]],
            alpha,
            shininess,
        };
        rust_set_material_colors(&mut self.inner, material_offset, &mat).map_err(js_err)
    }
}
