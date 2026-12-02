//! Material Object (`HSD_MObjDesc`, `0x18` bytes), `HSD_Material` (`0x14`), and `HSD_PEDesc` (`0x0C`).

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// `HSD_MObjDesc.rendermode` bit constants.
#[allow(missing_docs)]
pub mod render_flags {
    pub const DIFFUSE_SHIFT: u32 = 0;
    pub const DIFFUSE_BITS: u32 = 0x0000_0003;
    pub const DIFFUSE_MAT0: u32 = 0x0000_0000;
    pub const DIFFUSE_MAT: u32 = 0x0000_0001;
    pub const DIFFUSE_VTX: u32 = 0x0000_0002;
    pub const DIFFUSE_BOTH: u32 = 0x0000_0003;

    pub const CONSTANT: u32 = 1 << 0;
    pub const VERTEX: u32 = 1 << 1;
    pub const DIFFUSE: u32 = 1 << 2;
    pub const SPECULAR: u32 = 1 << 3;
    pub const CHANNEL_FIELD: u32 = CONSTANT | VERTEX | DIFFUSE | SPECULAR;

    pub const TEX0: u32 = 1 << 4;
    pub const TEX1: u32 = 1 << 5;
    pub const TEX2: u32 = 1 << 6;
    pub const TEX3: u32 = 1 << 7;
    pub const TEX4: u32 = 1 << 8;
    pub const TEX5: u32 = 1 << 9;
    pub const TEX6: u32 = 1 << 10;
    pub const TEX7: u32 = 1 << 11;
    pub const TEXTURES: u32 = 0x0000_0FF0;
    pub const TOON: u32 = 1 << 12;

    pub const ALPHA_SHIFT: u32 = 13;
    pub const ALPHA_BITS: u32 = 0x0000_6000;
    pub const ALPHA_COMPAT: u32 = 0x0000_0000;
    pub const ALPHA_MAT: u32 = 0x0000_2000;
    pub const ALPHA_VTX: u32 = 0x0000_4000;
    pub const ALPHA_BOTH: u32 = 0x0000_6000;

    pub const SHADOW: u32 = 1 << 26;
    pub const ZMODE_ALWAYS: u32 = 1 << 27;
    pub const NO_ZUPDATE: u32 = 1 << 29;
    pub const XLU: u32 = 1 << 30;
    pub const BLENDING: u32 = XLU | NO_ZUPDATE;
}

/// Material Object (`HSD_MObjDesc`).
#[derive(Debug, Clone, PartialEq)]
pub struct MObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Optional class-name string pointer (`+0x00`).
    pub class_name_ptr: Option<u32>,
    /// Render mode flags (`+0x04`).
    pub render_flags: u32,
    /// First texture object (`TObj`) in the linked list (`+0x08`).
    pub tobj_ptr: Option<u32>,
    /// Material colors pointer (`+0x0C`).
    pub material_ptr: Option<u32>,
    /// Render descriptor pointer (`+0x10`).
    pub renderdesc_ptr: Option<u32>,
    /// Pixel engine descriptor pointer (`+0x14`).
    pub pe_desc_ptr: Option<u32>,
    /// Parsed `Material` if `material_ptr` is non-null.
    pub material: Option<Material>,
    /// Parsed `PEDesc` if `pe_desc_ptr` is non-null.
    pub pe_desc: Option<PEDesc>,
}

impl MObj {
    /// Parses an `MObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "MObj", offset).require_extent(0x18)?;

        let class_name_ptr = source.pointer("class_name", 0x00)?;
        let render_flags = source.u32(0x04)?;
        let tobj_ptr = source.pointer("tobj", 0x08)?;
        let material_ptr = source.pointer("material", 0x0C)?;
        let renderdesc_ptr = source.pointer("renderdesc", 0x10)?;
        let pe_desc_ptr = source.pointer("pe_desc", 0x14)?;

        let material = material_ptr.map(|off| Material::parse(dat, off)).transpose()?;
        let pe_desc = pe_desc_ptr.map(|off| PEDesc::parse(dat, off)).transpose()?;

        Ok(Self {
            offset,
            class_name_ptr,
            render_flags,
            tobj_ptr,
            material_ptr,
            renderdesc_ptr,
            pe_desc_ptr,
            material,
            pe_desc,
        })
    }
}

/// Pixel-engine descriptor (`HSD_PEDesc`, `0x0C` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PEDesc {
    /// PE flags (`+0x00`).
    pub flags: u8,
    /// Alpha reference 0 (`+0x01`).
    pub ref0: u8,
    /// Alpha reference 1 (`+0x02`).
    pub ref1: u8,
    /// Destination alpha (`+0x03`).
    pub dst_alpha: u8,
    /// GX blend mode (`+0x04`).
    pub blend_mode: u8,
    /// GX source blend factor (`+0x05`).
    pub src_factor: u8,
    /// GX destination blend factor (`+0x06`).
    pub dst_factor: u8,
    /// GX logic op (`+0x07`).
    pub logic_op: u8,
    /// GX depth compare function (`+0x08`).
    pub z_compare: u8,
    /// GX alpha compare 0 (`+0x09`).
    pub alpha_compare0: u8,
    /// GX alpha compare op (`+0x0A`).
    pub alpha_op: u8,
    /// GX alpha compare 1 (`+0x0B`).
    pub alpha_compare1: u8,
}

impl PEDesc {
    /// Parses a `PEDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "PEDesc", offset).require_extent(0x0C)?;
        Ok(Self {
            flags: source.u8(0x00)?,
            ref0: source.u8(0x01)?,
            ref1: source.u8(0x02)?,
            dst_alpha: source.u8(0x03)?,
            blend_mode: source.u8(0x04)?,
            src_factor: source.u8(0x05)?,
            dst_factor: source.u8(0x06)?,
            logic_op: source.u8(0x07)?,
            z_compare: source.u8(0x08)?,
            alpha_compare0: source.u8(0x09)?,
            alpha_op: source.u8(0x0A)?,
            alpha_compare1: source.u8(0x0B)?,
        })
    }
}

/// Material color parameters (`HSD_Material`, `0x14` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    /// Ambient RGBA (`+0x00`).
    pub ambient: [u8; 4],
    /// Diffuse RGBA (`+0x04`).
    pub diffuse: [u8; 4],
    /// Specular RGBA (`+0x08`).
    pub specular: [u8; 4],
    /// Material alpha (`+0x0C`).
    pub alpha: f32,
    /// Specular shininess (`+0x10`).
    pub shininess: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            ambient: [128, 128, 128, 255],
            diffuse: [255, 255, 255, 255],
            specular: [255, 255, 255, 255],
            alpha: 1.0,
            shininess: 50.0,
        }
    }
}

impl Material {
    /// Parses a `Material` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "Material", offset).require_extent(0x14)?;
        Ok(Self {
            ambient: source.array(0x00)?,
            diffuse: source.array(0x04)?,
            specular: source.array(0x08)?,
            alpha: source.f32(0x0C)?,
            shininess: source.f32(0x10)?,
        })
    }
}
