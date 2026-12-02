//! Display Object (`HSD_DObjDesc`, `0x10` bytes).

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// Display Object — connects one material (`MObj`) to one or more polygon batches (`PObj`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Optional class-name string pointer (`+0x00`).
    pub class_name_ptr: Option<u32>,
    /// Next sibling `DObj` in the linked list (`+0x04`).
    pub next_ptr: Option<u32>,
    /// Material object (`+0x08`).
    pub mobj_ptr: Option<u32>,
    /// First polygon object (`+0x0C`).
    pub pobj_ptr: Option<u32>,
}

impl DObj {
    /// Parses a `DObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "DObj", offset).require_extent(0x10)?;
        Ok(Self {
            offset,
            class_name_ptr: source.pointer("class_name", 0x00)?,
            next_ptr: source.pointer("next", 0x04)?,
            mobj_ptr: source.pointer("mobj", 0x08)?,
            pobj_ptr: source.pointer("pobj", 0x0C)?,
        })
    }
}
