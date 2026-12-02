//! Bounded GX display-list primitive decoder for `PObj` geometry batches.

use thiserror::Error;

use crate::DatFile;
use crate::gx::{GxAttrName, GxAttrType, GxCompTypeClr, GxComponent, GxPrimitiveType};
use crate::hsd::pobj::GxAttribute;

/// One decoded primitive batch (`GX_TRIANGLESTRIP`, `GX_TRIANGLES`, `GX_QUADS`, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimitiveGroup {
    /// GX primitive opcode.
    pub primitive_type: GxPrimitiveType,
    /// Vertices in display-list order.
    pub vertices: Vec<RawVertex>,
}

/// One vertex entry read from a GX display list (indices into attribute buffers or inline values).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawVertex {
    /// Optional `GX_VA_PNMTXIDX` (divided by 3 in GX matrix memory).
    pub pn_mtx_idx: Option<u8>,
    /// Position attribute index.
    pub position_idx: Option<u16>,
    /// Normal attribute index.
    pub normal_idx: Option<u16>,
    /// Color 0 attribute index (when indexed).
    pub color0_idx: Option<u16>,
    /// Direct RGBA8 color 0 (when `GX_DIRECT`).
    pub color0_direct: Option<[u8; 4]>,
    /// Texture coordinate indices `Tex0..=Tex7`.
    pub tex_coord_idx: [Option<u16>; 8],
}

/// Error decoding a GX display list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DisplayListError {
    /// Display list slice lies outside the archive's data section.
    #[error("display list at {offset:#010x} (len {len:#x}) is out of bounds")]
    OutOfBounds {
        /// Data-section offset.
        offset: u32,
        /// Byte length.
        len: usize,
    },
    /// Unexpected end of display list while reading vertex attributes.
    #[error("display list truncated at byte +{pos:#x}")]
    Truncated {
        /// Byte position within the display list.
        pos: usize,
    },
    /// Unrecognized GX command byte.
    #[error("unknown GX display-list opcode {opcode:#04x} at byte +{pos:#x}")]
    UnknownOpcode {
        /// Raw opcode byte.
        opcode: u8,
        /// Byte position within the display list.
        pos: usize,
    },
}

/// Decodes a `PObj` display list at `offset` (`byte_len` bytes) using `attributes`.
pub fn decode_display_list(
    dat: &DatFile,
    offset: u32,
    byte_len: usize,
    attributes: &[GxAttribute],
) -> Result<Vec<PrimitiveGroup>, DisplayListError> {
    let bytes = dat
        .data_slice(offset, byte_len)
        .ok_or(DisplayListError::OutOfBounds { offset, len: byte_len })?;

    let mut groups = Vec::new();
    let mut pos = 0usize;

    while pos < bytes.len() {
        let opcode = bytes[pos];
        pos += 1;
        if opcode == 0x00 {
            continue; // GX_NOP padding
        }
        let Some(primitive_type) = GxPrimitiveType::from_u8(opcode) else {
            return Err(DisplayListError::UnknownOpcode { opcode, pos: pos - 1 });
        };
        if pos + 2 > bytes.len() {
            return Err(DisplayListError::Truncated { pos });
        }
        let count = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 2;

        let mut vertices = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            let mut v = RawVertex::default();
            for attr in attributes {
                match attr.attr_type {
                    GxAttrType::None => {}
                    GxAttrType::Index8 => {
                        if pos >= bytes.len() {
                            return Err(DisplayListError::Truncated { pos });
                        }
                        let idx = u16::from(bytes[pos]);
                        pos += 1;
                        assign_index(&mut v, attr.attr_name, idx);
                    }
                    GxAttrType::Index16 => {
                        if pos + 2 > bytes.len() {
                            return Err(DisplayListError::Truncated { pos });
                        }
                        let idx = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]);
                        pos += 2;
                        assign_index(&mut v, attr.attr_name, idx);
                    }
                    GxAttrType::Direct => match attr.attr_name {
                        GxAttrName::PosNrmMtxIdx => {
                            if pos >= bytes.len() {
                                return Err(DisplayListError::Truncated { pos });
                            }
                            v.pn_mtx_idx = Some(bytes[pos]);
                            pos += 1;
                        }
                        GxAttrName::Tex0MtxIdx
                        | GxAttrName::Tex1MtxIdx
                        | GxAttrName::Tex2MtxIdx
                        | GxAttrName::Tex3MtxIdx
                        | GxAttrName::Tex4MtxIdx
                        | GxAttrName::Tex5MtxIdx
                        | GxAttrName::Tex6MtxIdx
                        | GxAttrName::Tex7MtxIdx => {
                            if pos >= bytes.len() {
                                return Err(DisplayListError::Truncated { pos });
                            }
                            pos += 1;
                        }
                        GxAttrName::Color0 | GxAttrName::Color1 => {
                            let GxComponent::Color(clr_fmt) = attr.comp_type else {
                                return Err(DisplayListError::Truncated { pos });
                            };
                            let n = clr_fmt.byte_len();
                            if pos + n > bytes.len() {
                                return Err(DisplayListError::Truncated { pos });
                            }
                            let rgba = decode_direct_color(&bytes[pos..pos + n], clr_fmt);
                            if attr.attr_name == GxAttrName::Color0 {
                                v.color0_direct = Some(rgba);
                            }
                            pos += n;
                        }
                        _ => {
                            // Skip inline numeric attributes based on component count & format.
                            let GxComponent::Number(num_fmt) = attr.comp_type else {
                                return Err(DisplayListError::Truncated { pos });
                            };
                            let comps = match (attr.attr_name, attr.comp_count) {
                                (GxAttrName::Position, 0) => 2,
                                (GxAttrName::Position, _) => 3,
                                (GxAttrName::Normal, 0) => 3,
                                (GxAttrName::Normal | GxAttrName::NormalBinormalTangent, _) => 9,
                                (name, 0) if name.is_tex_coord() => 1,
                                (name, _) if name.is_tex_coord() => 2,
                                _ => 0,
                            };
                            let skip = comps * num_fmt.byte_len();
                            if pos + skip > bytes.len() {
                                return Err(DisplayListError::Truncated { pos });
                            }
                            pos += skip;
                        }
                    },
                }
            }
            vertices.push(v);
        }
        groups.push(PrimitiveGroup {
            primitive_type,
            vertices,
        });
    }

    Ok(groups)
}

