//! Python bindings for [`tgg_hsd`] built with PyO3 (`abi3-py311`).

use std::collections::HashMap;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use tgg_hsd::gx::display_list::decode_display_list;
use tgg_hsd::gx::encode::{EnvelopeSpec, MeshInput, MeshVertex, PObjBuildOptions, build_pobj, build_pobj_chain};
use tgg_hsd::gx::texture::decode_image as rust_decode_image;
use tgg_hsd::gx::vertex::decode_primitives;
use tgg_hsd::hsd::anim::{
    AObj, AnimJoint, FObj, FigaTrackInput, FigaTree, FighterAjBank, Interpolation, Keyframe, MatAnim, MatAnimJoint,
    ShapeAnim, ShapeAnimDObj, ShapeAnimJoint, TexAnim, add_figa_tree, decode_keyframes as rust_decode_keyframes,
    encode_keyframes as rust_encode_keyframes, evaluate_track as rust_evaluate_track,
};
use tgg_hsd::hsd::edit::{
    DObjSpec, ImagePalette, JObjSpec, MObjSpec, TObjSpec, add_dobj, add_image, add_jobj, add_material, add_mobj,
    add_pe_desc, add_tobj, add_tobj_tev_desc, point_image_desc as rust_point_image_desc,
    replace_image as rust_replace_image, replace_images as rust_replace_images,
    replace_palette as rust_replace_palette, replace_tex_bank as rust_replace_tex_bank, set_dobj_mobj, set_dobj_next,
    set_dobj_pobj, set_jobj_dobj, set_jobj_transform, set_material_colors, set_mobj_tobj, set_tobj_next,
};
use tgg_hsd::hsd::{
    CObj, CameraProjection, DObj, FogDesc, ImageDesc, JObj, LObj, MObj, MapHead, Material, PEDesc, PObj, SceneDesc,
    TObj, TObjTevDesc, TexGraphicBank, TlutDesc, find_model_roots,
};
use tgg_hsd::safety::{
    FingerprintBundle, GameplayFingerprint, SafetyVerdict, check_archive as rust_check_archive,
    check_costume as rust_check_costume, fingerprint_archive, fingerprint_costume,
};
use tgg_hsd::{BlockGraph, BlockId, DatFile};

fn to_py_err<E: std::fmt::Display>(err: E) -> PyErr {
    PyValueError::new_err(err.to_string())
}

/// Raw `GXTexFmt` texture format.
#[pyclass(eq, eq_int, frozen, from_py_object, hash, name = "TextureFormat")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(clippy::upper_case_acronyms)]
pub enum PyTextureFormat {
    /// 4-bit intensity (`GX_TF_I4`).
    I4 = 0,
    /// 8-bit intensity (`GX_TF_I8`).
    I8 = 1,
    /// 4-bit intensity + 4-bit alpha (`GX_TF_IA4`).
    IA4 = 2,
    /// 8-bit intensity + 8-bit alpha (`GX_TF_IA8`).
    IA8 = 3,
    /// 16-bit RGB565 (`GX_TF_RGB565`).
    RGB565 = 4,
    /// 16-bit RGB5A3 (`GX_TF_RGB5A3`).
    RGB5A3 = 5,
    /// 32-bit RGBA8 (`GX_TF_RGBA8`).
    RGBA8 = 6,
    /// 4-bit color-indexed (`GX_TF_C4`).
    CI4 = 8,
    /// 8-bit color-indexed (`GX_TF_C8`).
    CI8 = 9,
    /// 14-bit color-indexed (`GX_TF_C14X2`).
    CI14X2 = 10,
    /// GameCube DXT1 (`GX_TF_CMPR`).
    CMPR = 14,
}

impl PyTextureFormat {
    fn try_from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::I4),
            1 => Some(Self::I8),
            2 => Some(Self::IA4),
            3 => Some(Self::IA8),
            4 => Some(Self::RGB565),
            5 => Some(Self::RGB5A3),
            6 => Some(Self::RGBA8),
            8 => Some(Self::CI4),
            9 => Some(Self::CI8),
            10 => Some(Self::CI14X2),
            14 => Some(Self::CMPR),
            _ => None,
        }
    }
}

#[pymethods]
impl PyTextureFormat {
    /// Converts a raw `GXTexFmt` integer into a [`PyTextureFormat`].
    #[new]
    fn new(value: u32) -> PyResult<Self> {
        Self::from_int(value)
    }

    /// Converts a raw `GXTexFmt` integer into a [`PyTextureFormat`].
    #[staticmethod]
    fn from_int(value: u32) -> PyResult<Self> {
        Self::try_from_u32(value).ok_or_else(|| PyValueError::new_err(format!("unknown GX texture format: {value}")))
    }
}

#[derive(FromPyObject)]
enum TextureFormatArg {
    Enum(PyTextureFormat),
    Int(u32),
}

impl TextureFormatArg {
    fn resolve(self) -> PyResult<tgg_hsd::gx::TextureFormat> {
        match self {
            Self::Enum(e) => Ok(e.into()),
            Self::Int(v) => PyTextureFormat::from_int(v).map(Into::into),
        }
    }
}

impl From<PyTextureFormat> for tgg_hsd::gx::TextureFormat {
    fn from(value: PyTextureFormat) -> Self {
        match value {
            PyTextureFormat::I4 => Self::I4,
            PyTextureFormat::I8 => Self::I8,
            PyTextureFormat::IA4 => Self::Ia4,
            PyTextureFormat::IA8 => Self::Ia8,
            PyTextureFormat::RGB565 => Self::Rgb565,
            PyTextureFormat::RGB5A3 => Self::Rgb5a3,
            PyTextureFormat::RGBA8 => Self::Rgba8,
            PyTextureFormat::CI4 => Self::Ci4,
            PyTextureFormat::CI8 => Self::Ci8,
            PyTextureFormat::CI14X2 => Self::Ci14x2,
            PyTextureFormat::CMPR => Self::Cmpr,
        }
    }
}

/// Raw `GXTlutFmt` palette format.
#[pyclass(eq, eq_int, frozen, from_py_object, hash, name = "PaletteFormat")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(clippy::upper_case_acronyms)]
pub enum PyPaletteFormat {
    /// 8-bit intensity + 8-bit alpha (`GX_TL_IA8`).
    IA8 = 0,
    /// 16-bit RGB565 (`GX_TL_RGB565`).
    RGB565 = 1,
    /// 16-bit RGB5A3 (`GX_TL_RGB5A3`).
    RGB5A3 = 2,
}

impl PyPaletteFormat {
    fn try_from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::IA8),
            1 => Some(Self::RGB565),
            2 => Some(Self::RGB5A3),
            _ => None,
        }
    }
}

#[pymethods]
impl PyPaletteFormat {
    /// Converts a raw `GXTlutFmt` integer into a [`PyPaletteFormat`].
    #[new]
    fn new(value: u32) -> PyResult<Self> {
        Self::from_int(value)
    }

    /// Converts a raw `GXTlutFmt` integer into a [`PyPaletteFormat`].
    #[staticmethod]
    fn from_int(value: u32) -> PyResult<Self> {
        Self::try_from_u32(value).ok_or_else(|| PyValueError::new_err(format!("unknown GX palette format: {value}")))
    }
}

#[derive(FromPyObject)]
enum PaletteFormatArg {
    Enum(PyPaletteFormat),
    Int(u32),
}

impl PaletteFormatArg {
    fn resolve(self) -> PyResult<tgg_hsd::gx::PaletteFormat> {
        match self {
            Self::Enum(e) => Ok(e.into()),
            Self::Int(v) => PyPaletteFormat::from_int(v).map(Into::into),
        }
    }
}

impl From<PyPaletteFormat> for tgg_hsd::gx::PaletteFormat {
    fn from(value: PyPaletteFormat) -> Self {
        match value {
            PyPaletteFormat::IA8 => Self::Ia8,
            PyPaletteFormat::RGB565 => Self::Rgb565,
            PyPaletteFormat::RGB5A3 => Self::Rgb5a3,
        }
    }
}

/// `HSD_A_OP_*` keyframe interpolation opcode.
#[pyclass(eq, eq_int, frozen, from_py_object, hash, name = "Interpolation")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PyInterpolation {
    /// End-of-stream / no-op (`0`).
    None = 0,
    /// Step / constant hold (`1`).
    Constant = 1,
    /// Linear interpolation (`2`).
    Linear = 2,
    /// Cubic Hermite spline with zero outgoing slope (`3`).
    Spline0 = 3,
    /// Cubic Hermite spline with explicit slope (`4`).
    Spline = 4,
    /// Explicit slope override (`5`).
    Slope = 5,
    /// Single constant keyframe (`6`).
    Key = 6,
}

#[pymethods]
impl PyInterpolation {
    /// Converts a raw `HSD_A_OP_*` opcode integer into a [`PyInterpolation`].
    #[new]
    fn new(value: u32) -> PyResult<Self> {
        Self::from_int(value)
    }

    /// Converts a raw `HSD_A_OP_*` opcode integer into a [`PyInterpolation`].
    #[staticmethod]
    fn from_int(value: u32) -> PyResult<Self> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Constant),
            2 => Ok(Self::Linear),
            3 => Ok(Self::Spline0),
            4 => Ok(Self::Spline),
            5 => Ok(Self::Slope),
            6 => Ok(Self::Key),
            _ => Err(PyValueError::new_err(format!("unknown interpolation opcode: {value}"))),
        }
    }
}

impl From<PyInterpolation> for Interpolation {
    fn from(value: PyInterpolation) -> Self {
        match value {
            PyInterpolation::None => Self::None,
            PyInterpolation::Constant => Self::Constant,
            PyInterpolation::Linear => Self::Linear,
            PyInterpolation::Spline0 => Self::Spline0,
            PyInterpolation::Spline => Self::Spline,
            PyInterpolation::Slope => Self::Slope,
            PyInterpolation::Key => Self::Key,
        }
    }
}

impl From<Interpolation> for PyInterpolation {
    fn from(value: Interpolation) -> Self {
        match value {
            Interpolation::None => Self::None,
            Interpolation::Constant => Self::Constant,
            Interpolation::Linear => Self::Linear,
            Interpolation::Spline0 => Self::Spline0,
            Interpolation::Spline => Self::Spline,
            Interpolation::Slope => Self::Slope,
            Interpolation::Key => Self::Key,
        }
    }
}

/// MEP-1 cosmetic-safety verdict classification.
#[pyclass(eq, eq_int, frozen, from_py_object, hash, name = "SafetyVerdictKind")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PySafetyVerdictKind {
    /// Every difference from vanilla is strictly cosmetic.
    Cosmetic = 0,
    /// Archive may affect gameplay or could not be safely verified.
    Gameplay = 1,
    /// Archive is not applicable to this check tier.
    NotApplicable = 2,
}

#[pymethods]
impl PySafetyVerdictKind {
    /// Converts an integer code into a [`PySafetyVerdictKind`].
    #[new]
    fn new(value: u32) -> PyResult<Self> {
        Self::from_int(value)
    }

    /// Converts an integer code into a [`PySafetyVerdictKind`].
    #[staticmethod]
    fn from_int(value: u32) -> PyResult<Self> {
        match value {
            0 => Ok(Self::Cosmetic),
            1 => Ok(Self::Gameplay),
            2 => Ok(Self::NotApplicable),
            _ => Err(PyValueError::new_err(format!("unknown safety verdict kind: {value}"))),
        }
    }
}

/// Detailed result of an MEP-1 cosmetic-safety check.
#[pyclass(frozen, from_py_object, name = "SafetyVerdict")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PySafetyVerdict {
    /// Verdict classification.
    #[pyo3(get)]
    pub kind: PySafetyVerdictKind,
    /// Short reason string when `kind == SafetyVerdictKind.Gameplay`.
    #[pyo3(get)]
    pub reason: Option<String>,
    /// Optional offending root or node path.
    #[pyo3(get)]
    pub path: Option<String>,
}

#[pymethods]
impl PySafetyVerdict {
    /// Returns `True` if the verdict is `Cosmetic`.
    #[getter]
    fn is_cosmetic(&self) -> bool {
        self.kind == PySafetyVerdictKind::Cosmetic
    }

    fn __repr__(&self) -> String {
        format!(
            "SafetyVerdict(kind={:?}, reason={:?}, path={:?})",
            self.kind, self.reason, self.path
        )
    }
}

impl From<SafetyVerdict> for PySafetyVerdict {
    fn from(v: SafetyVerdict) -> Self {
        match v {
            SafetyVerdict::Cosmetic => Self {
                kind: PySafetyVerdictKind::Cosmetic,
                reason: None,
                path: None,
            },
            SafetyVerdict::NotApplicable => Self {
                kind: PySafetyVerdictKind::NotApplicable,
                reason: None,
                path: None,
            },
            SafetyVerdict::Gameplay { reason, path } => Self {
                kind: PySafetyVerdictKind::Gameplay,
                reason: Some(reason),
                path,
            },
        }
    }
}

/// Runs the MEP-1 Tier A fighter costume cosmetic-safety check.
#[pyfunction]
fn check_costume(vanilla: &[u8], modded: &[u8]) -> PySafetyVerdict {
    rust_check_costume(vanilla, modded).into()
}

/// Runs the MEP-1 Tier B general archive cosmetic-safety check.
#[pyfunction]
fn check_archive(vanilla: &[u8], modded: &[u8]) -> PySafetyVerdict {
    rust_check_archive(vanilla, modded).into()
}

/// Clean-room MEP-1 gameplay fingerprint bundle (no Nintendo assets).
#[pyclass(name = "FingerprintBundle")]
pub struct PyFingerprintBundle {
    inner: FingerprintBundle,
}

#[pymethods]
impl PyFingerprintBundle {
    /// Creates an empty clean-room MEP-1 fingerprint bundle.
    #[new]
    fn new() -> Self {
        Self {
            inner: FingerprintBundle::new(),
        }
    }

    /// Decodes a `.mep1` binary fingerprint bundle.
    #[staticmethod]
    fn from_bytes(data: &[u8]) -> PyResult<Self> {
        Ok(Self {
            inner: FingerprintBundle::from_bytes(data).map_err(to_py_err)?,
        })
    }

