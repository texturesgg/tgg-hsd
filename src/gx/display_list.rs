//! Bounded GX display-list primitive decoder for `PObj` geometry batches.

use thiserror::Error;

use crate::DatFile;
use crate::gx::{GxAttrName, GxAttrType, GxCompTypeClr, GxPrimitiveType};
use crate::hsd::pobj::GxAttribute;

/// One decoded primitive batch (`GX_TRIANGLESTRIP`, `GX_TRIANGLES`, `GX_QUADS`, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimitiveGroup {
    /// GX primitive opcode.
    pub primitive_type: GxPrimitiveType,
    /// Vertices in display-list order.
    pub vertices: Vec<RawVertex>,
}

/// An inline (`GX_DIRECT`) vertex color read from a display list, together with its file offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectColor {
    /// Decoded RGBA8 color as GameCube GX hardware expands it.
    pub rgba: [u8; 4],
    /// Data-section byte offset of the encoded color in the display list.
    pub offset: u32,
}

/// One vertex entry read from a GX display list (indices into attribute buffers or inline values).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawVertex {
    /// Optional `GX_VA_PNMTXIDX` (divided by 3 in GX matrix memory).
    pub pn_mtx_idx: Option<u8>,
    /// Position attribute index.
    pub position_idx: Option<u16>,
    /// Normal (or NBT) attribute index.
    pub normal_idx: Option<u16>,
    /// Color 0 attribute index (when indexed).
    pub color0_idx: Option<u16>,
    /// Direct RGBA8 color 0 and its display-list offset (when `GX_DIRECT`).
    pub color0_direct: Option<DirectColor>,
    /// Color 1 attribute index (when indexed).
    pub color1_idx: Option<u16>,
    /// Direct RGBA8 color 1 and its display-list offset (when `GX_DIRECT`).
    pub color1_direct: Option<DirectColor>,
    /// Texture coordinate indices `Tex0..=Tex7`.
    pub tex_coord_idx: [Option<u16>; 8],
}

/// Resource budgets enforced while decoding a GX display list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayListLimits {
    /// Maximum total vertices across all primitive groups.
    pub vertices: usize,
    /// Maximum number of primitive groups.
    pub primitive_groups: usize,
    /// Maximum total vertex × attribute decode operations.
    pub vertex_attribute_decodes: usize,
}

impl DisplayListLimits {
    /// Unbounded resource limits (`usize::MAX` for every counter).
    pub const UNLIMITED: Self = Self {
        vertices: usize::MAX,
        primitive_groups: usize::MAX,
        vertex_attribute_decodes: usize::MAX,
    };
}

impl Default for DisplayListLimits {
    fn default() -> Self {
        Self::UNLIMITED
    }
}

/// Resource budget exceeded while decoding a GX display list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DisplayListLimitExceeded {
    /// Total vertices exceeded [`DisplayListLimits::vertices`].
    #[error("GX display list exceeds the vertex budget of {limit}")]
    Vertices {
        /// Configured vertex budget.
        limit: usize,
    },
    /// Primitive group count exceeded [`DisplayListLimits::primitive_groups`].
    #[error("GX display list exceeds the primitive-group budget of {limit}")]
    PrimitiveGroups {
        /// Configured primitive-group budget.
        limit: usize,
    },
    /// Total vertex × attribute decodes exceeded [`DisplayListLimits::vertex_attribute_decodes`].
    #[error("GX display list exceeds the vertex-attribute decode budget of {limit}")]
    VertexAttributeDecodes {
        /// Configured vertex-attribute decode budget.
        limit: usize,
    },
}

/// Error decoding a GX display list. Offsets are into the DAT data section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DisplayListError {
    /// A configured [`DisplayListLimits`] budget was exceeded.
    #[error(transparent)]
    Limit(#[from] DisplayListLimitExceeded),
    /// Display list slice lies outside the archive's data section.
    #[error("GX display list at {offset:#010x} (len {len:#x}) runs past the data section")]
    OutOfBounds {
        /// Data-section offset.
        offset: u32,
        /// Byte length.
        len: usize,
    },
    /// Unrecognized GX command byte.
    #[error("GX display list byte {opcode:#04x} at {offset:#010x} is not a draw command")]
    UnknownOpcode {
        /// Data-section offset of the unrecognized command byte.
        offset: u32,
        /// Raw opcode byte.
        opcode: u8,
    },
    /// Unexpected end of display list inside a primitive group.
    #[error("GX display list ends inside the primitive group at {offset:#010x}")]
    Truncated {
        /// Data-section offset of the truncated primitive group.
        offset: u32,
    },
    /// Direct (`GX_DIRECT`) attribute is not a color or matrix index.
    #[error("vertex attribute {name:?} is direct; only colors and matrix indices are read direct")]
    UnsupportedDirectAttribute {
        /// Offending attribute name.
        name: GxAttrName,
    },
    /// Direct color attribute carries a numeric component type instead of a [`GxCompTypeClr`].
    #[error("direct {name:?} has a number component type, not a color format")]
    NotAColorFormat {
        /// Offending color attribute name.
        name: GxAttrName,
    },
}

