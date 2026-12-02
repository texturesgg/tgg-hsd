//! GameCube/Wii GX enums and texture decoding helpers over [`gx_texture`].

pub mod display_list;
pub mod encode;
pub mod texture;
pub mod vertex;

pub use gx_texture::{
    BuiltPalette, DecodeError, DecodeOptions, EncodeError, IntensityAlpha, PaletteError, PaletteFormat, TexelRect,
    TextureFormat, TextureOverwrite, TextureSizeError, UnsupportedPaletteFormat, UnsupportedTextureFormat,
};

/// GX primitive opcodes used in display lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GxPrimitiveType {
    /// `GX_QUADS` (`0x80`).
    Quads = 0x80,
    /// `GX_TRIANGLES` (`0x90`).
    Triangles = 0x90,
    /// `GX_TRIANGLESTRIP` (`0x98`).
    TriangleStrip = 0x98,
    /// `GX_TRIANGLEFAN` (`0xA0`).
    TriangleFan = 0xA0,
    /// `GX_LINES` (`0xA8`).
    Lines = 0xA8,
    /// `GX_LINESTRIP` (`0xB0`).
    LineStrip = 0xB0,
    /// `GX_POINTS` (`0xB8`).
    Points = 0xB8,
}

impl GxPrimitiveType {
    /// Converts a raw GX display-list command opcode into a [`GxPrimitiveType`].
    #[must_use]
    pub const fn from_u8(val: u8) -> Option<Self> {
        match val & 0xF8 {
            0x80 => Some(Self::Quads),
            0x90 => Some(Self::Triangles),
            0x98 => Some(Self::TriangleStrip),
            0xA0 => Some(Self::TriangleFan),
            0xA8 => Some(Self::Lines),
            0xB0 => Some(Self::LineStrip),
            0xB8 => Some(Self::Points),
            _ => None,
        }
    }
}

/// GX vertex attribute names (`GXAttr`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum GxAttrName {
    /// Position/normal matrix index (`GX_VA_PNMTXIDX`).
    PosNrmMtxIdx = 0,
    /// Texture 0 matrix index.
    Tex0MtxIdx = 1,
    /// Texture 1 matrix index.
    Tex1MtxIdx = 2,
    /// Texture 2 matrix index.
    Tex2MtxIdx = 3,
    /// Texture 3 matrix index.
    Tex3MtxIdx = 4,
    /// Texture 4 matrix index.
    Tex4MtxIdx = 5,
    /// Texture 5 matrix index.
    Tex5MtxIdx = 6,
    /// Texture 6 matrix index.
    Tex6MtxIdx = 7,
    /// Texture 7 matrix index.
    Tex7MtxIdx = 8,
    /// Vertex position (`GX_VA_POS`).
    Position = 9,
    /// Vertex normal (`GX_VA_NRM`).
    Normal = 10,
    /// Vertex color channel 0 (`GX_VA_CLR0`).
    Color0 = 11,
    /// Vertex color channel 1 (`GX_VA_CLR1`).
    Color1 = 12,
    /// Texture coordinate 0 (`GX_VA_TEX0`).
    Tex0 = 13,
    /// Texture coordinate 1 (`GX_VA_TEX1`).
    Tex1 = 14,
    /// Texture coordinate 2 (`GX_VA_TEX2`).
    Tex2 = 15,
    /// Texture coordinate 3 (`GX_VA_TEX3`).
    Tex3 = 16,
    /// Texture coordinate 4 (`GX_VA_TEX4`).
    Tex4 = 17,
    /// Texture coordinate 5 (`GX_VA_TEX5`).
    Tex5 = 18,
    /// Texture coordinate 6 (`GX_VA_TEX6`).
    Tex6 = 19,
    /// Texture coordinate 7 (`GX_VA_TEX7`).
    Tex7 = 20,
    /// Normal + binormal + tangent (`GX_VA_NBT`).
    NormalBinormalTangent = 25,
    /// Sentinel terminating an `HSD_VtxDescList` (`GX_VA_NULL`).
    Null = 0xFF,
}

impl GxAttrName {
    /// Converts a raw `u32` into a [`GxAttrName`].
    #[must_use]
    pub const fn from_u32(val: u32) -> Option<Self> {
        match val {
            0 => Some(Self::PosNrmMtxIdx),
            1 => Some(Self::Tex0MtxIdx),
            2 => Some(Self::Tex1MtxIdx),
            3 => Some(Self::Tex2MtxIdx),
            4 => Some(Self::Tex3MtxIdx),
            5 => Some(Self::Tex4MtxIdx),
            6 => Some(Self::Tex5MtxIdx),
            7 => Some(Self::Tex6MtxIdx),
            8 => Some(Self::Tex7MtxIdx),
            9 => Some(Self::Position),
            10 => Some(Self::Normal),
            11 => Some(Self::Color0),
            12 => Some(Self::Color1),
            13 => Some(Self::Tex0),
            14 => Some(Self::Tex1),
            15 => Some(Self::Tex2),
            16 => Some(Self::Tex3),
            17 => Some(Self::Tex4),
            18 => Some(Self::Tex5),
            19 => Some(Self::Tex6),
            20 => Some(Self::Tex7),
            25 => Some(Self::NormalBinormalTangent),
            0xFF => Some(Self::Null),
            _ => None,
        }
    }