    /// Serializes this bundle into canonical `.mep1` binary bytes.
    fn to_bytes<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.inner.to_bytes())
    }

    /// Number of vanilla file entries in the bundle.
    #[getter]
    fn entry_count(&self) -> usize {
        self.inner.entries.len()
    }

    /// Computes and inserts a Tier A costume fingerprint for `file_name` from vanilla `.dat` bytes.
    fn add_costume(&mut self, file_name: &str, vanilla: &[u8]) -> PyResult<()> {
        let fp = fingerprint_costume(vanilla).map_err(to_py_err)?;
        self.inner.insert(file_name, GameplayFingerprint::Costume(fp));
        Ok(())
    }

    /// Computes and inserts a Tier B general archive fingerprint for `file_name` from vanilla `.dat` bytes.
    fn add_archive(&mut self, file_name: &str, vanilla: &[u8]) -> PyResult<()> {
        let fp = fingerprint_archive(vanilla).map_err(to_py_err)?;
        self.inner.insert(file_name, GameplayFingerprint::Archive(fp));
        Ok(())
    }

    /// Verifies `modded` `.dat` bytes against the vanilla entry named `file_name`.
    fn verify_file(&self, file_name: &str, modded: &[u8]) -> PySafetyVerdict {
        self.inner.verify_file(file_name, modded).into()
    }

    /// Auto-matches `modded` `.dat` bytes by public root symbols and verifies them.
    /// Returns `(matched_stem, verdict)` or `None`.
    fn verify_by_roots(&self, modded: &[u8]) -> Option<(String, PySafetyVerdict)> {
        self.inner
            .verify_by_roots(modded)
            .map(|(stem, verdict)| (stem.to_string(), verdict.into()))
    }
}

/// `HSD_PObjDesc` deformation type constants (`PObj.pobj_type`).
#[pyclass(frozen, name = "PObjType")]
pub struct PyPObjType;

#[pymethods]
impl PyPObjType {
    /// Rigid or shared-vertex skinning (`0x0000`).
    #[classattr]
    const SKIN: u16 = tgg_hsd::hsd::pobj::flags::SKIN;
    /// Morph-target shape animation (`0x1000`).
    #[classattr]
    const SHAPEANIM: u16 = tgg_hsd::hsd::pobj::flags::SHAPEANIM;
    /// Multi-bone weighted envelope skinning (`0x2000`).
    #[classattr]
    const ENVELOPE: u16 = tgg_hsd::hsd::pobj::flags::ENVELOPE;
    /// Deformation type bitmask (`0x3000`).
    #[classattr]
    const TYPE_MASK: u16 = tgg_hsd::hsd::pobj::flags::TYPE_MASK;
}

/// `HSD_PObjDesc.flags` culling constants.
#[pyclass(frozen, name = "PObjFlags")]
pub struct PyPObjFlags;

#[pymethods]
impl PyPObjFlags {
    /// Front-face culling (`0x4000`).
    #[classattr]
    const CULLFRONT: u16 = tgg_hsd::hsd::pobj::flags::CULLFRONT;
    /// Back-face culling (`0x8000`).
    #[classattr]
    const CULLBACK: u16 = tgg_hsd::hsd::pobj::flags::CULLBACK;
    /// Culling flag bitmask (`0xC000`).
    #[classattr]
    const CULL_MASK: u16 = tgg_hsd::hsd::pobj::flags::CULL_MASK;
}

/// `HSD_JObjDesc.flags` bit constants.
#[pyclass(frozen, name = "JObjFlags")]
pub struct PyJObjFlags;

#[pymethods]
#[allow(missing_docs)]
impl PyJObjFlags {
    #[classattr]
    const SKELETON: u32 = tgg_hsd::hsd::jobj::flags::SKELETON;
    #[classattr]
    const SKELETON_ROOT: u32 = tgg_hsd::hsd::jobj::flags::SKELETON_ROOT;
    #[classattr]
    const ENVELOPE_MODEL: u32 = tgg_hsd::hsd::jobj::flags::ENVELOPE_MODEL;
    #[classattr]
    const CLASSICAL_SCALE: u32 = tgg_hsd::hsd::jobj::flags::CLASSICAL_SCALE;
    #[classattr]
    const HIDDEN: u32 = tgg_hsd::hsd::jobj::flags::HIDDEN;
    #[classattr]
    const PTCL: u32 = tgg_hsd::hsd::jobj::flags::PTCL;
    #[classattr]
    const MTX_DIRTY: u32 = tgg_hsd::hsd::jobj::flags::MTX_DIRTY;
    #[classattr]
    const LIGHTING: u32 = tgg_hsd::hsd::jobj::flags::LIGHTING;
    #[classattr]
    const TEXGEN: u32 = tgg_hsd::hsd::jobj::flags::TEXGEN;
    #[classattr]
    const BILLBOARD: u32 = tgg_hsd::hsd::jobj::flags::BILLBOARD;
    #[classattr]
    const VBILLBOARD: u32 = tgg_hsd::hsd::jobj::flags::VBILLBOARD;
    #[classattr]
    const HBILLBOARD: u32 = tgg_hsd::hsd::jobj::flags::HBILLBOARD;
    #[classattr]
    const RBILLBOARD: u32 = tgg_hsd::hsd::jobj::flags::RBILLBOARD;
    #[classattr]
    const INSTANCE: u32 = tgg_hsd::hsd::jobj::flags::INSTANCE;
    #[classattr]
    const PBILLBOARD: u32 = tgg_hsd::hsd::jobj::flags::PBILLBOARD;
    #[classattr]
    const SPLINE: u32 = tgg_hsd::hsd::jobj::flags::SPLINE;
    #[classattr]
    const FLIP_IK: u32 = tgg_hsd::hsd::jobj::flags::FLIP_IK;
    #[classattr]
    const SPECULAR: u32 = tgg_hsd::hsd::jobj::flags::SPECULAR;
    #[classattr]
    const USE_QUATERNION: u32 = tgg_hsd::hsd::jobj::flags::USE_QUATERNION;
    #[classattr]
    const NULL_OBJ: u32 = tgg_hsd::hsd::jobj::flags::NULL_OBJ;
    #[classattr]
    const JOINT1: u32 = tgg_hsd::hsd::jobj::flags::JOINT1;
    #[classattr]
    const JOINT2: u32 = tgg_hsd::hsd::jobj::flags::JOINT2;
    #[classattr]
    const JOINT: u32 = tgg_hsd::hsd::jobj::flags::JOINT;
    #[classattr]
    const EFFECTOR: u32 = tgg_hsd::hsd::jobj::flags::EFFECTOR;
    #[classattr]
    const USER_DEF_MTX: u32 = tgg_hsd::hsd::jobj::flags::USER_DEF_MTX;
    #[classattr]
    const MTX_INDEP_PARENT: u32 = tgg_hsd::hsd::jobj::flags::MTX_INDEP_PARENT;
    #[classattr]
    const MTX_INDEP_SRT: u32 = tgg_hsd::hsd::jobj::flags::MTX_INDEP_SRT;
    #[classattr]
    const ROOT_OPA: u32 = tgg_hsd::hsd::jobj::flags::ROOT_OPA;
    #[classattr]
    const ROOT_XLU: u32 = tgg_hsd::hsd::jobj::flags::ROOT_XLU;
    #[classattr]
    const ROOT_TEXEDGE: u32 = tgg_hsd::hsd::jobj::flags::ROOT_TEXEDGE;
    #[classattr]
    const ROOT_MASK: u32 = tgg_hsd::hsd::jobj::flags::ROOT_MASK;
}

/// `HSD_MObjDesc.render_flags` bit constants.
#[pyclass(frozen, name = "MObjRenderFlags")]
pub struct PyMObjRenderFlags;

#[pymethods]
#[allow(missing_docs)]
impl PyMObjRenderFlags {
    #[classattr]
    const CONSTANT: u32 = tgg_hsd::hsd::mobj::render_flags::CONSTANT;
    #[classattr]
    const VERTEX: u32 = tgg_hsd::hsd::mobj::render_flags::VERTEX;
    #[classattr]
    const DIFFUSE: u32 = tgg_hsd::hsd::mobj::render_flags::DIFFUSE;
    #[classattr]
    const SPECULAR: u32 = tgg_hsd::hsd::mobj::render_flags::SPECULAR;
    #[classattr]
    const TEX0: u32 = tgg_hsd::hsd::mobj::render_flags::TEX0;
    #[classattr]
    const TEX1: u32 = tgg_hsd::hsd::mobj::render_flags::TEX1;
    #[classattr]
    const TEX2: u32 = tgg_hsd::hsd::mobj::render_flags::TEX2;
    #[classattr]
    const TEX3: u32 = tgg_hsd::hsd::mobj::render_flags::TEX3;
    #[classattr]
    const TEX4: u32 = tgg_hsd::hsd::mobj::render_flags::TEX4;
    #[classattr]
    const TEX5: u32 = tgg_hsd::hsd::mobj::render_flags::TEX5;
    #[classattr]
    const TEX6: u32 = tgg_hsd::hsd::mobj::render_flags::TEX6;
    #[classattr]
    const TEX7: u32 = tgg_hsd::hsd::mobj::render_flags::TEX7;
    #[classattr]
    const TEXTURES: u32 = tgg_hsd::hsd::mobj::render_flags::TEXTURES;
    #[classattr]
    const TOON: u32 = tgg_hsd::hsd::mobj::render_flags::TOON;
    #[classattr]
    const ALPHA_COMPAT: u32 = tgg_hsd::hsd::mobj::render_flags::ALPHA_COMPAT;
    #[classattr]
    const ALPHA_MAT: u32 = tgg_hsd::hsd::mobj::render_flags::ALPHA_MAT;
    #[classattr]
    const ALPHA_VTX: u32 = tgg_hsd::hsd::mobj::render_flags::ALPHA_VTX;
    #[classattr]
    const ALPHA_BOTH: u32 = tgg_hsd::hsd::mobj::render_flags::ALPHA_BOTH;
    #[classattr]
    const SHADOW: u32 = tgg_hsd::hsd::mobj::render_flags::SHADOW;
    #[classattr]
    const ZMODE_ALWAYS: u32 = tgg_hsd::hsd::mobj::render_flags::ZMODE_ALWAYS;
    #[classattr]
    const NO_ZUPDATE: u32 = tgg_hsd::hsd::mobj::render_flags::NO_ZUPDATE;
    #[classattr]
    const XLU: u32 = tgg_hsd::hsd::mobj::render_flags::XLU;
    #[classattr]
    const BLENDING: u32 = tgg_hsd::hsd::mobj::render_flags::BLENDING;
}

/// `HSD_TObjDesc.flags` bit constants.
#[pyclass(frozen, name = "TObjFlags")]
pub struct PyTObjFlags;

#[pymethods]
#[allow(missing_docs)]
impl PyTObjFlags {
    #[classattr]
    const COORD_UV: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_UV;
    #[classattr]
    const COORD_REFLECTION: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_REFLECTION;
    #[classattr]
    const COORD_HILIGHT: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_HILIGHT;
    #[classattr]
    const COORD_SHADOW: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_SHADOW;
    #[classattr]
    const COORD_TOON: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_TOON;
    #[classattr]
    const COORD_GRADATION: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_GRADATION;
    #[classattr]
    const COORD_BACKLIGHT: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_BACKLIGHT;
    #[classattr]
    const COORD_MASK: u32 = tgg_hsd::hsd::tobj::texture_flags::COORD_MASK;
    #[classattr]
    const LIGHTMAP_DIFFUSE: u32 = tgg_hsd::hsd::tobj::texture_flags::LIGHTMAP_DIFFUSE;
    #[classattr]
    const LIGHTMAP_SPECULAR: u32 = tgg_hsd::hsd::tobj::texture_flags::LIGHTMAP_SPECULAR;
    #[classattr]
    const LIGHTMAP_AMBIENT: u32 = tgg_hsd::hsd::tobj::texture_flags::LIGHTMAP_AMBIENT;
    #[classattr]
    const LIGHTMAP_EXT: u32 = tgg_hsd::hsd::tobj::texture_flags::LIGHTMAP_EXT;
    #[classattr]
    const LIGHTMAP_SHADOW: u32 = tgg_hsd::hsd::tobj::texture_flags::LIGHTMAP_SHADOW;
    #[classattr]
    const COLORMAP_NONE: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_NONE;
    #[classattr]
    const COLORMAP_ALPHA_MASK: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_ALPHA_MASK;
    #[classattr]
    const COLORMAP_RGB_MASK: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_RGB_MASK;
    #[classattr]
    const COLORMAP_BLEND: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_BLEND;
    #[classattr]
    const COLORMAP_MODULATE: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_MODULATE;
    #[classattr]
    const COLORMAP_REPLACE: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_REPLACE;
    #[classattr]
    const COLORMAP_PASS: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_PASS;
    #[classattr]
    const COLORMAP_ADD: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_ADD;
    #[classattr]
    const COLORMAP_SUB: u32 = tgg_hsd::hsd::tobj::texture_flags::COLORMAP_SUB;
    #[classattr]
    const ALPHAMAP_NONE: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_NONE;
    #[classattr]
    const ALPHAMAP_ALPHA_MASK: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_ALPHA_MASK;
    #[classattr]
    const ALPHAMAP_BLEND: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_BLEND;
    #[classattr]
    const ALPHAMAP_MODULATE: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_MODULATE;
    #[classattr]
    const ALPHAMAP_REPLACE: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_REPLACE;
    #[classattr]
    const ALPHAMAP_PASS: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_PASS;
    #[classattr]
    const ALPHAMAP_ADD: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_ADD;
    #[classattr]
    const ALPHAMAP_SUB: u32 = tgg_hsd::hsd::tobj::texture_flags::ALPHAMAP_SUB;
    #[classattr]
    const BUMP: u32 = tgg_hsd::hsd::tobj::texture_flags::BUMP;
}

/// GX texture wrap mode constants (`TObj.wrap_s` / `TObj.wrap_t`).
#[pyclass(frozen, name = "WrapMode")]
pub struct PyWrapMode;

#[pymethods]
impl PyWrapMode {
    /// Clamp to edge (`GX_CLAMP = 0`).
    #[classattr]
    const CLAMP: u32 = 0;
    /// Repeat (`GX_REPEAT = 1`).
    #[classattr]
    const REPEAT: u32 = 1;
    /// Mirrored repeat (`GX_MIRROR = 2`).
    #[classattr]
    const MIRROR: u32 = 2;
}

/// Named public or external root node inside a [`PyDatFile`].
#[pyclass(frozen, from_py_object, name = "RootNode")]
#[derive(Clone, Debug)]
pub struct PyRootNode {
    /// Root symbol name.
    #[pyo3(get)]
    pub name: String,
    /// Data-section byte offset of the root descriptor (or extern chain head).
    #[pyo3(get)]
    pub data_offset: u32,
    /// `True` for external symbol roots.
    #[pyo3(get)]
    pub is_extern: bool,
}

#[pymethods]
impl PyRootNode {
    fn __repr__(&self) -> String {
        format!(
            "RootNode(name={:?}, data_offset={:#x}, is_extern={})",
            self.name, self.data_offset, self.is_extern
        )
    }
}

/// Named public root inside a [`PyBlockGraph`].
#[pyclass(frozen, from_py_object, name = "RootEntry")]
#[derive(Clone, Debug)]
pub struct PyRootEntry {
    /// Root symbol name.
    #[pyo3(get)]
    pub name: String,
    /// Target block ID.
    #[pyo3(get)]
    pub block_id: usize,
    /// Byte offset within target block.
    #[pyo3(get)]
    pub offset: u32,
}

