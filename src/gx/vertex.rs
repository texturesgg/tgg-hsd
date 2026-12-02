//! Triangulated vertex decoder for GX `PObj` display lists and attribute buffers.

use crate::DatFile;
use crate::gx::display_list::{PrimitiveGroup, RawVertex};
use crate::gx::{GxAttrName, GxAttrType, GxPrimitiveType};
use crate::hsd::pobj::GxAttribute;

/// One decoded vertex with position, normal/NBT, color, UVs, and envelope matrix selector.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecodedVertex {
    /// Vertex position `[x, y, z]`.
    pub position: [f32; 3],
    /// Vertex normal `[x, y, z]`.
    pub normal: [f32; 3],
    /// Binormal (valid when `has_nbt` is `true`).
    pub binormal: [f32; 3],
    /// Tangent (valid when `has_nbt` is `true`).
    pub tangent: [f32; 3],
    /// `true` when an indexed `GX_VA_NBT` attribute decoded for this vertex.
    pub has_nbt: bool,
    /// Texture coordinates `TEX0..=TEX7`.
    pub tex_coords: [[f32; 2]; 8],
    /// Bitmask of populated texture coordinate sets (`1 << set`).
    pub tex_coord_mask: u8,
    /// Vertex color channel 0 in `0.0..=1.0` RGBA (defaults to opaque white).
    pub color0: [f32; 4],
    /// `true` when `GX_VA_CLR0` was present on the `PObj`.
    pub has_color0: bool,
    /// Vertex color channel 1 in `0.0..=1.0` RGBA (defaults to opaque white).
    pub color1: [f32; 4],
    /// `true` when `GX_VA_CLR1` was present on the `PObj`.
    pub has_color1: bool,
    /// Raw GX `PNMTXIDX` selector (divide by 3 for envelope array index).
    pub pn_mtx_idx: u16,
}

/// One triangle as three indices into [`DecodedPrimitive::vertices`].
pub type Triangle = [usize; 3];

/// Decoded vertices and triangulated indices for one `PObj`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecodedPrimitive {
    /// Decoded vertices.
    pub vertices: Vec<DecodedVertex>,
    /// Triangulated face indices.
    pub triangles: Vec<Triangle>,
}

impl DecodedPrimitive {
    /// Removes index-degenerate and zero-area triangles (such as `GX_TRIANGLESTRIP`
    /// restart stitching triangles), returning the number of triangles removed.
    pub fn strip_degenerate_triangles(&mut self) -> usize {
        let before = self.triangles.len();
        let verts = &self.vertices;
        self.triangles.retain(|&[i0, i1, i2]| {
            if i0 == i1 || i1 == i2 || i2 == i0 {
                return false;
            }
            let (Some(v0), Some(v1), Some(v2)) = (verts.get(i0), verts.get(i1), verts.get(i2)) else {
                return false;
            };
            let ax = v1.position[0] - v0.position[0];
            let ay = v1.position[1] - v0.position[1];
            let az = v1.position[2] - v0.position[2];
            let bx = v2.position[0] - v0.position[0];
            let by = v2.position[1] - v0.position[1];
            let bz = v2.position[2] - v0.position[2];
            let cx = ay * bz - az * by;
            let cy = az * bx - ax * bz;
            let cz = ax * by - ay * bx;
            (cx * cx + cy * cy + cz * cz) >= 1e-12
        });
        before - self.triangles.len()
    }
}

