//! Scene descriptor (`SceneDesc`, `0x10` bytes) and `DynamicModelDesc` (`0x10` bytes).

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// Maximum entries read from null-terminated scene pointer tables.
pub const MAX_SCENE_ENTRIES: usize = 4096;

/// One animated model entry in a scene (`DynamicModelDesc`, `0x10` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicModelDesc {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Root `JObj` pointer (`+0x00`).
    pub joint_ptr: Option<u32>,
    /// `AnimJoint` pointer (`+0x04`).
    pub anim_joint_ptr: Option<u32>,
    /// `MatAnimJoint` pointer (`+0x08`).
    pub matanim_joint_ptr: Option<u32>,
    /// `ShapeAnimJoint` pointer (`+0x0C`).
    pub shapeanim_joint_ptr: Option<u32>,
}

impl DynamicModelDesc {
    /// Parses a `DynamicModelDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "DynamicModelDesc", offset).require_extent(0x10)?;
        Ok(Self {
            offset,
            joint_ptr: source.pointer("joint", 0x00)?,
            anim_joint_ptr: source.pointer("anim_joint", 0x04)?,
            matanim_joint_ptr: source.pointer("matanim_joint", 0x08)?,
            shapeanim_joint_ptr: source.pointer("shapeanim_joint", 0x0C)?,
        })
    }
}

/// Top-level scene descriptor (`SceneDesc`, `0x10` bytes, e.g. `*_scene_data` roots).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneDesc {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Null-terminated `DynamicModelDesc**` pointer (`+0x00`).
    pub models_ptr: Option<u32>,
    /// Camera descriptor table pointer (`+0x04`).
    pub cameras_ptr: Option<u32>,
    /// Light descriptor table pointer (`+0x08`).
    pub lights_ptr: Option<u32>,
    /// Fog descriptor pointer (`+0x0C`).
    pub fogs_ptr: Option<u32>,
}

impl SceneDesc {
    /// Parses a `SceneDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "SceneDesc", offset).require_extent(0x10)?;
        Ok(Self {
            offset,
            models_ptr: source.pointer("models", 0x00)?,
            cameras_ptr: source.pointer("cameras", 0x04)?,
            lights_ptr: source.pointer("lights", 0x08)?,
            fogs_ptr: source.pointer("fogs", 0x0C)?,
        })
    }

    /// Reads the null-terminated list of [`DynamicModelDesc`] entries from `models_ptr`.
    pub fn models(&self, dat: &DatFile) -> Result<Vec<DynamicModelDesc>, DescriptorParseError> {
        let Some(base) = self.models_ptr else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for idx in 0..MAX_SCENE_ENTRIES {
            let slot = base.saturating_add((idx as u32).saturating_mul(4));
            let Some(md_ptr) = DescriptorReader::new(dat, "SceneModels", slot).pointer("entry", 0)? else {
                break;
            };
            out.push(DynamicModelDesc::parse(dat, md_ptr)?);
        }
        Ok(out)
    }
}
