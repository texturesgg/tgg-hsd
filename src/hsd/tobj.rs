//! Texture Object (`HSD_TObjDesc`, `0x5C` bytes), `ImageDesc`, `TlutDesc`, and `TObjTevDesc`.

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// `HSD_TObjDesc.blend_flags` bit constants.
#[allow(missing_docs)]
pub mod texture_flags {
    pub const COORD_UV: u32 = 0;
    pub const COORD_REFLECTION: u32 = 1;
    pub const COORD_HILIGHT: u32 = 2;
    pub const COORD_SHADOW: u32 = 3;
    pub const COORD_TOON: u32 = 4;
    pub const COORD_GRADATION: u32 = 5;
    pub const COORD_BACKLIGHT: u32 = 6;
    pub const COORD_MASK: u32 = 0x0000_000F;

    pub const LIGHTMAP_DIFFUSE: u32 = 1 << 4;
    pub const LIGHTMAP_SPECULAR: u32 = 1 << 5;
    pub const LIGHTMAP_AMBIENT: u32 = 1 << 6;
    pub const LIGHTMAP_EXT: u32 = 1 << 7;
    pub const LIGHTMAP_SHADOW: u32 = 1 << 8;
    pub const LIGHTMAP_MASK: u32 = 0x0000_01F0;

    pub const COLORMAP_NONE: u32 = 0 << 16;
    pub const COLORMAP_ALPHA_MASK: u32 = 1 << 16;
    pub const COLORMAP_RGB_MASK: u32 = 2 << 16;
    pub const COLORMAP_BLEND: u32 = 3 << 16;
    pub const COLORMAP_MODULATE: u32 = 4 << 16;
    pub const COLORMAP_REPLACE: u32 = 5 << 16;
    pub const COLORMAP_PASS: u32 = 6 << 16;
    pub const COLORMAP_ADD: u32 = 7 << 16;
    pub const COLORMAP_SUB: u32 = 8 << 16;
    pub const COLORMAP_MASK: u32 = 0x000F_0000;

    pub const ALPHAMAP_NONE: u32 = 0 << 20;
    pub const ALPHAMAP_ALPHA_MASK: u32 = 1 << 20;
    pub const ALPHAMAP_BLEND: u32 = 2 << 20;
    pub const ALPHAMAP_MODULATE: u32 = 3 << 20;
    pub const ALPHAMAP_REPLACE: u32 = 4 << 20;
    pub const ALPHAMAP_PASS: u32 = 5 << 20;
    pub const ALPHAMAP_ADD: u32 = 6 << 20;
    pub const ALPHAMAP_SUB: u32 = 7 << 20;
    pub const ALPHAMAP_MASK: u32 = 0x00F0_0000;

    pub const BUMP: u32 = 1 << 24;
    pub const MTX_DIRTY: u32 = 1 << 31;

    /// Extracts the coordinate generation mode from `flags`.
    #[must_use]
    pub const fn coord(flags: u32) -> u32 {
        flags & COORD_MASK
    }
}

/// `HSD_TObjTevDesc.active` bit constants.
#[allow(missing_docs)]
pub mod tev_active {
    pub const KONST_R: u32 = 1 << 0;
    pub const KONST_G: u32 = 1 << 1;
    pub const KONST_B: u32 = 1 << 2;
    pub const KONST_A: u32 = 1 << 3;
    pub const TEV0_R: u32 = 1 << 4;
    pub const TEV0_G: u32 = 1 << 5;
    pub const TEV0_B: u32 = 1 << 6;
    pub const TEV0_A: u32 = 1 << 7;
    pub const TEV1_R: u32 = 1 << 8;
    pub const TEV1_G: u32 = 1 << 9;
    pub const TEV1_B: u32 = 1 << 10;
    pub const TEV1_A: u32 = 1 << 11;
    pub const COLOR_TEV: u32 = 1 << 30;
    pub const ALPHA_TEV: u32 = 1 << 31;
    pub const DECLARED_MASK: u32 = 0xC000_0FFF;
}

