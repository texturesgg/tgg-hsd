//! Camera Object (`HSD_CameraDesc*`, `0x38` bytes for perspective, `0x40` for frustum/ortho).

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};
use crate::hsd::wobj::WObj;

/// Camera projection mode and parameters (`HSD_CObj`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraProjection {
    /// `PROJ_PERSPECTIVE` (`1`).
    Perspective {
        /// Vertical field of view in degrees (`+0x30`).
        fov: f32,
        /// Viewport aspect ratio (`+0x34`).
        aspect: f32,
    },
    /// `PROJ_FRUSTUM` (`2`).
    Frustum {
        /// Top clip plane (`+0x30`).
        top: f32,
        /// Bottom clip plane (`+0x34`).
        bottom: f32,
        /// Left clip plane (`+0x38`).
        left: f32,
        /// Right clip plane (`+0x3C`).
        right: f32,
    },
    /// `PROJ_ORTHO` (`3`).
    Ortho {
        /// Top clip plane (`+0x30`).
        top: f32,
        /// Bottom clip plane (`+0x34`).
        bottom: f32,
        /// Left clip plane (`+0x38`).
        left: f32,
        /// Right clip plane (`+0x3C`).
        right: f32,
    },
}

/// Camera Object (`HSD_CameraDesc*`).
#[derive(Debug, Clone, PartialEq)]
pub struct CObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Optional class-name string pointer (`+0x00`).
    pub class_name_ptr: Option<u32>,
    /// Camera flags (`+0x04`).
    pub flags: u16,
    /// Viewport `[xmin, xmax, ymin, ymax]` (`+0x08..+0x10`).
    pub viewport: [i16; 4],
    /// Scissor `[left, right, top, bottom]` (`+0x10..+0x18`).
    pub scissor: [u16; 4],
    /// Eye position `WObj` pointer (`+0x18`).
    pub eyepos_ptr: Option<u32>,
    /// Target interest `WObj` pointer (`+0x1C`).
    pub interest_ptr: Option<u32>,
    /// Parsed eye position `WObj`, if present.
    pub eyepos: Option<WObj>,
    /// Parsed target interest `WObj`, if present.
    pub interest: Option<WObj>,
    /// Camera roll in radians (`+0x20`).
    pub roll: f32,
    /// Optional up-vector `Vec3` pointer (`+0x24`).
    pub up_vector_ptr: Option<u32>,
    /// Near clip distance (`+0x28`).
    pub near: f32,
    /// Far clip distance (`+0x2C`).
    pub far: f32,
    /// Projection parameters (`+0x30..+0x38` or `+0x40`).
    pub projection: CameraProjection,
}

impl CObj {
    /// Parses a `CObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "CObj", offset).require_extent(0x38)?;
        let class_name_ptr = source.pointer("class_name", 0x00)?;
        let flags = source.u16(0x04)?;
        let proj_type = source.u16(0x06)?;
        let viewport = [
            source.u16(0x08)? as i16,
            source.u16(0x0A)? as i16,
            source.u16(0x0C)? as i16,
            source.u16(0x0E)? as i16,
        ];
        let scissor = [
            source.u16(0x10)?,
            source.u16(0x12)?,
            source.u16(0x14)?,
            source.u16(0x16)?,
        ];
        let eyepos_ptr = source.pointer("eyepos", 0x18)?;
        let interest_ptr = source.pointer("interest", 0x1C)?;
        let eyepos = eyepos_ptr.map(|off| WObj::parse(dat, off)).transpose()?;
        let interest = interest_ptr.map(|off| WObj::parse(dat, off)).transpose()?;
        let roll = source.f32(0x20)?;
        let up_vector_ptr = source.pointer("up_vector", 0x24)?;
        let near = source.f32(0x28)?;
        let far = source.f32(0x2C)?;

        let projection = match proj_type {
            1 => CameraProjection::Perspective {
                fov: source.f32(0x30)?,
                aspect: source.f32(0x34)?,
            },
            2 => {
                let ext = source.require_extent(0x40)?;
                CameraProjection::Frustum {
                    top: ext.f32(0x30)?,
                    bottom: ext.f32(0x34)?,
                    left: ext.f32(0x38)?,
                    right: ext.f32(0x3C)?,
                }
            }
            3 => {
                let ext = source.require_extent(0x40)?;
                CameraProjection::Ortho {
                    top: ext.f32(0x30)?,
                    bottom: ext.f32(0x34)?,
                    left: ext.f32(0x38)?,
                    right: ext.f32(0x3C)?,
                }
            }
            other => return Err(source.invalid_value("projection_type", 0x06, u32::from(other))),
        };

        Ok(Self {
            offset,
            class_name_ptr,
            flags,
            viewport,
            scissor,
            eyepos_ptr,
            interest_ptr,
            eyepos,
            interest,
            roll,
            up_vector_ptr,
            near,
            far,
            projection,
        })
    }
}
