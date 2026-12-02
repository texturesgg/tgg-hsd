//! World Object (`HSD_WObjDesc`, `0x14` bytes) — 3D position + optional `RObj` chain.

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// World Object (`HSD_WObjDesc`) used by cameras (`CObj`) and lights (`LObj`).
#[derive(Debug, Clone, PartialEq)]
pub struct WObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Optional class-name string pointer (`+0x00`).
    pub class_name_ptr: Option<u32>,
    /// World-space `[x, y, z]` position (`+0x04..+0x10`).
    pub position: [f32; 3],
    /// Optional `RObj` chain pointer (`+0x10`).
    pub robj_ptr: Option<u32>,
}

impl WObj {
    /// Parses a `WObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "WObj", offset).require_extent(0x14)?;
        Ok(Self {
            offset,
            class_name_ptr: source.pointer("class_name", 0x00)?,
            position: [source.f32(0x04)?, source.f32(0x08)?, source.f32(0x0C)?],
            robj_ptr: source.pointer("robj", 0x10)?,
        })
    }
}