/// HSD-specific `TObj` TEV alpha-input selectors.
#[allow(missing_docs)]
pub mod tev_alpha_input {
    pub const TEXA: u8 = 4;
    pub const ZERO: u8 = 7;
    pub const KONST_R: u8 = 0x40;
    pub const KONST_G: u8 = 0x41;
    pub const KONST_B: u8 = 0x42;
    pub const KONST_A: u8 = 0x43;
    pub const TEX0_A: u8 = 0x44;
    pub const TEX1_A: u8 = 0x45;
}

/// GX operation ordinals used by custom `TObj` TEV descriptors.
#[allow(missing_docs)]
pub mod tev_op {
    pub const ADD: u8 = 0;
    pub const SUB: u8 = 1;
    pub const R8_GT: u8 = 8;
    pub const R8_EQ: u8 = 9;
    pub const GR16_GT: u8 = 10;
    pub const GR16_EQ: u8 = 11;
    pub const BGR24_GT: u8 = 12;
    pub const BGR24_EQ: u8 = 13;
    pub const RGB8_GT: u8 = 14;
    pub const A8_GT: u8 = 14;
    pub const RGB8_EQ: u8 = 15;
    pub const A8_EQ: u8 = 15;
}

/// GX TEV bias values.
#[allow(missing_docs)]
pub mod tev_bias {
    pub const ZERO: u8 = 0;
    pub const ADD_HALF: u8 = 1;
    pub const SUB_HALF: u8 = 2;
}

/// GX TEV scale values.
#[allow(missing_docs)]
pub mod tev_scale {
    pub const SCALE_1: u8 = 0;
    pub const SCALE_2: u8 = 1;
    pub const SCALE_4: u8 = 2;
    pub const DIVIDE_2: u8 = 3;
}

/// HSD-specific `TObj` TEV color-input selectors.
#[allow(missing_docs)]
pub mod tev_color_input {
    pub const TEXC: u8 = 8;
    pub const TEXA: u8 = 9;
    pub const ONE: u8 = 12;
    pub const HALF: u8 = 13;
    pub const ZERO: u8 = 15;
    pub const KONST_RGB: u8 = 0x80;
    pub const KONST_RRR: u8 = 0x81;
    pub const KONST_GGG: u8 = 0x82;
    pub const KONST_BBB: u8 = 0x83;
    pub const KONST_AAA: u8 = 0x84;
    pub const TEX0_RGB: u8 = 0x85;
    pub const TEX0_AAA: u8 = 0x86;
    pub const TEX1_RGB: u8 = 0x87;
    pub const TEX1_AAA: u8 = 0x88;
}

/// Texture Object (`HSD_TObjDesc`).
#[derive(Debug, Clone, PartialEq)]
pub struct TObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next `TObj` in the linked list (`+0x04`).
    pub next_ptr: Option<u32>,
    /// GX texture map ID (`+0x08`).
    pub tex_map_id: u32,
    /// GX texture coordinate source (`+0x0C`).
    pub tex_gen_src: u32,
    /// UV rotation (`+0x10..+0x1C`).
    pub rotation: [f32; 3],
    /// UV scale (`+0x1C..+0x28`).
    pub scale: [f32; 3],
    /// UV translation (`+0x28..+0x34`).
    pub translation: [f32; 3],
    /// S-axis wrap mode (`+0x34`).
    pub wrap_s: u32,
    /// T-axis wrap mode (`+0x38`).
    pub wrap_t: u32,
    /// S-axis repeat count (`+0x3C`).
    pub repeat_s: u8,
    /// T-axis repeat count (`+0x3D`).
    pub repeat_t: u8,
    /// Coordinate, light-map, and combiner flags (`+0x40`).
    pub flags: u32,
    /// Blend factor (`+0x44`).
    pub blending: f32,
    /// Magnification filter (`+0x48`).
    pub mag_filter: u32,
    /// `ImageDesc` pointer (`+0x4C`).
    pub image_ptr: Option<u32>,
    /// `TlutDesc` pointer (`+0x50`).
    pub tlut_ptr: Option<u32>,
    /// `TexLODDesc` pointer (`+0x54`).
    pub lod_ptr: Option<u32>,
    /// `TObjTevDesc` pointer (`+0x58`).
    pub tev_ptr: Option<u32>,
    /// Parsed `ImageDesc` if `image_ptr` is non-null.
    pub image: Option<ImageDesc>,
    /// Parsed `TlutDesc` if `tlut_ptr` is non-null.
    pub tlut: Option<TlutDesc>,
    /// Parsed `TObjTevDesc` if `tev_ptr` is non-null.
    pub tev_desc: Option<TObjTevDesc>,
}

