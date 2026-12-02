//! Light Object (`HSD_LightDesc`, `0x1C` bytes).

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};
use crate::hsd::wobj::WObj;

/// `HSD_LightDesc.flags` and `attnflags` constants.
#[allow(missing_docs)]
pub mod flags {
    pub const TYPE_MASK: u16 = 0x0003;
    pub const AMBIENT: u16 = 0;
    pub const INFINITE: u16 = 1;
    pub const POINT: u16 = 2;
    pub const SPOT: u16 = 3;

    pub const DIFFUSE: u16 = 1 << 2;
    pub const SPECULAR: u16 = 1 << 3;
    pub const ALPHA: u16 = 1 << 4;
    pub const HIDDEN: u16 = 1 << 5;
    pub const RAW_PARAM: u16 = 1 << 6;
    pub const SHADOW: u16 = 1 << 10;

    pub const ATTN_NONE: u16 = 0;
    pub const ATTN_RAW: u16 = 1;
}

/// Type-specific light payload pointed to by `HSD_LightDesc+0x18`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightData {
    /// Null payload pointer.
    None,
    /// Specular shininess float for ambient/infinite lights.
    Shininess(f32),
    /// Point light parameters (`HSD_LightPointDesc`).
    Point {
        /// Reference brightness (`+0x00`).
        ref_brightness: f32,
        /// Reference distance (`+0x04`).
        ref_distance: f32,
        /// GX distance attenuation function (`+0x08`).
        dist_func: u32,
    },
    /// Spot light parameters (`HSD_LightSpotDesc`).
    Spot {
        /// Spotlight cutoff angle (`+0x00`).
        cutoff: f32,
        /// GX spotlight function (`+0x04`).
        spot_func: u32,
        /// Reference brightness (`+0x08`).
        ref_brightness: f32,
        /// Reference distance (`+0x0C`).
        ref_distance: f32,
        /// GX distance attenuation function (`+0x10`).
        dist_func: u32,
    },
    /// Raw GX attenuation polynomials (`HSD_LightAttn`).
    Attn {
        /// Angular attenuation `[a0, a1, a2]`.
        a: [f32; 3],
        /// Distance attenuation `[k0, k1, k2]`.
        k: [f32; 3],
    },
}

/// Light Object (`HSD_LightDesc`).
#[derive(Debug, Clone, PartialEq)]
pub struct LObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Optional class-name string pointer (`+0x00`).
    pub class_name_ptr: Option<u32>,
    /// Next light in the linked list (`+0x04`).
    pub next_ptr: Option<u32>,
    /// Light flags (`+0x08`).
    pub flags: u16,
    /// Attenuation flags (`+0x0A`).
    pub attn_flags: u16,
    /// Light RGBA color (`+0x0C..+0x10`).
    pub color: [u8; 4],
    /// Position `WObj` pointer (`+0x10`).
    pub position_ptr: Option<u32>,
    /// Interest `WObj` pointer (`+0x14`).
    pub interest_ptr: Option<u32>,
    /// Parsed position `WObj`, if present.
    pub position: Option<WObj>,
    /// Parsed interest `WObj`, if present.
    pub interest: Option<WObj>,
    /// Raw union payload pointer (`+0x18`).
    pub data_ptr: Option<u32>,
    /// Decoded light parameters.
    pub data: LightData,
}

impl LObj {
    /// Parses an `LObj` (`HSD_LightDesc`) at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "LObj", offset).require_extent(0x1C)?;
        let class_name_ptr = source.pointer("class_name", 0x00)?;
        let next_ptr = source.pointer("next", 0x04)?;
        let raw_flags = source.u16(0x08)?;
        let attn_flags = source.u16(0x0A)?;
        let color = source.array(0x0C)?;
        let position_ptr = source.pointer("position", 0x10)?;
        let interest_ptr = source.pointer("interest", 0x14)?;
        let position = position_ptr.map(|off| WObj::parse(dat, off)).transpose()?;
        let interest = interest_ptr.map(|off| WObj::parse(dat, off)).transpose()?;
        let data_ptr = source.pointer("data", 0x18)?;

        let data = if let Some(ptr) = data_ptr {
            let kind = raw_flags & flags::TYPE_MASK;
            match (kind, attn_flags & flags::ATTN_RAW != 0) {
                (flags::AMBIENT | flags::INFINITE, _) => {
                    let s = DescriptorReader::new(dat, "LightShininess", ptr).require_extent(4)?;
                    LightData::Shininess(s.f32(0)?)
                }
                (flags::POINT, false) => {
                    let p = DescriptorReader::new(dat, "LightPointDesc", ptr).require_extent(0x0C)?;
                    LightData::Point {
                        ref_brightness: p.f32(0x00)?,
                        ref_distance: p.f32(0x04)?,
                        dist_func: p.u32(0x08)?,
                    }
                }
                (flags::SPOT, false) => {
                    let s = DescriptorReader::new(dat, "LightSpotDesc", ptr).require_extent(0x14)?;
                    LightData::Spot {
                        cutoff: s.f32(0x00)?,
                        spot_func: s.u32(0x04)?,
                        ref_brightness: s.f32(0x08)?,
                        ref_distance: s.f32(0x0C)?,
                        dist_func: s.u32(0x10)?,
                    }
                }
                (flags::POINT | flags::SPOT, true) => {
                    let a = DescriptorReader::new(dat, "LightAttn", ptr).require_extent(0x18)?;
                    LightData::Attn {
                        a: [a.f32(0x00)?, a.f32(0x04)?, a.f32(0x08)?],
                        k: [a.f32(0x0C)?, a.f32(0x10)?, a.f32(0x14)?],
                    }
                }
                _ => LightData::None,
            }
        } else {
            LightData::None
        };

        Ok(Self {
            offset,
            class_name_ptr,
            next_ptr,
            flags: raw_flags,
            attn_flags,
            color,
            position_ptr,
            interest_ptr,
            position,
            interest,
            data_ptr,
            data,
        })
    }
}