/// Joint Object (`HSD_JObjDesc`).
#[pyclass(frozen, from_py_object, name = "JObj")]
#[derive(Clone, Debug)]
pub struct PyJObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Joint flags.
    #[pyo3(get)]
    pub flags: u32,
    /// First child joint offset.
    #[pyo3(get)]
    pub child_ptr: Option<u32>,
    /// Next sibling joint offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Raw flag-selected union pointer at `+0x10` (`DObj`, `Spline`, or `Ptcl`).
    #[pyo3(get)]
    pub union_ptr: Option<u32>,
    /// `DObj` offset when neither `SPLINE` nor `PTCL` is set.
    #[pyo3(get)]
    pub dobj_ptr: Option<u32>,
    /// Local Euler XYZ rotation in radians.
    #[pyo3(get)]
    pub rotation: (f32, f32, f32),
    /// Local scale.
    #[pyo3(get)]
    pub scale: (f32, f32, f32),
    /// Local translation.
    #[pyo3(get)]
    pub translation: (f32, f32, f32),
    /// Optional inverse bind matrix offset.
    #[pyo3(get)]
    pub inverse_bind_ptr: Option<u32>,
    /// Optional `RObj` chain offset.
    #[pyo3(get)]
    pub robj_ptr: Option<u32>,
    inner: JObj,
}

type Matrix3x4Rows = Vec<(f32, f32, f32, f32)>;

#[pymethods]
impl PyJObj {
    /// Reads the 3x4 row-major inverse bind matrix from `dat`, or returns `None` if absent.
    fn inverse_bind_matrix(&self, dat: &PyDatFile) -> PyResult<Option<Matrix3x4Rows>> {
        let rows = self.inner.inverse_bind_rows(&dat.inner).map_err(to_py_err)?;
        Ok(rows.map(|r| r.into_iter().map(|row| (row[0], row[1], row[2], row[3])).collect()))
    }
}

impl From<JObj> for PyJObj {
    fn from(j: JObj) -> Self {
        Self {
            offset: j.offset,
            flags: j.flags,
            child_ptr: j.child_ptr,
            next_ptr: j.next_ptr,
            union_ptr: j.union_ptr,
            dobj_ptr: j.dobj_ptr,
            rotation: (j.rotation[0], j.rotation[1], j.rotation[2]),
            scale: (j.scale[0], j.scale[1], j.scale[2]),
            translation: (j.translation[0], j.translation[1], j.translation[2]),
            inverse_bind_ptr: j.inverse_bind_ptr,
            robj_ptr: j.robj_ptr,
            inner: j,
        }
    }
}

/// Display Object (`HSD_DObjDesc`).
#[pyclass(frozen, from_py_object, name = "DObj")]
#[derive(Clone, Debug)]
pub struct PyDObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `DObj` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// `MObj` offset.
    #[pyo3(get)]
    pub mobj_ptr: Option<u32>,
    /// First `PObj` offset.
    #[pyo3(get)]
    pub pobj_ptr: Option<u32>,
}

impl From<DObj> for PyDObj {
    fn from(d: DObj) -> Self {
        Self {
            offset: d.offset,
            next_ptr: d.next_ptr,
            mobj_ptr: d.mobj_ptr,
            pobj_ptr: d.pobj_ptr,
        }
    }
}

/// Material colors (`HSD_Material`).
#[pyclass(frozen, from_py_object, name = "Material")]
#[derive(Clone, Debug)]
pub struct PyMaterial {
    /// Ambient RGBA `(r, g, b, a)`.
    #[pyo3(get)]
    pub ambient: (u8, u8, u8, u8),
    /// Diffuse RGBA `(r, g, b, a)`.
    #[pyo3(get)]
    pub diffuse: (u8, u8, u8, u8),
    /// Specular RGBA `(r, g, b, a)`.
    #[pyo3(get)]
    pub specular: (u8, u8, u8, u8),
    /// Material alpha.
    #[pyo3(get)]
    pub alpha: f32,
    /// Specular shininess.
    #[pyo3(get)]
    pub shininess: f32,
}

#[pymethods]
impl PyMaterial {
    #[new]
    #[pyo3(signature = (ambient=(128, 128, 128, 255), diffuse=(255, 255, 255, 255), specular=(255, 255, 255, 255), alpha=1.0, shininess=50.0))]
    fn new(
        ambient: (u8, u8, u8, u8),
        diffuse: (u8, u8, u8, u8),
        specular: (u8, u8, u8, u8),
        alpha: f32,
        shininess: f32,
    ) -> Self {
        Self {
            ambient,
            diffuse,
            specular,
            alpha,
            shininess,
        }
    }
}

impl From<Material> for PyMaterial {
    fn from(m: Material) -> Self {
        Self {
            ambient: (m.ambient[0], m.ambient[1], m.ambient[2], m.ambient[3]),
            diffuse: (m.diffuse[0], m.diffuse[1], m.diffuse[2], m.diffuse[3]),
            specular: (m.specular[0], m.specular[1], m.specular[2], m.specular[3]),
            alpha: m.alpha,
            shininess: m.shininess,
        }
    }
}

impl From<&PyMaterial> for Material {
    fn from(m: &PyMaterial) -> Self {
        Self {
            ambient: [m.ambient.0, m.ambient.1, m.ambient.2, m.ambient.3],
            diffuse: [m.diffuse.0, m.diffuse.1, m.diffuse.2, m.diffuse.3],
            specular: [m.specular.0, m.specular.1, m.specular.2, m.specular.3],
            alpha: m.alpha,
            shininess: m.shininess,
        }
    }
}

/// Pixel-engine descriptor (`HSD_PEDesc`, `0x0C` bytes).
#[pyclass(from_py_object, name = "PEDesc")]
#[derive(Clone, Copy, Debug)]
pub struct PyPEDesc {
    /// PE flags (`+0x00`).
    #[pyo3(get, set)]
    pub flags: u8,
    /// Alpha reference 0 (`+0x01`).
    #[pyo3(get, set)]
    pub ref0: u8,
    /// Alpha reference 1 (`+0x02`).
    #[pyo3(get, set)]
    pub ref1: u8,
    /// Destination alpha (`+0x03`).
    #[pyo3(get, set)]
    pub dst_alpha: u8,
    /// GX blend mode (`+0x04`).
    #[pyo3(get, set)]
    pub blend_mode: u8,
    /// GX source blend factor (`+0x05`).
    #[pyo3(get, set)]
    pub src_factor: u8,
    /// GX destination blend factor (`+0x06`).
    #[pyo3(get, set)]
    pub dst_factor: u8,
    /// GX logic op (`+0x07`).
    #[pyo3(get, set)]
    pub logic_op: u8,
    /// GX depth compare function (`+0x08`).
    #[pyo3(get, set)]
    pub z_compare: u8,
    /// GX alpha compare 0 (`+0x09`).
    #[pyo3(get, set)]
    pub alpha_compare0: u8,
    /// GX alpha compare op (`+0x0A`).
    #[pyo3(get, set)]
    pub alpha_op: u8,
    /// GX alpha compare 1 (`+0x0B`).
    #[pyo3(get, set)]
    pub alpha_compare1: u8,
}

#[pymethods]
impl PyPEDesc {
    #[new]
    #[pyo3(signature = (flags=0, ref0=0, ref1=0, dst_alpha=0, blend_mode=0, src_factor=0, dst_factor=0, logic_op=0, z_compare=3, alpha_compare0=7, alpha_op=0, alpha_compare1=7))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        flags: u8,
        ref0: u8,
        ref1: u8,
        dst_alpha: u8,
        blend_mode: u8,
        src_factor: u8,
        dst_factor: u8,
        logic_op: u8,
        z_compare: u8,
        alpha_compare0: u8,
        alpha_op: u8,
        alpha_compare1: u8,
    ) -> Self {
        Self {
            flags,
            ref0,
            ref1,
            dst_alpha,
            blend_mode,
            src_factor,
            dst_factor,
            logic_op,
            z_compare,
            alpha_compare0,
            alpha_op,
            alpha_compare1,
        }
    }
}

impl From<PEDesc> for PyPEDesc {
    fn from(p: PEDesc) -> Self {
        Self {
            flags: p.flags,
            ref0: p.ref0,
            ref1: p.ref1,
            dst_alpha: p.dst_alpha,
            blend_mode: p.blend_mode,
            src_factor: p.src_factor,
            dst_factor: p.dst_factor,
            logic_op: p.logic_op,
            z_compare: p.z_compare,
            alpha_compare0: p.alpha_compare0,
            alpha_op: p.alpha_op,
            alpha_compare1: p.alpha_compare1,
        }
    }
}

impl From<&PyPEDesc> for PEDesc {
    fn from(p: &PyPEDesc) -> Self {
        Self {
            flags: p.flags,
            ref0: p.ref0,
            ref1: p.ref1,
            dst_alpha: p.dst_alpha,
            blend_mode: p.blend_mode,
            src_factor: p.src_factor,
            dst_factor: p.dst_factor,
            logic_op: p.logic_op,
            z_compare: p.z_compare,
            alpha_compare0: p.alpha_compare0,
            alpha_op: p.alpha_op,
            alpha_compare1: p.alpha_compare1,
        }
    }
}

/// Material Object (`HSD_MObjDesc`).
#[pyclass(frozen, from_py_object, name = "MObj")]
#[derive(Clone, Debug)]
pub struct PyMObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Render flags.
    #[pyo3(get)]
    pub render_flags: u32,
    /// First `TObj` offset.
    #[pyo3(get)]
    pub tobj_ptr: Option<u32>,
    /// `Material` offset.
    #[pyo3(get)]
    pub material_ptr: Option<u32>,
    /// `PEDesc` offset.
    #[pyo3(get)]
    pub pe_desc_ptr: Option<u32>,
    /// Parsed `Material` if present.
    #[pyo3(get)]
    pub material: Option<PyMaterial>,
    /// Parsed `PEDesc` if present.
    #[pyo3(get)]
    pub pe_desc: Option<PyPEDesc>,
}

impl From<MObj> for PyMObj {
    fn from(m: MObj) -> Self {
        Self {
            offset: m.offset,
            render_flags: m.render_flags,
            tobj_ptr: m.tobj_ptr,
            material_ptr: m.material_ptr,
            pe_desc_ptr: m.pe_desc_ptr,
            material: m.material.map(Into::into),
            pe_desc: m.pe_desc.map(Into::into),
        }
    }
}

/// Image descriptor (`HSD_ImageDesc`).
#[pyclass(frozen, from_py_object, name = "ImageDesc")]
#[derive(Clone, Debug)]
pub struct PyImageDesc {
    /// Texel buffer data-section offset.
    #[pyo3(get)]
    pub data_ptr: Option<u32>,
    /// Image width in texels.
    #[pyo3(get)]
    pub width: u16,
    /// Image height in texels.
    #[pyo3(get)]
    pub height: u16,
    /// Mipmap flag.
    #[pyo3(get)]
    pub mipmap: u32,
    /// Minimum LOD.
    #[pyo3(get)]
    pub min_lod: f32,
    /// Maximum LOD.
    #[pyo3(get)]
    pub max_lod: f32,
    inner: ImageDesc,
}

#[pymethods]
impl PyImageDesc {
    /// `TextureFormat` enum value (falls back to raw `int` for unknown GX format codes).
    #[getter]
    fn format<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        if let Some(fmt) = PyTextureFormat::try_from_u32(self.inner.format) {
            fmt.into_pyobject(py).map(Bound::into_any)
        } else {
            self.inner
                .format
                .into_pyobject(py)
                .map(Bound::into_any)
                .map_err(Into::into)
        }
    }

    /// Short GX texture format name (e.g. `"CMP"`, `"RGBA8"`, `"CI8"`).
    #[getter]
    fn format_name(&self) -> &'static str {
        self.inner.format_name()
    }
}

impl From<ImageDesc> for PyImageDesc {
    fn from(inner: ImageDesc) -> Self {
        Self {
            data_ptr: inner.data_ptr,
            width: inner.width,
            height: inner.height,
            mipmap: inner.mipmap,
            min_lod: inner.min_lod,
            max_lod: inner.max_lod,
            inner,
        }
    }
}

/// Palette descriptor (`HSD_TlutDesc`).
#[pyclass(frozen, from_py_object, name = "TlutDesc")]
#[derive(Clone, Debug)]
pub struct PyTlutDesc {
    /// Palette buffer data-section offset.
    #[pyo3(get)]
    pub data_ptr: Option<u32>,
    /// Number of palette entries.
    #[pyo3(get)]
    pub color_count: u16,
    inner: TlutDesc,
}

#[pymethods]
impl PyTlutDesc {
    /// `PaletteFormat` enum value (falls back to raw `int` for unknown GX format codes).
    #[getter]
    fn format<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        if let Some(fmt) = PyPaletteFormat::try_from_u32(self.inner.format) {
            fmt.into_pyobject(py).map(Bound::into_any)
        } else {
            self.inner
                .format
                .into_pyobject(py)
                .map(Bound::into_any)
                .map_err(Into::into)
        }
    }
}

impl From<TlutDesc> for PyTlutDesc {
    fn from(inner: TlutDesc) -> Self {
        Self {
            data_ptr: inner.data_ptr,
            color_count: inner.color_count,
            inner,
        }
    }
}

/// Per-texture custom TEV stage descriptor (`HSD_TObjTevDesc`, `0x20` bytes).
#[pyclass(from_py_object, name = "TObjTevDesc")]
#[derive(Clone, Copy, Debug)]
pub struct PyTObjTevDesc {
    /// Color TEV op (`+0x00`).
    #[pyo3(get, set)]
    pub color_op: u8,
    /// Alpha TEV op (`+0x01`).
    #[pyo3(get, set)]
    pub alpha_op: u8,
    /// Color TEV bias (`+0x02`).
    #[pyo3(get, set)]
    pub color_bias: u8,
    /// Alpha TEV bias (`+0x03`).
    #[pyo3(get, set)]
    pub alpha_bias: u8,
    /// Color TEV scale (`+0x04`).
    #[pyo3(get, set)]
    pub color_scale: u8,
    /// Alpha TEV scale (`+0x05`).
    #[pyo3(get, set)]
    pub alpha_scale: u8,
    /// Color TEV clamp (`+0x06`).
    #[pyo3(get, set)]
    pub color_clamp: u8,
    /// Alpha TEV clamp (`+0x07`).
    #[pyo3(get, set)]
    pub alpha_clamp: u8,
    /// Color TEV inputs `(a, b, c, d)`.
    #[pyo3(get, set)]
    pub color_inputs: (u8, u8, u8, u8),
    /// Alpha TEV inputs `(a, b, c, d)`.
    #[pyo3(get, set)]
    pub alpha_inputs: (u8, u8, u8, u8),
    /// Konst RGBA.
    #[pyo3(get, set)]
    pub konst: (u8, u8, u8, u8),
    /// TEV0 RGBA.
    #[pyo3(get, set)]
    pub tev0: (u8, u8, u8, u8),
    /// TEV1 RGBA.
    #[pyo3(get, set)]
    pub tev1: (u8, u8, u8, u8),
    /// Active bitmask.
    #[pyo3(get, set)]
    pub active: u32,
}

