//! Fog descriptor (`HSD_FogDesc`, `0x14` bytes).

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// Fog descriptor (`HSD_FogDesc`).
#[derive(Debug, Clone, PartialEq)]
pub struct FogDesc {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// GX fog type (`+0x00`).
    pub fog_type: u32,
    /// Optional `HSD_FogAdjDesc` pointer (`+0x04`).
    pub fog_adj_ptr: Option<u32>,
    /// Fog start distance (`+0x08`).
    pub start: f32,
    /// Fog end distance (`+0x0C`).
    pub end: f32,
    /// Fog RGBA color (`+0x10..+0x14`).
    pub color: [u8; 4],
}

impl FogDesc {
    /// Parses a `FogDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "FogDesc", offset).require_extent(0x14)?;
        Ok(Self {
            offset,
            fog_type: source.u32(0x00)?,
            fog_adj_ptr: source.pointer("fog_adj", 0x04)?,
            start: source.f32(0x08)?,
            end: source.f32(0x0C)?,
            color: source.array(0x10)?,
        })
    }
}