impl TObj {
    /// Parses a `TObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "TObj", offset).require_extent(0x5C)?;

        let next_ptr = source.pointer("next", 0x04)?;
        let tex_map_id = source.u32(0x08)?;
        let tex_gen_src = source.u32(0x0C)?;
        let rotation = [source.f32(0x10)?, source.f32(0x14)?, source.f32(0x18)?];
        let scale = [source.f32(0x1C)?, source.f32(0x20)?, source.f32(0x24)?];
        let translation = [source.f32(0x28)?, source.f32(0x2C)?, source.f32(0x30)?];
        let wrap_s = source.u32(0x34)?;
        let wrap_t = source.u32(0x38)?;
        let repeat_s = source.u8(0x3C)?;
        let repeat_t = source.u8(0x3D)?;
        let flags = source.u32(0x40)?;
        let blending = source.f32(0x44)?;
        let mag_filter = source.u32(0x48)?;
        let image_ptr = source.pointer("image", 0x4C)?;
        let tlut_ptr = source.pointer("tlut", 0x50)?;
        let lod_ptr = source.pointer("lod", 0x54)?;
        let tev_ptr = source.pointer("tev", 0x58)?;

        let image = image_ptr.map(|off| ImageDesc::parse(dat, off)).transpose()?;
        let tlut = tlut_ptr.map(|off| TlutDesc::parse(dat, off)).transpose()?;
        let tev_desc = tev_ptr.map(|off| TObjTevDesc::parse(dat, off)).transpose()?;

        Ok(Self {
            offset,
            next_ptr,
            tex_map_id,
            tex_gen_src,
            rotation,
            scale,
            translation,
            wrap_s,
            wrap_t,
            repeat_s,
            repeat_t,
            flags,
            blending,
            mag_filter,
            image_ptr,
            tlut_ptr,
            lod_ptr,
            tev_ptr,
            image,
            tlut,
            tev_desc,
        })
    }
}

/// Per-texture custom TEV stage descriptor (`HSD_TObjTevDesc`, `0x20` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TObjTevDesc {
    /// Color TEV op (`+0x00`).
    pub color_op: u8,
    /// Alpha TEV op (`+0x01`).
    pub alpha_op: u8,
    /// Color TEV bias (`+0x02`).
    pub color_bias: u8,
    /// Alpha TEV bias (`+0x03`).
    pub alpha_bias: u8,
    /// Color TEV scale (`+0x04`).
    pub color_scale: u8,
    /// Alpha TEV scale (`+0x05`).
    pub alpha_scale: u8,
    /// Color TEV clamp (`+0x06`).
    pub color_clamp: u8,
    /// Alpha TEV clamp (`+0x07`).
    pub alpha_clamp: u8,
    /// Color TEV inputs `[a, b, c, d]` (`+0x08..+0x0C`).
    pub color_inputs: [u8; 4],
    /// Alpha TEV inputs `[a, b, c, d]` (`+0x0C..+0x10`).
    pub alpha_inputs: [u8; 4],
    /// Konst RGBA (`+0x10..+0x14`).
    pub konst: [u8; 4],
    /// TEV0 RGBA (`+0x14..+0x18`).
    pub tev0: [u8; 4],
    /// TEV1 RGBA (`+0x18..+0x1C`).
    pub tev1: [u8; 4],
    /// Active register/stage bitmask (`+0x1C`).
    pub active: u32,
}