fn assign_index(v: &mut RawVertex, name: GxAttrName, idx: u16) {
    match name {
        GxAttrName::Position => v.position_idx = Some(idx),
        GxAttrName::Normal | GxAttrName::NormalBinormalTangent => v.normal_idx = Some(idx),
        GxAttrName::Color0 => v.color0_idx = Some(idx),
        GxAttrName::Tex0 => v.tex_coord_idx[0] = Some(idx),
        GxAttrName::Tex1 => v.tex_coord_idx[1] = Some(idx),
        GxAttrName::Tex2 => v.tex_coord_idx[2] = Some(idx),
        GxAttrName::Tex3 => v.tex_coord_idx[3] = Some(idx),
        GxAttrName::Tex4 => v.tex_coord_idx[4] = Some(idx),
        GxAttrName::Tex5 => v.tex_coord_idx[5] = Some(idx),
        GxAttrName::Tex6 => v.tex_coord_idx[6] = Some(idx),
        GxAttrName::Tex7 => v.tex_coord_idx[7] = Some(idx),
        _ => {}
    }
}

fn decode_direct_color(raw: &[u8], fmt: GxCompTypeClr) -> [u8; 4] {
    match fmt {
        GxCompTypeClr::Rgb565 => {
            let v = u16::from_be_bytes([raw[0], raw[1]]);
            let r = ((v >> 11) & 0x1F) as u8;
            let g = ((v >> 5) & 0x3F) as u8;
            let b = (v & 0x1F) as u8;
            [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2), 255]
        }
        GxCompTypeClr::Rgb8 => [raw[0], raw[1], raw[2], 255],
        GxCompTypeClr::Rgbx8 => [raw[0], raw[1], raw[2], 255],
        GxCompTypeClr::Rgba4 => {
            let r = raw[0] >> 4;
            let g = raw[0] & 0x0F;
            let b = raw[1] >> 4;
            let a = raw[1] & 0x0F;
            [(r << 4) | r, (g << 4) | g, (b << 4) | b, (a << 4) | a]
        }
        GxCompTypeClr::Rgba6 => {
            let v = (u32::from(raw[0]) << 16) | (u32::from(raw[1]) << 8) | u32::from(raw[2]);
            let r = ((v >> 18) & 0x3F) as u8;
            let g = ((v >> 12) & 0x3F) as u8;
            let b = ((v >> 6) & 0x3F) as u8;
            let a = (v & 0x3F) as u8;
            [
                (r << 2) | (r >> 4),
                (g << 2) | (g >> 4),
                (b << 2) | (b >> 4),
                (a << 2) | (a >> 4),
            ]
        }
        GxCompTypeClr::Rgba8 => [raw[0], raw[1], raw[2], raw[3]],
    }
}