#[pymethods]
impl PyTObjTevDesc {
    #[new]
    #[pyo3(signature = (color_op=0, alpha_op=0, color_bias=0, alpha_bias=0, color_scale=0, alpha_scale=0, color_clamp=1, alpha_clamp=1, color_inputs=(15, 15, 15, 15), alpha_inputs=(7, 7, 7, 7), konst=(0, 0, 0, 0), tev0=(0, 0, 0, 0), tev1=(0, 0, 0, 0), active=0))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        color_op: u8,
        alpha_op: u8,
        color_bias: u8,
        alpha_bias: u8,
        color_scale: u8,
        alpha_scale: u8,
        color_clamp: u8,
        alpha_clamp: u8,
        color_inputs: (u8, u8, u8, u8),
        alpha_inputs: (u8, u8, u8, u8),
        konst: (u8, u8, u8, u8),
        tev0: (u8, u8, u8, u8),
        tev1: (u8, u8, u8, u8),
        active: u32,
    ) -> Self {
        Self {
            color_op,
            alpha_op,
            color_bias,
            alpha_bias,
            color_scale,
            alpha_scale,
            color_clamp,
            alpha_clamp,
            color_inputs,
            alpha_inputs,
            konst,
            tev0,
            tev1,
            active,
        }
    }
}

impl From<TObjTevDesc> for PyTObjTevDesc {
    fn from(t: TObjTevDesc) -> Self {
        Self {
            color_op: t.color_op,
            alpha_op: t.alpha_op,
            color_bias: t.color_bias,
            alpha_bias: t.alpha_bias,
            color_scale: t.color_scale,
            alpha_scale: t.alpha_scale,
            color_clamp: t.color_clamp,
            alpha_clamp: t.alpha_clamp,
            color_inputs: (
                t.color_inputs[0],
                t.color_inputs[1],
                t.color_inputs[2],
                t.color_inputs[3],
            ),
            alpha_inputs: (
                t.alpha_inputs[0],
                t.alpha_inputs[1],
                t.alpha_inputs[2],
                t.alpha_inputs[3],
            ),
            konst: (t.konst[0], t.konst[1], t.konst[2], t.konst[3]),
            tev0: (t.tev0[0], t.tev0[1], t.tev0[2], t.tev0[3]),
            tev1: (t.tev1[0], t.tev1[1], t.tev1[2], t.tev1[3]),
            active: t.active,
        }
    }
}

impl From<&PyTObjTevDesc> for TObjTevDesc {
    fn from(t: &PyTObjTevDesc) -> Self {
        Self {
            color_op: t.color_op,
            alpha_op: t.alpha_op,
            color_bias: t.color_bias,
            alpha_bias: t.alpha_bias,
            color_scale: t.color_scale,
            alpha_scale: t.alpha_scale,
            color_clamp: t.color_clamp,
            alpha_clamp: t.alpha_clamp,
            color_inputs: [t.color_inputs.0, t.color_inputs.1, t.color_inputs.2, t.color_inputs.3],
            alpha_inputs: [t.alpha_inputs.0, t.alpha_inputs.1, t.alpha_inputs.2, t.alpha_inputs.3],
            konst: [t.konst.0, t.konst.1, t.konst.2, t.konst.3],
            tev0: [t.tev0.0, t.tev0.1, t.tev0.2, t.tev0.3],
            tev1: [t.tev1.0, t.tev1.1, t.tev1.2, t.tev1.3],
            active: t.active,
        }
    }
}

/// Texture Object (`HSD_TObjDesc`).
#[pyclass(frozen, from_py_object, name = "TObj")]
#[derive(Clone, Debug)]
pub struct PyTObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `TObj` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// GX texture map ID.
    #[pyo3(get)]
    pub tex_map_id: u32,
    /// GX texgen source.
    #[pyo3(get)]
    pub tex_gen_src: u32,
    /// UV rotation.
    #[pyo3(get)]
    pub rotation: (f32, f32, f32),
    /// UV scale.
    #[pyo3(get)]
    pub scale: (f32, f32, f32),
    /// UV translation.
    #[pyo3(get)]
    pub translation: (f32, f32, f32),
    /// S wrap mode.
    #[pyo3(get)]
    pub wrap_s: u32,
    /// T wrap mode.
    #[pyo3(get)]
    pub wrap_t: u32,
    /// S-axis repeat count.
    #[pyo3(get)]
    pub repeat_s: u8,
    /// T-axis repeat count.
    #[pyo3(get)]
    pub repeat_t: u8,
    /// Blend/combiner flags.
    #[pyo3(get)]
    pub flags: u32,
    /// Blend factor.
    #[pyo3(get)]
    pub blending: f32,
    /// Magnification filter.
    #[pyo3(get)]
    pub mag_filter: u32,
    /// `ImageDesc` offset.
    #[pyo3(get)]
    pub image_ptr: Option<u32>,
    /// `TlutDesc` offset.
    #[pyo3(get)]
    pub tlut_ptr: Option<u32>,
    /// `TexLODDesc` offset.
    #[pyo3(get)]
    pub lod_ptr: Option<u32>,
    /// `TObjTevDesc` offset.
    #[pyo3(get)]
    pub tev_ptr: Option<u32>,
    /// Parsed `ImageDesc` if present.
    #[pyo3(get)]
    pub image: Option<PyImageDesc>,
    /// Parsed `TlutDesc` if present.
    #[pyo3(get)]
    pub tlut: Option<PyTlutDesc>,
    /// Parsed `TObjTevDesc` if present.
    #[pyo3(get)]
    pub tev_desc: Option<PyTObjTevDesc>,
}

impl From<TObj> for PyTObj {
    fn from(t: TObj) -> Self {
        Self {
            offset: t.offset,
            next_ptr: t.next_ptr,
            tex_map_id: t.tex_map_id,
            tex_gen_src: t.tex_gen_src,
            rotation: (t.rotation[0], t.rotation[1], t.rotation[2]),
            scale: (t.scale[0], t.scale[1], t.scale[2]),
            translation: (t.translation[0], t.translation[1], t.translation[2]),
            wrap_s: t.wrap_s,
            wrap_t: t.wrap_t,
            repeat_s: t.repeat_s,
            repeat_t: t.repeat_t,
            flags: t.flags,
            blending: t.blending,
            mag_filter: t.mag_filter,
            image_ptr: t.image_ptr,
            tlut_ptr: t.tlut_ptr,
            lod_ptr: t.lod_ptr,
            tev_ptr: t.tev_ptr,
            image: t.image.map(Into::into),
            tlut: t.tlut.map(Into::into),
            tev_desc: t.tev_desc.map(Into::into),
        }
    }
}

/// One joint/weight pair in an envelope matrix.
#[pyclass(frozen, from_py_object, name = "EnvelopeWeight")]
#[derive(Clone, Copy, Debug)]
pub struct PyEnvelopeWeight {
    /// Data-section offset of influencing `JObj`.
    #[pyo3(get)]
    pub joint_ptr: u32,
    /// Blend weight.
    #[pyo3(get)]
    pub weight: f32,
}

/// One skinning envelope entry (list of joint weights).
#[pyclass(frozen, from_py_object, name = "EnvelopeEntry")]
#[derive(Clone, Debug)]
pub struct PyEnvelopeEntry {
    /// Data-section offset of this envelope's weight array.
    #[pyo3(get)]
    pub offset: u32,
    /// Joint weights.
    #[pyo3(get)]
    pub weights: Vec<PyEnvelopeWeight>,
}

/// Polygon Object (`HSD_PObjDesc`).
#[pyclass(frozen, from_py_object, name = "PObj")]
#[derive(Clone, Debug)]
pub struct PyPObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `PObj` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// `PObj` flags (type + culling).
    #[pyo3(get)]
    pub flags: u16,
    /// Display list size in 32-byte units.
    #[pyo3(get)]
    pub n_display: u16,
    /// Display list data-section offset.
    #[pyo3(get)]
    pub display_list_offset: Option<u32>,
    /// Union pointer (single joint, shape set, or envelope list).
    #[pyo3(get)]
    pub union_ptr: Option<u32>,
    inner: PObj,
}

impl From<PObj> for PyPObj {
    fn from(inner: PObj) -> Self {
        Self {
            offset: inner.offset,
            next_ptr: inner.next_ptr,
            flags: inner.flags,
            n_display: inner.n_display,
            display_list_offset: inner.display_list_offset,
            union_ptr: inner.union_ptr,
            inner,
        }
    }
}

#[pymethods]
impl PyPObj {
    /// Returns the `PObj` deformation type bits (`0x0000` SKIN, `0x1000` SHAPEANIM, `0x2000` ENVELOPE).
    #[getter]
    fn pobj_type(&self) -> u16 {
        tgg_hsd::hsd::pobj::flags::pobj_type(self.flags)
    }

    /// Parses this `PObj`'s skinning envelope entries (empty if not `ENVELOPE`).
    fn envelopes(&self, dat: &PyDatFile) -> PyResult<Vec<PyEnvelopeEntry>> {
        let envs = self.inner.parse_envelopes(&dat.inner, 64, 512).map_err(to_py_err)?;
        Ok(envs
            .into_iter()
            .map(|e| PyEnvelopeEntry {
                offset: e.offset,
                weights: e
                    .weights
                    .into_iter()
                    .map(|w| PyEnvelopeWeight {
                        joint_ptr: w.joint_ptr,
                        weight: w.weight,
                    })
                    .collect(),
            })
            .collect())
    }
}

/// Decoded and triangulated mesh geometry from a `PObj`.
#[pyclass(frozen, from_py_object, name = "DecodedMesh")]
#[derive(Clone, Debug)]
pub struct PyDecodedMesh {
    /// Vertex positions `[(x, y, z), ...]`.
    #[pyo3(get)]
    pub positions: Vec<(f32, f32, f32)>,
    /// Vertex normals `[(nx, ny, nz), ...]`.
    #[pyo3(get)]
    pub normals: Vec<(f32, f32, f32)>,
    /// Primary texture coordinates (`TEX0`) `[(u, v), ...]`.
    #[pyo3(get)]
    pub tex_coords_0: Vec<(f32, f32)>,
    /// Secondary texture coordinates (`TEX1`) `[(u, v), ...]`.
    #[pyo3(get)]
    pub tex_coords_1: Vec<(f32, f32)>,
    /// Bitmask of populated texture coordinate sets (`1 << set` for `0..=7`).
    #[pyo3(get)]
    pub tex_coord_mask: u8,
    /// Vertex color channel 0 `[(r, g, b, a), ...]` in `0.0..=1.0`.
    #[pyo3(get)]
    pub colors_0: Vec<(f32, f32, f32, f32)>,
    /// `True` when `GX_VA_CLR0` was present on this `PObj`.
    #[pyo3(get)]
    pub has_color0: bool,
    /// Vertex color channel 1 `[(r, g, b, a), ...]` in `0.0..=1.0`.
    #[pyo3(get)]
    pub colors_1: Vec<(f32, f32, f32, f32)>,
    /// `True` when `GX_VA_CLR1` was present on this `PObj`.
    #[pyo3(get)]
    pub has_color1: bool,
    /// Raw GX `PNMTXIDX` values (`0, 3, 6, ...`).
    #[pyo3(get)]
    pub pn_mtx_indices: Vec<u16>,
    /// Logical envelope indices (`pn_mtx_idx // 3`).
    #[pyo3(get)]
    pub envelope_indices: Vec<u16>,
    /// Triangulated face index triples `[(i0, i1, i2), ...]` (GX CW front-face winding).
    #[pyo3(get)]
    pub triangles: Vec<(usize, usize, usize)>,
    all_tex_coords: [Vec<(f32, f32)>; 8],
}

#[pymethods]
impl PyDecodedMesh {
    /// Returns the UV list `[(u, v), ...]` for texture coordinate set `set_index` (`0..=7`).
    fn tex_coords(&self, set_index: usize) -> PyResult<Vec<(f32, f32)>> {
        self.all_tex_coords
            .get(set_index)
            .cloned()
            .ok_or_else(|| PyValueError::new_err("tex_coords set_index must be in 0..=7"))
    }
}

/// One vertex input for [`PyBlockGraph::build_pobj`] and [`PyBlockGraph::build_pobj_chain`].
#[pyclass(from_py_object, name = "MeshVertex")]
#[derive(Clone, Copy, Debug)]
pub struct PyMeshVertex {
    /// Vertex position `(x, y, z)`.
    #[pyo3(get, set)]
    pub position: (f32, f32, f32),
    /// Optional normal `(nx, ny, nz)`.
    #[pyo3(get, set)]
    pub normal: Option<(f32, f32, f32)>,
    /// Optional `TEX0` `(u, v)`.
    #[pyo3(get, set)]
    pub tex0: Option<(f32, f32)>,
    /// Optional `TEX1` `(u, v)`.
    #[pyo3(get, set)]
    pub tex1: Option<(f32, f32)>,
    /// Optional `CLR0` `(r, g, b, a)` in `0..=255`.
    #[pyo3(get, set)]
    pub color0: Option<(u8, u8, u8, u8)>,
    /// Optional `CLR1` `(r, g, b, a)` in `0..=255`.
    #[pyo3(get, set)]
    pub color1: Option<(u8, u8, u8, u8)>,
    /// Envelope index (`0..envelopes.len()`) for enveloped meshes.
    #[pyo3(get, set)]
    pub envelope_index: u8,
    tex_extra: [Option<(f32, f32)>; 6], // TEX2..=TEX7
}

#[pymethods]
impl PyMeshVertex {
    #[new]
    #[pyo3(signature = (position, normal=None, tex0=None, color0=None, envelope_index=0, tex1=None, color1=None, tex_coords=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        position: (f32, f32, f32),
        normal: Option<(f32, f32, f32)>,
        mut tex0: Option<(f32, f32)>,
        color0: Option<(u8, u8, u8, u8)>,
        envelope_index: u8,
        mut tex1: Option<(f32, f32)>,
        color1: Option<(u8, u8, u8, u8)>,
        tex_coords: Option<HashMap<usize, (f32, f32)>>,
    ) -> PyResult<Self> {
        let mut tex_extra = [None; 6];
        if let Some(map) = tex_coords {
            for (set, uv) in map {
                match set {
                    0 => tex0 = Some(uv),
                    1 => tex1 = Some(uv),
                    2..=7 => tex_extra[set - 2] = Some(uv),
                    _ => return Err(PyValueError::new_err("tex_coords key must be in 0..=7")),
                }
            }
        }
        Ok(Self {
            position,
            normal,
            tex0,
            tex1,
            color0,
            color1,
            envelope_index,
            tex_extra,
        })
    }
}