/// Decodes and triangulates all `primitive_groups` from a `PObj` against `attributes` in `dat`.
#[must_use]
pub fn decode_primitives(
    dat: &DatFile,
    attributes: &[GxAttribute],
    primitive_groups: &[PrimitiveGroup],
) -> DecodedPrimitive {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();

    for group in primitive_groups {
        let base_idx = vertices.len();
        for raw in &group.vertices {
            vertices.push(decode_vertex(dat, attributes, raw));
        }

        let count = group.vertices.len();
        match group.primitive_type {
            GxPrimitiveType::Triangles => {
                for i in (0..count).step_by(3) {
                    if i + 2 < count {
                        triangles.push([base_idx + i, base_idx + i + 1, base_idx + i + 2]);
                    }
                }
            }
            GxPrimitiveType::TriangleStrip => {
                for i in 0..count.saturating_sub(2) {
                    if i % 2 == 0 {
                        triangles.push([base_idx + i, base_idx + i + 1, base_idx + i + 2]);
                    } else {
                        triangles.push([base_idx + i + 1, base_idx + i, base_idx + i + 2]);
                    }
                }
            }
            GxPrimitiveType::TriangleFan => {
                for i in 1..count.saturating_sub(1) {
                    triangles.push([base_idx, base_idx + i, base_idx + i + 1]);
                }
            }
            GxPrimitiveType::Quads => {
                for i in (0..count).step_by(4) {
                    if i + 3 < count {
                        triangles.push([base_idx + i, base_idx + i + 1, base_idx + i + 2]);
                        triangles.push([base_idx + i, base_idx + i + 2, base_idx + i + 3]);
                    }
                }
            }
            GxPrimitiveType::Lines | GxPrimitiveType::LineStrip | GxPrimitiveType::Points => {}
        }
    }

    DecodedPrimitive { vertices, triangles }
}

fn decode_vertex(dat: &DatFile, attributes: &[GxAttribute], raw: &RawVertex) -> DecodedVertex {
    let mut vtx = DecodedVertex {
        color0: [1.0, 1.0, 1.0, 1.0],
        color1: [1.0, 1.0, 1.0, 1.0],
        pn_mtx_idx: u16::from(raw.pn_mtx_idx.unwrap_or(0)),
        ..Default::default()
    };

    for attr in attributes {
        match attr.attr_name {
            GxAttrName::Position => {
                if let Some(idx) = raw.position_idx
                    && attr.attr_type != GxAttrType::Direct
                {
                    let f = attr.decode_at(dat, idx);
                    if f.len() >= 3 {
                        vtx.position = [f[0], f[1], f[2]];
                    } else if f.len() >= 2 {
                        vtx.position = [f[0], f[1], 0.0];
                    }
                }
            }
            GxAttrName::Normal => {
                if let Some(idx) = raw.normal_idx
                    && attr.attr_type != GxAttrType::Direct
                {
                    let f = attr.decode_at(dat, idx);
                    if f.len() >= 3 {
                        vtx.normal = [f[0], f[1], f[2]];
                    }
                }
            }
            GxAttrName::NormalBinormalTangent => {
                if let Some(idx) = raw.normal_idx
                    && let Some([n, b, t]) = attr.decode_nbt_at(dat, idx)
                {
                    vtx.normal = n;
                    vtx.binormal = b;
                    vtx.tangent = t;
                    vtx.has_nbt = true;
                }
            }
            name if name.is_tex_coord() => {
                let set = name as usize - GxAttrName::Tex0 as usize;
                if let Some(idx) = raw.tex_coord_idx[set]
                    && matches!(attr.attr_type, GxAttrType::Index8 | GxAttrType::Index16)
                {
                    let f = attr.decode_at(dat, idx);
                    if f.len() >= 2 {
                        vtx.tex_coords[set] = [f[0], f[1]];
                        vtx.tex_coord_mask |= 1 << set;
                    }
                }
            }
            GxAttrName::Color0 => {
                if let Some(color) = raw.color0_direct {
                    vtx.color0 = color.rgba.map(|c| f32::from(c) / 255.0);
                    vtx.has_color0 = true;
                } else if let Some(idx) = raw.color0_idx
                    && attr.attr_type != GxAttrType::Direct
                {
                    let f = attr.decode_at(dat, idx);
                    if f.len() >= 4 {
                        vtx.color0 = [f[0], f[1], f[2], f[3]];
                        vtx.has_color0 = true;
                    }
                }
            }
            GxAttrName::Color1 => {
                if let Some(color) = raw.color1_direct {
                    vtx.color1 = color.rgba.map(|c| f32::from(c) / 255.0);
                    vtx.has_color1 = true;
                } else if let Some(idx) = raw.color1_idx
                    && attr.attr_type != GxAttrType::Direct
                {
                    let f = attr.decode_at(dat, idx);
                    if f.len() >= 4 {
                        vtx.color1 = [f[0], f[1], f[2], f[3]];
                        vtx.has_color1 = true;
                    }
                }
            }
            _ => {}
        }
    }

    vtx
}