/// Decodes a `PObj` display list at `offset` (`byte_len` bytes) using `attributes` without
/// explicit resource limits.
pub fn decode_display_list(
    dat: &DatFile,
    offset: u32,
    byte_len: usize,
    attributes: &[GxAttribute],
) -> Result<Vec<PrimitiveGroup>, DisplayListError> {
    decode_display_list_limited(dat, offset, byte_len, attributes, DisplayListLimits::UNLIMITED)
}

/// Decodes a `PObj` display list at `offset` (`byte_len` bytes) using `attributes`, enforcing
/// `limits` before allocating vertex buffers.
pub fn decode_display_list_limited(
    dat: &DatFile,
    offset: u32,
    byte_len: usize,
    attributes: &[GxAttribute],
    limits: DisplayListLimits,
) -> Result<Vec<PrimitiveGroup>, DisplayListError> {
    let bytes = dat
        .data_slice(offset, byte_len)
        .ok_or(DisplayListError::OutOfBounds { offset, len: byte_len })?;
    let at = |pos: usize| offset + pos as u32;

    let mut groups = Vec::new();
    let mut total_vertices = 0usize;
    let mut total_vertex_attribute_decodes = 0usize;
    let mut pos = 0usize;

    while pos < bytes.len() {
        let group_start = pos;
        let opcode = bytes[pos];
        pos += 1;
        if opcode == 0x00 {
            continue; // GX_NOP padding
        }
        let Some(primitive_type) = GxPrimitiveType::from_u8(opcode) else {
            return Err(DisplayListError::UnknownOpcode {
                offset: at(group_start),
                opcode,
            });
        };
        let truncated = DisplayListError::Truncated {
            offset: at(group_start),
        };
        let count = bytes
            .get(pos..pos + 2)
            .map(|c| usize::from(u16::from_be_bytes([c[0], c[1]])))
            .ok_or(truncated)?;
        pos += 2;

        if groups.len() >= limits.primitive_groups {
            return Err(DisplayListLimitExceeded::PrimitiveGroups {
                limit: limits.primitive_groups,
            }
            .into());
        }
        total_vertices = total_vertices
            .checked_add(count)
            .filter(|total| *total <= limits.vertices)
            .ok_or(DisplayListLimitExceeded::Vertices { limit: limits.vertices })?;
        let attr_decodes =
            count
                .checked_mul(attributes.len())
                .ok_or(DisplayListLimitExceeded::VertexAttributeDecodes {
                    limit: limits.vertex_attribute_decodes,
                })?;
        total_vertex_attribute_decodes = total_vertex_attribute_decodes
            .checked_add(attr_decodes)
            .filter(|total| *total <= limits.vertex_attribute_decodes)
            .ok_or(DisplayListLimitExceeded::VertexAttributeDecodes {
                limit: limits.vertex_attribute_decodes,
            })?;

        let mut vertices = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            let mut v = RawVertex::default();
            for attr in attributes {
                if attr.attr_name == GxAttrName::Null {
                    continue;
                }
                match attr.attr_type {
                    GxAttrType::None => {}
                    GxAttrType::Index8 => {
                        let idx = u16::from(*bytes.get(pos).ok_or(truncated)?);
                        pos += 1;
                        assign_index(&mut v, attr.attr_name, idx);
                    }
                    GxAttrType::Index16 => {
                        let raw = bytes.get(pos..pos + 2).ok_or(truncated)?;
                        let idx = u16::from_be_bytes([raw[0], raw[1]]);
                        pos += 2;
                        assign_index(&mut v, attr.attr_name, idx);
                    }
                    GxAttrType::Direct => match attr.attr_name {
                        GxAttrName::PosNrmMtxIdx => {
                            v.pn_mtx_idx = Some(*bytes.get(pos).ok_or(truncated)?);
                            pos += 1;
                        }
                        name if name.is_matrix_index() => {
                            let _ = bytes.get(pos).ok_or(truncated)?;
                            pos += 1;
                        }
                        GxAttrName::Color0 | GxAttrName::Color1 => {
                            let format = attr
                                .comp_type
                                .color()
                                .ok_or(DisplayListError::NotAColorFormat { name: attr.attr_name })?;
                            let color_offset = at(pos);
                            let n = format.byte_len();
                            let raw = bytes.get(pos..pos + n).ok_or(truncated)?;
                            let rgba = decode_direct_color(format, raw).ok_or(truncated)?;
                            pos += n;
                            let color = Some(DirectColor {
                                rgba,
                                offset: color_offset,
                            });
                            if attr.attr_name == GxAttrName::Color0 {
                                v.color0_direct = color;
                            } else {
                                v.color1_direct = color;
                            }
                        }
                        name => {
                            return Err(DisplayListError::UnsupportedDirectAttribute { name });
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
        GxAttrName::Color1 => v.color1_idx = Some(idx),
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

/// Encodes an RGBA8 color into the bytes a GX display list holds for `format`.
///
/// Uses nearest-level rounding so `decode_direct_color(format, &encode_direct_color(format, c))`
/// returns the closest representable color, and re-encoding any decoded color reproduces the
/// exact original bytes.
#[must_use]
pub fn encode_direct_color(format: GxCompTypeClr, rgba: [u8; 4]) -> Vec<u8> {
    let [r, g, b, a] = rgba.map(u32::from);
    match format {
        GxCompTypeClr::Rgb565 => {
            let r5 = (r * 31 + 127) / 255;
            let g6 = (g * 63 + 127) / 255;
            let b5 = (b * 31 + 127) / 255;
            (((r5 << 11) | (g6 << 5) | b5) as u16).to_be_bytes().to_vec()
        }
        GxCompTypeClr::Rgb8 => rgba[..3].to_vec(),
        GxCompTypeClr::Rgbx8 => vec![rgba[0], rgba[1], rgba[2], 255],
        GxCompTypeClr::Rgba4 => {
            let nibble = |v: u32| (v * 15 + 127) / 255;
            (((nibble(r) << 12) | (nibble(g) << 8) | (nibble(b) << 4) | nibble(a)) as u16)
                .to_be_bytes()
                .to_vec()
        }
        GxCompTypeClr::Rgba6 => {
            let c6 = |v: u32| (v * 63 + 127) / 255;
            let packed = (c6(r) << 18) | (c6(g) << 12) | (c6(b) << 6) | c6(a);
            packed.to_be_bytes()[1..].to_vec()
        }
        GxCompTypeClr::Rgba8 => rgba.to_vec(),
    }
}

/// Decodes one direct GX color from `bytes` in `format`, using hardware-accurate bit replication
/// (`RGB565`, `RGBA4`, `RGBA6`). Returns `None` if `bytes.len() < format.byte_len()`.
#[must_use]
pub fn decode_direct_color(format: GxCompTypeClr, bytes: &[u8]) -> Option<[u8; 4]> {
    let raw = bytes.get(..format.byte_len())?;
    Some(match format {
        GxCompTypeClr::Rgb565 => {
            let v = u16::from_be_bytes([raw[0], raw[1]]);
            let r = ((v >> 11) & 0x1F) as u8;
            let g = ((v >> 5) & 0x3F) as u8;
            let b = (v & 0x1F) as u8;
            [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2), 255]
        }
        GxCompTypeClr::Rgb8 | GxCompTypeClr::Rgbx8 => [raw[0], raw[1], raw[2], 255],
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gx::{GxCompType, GxComponent};

    fn dat_with_data(data: Vec<u8>) -> DatFile {
        DatFile::from_parts(data, Vec::new(), Vec::new())
    }

    fn limits(vertices: usize, primitive_groups: usize, vertex_attribute_decodes: usize) -> DisplayListLimits {
        DisplayListLimits {
            vertices,
            primitive_groups,
            vertex_attribute_decodes,
        }
    }

    fn direct_color(format: GxCompTypeClr) -> GxAttribute {
        GxAttribute {
            attr_name: GxAttrName::Color0,
            attr_type: GxAttrType::Direct,
            comp_count: 1,
            comp_type: GxComponent::Color(format),
            scale: 0,
            stride: 0,
            buffer_ptr: None,
        }
    }

    #[test]
    fn rejects_claimed_vertices_before_allocating_them() {
        let dat = dat_with_data(vec![0, 0x90, 0xFF, 0xFF]);
        assert_eq!(
            decode_display_list_limited(&dat, 1, 3, &[], limits(10, 10, 10)).unwrap_err(),
            DisplayListLimitExceeded::Vertices { limit: 10 }.into()
        );
    }

    #[test]
    fn rejects_zero_vertex_groups_before_growing_the_group_vector() {
        let dat = dat_with_data(vec![0, 0x90, 0, 0, 0x90, 0, 0]);
        assert_eq!(
            decode_display_list_limited(&dat, 1, 6, &[], limits(10, 1, 10)).unwrap_err(),
            DisplayListLimitExceeded::PrimitiveGroups { limit: 1 }.into()
        );
    }

    #[test]
    fn rejects_vertex_attribute_work_before_allocating_raw_vertices() {
        let dat = dat_with_data(vec![0, 0x90, 0, 2]);
        let attributes = vec![GxAttribute {
            attr_name: GxAttrName::Position,
            attr_type: GxAttrType::Index8,
            comp_count: 1,
            comp_type: GxComponent::Number(GxCompType::UInt8),
            scale: 0,
            stride: 1,
            buffer_ptr: Some(0),
        }];
        assert_eq!(
            decode_display_list_limited(&dat, 1, 3, &attributes, limits(10, 10, 1)).unwrap_err(),
            DisplayListLimitExceeded::VertexAttributeDecodes { limit: 1 }.into()
        );
    }

    #[test]
    fn malformed_display_lists_return_typed_errors() {
        let position = |attr_type| GxAttribute {
            attr_name: GxAttrName::Position,
            attr_type,
            comp_count: 1,
            comp_type: GxComponent::Number(GxCompType::Float),
            scale: 0,
            stride: 12,
            buffer_ptr: Some(0),
        };
        let parse = |data: Vec<u8>, attributes: &[GxAttribute]| {
            let size = data.len();
            decode_display_list_limited(&dat_with_data(data), 0, size, attributes, limits(10, 10, 10))
        };

        assert_eq!(
            parse(vec![0, 0x61, 0, 0], &[]).unwrap_err(),
            DisplayListError::UnknownOpcode {
                offset: 1,
                opcode: 0x61
            }
        );
        assert_eq!(
            parse(vec![0x90, 0], &[]).unwrap_err(),
            DisplayListError::Truncated { offset: 0 }
        );
        assert_eq!(
            parse(vec![0x90, 0, 2, 7], &[position(GxAttrType::Index8)]).unwrap_err(),
            DisplayListError::Truncated { offset: 0 }
        );
        assert_eq!(
            parse(vec![0x90, 0, 1, 0, 0, 0, 0], &[position(GxAttrType::Direct)]).unwrap_err(),
            DisplayListError::UnsupportedDirectAttribute {
                name: GxAttrName::Position
            }
        );
        let miscast = GxAttribute {
            comp_type: GxComponent::Number(GxCompType::UInt8),
            ..direct_color(GxCompTypeClr::Rgb565)
        };
        assert_eq!(
            parse(vec![0x90, 0, 1, 0], &[miscast]).unwrap_err(),
            DisplayListError::NotAColorFormat {
                name: GxAttrName::Color0
            }
        );
        assert_eq!(
            decode_display_list_limited(&dat_with_data(vec![0; 4]), 2, 4, &[], limits(10, 10, 10)).unwrap_err(),
            DisplayListError::OutOfBounds { offset: 2, len: 4 }
        );
    }

    #[test]
    fn direct_colors_record_exact_display_list_offsets() {
        // Pokemon Stadium's platform green (0x670C) and arrow yellow (0xFFE6).
        let dat = dat_with_data(vec![0xAA, 0x90, 0, 2, 0x67, 0x0C, 0xFF, 0xE6]);
        let attributes = [direct_color(GxCompTypeClr::Rgb565)];
        let groups = decode_display_list_limited(&dat, 1, 7, &attributes, limits(10, 10, 10)).unwrap();
        let vertices = &groups[0].vertices;
        assert_eq!(
            vertices[0].color0_direct,
            Some(DirectColor {
                rgba: [99, 227, 99, 255],
                offset: 4,
            })
        );
        assert_eq!(vertices[1].color0_direct.map(|c| c.offset), Some(6));
    }

    #[test]
    fn direct_color_round_trips_and_approximates_nearest_level() {
        for format in 0..6 {
            let kind = GxCompTypeClr::from_u32(format).unwrap();
            for rgba in [[0, 0, 0, 0], [255; 4], [99, 227, 99, 255], [13, 130, 201, 77]] {
                let bytes = encode_direct_color(kind, rgba);
                assert_eq!(bytes.len(), kind.byte_len());
                let read = decode_direct_color(kind, &bytes).unwrap();
                assert_eq!(encode_direct_color(kind, read), bytes, "{kind:?} {rgba:?}");
                let channels = if kind.has_alpha() { 4 } else { 3 };
                for ch in 0..channels {
                    let err = read[ch].abs_diff(rgba[ch]);
                    assert!(err <= 9, "{kind:?} {rgba:?} read {read:?}");
                }
            }
        }
        assert_eq!(
            encode_direct_color(GxCompTypeClr::Rgb565, [99, 227, 99, 255]),
            [0x67, 0x0C]
        );
    }
}