impl From<PyMeshVertex> for MeshVertex {
    fn from(v: PyMeshVertex) -> Self {
        Self {
            position: [v.position.0, v.position.1, v.position.2],
            normal: v.normal.map(|n| [n.0, n.1, n.2]),
            tex0: v.tex0.map(|t| [t.0, t.1]),
            tex_coords_extra: [
                v.tex1.map(|t| [t.0, t.1]),
                v.tex_extra[0].map(|t| [t.0, t.1]),
                v.tex_extra[1].map(|t| [t.0, t.1]),
                v.tex_extra[2].map(|t| [t.0, t.1]),
                v.tex_extra[3].map(|t| [t.0, t.1]),
                v.tex_extra[4].map(|t| [t.0, t.1]),
                v.tex_extra[5].map(|t| [t.0, t.1]),
            ],
            color0: v.color0.map(|c| [c.0, c.1, c.2, c.3]),
            color1: v.color1.map(|c| [c.0, c.1, c.2, c.3]),
            envelope_index: v.envelope_index,
        }
    }
}

/// Camera Object (`HSD_CObjDesc`).
#[pyclass(frozen, from_py_object, name = "CObj")]
#[derive(Clone, Debug)]
pub struct PyCObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Camera flags.
    #[pyo3(get)]
    pub flags: u16,
    /// Projection mode (`"perspective"`, `"frustum"`, or `"ortho"`).
    #[pyo3(get)]
    pub projection_kind: String,
    /// Near clip plane.
    #[pyo3(get)]
    pub near: f32,
    /// Far clip plane.
    #[pyo3(get)]
    pub far: f32,
    /// Eye position `(x, y, z)` if present.
    #[pyo3(get)]
    pub eye_position: Option<(f32, f32, f32)>,
    /// Interest target `(x, y, z)` if present.
    #[pyo3(get)]
    pub interest: Option<(f32, f32, f32)>,
    /// Vertical FOV in degrees (perspective cameras only).
    #[pyo3(get)]
    pub fov: Option<f32>,
    /// Viewport aspect ratio (perspective cameras only).
    #[pyo3(get)]
    pub aspect: Option<f32>,
}

impl From<CObj> for PyCObj {
    fn from(c: CObj) -> Self {
        let (projection_kind, fov, aspect) = match c.projection {
            CameraProjection::Perspective { fov, aspect } => ("perspective".to_string(), Some(fov), Some(aspect)),
            CameraProjection::Frustum { .. } => ("frustum".to_string(), None, None),
            CameraProjection::Ortho { .. } => ("ortho".to_string(), None, None),
        };
        Self {
            offset: c.offset,
            flags: c.flags,
            projection_kind,
            near: c.near,
            far: c.far,
            eye_position: c.eyepos.map(|w| (w.position[0], w.position[1], w.position[2])),
            interest: c.interest.map(|w| (w.position[0], w.position[1], w.position[2])),
            fov,
            aspect,
        }
    }
}

/// Light Object (`HSD_LightDesc`).
#[pyclass(frozen, from_py_object, name = "LObj")]
#[derive(Clone, Debug)]
pub struct PyLObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Light flags.
    #[pyo3(get)]
    pub flags: u16,
    /// Light RGBA color.
    #[pyo3(get)]
    pub color: (u8, u8, u8, u8),
    /// Light position `(x, y, z)` if present.
    #[pyo3(get)]
    pub position: Option<(f32, f32, f32)>,
    /// Light interest target `(x, y, z)` if present.
    #[pyo3(get)]
    pub interest: Option<(f32, f32, f32)>,
}

impl From<LObj> for PyLObj {
    fn from(l: LObj) -> Self {
        Self {
            offset: l.offset,
            flags: l.flags,
            color: (l.color[0], l.color[1], l.color[2], l.color[3]),
            position: l.position.map(|w| (w.position[0], w.position[1], w.position[2])),
            interest: l.interest.map(|w| (w.position[0], w.position[1], w.position[2])),
        }
    }
}

/// Fog descriptor (`HSD_FogDesc`).
#[pyclass(frozen, from_py_object, name = "FogDesc")]
#[derive(Clone, Debug)]
pub struct PyFogDesc {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// GX fog type.
    #[pyo3(get)]
    pub fog_type: u32,
    /// Start distance.
    #[pyo3(get)]
    pub start: f32,
    /// End distance.
    #[pyo3(get)]
    pub end: f32,
    /// Fog RGBA color.
    #[pyo3(get)]
    pub color: (u8, u8, u8, u8),
}

impl From<FogDesc> for PyFogDesc {
    fn from(f: FogDesc) -> Self {
        Self {
            offset: f.offset,
            fog_type: f.fog_type,
            start: f.start,
            end: f.end,
            color: (f.color[0], f.color[1], f.color[2], f.color[3]),
        }
    }
}

/// Top-level scene descriptor (`SceneDesc`).
#[pyclass(frozen, from_py_object, name = "SceneDesc")]
#[derive(Clone, Debug)]
pub struct PySceneDesc {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Models pointer table offset.
    #[pyo3(get)]
    pub models_ptr: Option<u32>,
    /// Cameras pointer table offset.
    #[pyo3(get)]
    pub cameras_ptr: Option<u32>,
    /// Lights pointer table offset.
    #[pyo3(get)]
    pub lights_ptr: Option<u32>,
    /// Fog descriptor offset.
    #[pyo3(get)]
    pub fogs_ptr: Option<u32>,
}

impl From<SceneDesc> for PySceneDesc {
    fn from(s: SceneDesc) -> Self {
        Self {
            offset: s.offset,
            models_ptr: s.models_ptr,
            cameras_ptr: s.cameras_ptr,
            lights_ptr: s.lights_ptr,
            fogs_ptr: s.fogs_ptr,
        }
    }
}

/// One decoded or authored `FObj` keyframe.
#[pyclass(from_py_object, name = "Keyframe")]
#[derive(Clone, Copy, Debug)]
pub struct PyKeyframe {
    /// Frame time.
    #[pyo3(get, set)]
    pub frame: f32,
    /// Keyframe scalar value.
    #[pyo3(get, set)]
    pub value: f32,
    /// Tangent slope (`dvalue / dframe`).
    #[pyo3(get, set)]
    pub slope: f32,
    /// Interpolation mode into next key.
    #[pyo3(get, set)]
    pub interpolation: PyInterpolation,
}

#[pymethods]
impl PyKeyframe {
    #[new]
    #[pyo3(signature = (frame, value, slope=0.0, interpolation=PyInterpolation::Linear))]
    fn new(frame: f32, value: f32, slope: f32, interpolation: PyInterpolation) -> Self {
        Self {
            frame,
            value,
            slope,
            interpolation,
        }
    }
}

impl From<Keyframe> for PyKeyframe {
    fn from(k: Keyframe) -> Self {
        Self {
            frame: k.frame,
            value: k.value,
            slope: k.slope,
            interpolation: k.interpolation.into(),
        }
    }
}

impl From<&PyKeyframe> for Keyframe {
    fn from(k: &PyKeyframe) -> Self {
        Self {
            frame: k.frame,
            value: k.value,
            slope: k.slope,
            interpolation: k.interpolation.into(),
        }
    }
}

/// Result of encoding keyframes into a packed `HSD_FObj` byte stream.
#[pyclass(frozen, from_py_object, name = "EncodedFObj")]
#[derive(Clone, Debug)]
pub struct PyEncodedFObj {
    /// Quantization descriptor byte for values.
    #[pyo3(get)]
    pub frac_value: u8,
    /// Quantization descriptor byte for slopes.
    #[pyo3(get)]
    pub frac_slope: u8,
    data: Vec<u8>,
}

#[pymethods]
impl PyEncodedFObj {
    /// Packed `FObj` byte stream.
    #[getter]
    fn data<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.data)
    }
}

/// Decodes a packed `HSD_FObj` byte stream into [`PyKeyframe`]s.
#[pyfunction]
#[pyo3(signature = (data, frac_value, frac_slope, start_frame=0.0))]
fn decode_keyframes(data: &[u8], frac_value: u8, frac_slope: u8, start_frame: f32) -> PyResult<Vec<PyKeyframe>> {
    let keys = rust_decode_keyframes(data, frac_value, frac_slope, start_frame).map_err(to_py_err)?;
    Ok(keys.into_iter().map(Into::into).collect())
}

/// Encodes [`PyKeyframe`]s into an auto-quantized packed `HSD_FObj` stream.
#[pyfunction]
#[pyo3(signature = (keyframes, tolerance=1e-4))]
fn encode_keyframes(keyframes: Vec<PyKeyframe>, tolerance: f32) -> PyEncodedFObj {
    let rust_keys: Vec<Keyframe> = keyframes.iter().map(Into::into).collect();
    let enc = rust_encode_keyframes(&rust_keys, tolerance);
    PyEncodedFObj {
        frac_value: enc.frac_value,
        frac_slope: enc.frac_slope,
        data: enc.data,
    }
}

/// Evaluates an `FObj` keyframe track at `frame` using cubic Hermite interpolation.
#[pyfunction]
fn evaluate_track(keyframes: Vec<PyKeyframe>, frame: f32) -> Option<f32> {
    let rust_keys: Vec<Keyframe> = keyframes.iter().map(Into::into).collect();
    rust_evaluate_track(&rust_keys, frame)
}

/// Animation Object (`HSD_AObjDesc`).
#[pyclass(frozen, from_py_object, name = "AObj")]
#[derive(Clone, Debug)]
pub struct PyAObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Animation flags.
    #[pyo3(get)]
    pub flags: u32,
    /// End frame.
    #[pyo3(get)]
    pub end_frame: f32,
    /// First `FObj` offset.
    #[pyo3(get)]
    pub fobj_ptr: Option<u32>,
}

impl From<AObj> for PyAObj {
    fn from(a: AObj) -> Self {
        Self {
            offset: a.offset,
            flags: a.flags,
            end_frame: a.end_frame,
            fobj_ptr: a.fobj_ptr,
        }
    }
}

/// Function Object (`HSD_FObjDesc`).
#[pyclass(frozen, from_py_object, name = "FObj")]
#[derive(Clone, Debug)]
pub struct PyFObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `FObj` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Packed stream byte length.
    #[pyo3(get)]
    pub data_length: u32,
    /// Start frame.
    #[pyo3(get)]
    pub start_frame: f32,
    /// Target track ID.
    #[pyo3(get)]
    pub track_type: u8,
    /// Value quantization byte.
    #[pyo3(get)]
    pub frac_value: u8,
    /// Slope quantization byte.
    #[pyo3(get)]
    pub frac_slope: u8,
    /// Packed keyframe stream data-section offset.
    #[pyo3(get)]
    pub packed_data_ptr: Option<u32>,
    inner: FObj,
}

impl From<FObj> for PyFObj {
    fn from(inner: FObj) -> Self {
        Self {
            offset: inner.offset,
            next_ptr: inner.next_ptr,
            data_length: inner.data_length,
            start_frame: inner.start_frame,
            track_type: inner.track_type,
            frac_value: inner.frac_value,
            frac_slope: inner.frac_slope,
            packed_data_ptr: inner.packed_data_ptr,
            inner,
        }
    }
}

#[pymethods]
impl PyFObj {
    /// Decodes this `FObj`'s keyframes from `dat`.
    fn decode_keyframes(&self, dat: &PyDatFile) -> PyResult<Vec<PyKeyframe>> {
        let keys = self.inner.decode_keyframes(&dat.inner).map_err(to_py_err)?;
        Ok(keys.into_iter().map(Into::into).collect())
    }
}

/// One track inside a [`PyFigaTree`].
#[pyclass(frozen, from_py_object, name = "FigaTrack")]
#[derive(Clone, Debug)]
pub struct PyFigaTrack {
    /// Owning joint index in DFS preorder.
    #[pyo3(get)]
    pub node_index: usize,
    /// Byte length of packed keyframe stream.
    #[pyo3(get)]
    pub length: u16,
    /// Start frame.
    #[pyo3(get)]
    pub start_frame: u16,
    /// Track ID (`HSD_A_J_*`).
    #[pyo3(get)]
    pub track_type: u8,
    /// Value quantization byte.
    #[pyo3(get)]
    pub frac_value: u8,
    /// Slope quantization byte.
    #[pyo3(get)]
    pub frac_slope: u8,
    inner: tgg_hsd::hsd::FigaTrack,
}

#[pymethods]
impl PyFigaTrack {
    /// Decodes this track's keyframes from `dat`.
    fn decode_keyframes(&self, dat: &PyDatFile) -> PyResult<Vec<PyKeyframe>> {
        let keys = self.inner.decode_keyframes(&dat.inner).map_err(to_py_err)?;
        Ok(keys.into_iter().map(Into::into).collect())
    }
}

/// Joint animation tree node (`HSD_AnimJoint`).
#[pyclass(frozen, from_py_object, name = "AnimJoint")]
#[derive(Clone, Copy, Debug)]
pub struct PyAnimJoint {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// First child `AnimJoint` offset.
    #[pyo3(get)]
    pub child_ptr: Option<u32>,
    /// Next sibling `AnimJoint` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Optional `AObj` offset.
    #[pyo3(get)]
    pub aobj_ptr: Option<u32>,
    /// Optional `RObjAnimJoint` offset.
    #[pyo3(get)]
    pub robj_anim_ptr: Option<u32>,
    /// Joint animation flags.
    #[pyo3(get)]
    pub flags: u32,
}

impl From<AnimJoint> for PyAnimJoint {
    fn from(a: AnimJoint) -> Self {
        Self {
            offset: a.offset,
            child_ptr: a.child_ptr,
            next_ptr: a.next_ptr,
            aobj_ptr: a.aobj_ptr,
            robj_anim_ptr: a.robj_anim_ptr,
            flags: a.flags,
        }
    }
}

/// Material animation tree node (`HSD_MatAnimJoint`).
#[pyclass(frozen, from_py_object, name = "MatAnimJoint")]
#[derive(Clone, Copy, Debug)]
pub struct PyMatAnimJoint {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// First child `MatAnimJoint` offset.
    #[pyo3(get)]
    pub child_ptr: Option<u32>,
    /// Next sibling `MatAnimJoint` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Head of the `MatAnim` list.
    #[pyo3(get)]
    pub mat_anim_ptr: Option<u32>,
}

impl From<MatAnimJoint> for PyMatAnimJoint {
    fn from(m: MatAnimJoint) -> Self {
        Self {
            offset: m.offset,
            child_ptr: m.child_ptr,
            next_ptr: m.next_ptr,
            mat_anim_ptr: m.mat_anim_ptr,
        }
    }
}