    /// Returns `true` if this attribute is the position/normal or a texture matrix index (`0..=8`).
    #[must_use]
    pub const fn is_matrix_index(self) -> bool {
        (self as u32) <= Self::Tex7MtxIdx as u32
    }

    /// Returns `true` if this attribute is `Tex0..=Tex7`.
    #[must_use]
    pub const fn is_tex_coord(self) -> bool {
        matches!(
            self,
            Self::Tex0 | Self::Tex1 | Self::Tex2 | Self::Tex3 | Self::Tex4 | Self::Tex5 | Self::Tex6 | Self::Tex7
        )
    }
}

/// GX vertex attribute input mode (`GXAttrType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GxAttrType {
    /// Attribute disabled (`GX_NONE`).
    None = 0,
    /// Inline vertex data in display list (`GX_DIRECT`).
    Direct = 1,
    /// 8-bit index into attribute array (`GX_INDEX8`).
    Index8 = 2,
    /// 16-bit index into attribute array (`GX_INDEX16`).
    Index16 = 3,
}

impl GxAttrType {
    /// Converts a raw `u32` into a [`GxAttrType`].
    #[must_use]
    pub const fn from_u32(val: u32) -> Option<Self> {
        match val {
            0 => Some(Self::None),
            1 => Some(Self::Direct),
            2 => Some(Self::Index8),
            3 => Some(Self::Index16),
            _ => None,
        }
    }
}

/// GX numeric component format (`GXCompType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GxCompType {
    /// Unsigned 8-bit integer (`GX_U8`).
    UInt8 = 0,
    /// Signed 8-bit integer (`GX_S8`).
    Int8 = 1,
    /// Unsigned 16-bit integer (`GX_U16`).
    UInt16 = 2,
    /// Signed 16-bit integer (`GX_S16`).
    Int16 = 3,
    /// 32-bit IEEE-754 float (`GX_F32`).
    Float = 4,
}

impl GxCompType {
    /// Converts a raw `u32` into a [`GxCompType`].
    #[must_use]
    pub const fn from_u32(val: u32) -> Option<Self> {
        match val {
            0 => Some(Self::UInt8),
            1 => Some(Self::Int8),
            2 => Some(Self::UInt16),
            3 => Some(Self::Int16),
            4 => Some(Self::Float),
            _ => None,
        }
    }

    /// Size of one component in bytes.
    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::UInt8 | Self::Int8 => 1,
            Self::UInt16 | Self::Int16 => 2,
            Self::Float => 4,
        }
    }
}

/// GX color component format (`GXCompType` for `GX_VA_CLR0`/`GX_VA_CLR1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GxCompTypeClr {
    /// 16-bit RGB565 (`GX_RGB565`).
    Rgb565 = 0,
    /// 24-bit RGB8 (`GX_RGB8`).
    Rgb8 = 1,
    /// 32-bit RGBX8 (`GX_RGBX8`).
    Rgbx8 = 2,
    /// 16-bit RGBA4 (`GX_RGBA4`).
    Rgba4 = 3,
    /// 24-bit RGBA6 (`GX_RGBA6`).
    Rgba6 = 4,
    /// 32-bit RGBA8 (`GX_RGBA8`).
    Rgba8 = 5,
}

impl GxCompTypeClr {
    /// Converts a raw `u32` into a [`GxCompTypeClr`].
    #[must_use]
    pub const fn from_u32(val: u32) -> Option<Self> {
        match val {
            0 => Some(Self::Rgb565),
            1 => Some(Self::Rgb8),
            2 => Some(Self::Rgbx8),
            3 => Some(Self::Rgba4),
            4 => Some(Self::Rgba6),
            5 => Some(Self::Rgba8),
            _ => None,
        }
    }

    /// Size of one encoded color value in bytes.
    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::Rgb565 | Self::Rgba4 => 2,
            Self::Rgb8 | Self::Rgba6 => 3,
            Self::Rgbx8 | Self::Rgba8 => 4,
        }
    }

    /// Returns `true` if this format stores an alpha channel (`RGBA4`, `RGBA6`, `RGBA8`).
    #[must_use]
    pub const fn has_alpha(self) -> bool {
        matches!(self, Self::Rgba4 | Self::Rgba6 | Self::Rgba8)
    }
}

/// Component type of a GX vertex attribute: color format for `CLR0`/`CLR1`, numeric otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GxComponent {
    /// Numeric component format.
    Number(GxCompType),
    /// Color component format.
    Color(GxCompTypeClr),
}

impl GxComponent {
    /// Returns the numeric component format if this is `Number`.
    #[must_use]
    pub const fn number(self) -> Option<GxCompType> {
        match self {
            Self::Number(n) => Some(n),
            Self::Color(_) => None,
        }
    }

    /// Returns the color component format if this is `Color`.
    #[must_use]
    pub const fn color(self) -> Option<GxCompTypeClr> {
        match self {
            Self::Number(_) => None,
            Self::Color(c) => Some(c),
        }
    }
}