impl TObjTevDesc {
    /// Parses a `TObjTevDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "TObjTevDesc", offset).require_extent(0x20)?;
        Ok(Self {
            color_op: source.u8(0x00)?,
            alpha_op: source.u8(0x01)?,
            color_bias: source.u8(0x02)?,
            alpha_bias: source.u8(0x03)?,
            color_scale: source.u8(0x04)?,
            alpha_scale: source.u8(0x05)?,
            color_clamp: source.u8(0x06)?,
            alpha_clamp: source.u8(0x07)?,
            color_inputs: source.array(0x08)?,
            alpha_inputs: source.array(0x0C)?,
            konst: source.array(0x10)?,
            tev0: source.array(0x14)?,
            tev1: source.array(0x18)?,
            active: source.u32(0x1C)?,
        })
    }

    /// Returns `true` when custom color TEV evaluation is enabled.
    #[must_use]
    pub const fn color_tev_active(&self) -> bool {
        self.active & tev_active::COLOR_TEV != 0
    }

    /// Returns `true` when custom alpha TEV evaluation is enabled.
    #[must_use]
    pub const fn alpha_tev_active(&self) -> bool {
        self.active & tev_active::ALPHA_TEV != 0
    }
}

/// Image descriptor (`HSD_ImageDesc`, `0x18` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageDesc {
    /// Data-section pointer to GX-encoded texel bytes (`+0x00`).
    pub data_ptr: Option<u32>,
    /// Texture width in texels (`+0x04`).
    pub width: u16,
    /// Texture height in texels (`+0x06`).
    pub height: u16,
    /// Raw `GXTexFmt` value (`+0x08`).
    pub format: u32,
    /// Non-zero when mipmap levels follow the base image (`+0x0C`).
    pub mipmap: u32,
    /// Minimum LOD (`+0x10`).
    pub min_lod: f32,
    /// Maximum LOD (`+0x14`).
    pub max_lod: f32,
}

impl ImageDesc {
    /// Parses an `ImageDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "ImageDesc", offset).require_extent(0x18)?;
        Ok(Self {
            data_ptr: source.pointer("data", 0x00)?,
            width: source.u16(0x04)?,
            height: source.u16(0x06)?,
            format: source.u32(0x08)?,
            mipmap: source.u32(0x0C)?,
            min_lod: source.f32(0x10)?,
            max_lod: source.f32(0x14)?,
        })
    }

    /// Returns the short GX texture format name (e.g. `"CMP"`, `"RGBA8"`, `"CI8"`).
    #[must_use]
    pub const fn format_name(&self) -> &'static str {
        match self.format {
            0 => "I4",
            1 => "I8",
            2 => "IA4",
            3 => "IA8",
            4 => "RGB565",
            5 => "RGB5A3",
            6 => "RGBA8",
            8 => "CI4",
            9 => "CI8",
            10 => "CI14X2",
            14 => "CMP",
            _ => "Unknown",
        }
    }
}

/// Palette (TLUT) descriptor (`HSD_TlutDesc`, `0x0E` bytes read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlutDesc {
    /// Data-section pointer to palette color entries (`+0x00`).
    pub data_ptr: Option<u32>,
    /// Raw `GXTlutFmt` value (`+0x04`).
    pub format: u32,
    /// Number of palette entries (`+0x0C`).
    pub color_count: u16,
}

impl TlutDesc {
    /// Parses a `TlutDesc` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "TlutDesc", offset).require_extent(0x0E)?;
        Ok(Self {
            data_ptr: source.pointer("data", 0x00)?,
            format: source.u32(0x04)?,
            color_count: source.u16(0x0C)?,
        })
    }
}