/// Material animation entry (`HSD_MatAnim`).
#[pyclass(frozen, from_py_object, name = "MatAnim")]
#[derive(Clone, Copy, Debug)]
pub struct PyMatAnim {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `MatAnim` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Optional material `AObj` offset.
    #[pyo3(get)]
    pub aobj_ptr: Option<u32>,
    /// Head of the `TexAnim` list.
    #[pyo3(get)]
    pub tex_anim_ptr: Option<u32>,
    /// Optional render animation offset.
    #[pyo3(get)]
    pub render_anim_ptr: Option<u32>,
}

impl From<MatAnim> for PyMatAnim {
    fn from(m: MatAnim) -> Self {
        Self {
            offset: m.offset,
            next_ptr: m.next_ptr,
            aobj_ptr: m.aobj_ptr,
            tex_anim_ptr: m.tex_anim_ptr,
            render_anim_ptr: m.render_anim_ptr,
        }
    }
}

/// Texture animation entry (`HSD_TexAnim`).
#[pyclass(frozen, from_py_object, name = "TexAnim")]
#[derive(Clone, Copy, Debug)]
pub struct PyTexAnim {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `TexAnim` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Target `GXTexMapID`.
    #[pyo3(get)]
    pub texture_map_id: u32,
    /// Optional texture `AObj` offset.
    #[pyo3(get)]
    pub aobj_ptr: Option<u32>,
    /// Pointer to `image_count` `ImageDesc*` pointers.
    #[pyo3(get)]
    pub image_table_ptr: Option<u32>,
    /// Pointer to `tlut_count` `TlutDesc*` pointers.
    #[pyo3(get)]
    pub tlut_table_ptr: Option<u32>,
    /// Number of entries in `image_table_ptr`.
    #[pyo3(get)]
    pub image_count: u16,
    /// Number of entries in `tlut_table_ptr`.
    #[pyo3(get)]
    pub tlut_count: u16,
}

impl From<TexAnim> for PyTexAnim {
    fn from(t: TexAnim) -> Self {
        Self {
            offset: t.offset,
            next_ptr: t.next_ptr,
            texture_map_id: t.texture_map_id,
            aobj_ptr: t.aobj_ptr,
            image_table_ptr: t.image_table_ptr,
            tlut_table_ptr: t.tlut_table_ptr,
            image_count: t.image_count,
            tlut_count: t.tlut_count,
        }
    }
}

/// Shape animation joint tree node (`HSD_ShapeAnimJoint`).
#[pyclass(frozen, from_py_object, name = "ShapeAnimJoint")]
#[derive(Clone, Copy, Debug)]
pub struct PyShapeAnimJoint {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// First child `ShapeAnimJoint` offset.
    #[pyo3(get)]
    pub child_ptr: Option<u32>,
    /// Next sibling `ShapeAnimJoint` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Head of the `ShapeAnimDObj` list.
    #[pyo3(get)]
    pub shape_anim_dobj_ptr: Option<u32>,
}

impl From<ShapeAnimJoint> for PyShapeAnimJoint {
    fn from(s: ShapeAnimJoint) -> Self {
        Self {
            offset: s.offset,
            child_ptr: s.child_ptr,
            next_ptr: s.next_ptr,
            shape_anim_dobj_ptr: s.shape_anim_dobj_ptr,
        }
    }
}

/// Per-DObj shape animation link (`HSD_ShapeAnimDObj`).
#[pyclass(frozen, from_py_object, name = "ShapeAnimDObj")]
#[derive(Clone, Copy, Debug)]
pub struct PyShapeAnimDObj {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `ShapeAnimDObj` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Head of the `ShapeAnim` list.
    #[pyo3(get)]
    pub shape_anim_ptr: Option<u32>,
}

impl From<ShapeAnimDObj> for PyShapeAnimDObj {
    fn from(s: ShapeAnimDObj) -> Self {
        Self {
            offset: s.offset,
            next_ptr: s.next_ptr,
            shape_anim_ptr: s.shape_anim_ptr,
        }
    }
}

/// Per-PObj shape animation node (`HSD_ShapeAnim`).
#[pyclass(frozen, from_py_object, name = "ShapeAnim")]
#[derive(Clone, Copy, Debug)]
pub struct PyShapeAnim {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Next sibling `ShapeAnim` offset.
    #[pyo3(get)]
    pub next_ptr: Option<u32>,
    /// Optional `AObj` offset.
    #[pyo3(get)]
    pub aobj_ptr: Option<u32>,
}

impl From<ShapeAnim> for PyShapeAnim {
    fn from(s: ShapeAnim) -> Self {
        Self {
            offset: s.offset,
            next_ptr: s.next_ptr,
            aobj_ptr: s.aobj_ptr,
        }
    }
}

/// Flattened joint animation tree (`HSD_FigaTree`).
#[pyclass(frozen, from_py_object, name = "FigaTree")]
#[derive(Clone, Debug)]
pub struct PyFigaTree {
    /// Data-section offset.
    #[pyo3(get)]
    pub offset: u32,
    /// Tree type.
    #[pyo3(get)]
    pub tree_type: u32,
    /// Tree flags.
    #[pyo3(get)]
    pub flags: u32,
    /// End frame.
    #[pyo3(get)]
    pub end_frame: f32,
    /// Track count per DFS joint node.
    #[pyo3(get)]
    pub track_counts: Vec<u8>,
    /// All tracks across all nodes.
    #[pyo3(get)]
    pub tracks: Vec<PyFigaTrack>,
}

impl From<FigaTree> for PyFigaTree {
    fn from(t: FigaTree) -> Self {
        Self {
            offset: t.offset,
            tree_type: t.tree_type,
            flags: t.flags,
            end_frame: t.end_frame,
            track_counts: t.track_counts,
            tracks: t
                .tracks
                .into_iter()
                .map(|tr| PyFigaTrack {
                    node_index: tr.node_index,
                    length: tr.length,
                    start_frame: tr.start_frame,
                    track_type: tr.track_type,
                    frac_value: tr.frac_value,
                    frac_slope: tr.frac_slope,
                    inner: tr,
                })
                .collect(),
        }
    }
}

/// Particle texture graphic bank (`map_texg` / `EffectDataTable::tex_bank`).
#[pyclass(name = "TexGraphicBank")]
pub struct PyTexGraphicBank {
    inner: TexGraphicBank,
}

#[pymethods]
impl PyTexGraphicBank {
    /// Parses a `TexGraphicBank` from raw bytes.
    #[staticmethod]
    fn parse(data: &[u8]) -> PyResult<Self> {
        Ok(Self {
            inner: TexGraphicBank::parse(data).map_err(to_py_err)?,
        })
    }

    /// Number of slots in the bank (including null slots).
    #[getter]
    fn group_count(&self) -> usize {
        self.inner.groups.len()
    }

    /// Returns `(width, height, format, frame_count)` for group `index`, or `None` if null.
    fn group_info(&self, index: usize) -> PyResult<Option<(u16, u16, u32, usize)>> {
        let slot = self
            .inner
            .groups
            .get(index)
            .ok_or_else(|| PyValueError::new_err("group index out of bounds"))?;
        Ok(slot
            .as_ref()
            .map(|g| (g.width, g.height, g.format.to_gx(), g.images.len())))
    }

    /// Decodes frame `frame_index` of group `group_index` to RGBA8 bytes.
    fn decode_frame<'py>(
        &self,
        py: Python<'py>,
        group_index: usize,
        frame_index: usize,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let group = self
            .inner
            .groups
            .get(group_index)
            .and_then(Option::as_ref)
            .ok_or_else(|| PyValueError::new_err("invalid or null texture group"))?;
        let rgba = group.decode_rgba(frame_index).map_err(to_py_err)?;
        Ok(PyBytes::new(py, &rgba))
    }

    /// Replaces frame `frame_index` of group `group_index` with RGBA8 bytes.
    fn replace_frame(&mut self, group_index: usize, frame_index: usize, rgba: &[u8]) -> PyResult<()> {
        let group = self
            .inner
            .groups
            .get_mut(group_index)
            .and_then(Option::as_mut)
            .ok_or_else(|| PyValueError::new_err("invalid or null texture group"))?;
        group.replace_frame_rgba(frame_index, rgba).map_err(to_py_err)
    }

    /// Serializes the bank back to bytes.
    fn to_bytes<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.inner.to_bytes())
    }
}

/// Fighter Animation Archive (`PlXxAJ.dat`) bank scanner and rebuilder.
#[pyclass(name = "FighterAjBank")]
pub struct PyFighterAjBank {
    inner: FighterAjBank,
}

#[pymethods]
impl PyFighterAjBank {
    /// Parses a `PlXxAJ.dat` bank from raw bytes.
    #[staticmethod]
    fn parse(data: &[u8]) -> PyResult<Self> {
        Ok(Self {
            inner: FighterAjBank::parse(data).map_err(to_py_err)?,
        })
    }

    /// Returns all entry symbol names in bank order.
    #[getter]
    fn symbols(&self) -> Vec<String> {
        self.inner.entries.iter().map(|e| e.symbol.clone()).collect()
    }

    /// Number of embedded animation DAT entries.
    fn __len__(&self) -> usize {
        self.inner.entries.len()
    }

    /// Returns raw `.dat` bytes for `symbol`, or `None` if absent.
    fn get_bytes<'py>(&self, py: Python<'py>, symbol: &str) -> Option<Bound<'py, PyBytes>> {
        self.inner.get(symbol).map(|e| PyBytes::new(py, &e.data))
    }

    /// Parses the embedded [`PyDatFile`] for `symbol`, or `None` if absent.
    fn parse_dat(&self, symbol: &str) -> PyResult<Option<PyDatFile>> {
        match self.inner.parse_dat(symbol) {
            Some(Ok(dat)) => Ok(Some(PyDatFile { inner: dat })),
            Some(Err(e)) => Err(to_py_err(e)),
            None => Ok(None),
        }
    }

    /// Replaces or appends an embedded `.dat` entry by symbol.
    fn set(&mut self, symbol: String, data: &[u8]) {
        self.inner.set(symbol, data.to_vec());
    }

    /// Removes an entry by symbol; returns `True` if removed.
    fn remove(&mut self, symbol: &str) -> bool {
        self.inner.remove(symbol)
    }

    /// Serializes the bank to `(bytes, [(symbol, offset, size), ...])`.
    fn to_bytes<'py>(&self, py: Python<'py>) -> (Bound<'py, PyBytes>, Vec<(String, u32, u32)>) {
        let (bytes, layout) = self.inner.to_bytes();
        let table = layout.into_iter().map(|l| (l.symbol, l.offset, l.size)).collect();
        (PyBytes::new(py, &bytes), table)
    }
}

/// Bounded read-only HAL HSD `.dat` archive parser.
#[pyclass(name = "DatFile")]
pub struct PyDatFile {
    inner: DatFile,
}

#[pymethods]
impl PyDatFile {
    /// Parses a `.dat` archive from raw bytes.
    #[staticmethod]
    fn parse(data: &[u8]) -> PyResult<Self> {
        Ok(Self {
            inner: DatFile::parse(data).map_err(to_py_err)?,
        })
    }

    /// Byte length of the archive's data section.
    #[getter]
    fn data_len(&self) -> usize {
        self.inner.data.len()
    }

    /// Named public roots.
    #[getter]
    fn roots(&self) -> Vec<PyRootNode> {
        self.inner
            .roots
            .iter()
            .map(|r| PyRootNode {
                name: r.name.clone(),
                data_offset: r.data_offset,
                is_extern: false,
            })
            .collect()
    }

    /// Named external symbol roots.
    #[getter]
    fn extern_roots(&self) -> Vec<PyRootNode> {
        self.inner
            .externs
            .iter()
            .map(|r| PyRootNode {
                name: r.name.clone(),
                data_offset: r.data_offset,
                is_extern: true,
            })
            .collect()
    }

    /// Finds a public root by exact name.
    fn root(&self, name: &str) -> Option<PyRootNode> {
        self.inner.roots.iter().find(|r| r.name == name).map(|r| PyRootNode {
            name: r.name.clone(),
            data_offset: r.data_offset,
            is_extern: false,
        })
    }

    /// Reads raw bytes from the data section at `[offset, offset + length)`.
    fn read_bytes<'py>(&self, py: Python<'py>, offset: u32, length: usize) -> PyResult<Bound<'py, PyBytes>> {
        let slice = self
            .inner
            .data_slice(offset, length)
            .ok_or_else(|| PyValueError::new_err("data slice out of bounds"))?;
        Ok(PyBytes::new(py, slice))
    }

    /// Parses a `JObj` at `offset`.
    fn parse_jobj(&self, offset: u32) -> PyResult<PyJObj> {
        Ok(JObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `DObj` at `offset`.
    fn parse_dobj(&self, offset: u32) -> PyResult<PyDObj> {
        Ok(DObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses an `MObj` at `offset`.
    fn parse_mobj(&self, offset: u32) -> PyResult<PyMObj> {
        Ok(MObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `TObj` at `offset`.
    fn parse_tobj(&self, offset: u32) -> PyResult<PyTObj> {
        Ok(TObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `PObj` at `offset`.
    fn parse_pobj(&self, offset: u32) -> PyResult<PyPObj> {
        Ok(PObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `CObj` at `offset`.
    fn parse_cobj(&self, offset: u32) -> PyResult<PyCObj> {
        Ok(CObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses an `LObj` at `offset`.
    fn parse_lobj(&self, offset: u32) -> PyResult<PyLObj> {
        Ok(LObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `FogDesc` at `offset`.
    fn parse_fog(&self, offset: u32) -> PyResult<PyFogDesc> {
        Ok(FogDesc::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `SceneDesc` at `offset`.
    fn parse_scene(&self, offset: u32) -> PyResult<PySceneDesc> {
        Ok(SceneDesc::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses an `AObj` at `offset`.
    fn parse_aobj(&self, offset: u32) -> PyResult<PyAObj> {
        Ok(AObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses an `FObj` at `offset`.
    fn parse_fobj(&self, offset: u32) -> PyResult<PyFObj> {
        Ok(FObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `FigaTree` at `offset`.
    fn parse_figa_tree(&self, offset: u32) -> PyResult<PyFigaTree> {
        Ok(FigaTree::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `PEDesc` at `offset`.
    fn parse_pe_desc(&self, offset: u32) -> PyResult<PyPEDesc> {
        Ok(PEDesc::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `TObjTevDesc` at `offset`.
    fn parse_tobj_tev_desc(&self, offset: u32) -> PyResult<PyTObjTevDesc> {
        Ok(TObjTevDesc::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses an `AnimJoint` at `offset`.
    fn parse_anim_joint(&self, offset: u32) -> PyResult<PyAnimJoint> {
        Ok(AnimJoint::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `MatAnimJoint` at `offset`.
    fn parse_mat_anim_joint(&self, offset: u32) -> PyResult<PyMatAnimJoint> {
        Ok(MatAnimJoint::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `MatAnim` at `offset`.
    fn parse_mat_anim(&self, offset: u32) -> PyResult<PyMatAnim> {
        Ok(MatAnim::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `TexAnim` at `offset`.
    fn parse_tex_anim(&self, offset: u32) -> PyResult<PyTexAnim> {
        Ok(TexAnim::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `ShapeAnimJoint` at `offset`.
    fn parse_shape_anim_joint(&self, offset: u32) -> PyResult<PyShapeAnimJoint> {
        Ok(ShapeAnimJoint::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `ShapeAnimDObj` at `offset`.
    fn parse_shape_anim_dobj(&self, offset: u32) -> PyResult<PyShapeAnimDObj> {
        Ok(ShapeAnimDObj::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Parses a `ShapeAnim` at `offset`.
    fn parse_shape_anim(&self, offset: u32) -> PyResult<PyShapeAnim> {
        Ok(ShapeAnim::parse(&self.inner, offset).map_err(to_py_err)?.into())
    }

    /// Discovers top-level model `JObj` public roots (excluding `*_anim_joint`,
    /// `*_matanim_joint`, and `*_shapeanim_joint`).
    fn model_roots(&self) -> Vec<PyRootNode> {
        find_model_roots(&self.inner)
            .into_iter()
            .map(|(name, data_offset)| PyRootNode {
                name,
                data_offset,
                is_extern: false,
            })
            .collect()
    }

    /// Returns `map_head` model-group root `JObj` offsets, if this archive has `map_head`.
    fn map_head_jobj_offsets(&self) -> PyResult<Vec<u32>> {
        let Some(head) = MapHead::find(&self.inner) else {
            return Ok(Vec::new());
        };
        let groups = head.model_groups().map_err(to_py_err)?;
        let mut out = Vec::new();
        for g in groups {
            if let Some(off) = g.root().map_err(to_py_err)? {
                out.push(off);
            }
        }
        Ok(out)
    }

    /// Decodes an `ImageDesc` (and optional `TlutDesc`) into row-major RGBA8 bytes.
    #[pyo3(signature = (image, tlut=None))]
    fn decode_image<'py>(
        &self,
        py: Python<'py>,
        image: &PyImageDesc,
        tlut: Option<&PyTlutDesc>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let rgba = rust_decode_image(&self.inner, &image.inner, tlut.map(|t| &t.inner)).map_err(to_py_err)?;
        Ok(PyBytes::new(py, &rgba))
    }

    /// Decodes and triangulates a `PObj`'s display list and vertex attributes.
    ///
    /// By default (`keep_degenerate=False`), zero-area `GX_TRIANGLESTRIP` restart-stitching
    /// triangles are stripped. Pass `keep_degenerate=True` to preserve raw triangulated output.
    #[pyo3(signature = (pobj, keep_degenerate=false))]
    fn decode_pobj_mesh(&self, pobj: &PyPObj, keep_degenerate: bool) -> PyResult<PyDecodedMesh> {
        let Some(dl_off) = pobj.inner.display_list_offset else {
            return Ok(PyDecodedMesh {
                positions: Vec::new(),
                normals: Vec::new(),
                tex_coords_0: Vec::new(),
                tex_coords_1: Vec::new(),
                tex_coord_mask: 0,
                colors_0: Vec::new(),
                has_color0: false,
                colors_1: Vec::new(),
                has_color1: false,
                pn_mtx_indices: Vec::new(),
                envelope_indices: Vec::new(),
                triangles: Vec::new(),
                all_tex_coords: std::array::from_fn(|_| Vec::new()),
            });
        };
        let byte_len = usize::from(pobj.inner.n_display) * 32;
        let groups = decode_display_list(&self.inner, dl_off, byte_len, &pobj.inner.attributes).map_err(to_py_err)?;
        let mut decoded = decode_primitives(&self.inner, &pobj.inner.attributes, &groups);
        if !keep_degenerate {
            decoded.strip_degenerate_triangles();
        }
        let n = decoded.vertices.len();
        let mut positions = Vec::with_capacity(n);
        let mut normals = Vec::with_capacity(n);
        let mut all_tex_coords: [Vec<(f32, f32)>; 8] = std::array::from_fn(|_| Vec::with_capacity(n));
        let mut tex_coord_mask = 0u8;
        let mut colors_0 = Vec::with_capacity(n);
        let mut has_color0 = false;
        let mut colors_1 = Vec::with_capacity(n);
        let mut has_color1 = false;
        let mut pn_mtx_indices = Vec::with_capacity(n);
        let mut envelope_indices = Vec::with_capacity(n);
        for v in decoded.vertices {
            positions.push((v.position[0], v.position[1], v.position[2]));
            normals.push((v.normal[0], v.normal[1], v.normal[2]));
            tex_coord_mask |= v.tex_coord_mask;
            for set in 0..8 {
                all_tex_coords[set].push((v.tex_coords[set][0], v.tex_coords[set][1]));
            }
            colors_0.push((v.color0[0], v.color0[1], v.color0[2], v.color0[3]));
            has_color0 |= v.has_color0;
            colors_1.push((v.color1[0], v.color1[1], v.color1[2], v.color1[3]));
            has_color1 |= v.has_color1;
            pn_mtx_indices.push(v.pn_mtx_idx);
            envelope_indices.push(v.pn_mtx_idx / 3);
        }
        let tex_coords_0 = all_tex_coords[0].clone();
        let tex_coords_1 = all_tex_coords[1].clone();
        let triangles = decoded.triangles.into_iter().map(|t| (t[0], t[1], t[2])).collect();
        Ok(PyDecodedMesh {
            positions,
            normals,
            tex_coords_0,
            tex_coords_1,
            tex_coord_mask,
            colors_0,
            has_color0,
            colors_1,
            has_color1,
            pn_mtx_indices,
            envelope_indices,
            triangles,
            all_tex_coords,
        })
    }

    /// Converts this parsed archive into a mutable [`PyBlockGraph`].
    fn to_block_graph(&self) -> PyResult<PyBlockGraph> {
        Ok(PyBlockGraph {
            inner: BlockGraph::from_dat(&self.inner).map_err(to_py_err)?,
        })
    }
}

/// Mutable HSD `.dat` block graph and deterministic relocator.
#[pyclass(name = "BlockGraph")]
pub struct PyBlockGraph {
    inner: BlockGraph,
}

#[pymethods]
impl PyBlockGraph {
    /// Creates a new empty `BlockGraph`.
    #[new]
    fn new() -> Self {
        Self {
            inner: BlockGraph::new(),
        }
    }

    /// Parses raw `.dat` bytes directly into a mutable `BlockGraph`.
    #[staticmethod]
    fn from_bytes(data: &[u8]) -> PyResult<Self> {
        let dat = DatFile::parse(data).map_err(to_py_err)?;
        Ok(Self {
            inner: BlockGraph::from_dat(&dat).map_err(to_py_err)?,
        })
    }

    /// Builds a `BlockGraph` from an already-parsed [`PyDatFile`].
    #[staticmethod]
    fn from_dat(dat: &PyDatFile) -> PyResult<Self> {
        Ok(Self {
            inner: BlockGraph::from_dat(&dat.inner).map_err(to_py_err)?,
        })
    }

    /// Serializes the graph back into a valid relocated `.dat` archive.
    fn to_bytes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let bytes = self.inner.to_bytes().map_err(to_py_err)?;
        Ok(PyBytes::new(py, &bytes))
    }

    /// Number of blocks in the graph.
    #[getter]
    fn block_count(&self) -> usize {
        self.inner.blocks.len()
    }

    /// Public root entries.
    #[getter]
    fn roots(&self) -> Vec<PyRootEntry> {
        self.inner
            .roots
            .iter()
            .map(|r| PyRootEntry {
                name: r.name.clone(),
                block_id: r.block.0,
                offset: r.offset,
            })
            .collect()
    }

    /// Maps an original data-section offset to `(block_id, offset_within_block)`.
    fn locate_original_offset(&self, original_offset: u32) -> Option<(usize, u32)> {
        self.inner
            .locate_original_offset(original_offset)
            .map(|(id, off)| (id.0, off))
    }

    /// Appends a new block with the given bytes and alignment; returns its `block_id`.
    #[pyo3(signature = (data, align=4))]
    fn add_block(&mut self, data: &[u8], align: u32) -> usize {
        self.inner.add_aligned_block(data.to_vec(), align).0
    }

    /// Sets or updates a public root entry.
    #[pyo3(signature = (name, block_id, offset=0))]
    fn set_root(&mut self, name: String, block_id: usize, offset: u32) {
        self.inner.set_root(name, BlockId(block_id), offset);
    }

    /// Sets an ordinary relocation inside `block_id` at `offset` pointing to `(target_block, target_offset)`.
    #[pyo3(signature = (block_id, offset, target_block, target_offset=0))]
    fn set_reloc(&mut self, block_id: usize, offset: u32, target_block: usize, target_offset: u32) -> PyResult<()> {
        let blk = self
            .inner
            .block_mut(BlockId(block_id))
            .ok_or_else(|| PyValueError::new_err("invalid block_id"))?;
        blk.set_reloc(offset, BlockId(target_block), target_offset);
        Ok(())
    }

    /// Removes any ordinary relocation inside `block_id` at `offset` and zeroes its 4-byte slot.
    fn clear_reloc(&mut self, block_id: usize, offset: u32) -> PyResult<bool> {
        if self.inner.block(BlockId(block_id)).is_none() {
            return Err(PyValueError::new_err("invalid block_id"));
        }
        Ok(self.inner.clear_reloc(BlockId(block_id), offset))
    }

    /// Sets or clears the `pin_to_prev` contiguous-layout flag on `block_id`.
    fn set_pin_to_prev(&mut self, block_id: usize, pinned: bool) -> PyResult<()> {
        if !self.inner.set_pin_to_prev(BlockId(block_id), pinned) {
            return Err(PyValueError::new_err("invalid block_id"));
        }
        Ok(())
    }

    /// Opt-in garbage collection of blocks unreachable from roots and extern chains.
    fn gc_unreachable(&mut self) -> usize {
        self.inner.gc_unreachable()
    }

    /// Opt-in exact-byte deduplication of identical newly added leaf data blocks.
    fn deduplicate_buffers(&mut self) -> usize {
        self.inner.deduplicate_buffers()
    }

    /// Updates an `ImageDesc` (`width`, `height`, `format`, `mipmap=0`) and points its `data_ptr` at `texel_block`.
    fn point_image_desc(
        &mut self,
        image_desc_offset: u32,
        width: u16,
        height: u16,
        format: TextureFormatArg,
        texel_block: usize,
    ) -> PyResult<()> {
        rust_point_image_desc(
            &mut self.inner,
            image_desc_offset,
            width,
            height,
            format.resolve()?,
            BlockId(texel_block),
        )
        .map_err(to_py_err)
    }

    /// Replaces an `ImageDesc`'s texel buffer (and optional `TlutDesc`) with newly encoded RGBA8 pixels.
    #[pyo3(signature = (image_desc_offset, rgba, width, height, format, tlut_desc_offset=None, palette_format=None))]
    #[allow(clippy::too_many_arguments)]
    fn replace_image(
        &mut self,
        image_desc_offset: u32,
        rgba: &[u8],
        width: u16,
        height: u16,
        format: TextureFormatArg,
        tlut_desc_offset: Option<u32>,
        palette_format: Option<PaletteFormatArg>,
    ) -> PyResult<usize> {
        let pal = match (tlut_desc_offset, palette_format) {
            (Some(off), Some(fmt)) => ImagePalette::Rebuild {
                tlut_desc_offset: off,
                format: fmt.resolve()?,
                max_colors: None,
            },
            (None, None) => ImagePalette::None,
            _ => {
                return Err(PyValueError::new_err(
                    "tlut_desc_offset and palette_format must both be supplied or both omitted",
                ));
            }
        };
        let res = rust_replace_image(
            &mut self.inner,
            image_desc_offset,
            rgba,
            width,
            height,
            format.resolve()?,
            pal,
        )
        .map_err(to_py_err)?;
        Ok(res.texel_block.0)
    }

    /// Replaces the shared texel buffer of multiple `ImageDesc` descriptors with one newly encoded buffer.
    #[pyo3(signature = (image_desc_offsets, rgba, width, height, format, tlut_desc_offset=None, palette_format=None))]
    #[allow(clippy::too_many_arguments)]
    fn replace_images(
        &mut self,
        image_desc_offsets: Vec<u32>,
        rgba: &[u8],
        width: u16,
        height: u16,
        format: TextureFormatArg,
        tlut_desc_offset: Option<u32>,
        palette_format: Option<PaletteFormatArg>,
    ) -> PyResult<usize> {
        let pal = match (tlut_desc_offset, palette_format) {
            (Some(off), Some(fmt)) => ImagePalette::Rebuild {
                tlut_desc_offset: off,
                format: fmt.resolve()?,
                max_colors: None,
            },
            (None, None) => ImagePalette::None,
            _ => {
                return Err(PyValueError::new_err(
                    "tlut_desc_offset and palette_format must both be supplied or both omitted",
                ));
            }
        };
        let res = rust_replace_images(
            &mut self.inner,
            &image_desc_offsets,
            rgba,
            width,
            height,
            format.resolve()?,
            pal,
        )
        .map_err(to_py_err)?;
        Ok(res.texel_block.0)
    }

    /// Replaces a `TlutDesc`'s palette entries with `colors` (`[(r, g, b, a), ...]`) encoded in `format`.
    fn replace_palette(
        &mut self,
        tlut_desc_offset: u32,
        colors: Vec<(u8, u8, u8, u8)>,
        format: PaletteFormatArg,
    ) -> PyResult<usize> {
        let rgba: Vec<[u8; 4]> = colors.into_iter().map(|(r, g, b, a)| [r, g, b, a]).collect();
        let blk =
            rust_replace_palette(&mut self.inner, tlut_desc_offset, &rgba, format.resolve()?).map_err(to_py_err)?;
        Ok(blk.0)
    }

    /// Replaces a particle texture bank (`map_texg` / `EffectDataTable::tex_bank`) block.
    fn replace_tex_bank(&mut self, tex_bank_offset: u32, bank: &PyTexGraphicBank) -> PyResult<usize> {
        let blk = rust_replace_tex_bank(&mut self.inner, tex_bank_offset, &bank.inner).map_err(to_py_err)?;
        Ok(blk.0)
    }

    /// Updates a `JObj`'s rest transform `(rotation, scale, translation)`.
    fn set_jobj_transform(
        &mut self,
        jobj_offset: u32,
        rotation: (f32, f32, f32),
        scale: (f32, f32, f32),
        translation: (f32, f32, f32),
    ) -> PyResult<()> {
        set_jobj_transform(
            &mut self.inner,
            jobj_offset,
            [rotation.0, rotation.1, rotation.2],
            [scale.0, scale.1, scale.2],
            [translation.0, translation.1, translation.2],
        )
        .map_err(to_py_err)
    }

    /// Sets or clears a `JObj`'s `DObj` pointer (`+0x10`).
    fn set_jobj_dobj(&mut self, jobj_offset: u32, dobj_block: Option<usize>) -> PyResult<()> {
        set_jobj_dobj(&mut self.inner, jobj_offset, dobj_block.map(BlockId)).map_err(to_py_err)
    }

    /// Sets or clears a `DObj`'s `next` pointer (`+0x04`).
    fn set_dobj_next(&mut self, dobj_offset: u32, next_block: Option<usize>) -> PyResult<()> {
        set_dobj_next(&mut self.inner, dobj_offset, next_block.map(BlockId)).map_err(to_py_err)
    }

    /// Sets or clears a `DObj`'s `MObj` pointer (`+0x08`).
    fn set_dobj_mobj(&mut self, dobj_offset: u32, mobj_block: Option<usize>) -> PyResult<()> {
        set_dobj_mobj(&mut self.inner, dobj_offset, mobj_block.map(BlockId)).map_err(to_py_err)
    }

    /// Sets or clears a `DObj`'s `PObj` pointer (`+0x0C`).
    fn set_dobj_pobj(&mut self, dobj_offset: u32, pobj_block: Option<usize>) -> PyResult<()> {
        set_dobj_pobj(&mut self.inner, dobj_offset, pobj_block.map(BlockId)).map_err(to_py_err)
    }

    /// Sets or clears an `MObj`'s `TObj` pointer (`+0x08`).
    fn set_mobj_tobj(&mut self, mobj_offset: u32, tobj_block: Option<usize>) -> PyResult<()> {
        set_mobj_tobj(&mut self.inner, mobj_offset, tobj_block.map(BlockId)).map_err(to_py_err)
    }

    /// Sets or clears a `TObj`'s `next` pointer (`+0x04`).
    fn set_tobj_next(&mut self, tobj_offset: u32, next_block: Option<usize>) -> PyResult<()> {
        set_tobj_next(&mut self.inner, tobj_offset, next_block.map(BlockId)).map_err(to_py_err)
    }

    /// Updates an `HSD_Material`'s colors, alpha, and shininess.
    fn set_material_colors(&mut self, material_offset: u32, material: &PyMaterial) -> PyResult<()> {
        set_material_colors(&mut self.inner, material_offset, &material.into()).map_err(to_py_err)
    }

    /// Appends a new `HSD_Material` block and returns its `block_id`.
    fn add_material(&mut self, material: &PyMaterial) -> usize {
        add_material(&mut self.inner, &material.into()).0
    }

    /// Appends a new `HSD_PEDesc` block and returns its `block_id`.
    fn add_pe_desc(&mut self, pe: &PyPEDesc) -> usize {
        add_pe_desc(&mut self.inner, &pe.into()).0
    }

    /// Appends a new `HSD_TObjTevDesc` block and returns its `block_id`.
    fn add_tobj_tev_desc(&mut self, tev: &PyTObjTevDesc) -> usize {
        add_tobj_tev_desc(&mut self.inner, &tev.into()).0
    }

    /// Appends a new `HSD_ImageDesc` (and optional `HSD_TlutDesc`) and returns `(image_block, tlut_block)`.
    #[pyo3(signature = (rgba, width, height, format, palette_format=None))]
    fn add_image(
        &mut self,
        rgba: &[u8],
        width: u16,
        height: u16,
        format: TextureFormatArg,
        palette_format: Option<PaletteFormatArg>,
    ) -> PyResult<(usize, Option<usize>)> {
        let pal_fmt = palette_format.map(PaletteFormatArg::resolve).transpose()?;
        let (img, tlut) =
            add_image(&mut self.inner, rgba, width, height, format.resolve()?, pal_fmt).map_err(to_py_err)?;
        Ok((img.0, tlut.map(|id| id.0)))
    }

    /// Appends a new `HSD_TObjDesc` block and returns its `block_id`.
    #[pyo3(signature = (tex_map_id, tex_gen_src, wrap_s, wrap_t, flags, blending, image_block=None, tlut_block=None, next_block=None, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0), translation=(0.0, 0.0, 0.0), repeat_s=1, repeat_t=1, mag_filter=1, lod_block=None, tev_block=None))]
    #[allow(clippy::too_many_arguments)]
    fn add_tobj(
        &mut self,
        tex_map_id: u32,
        tex_gen_src: u32,
        wrap_s: u32,
        wrap_t: u32,
        flags: u32,
        blending: f32,
        image_block: Option<usize>,
        tlut_block: Option<usize>,
        next_block: Option<usize>,
        rotation: (f32, f32, f32),
        scale: (f32, f32, f32),
        translation: (f32, f32, f32),
        repeat_s: u8,
        repeat_t: u8,
        mag_filter: u32,
        lod_block: Option<usize>,
        tev_block: Option<usize>,
    ) -> usize {
        add_tobj(
            &mut self.inner,
            &TObjSpec {
                next: next_block.map(BlockId),
                tex_map_id,
                tex_gen_src,
                rotation: [rotation.0, rotation.1, rotation.2],
                scale: [scale.0, scale.1, scale.2],
                translation: [translation.0, translation.1, translation.2],
                wrap_s,
                wrap_t,
                repeat_s,
                repeat_t,
                flags,
                blending,
                mag_filter,
                image: image_block.map(BlockId),
                tlut: tlut_block.map(BlockId),
                lod_desc: lod_block.map(BlockId),
                tev_desc: tev_block.map(BlockId),
            },
        )
        .0
    }

    /// Appends a new `HSD_MObjDesc` block and returns its `block_id`.
    #[pyo3(signature = (render_flags, tobj_block=None, material_block=None, pe_desc_block=None))]
    fn add_mobj(
        &mut self,
        render_flags: u32,
        tobj_block: Option<usize>,
        material_block: Option<usize>,
        pe_desc_block: Option<usize>,
    ) -> usize {
        add_mobj(
            &mut self.inner,
            &MObjSpec {
                render_flags,
                tobj: tobj_block.map(BlockId),
                material: material_block.map(BlockId),
                pe_desc: pe_desc_block.map(BlockId),
            },
        )
        .0
    }

    /// Appends a new `HSD_DObjDesc` block and returns its `block_id`.
    #[pyo3(signature = (mobj_block=None, pobj_block=None, next_block=None))]
    fn add_dobj(&mut self, mobj_block: Option<usize>, pobj_block: Option<usize>, next_block: Option<usize>) -> usize {
        add_dobj(
            &mut self.inner,
            &DObjSpec {
                next: next_block.map(BlockId),
                mobj: mobj_block.map(BlockId),
                pobj: pobj_block.map(BlockId),
            },
        )
        .0
    }

    /// Appends a new `HSD_JObjDesc` block and returns its `block_id`.
    #[pyo3(signature = (flags, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0), translation=(0.0, 0.0, 0.0), child_block=None, next_block=None, dobj_block=None, inverse_bind_block=None, robj_block=None))]
    #[allow(clippy::too_many_arguments)]
    fn add_jobj(
        &mut self,
        flags: u32,
        rotation: (f32, f32, f32),
        scale: (f32, f32, f32),
        translation: (f32, f32, f32),
        child_block: Option<usize>,
        next_block: Option<usize>,
        dobj_block: Option<usize>,
        inverse_bind_block: Option<usize>,
        robj_block: Option<usize>,
    ) -> usize {
        add_jobj(
            &mut self.inner,
            &JObjSpec {
                flags,
                child: child_block.map(BlockId),
                next: next_block.map(BlockId),
                dobj: dobj_block.map(BlockId),
                rotation: [rotation.0, rotation.1, rotation.2],
                scale: [scale.0, scale.1, scale.2],
                translation: [translation.0, translation.1, translation.2],
                inverse_bind: inverse_bind_block.map(BlockId),
                robj: robj_block.map(BlockId),
            },
        )
        .0
    }

    /// Encodes a mesh into 32-byte-aligned GX vertex buffers, display list, envelopes, and `HSD_PObjDesc`.
    ///
    /// `envelopes` is a list of envelopes where each envelope is a list of `(joint_block_id, weight)` pairs
    /// (at most 10 envelopes; use [`build_pobj_chain`] to split meshes with >10 envelopes automatically).
    #[pyo3(signature = (vertices, triangles, envelopes=None, bind_joint=None, cull_flags=0x8000, next_pobj=None, stripify=true))]
    #[allow(clippy::too_many_arguments)]
    fn build_pobj(
        &mut self,
        vertices: Vec<PyMeshVertex>,
        triangles: Vec<(usize, usize, usize)>,
        envelopes: Option<Vec<Vec<(usize, f32)>>>,
        bind_joint: Option<usize>,
        cull_flags: u16,
        next_pobj: Option<usize>,
        stripify: bool,
    ) -> PyResult<usize> {
        let input = MeshInput {
            vertices: vertices.into_iter().map(Into::into).collect(),
            triangles: triangles.into_iter().map(|t| [t.0, t.1, t.2]).collect(),
            envelopes: envelopes
                .unwrap_or_default()
                .into_iter()
                .map(|weights| EnvelopeSpec {
                    weights: weights.into_iter().map(|(b, w)| (BlockId(b), w)).collect(),
                })
                .collect(),
            bind_joint: bind_joint.map(BlockId),
        };
        let opts = PObjBuildOptions {
            cull_flags,
            next_pobj: next_pobj.map(BlockId),
            stripify,
        };
        let id = build_pobj(&mut self.inner, &input, &opts).map_err(to_py_err)?;
        Ok(id.0)
    }

    /// Encodes a mesh into one or more linked `HSD_PObjDesc` blocks, automatically splitting
    /// across linked `PObj`s when `len(envelopes) > 10`. Returns the head `PObj` block ID.
    #[pyo3(signature = (vertices, triangles, envelopes=None, bind_joint=None, cull_flags=0x8000, next_pobj=None, stripify=true))]
    #[allow(clippy::too_many_arguments)]
    fn build_pobj_chain(
        &mut self,
        vertices: Vec<PyMeshVertex>,
        triangles: Vec<(usize, usize, usize)>,
        envelopes: Option<Vec<Vec<(usize, f32)>>>,
        bind_joint: Option<usize>,
        cull_flags: u16,
        next_pobj: Option<usize>,
        stripify: bool,
    ) -> PyResult<usize> {
        let input = MeshInput {
            vertices: vertices.into_iter().map(Into::into).collect(),
            triangles: triangles.into_iter().map(|t| [t.0, t.1, t.2]).collect(),
            envelopes: envelopes
                .unwrap_or_default()
                .into_iter()
                .map(|weights| EnvelopeSpec {
                    weights: weights.into_iter().map(|(b, w)| (BlockId(b), w)).collect(),
                })
                .collect(),
            bind_joint: bind_joint.map(BlockId),
        };
        let opts = PObjBuildOptions {
            cull_flags,
            next_pobj: next_pobj.map(BlockId),
            stripify,
        };
        let id = build_pobj_chain(&mut self.inner, &input, &opts).map_err(to_py_err)?;
        Ok(id.0)
    }

    /// Builds and appends an `HSD_FigaTree` block from per-node lists of `(track_type, start_frame, keyframes)`.
    #[pyo3(signature = (end_frame, node_tracks, tree_type=1, tolerance=1e-4))]
    fn add_figa_tree(
        &mut self,
        end_frame: f32,
        node_tracks: Vec<Vec<(u8, u16, Vec<PyKeyframe>)>>,
        tree_type: u32,
        tolerance: f32,
    ) -> usize {
        let rust_nodes: Vec<Vec<FigaTrackInput>> = node_tracks
            .into_iter()
            .map(|tracks| {
                tracks
                    .into_iter()
                    .map(|(track_type, start_frame, keys)| {
                        let rust_keys: Vec<Keyframe> = keys.iter().map(Into::into).collect();
                        FigaTrackInput {
                            track_type,
                            start_frame,
                            encoded: rust_encode_keyframes(&rust_keys, tolerance),
                        }
                    })
                    .collect()
            })
            .collect();
        add_figa_tree(&mut self.inner, tree_type, end_frame, &rust_nodes).0
    }
}

#[pymodule]
fn _tgg_hsd(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<PyTextureFormat>()?;
    m.add_class::<PyPaletteFormat>()?;
    m.add_class::<PyInterpolation>()?;
    m.add_class::<PySafetyVerdictKind>()?;
    m.add_class::<PySafetyVerdict>()?;
    m.add_class::<PyFingerprintBundle>()?;
    m.add_class::<PyPObjType>()?;
    m.add_class::<PyPObjFlags>()?;
    m.add_class::<PyJObjFlags>()?;
    m.add_class::<PyMObjRenderFlags>()?;
    m.add_class::<PyTObjFlags>()?;
    m.add_class::<PyWrapMode>()?;
    m.add_class::<PyRootNode>()?;
    m.add_class::<PyRootEntry>()?;
    m.add_class::<PyJObj>()?;
    m.add_class::<PyDObj>()?;
    m.add_class::<PyMaterial>()?;
    m.add_class::<PyPEDesc>()?;
    m.add_class::<PyMObj>()?;
    m.add_class::<PyImageDesc>()?;
    m.add_class::<PyTlutDesc>()?;
    m.add_class::<PyTObjTevDesc>()?;
    m.add_class::<PyTObj>()?;
    m.add_class::<PyEnvelopeWeight>()?;
    m.add_class::<PyEnvelopeEntry>()?;
    m.add_class::<PyPObj>()?;
    m.add_class::<PyDecodedMesh>()?;
    m.add_class::<PyMeshVertex>()?;
    m.add_class::<PyCObj>()?;
    m.add_class::<PyLObj>()?;
    m.add_class::<PyFogDesc>()?;
    m.add_class::<PySceneDesc>()?;
    m.add_class::<PyKeyframe>()?;
    m.add_class::<PyEncodedFObj>()?;
    m.add_class::<PyAObj>()?;
    m.add_class::<PyFObj>()?;
    m.add_class::<PyAnimJoint>()?;
    m.add_class::<PyMatAnimJoint>()?;
    m.add_class::<PyMatAnim>()?;
    m.add_class::<PyTexAnim>()?;
    m.add_class::<PyShapeAnimJoint>()?;
    m.add_class::<PyShapeAnimDObj>()?;
    m.add_class::<PyShapeAnim>()?;
    m.add_class::<PyFigaTrack>()?;
    m.add_class::<PyFigaTree>()?;
    m.add_class::<PyTexGraphicBank>()?;
    m.add_class::<PyFighterAjBank>()?;
    m.add_class::<PyDatFile>()?;
    m.add_class::<PyBlockGraph>()?;
    m.add_function(wrap_pyfunction!(check_costume, m)?)?;
    m.add_function(wrap_pyfunction!(check_archive, m)?)?;
    m.add_function(wrap_pyfunction!(decode_keyframes, m)?)?;
    m.add_function(wrap_pyfunction!(encode_keyframes, m)?)?;
    m.add_function(wrap_pyfunction!(evaluate_track, m)?)?;
    Ok(())
}
