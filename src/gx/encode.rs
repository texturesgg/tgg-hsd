//! GX geometry & `HSD_PObjDesc` builder for authoring meshes on a [`BlockGraph`].
//!
//! Emits 32-byte-aligned vertex attribute buffers, a 32-byte-aligned `GX_TRIANGLES`
//! display list, a `GX_VA_NULL`-terminated `HSD_VtxDescList`, optional `HSD_EnvelopeDesc`
//! weight chains, and the owning `HSD_PObjDesc` block.

use std::collections::HashMap;

use thiserror::Error;

use crate::gx::{GxAttrName, GxAttrType, GxCompType, GxCompTypeClr, GxPrimitiveType};
use crate::hsd::pobj::flags as pobj_flags;
use crate::{BlockGraph, BlockId};

/// Maximum distinct envelope matrices per GX `PObj` (`PNMTXIDX` `0, 3, ..., 27`).
pub const MAX_GX_ENVELOPES_PER_POBJ: usize = 10;

/// One input vertex for [`build_pobj`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    /// Vertex position `[x, y, z]`.
    pub position: [f32; 3],
    /// Optional vertex normal `[x, y, z]`.
    pub normal: Option<[f32; 3]>,
    /// Optional `TEX0` coordinate `[u, v]`.
    pub tex0: Option<[f32; 2]>,
    /// Optional `CLR0` vertex color `[r, g, b, a]`.
    pub color0: Option<[u8; 4]>,
    /// Envelope index (`0..envelopes.len()`) when building an enveloped `PObj`.
    pub envelope_index: u8,
}

/// One skinning envelope entry (list of `(joint_block, weight)` pairs).
#[derive(Debug, Clone, PartialEq)]
pub struct EnvelopeSpec {
    /// Influencing `JObj` blocks and their weights.
    pub weights: Vec<(BlockId, f32)>,
}

/// Mesh geometry input for [`build_pobj`].
#[derive(Debug, Clone, PartialEq)]
pub struct MeshInput {
    /// Mesh vertices.
    pub vertices: Vec<MeshVertex>,
    /// Triangle vertex indices (`triangles.len() * 3` vertices emitted).
    pub triangles: Vec<[usize; 3]>,
    /// Optional skinning envelopes (`ENVELOPE` mode when non-empty; max [`MAX_GX_ENVELOPES_PER_POBJ`]).
    pub envelopes: Vec<EnvelopeSpec>,
    /// Optional single-joint bind target (`SKIN` mode when `envelopes` is empty).
    pub bind_joint: Option<BlockId>,
}

/// Build options for [`build_pobj`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PObjBuildOptions {
    /// `PObj` culling flags (`pobj::flags::CULLFRONT`, `CULLBACK`, or `0`).
    pub cull_flags: u16,
    /// Optional `next` `PObj` block to link at `+0x04`.
    pub next_pobj: Option<BlockId>,
}

impl Default for PObjBuildOptions {
    fn default() -> Self {
        Self {
            cull_flags: pobj_flags::CULLBACK,
            next_pobj: None,
        }
    }
}

/// Error building a `PObj` onto a [`BlockGraph`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum PObjBuildError {
    /// No triangles were supplied.
    #[error("mesh has no triangles")]
    EmptyMesh,
    /// A triangle index exceeds `vertices.len()`.
    #[error("triangle vertex index {index} is out of bounds (vertices: {vertex_count})")]
    VertexIndexOutOfBounds {
        /// Invalid index.
        index: usize,
        /// Available vertex count.
        vertex_count: usize,
    },
    /// More than 10 envelopes were supplied for a single `PObj` (GX hardware limit).
    #[error("envelope count {count} exceeds GX per-PObj limit of {limit}")]
    TooManyEnvelopes {
        /// Supplied envelope count.
        count: usize,
        /// Hardware limit (10).
        limit: usize,
    },
    /// A vertex references an `envelope_index` outside `0..envelopes.len()`.
    #[error("vertex envelope index {index} is out of bounds (envelopes: {envelope_count})")]
    EnvelopeIndexOutOfBounds {
        /// Invalid envelope index.
        index: u8,
        /// Available envelope count.
        envelope_count: usize,
    },
    /// More than 65,535 unique entries in one attribute buffer or display-list primitive batch.
    #[error("mesh exceeds 16-bit GX index/count limits")]
    IndexOverflow,
}

/// Encodes `mesh` into 32-byte-aligned GX vertex buffers, a 32-byte-aligned display list,
/// `HSD_VtxDescList`, optional `HSD_EnvelopeDesc` chains, and an `HSD_PObjDesc` block on `graph`.
///
/// Returns the [`BlockId`] of the newly created `HSD_PObjDesc`.
pub fn build_pobj(
    graph: &mut BlockGraph,
    mesh: &MeshInput,
    options: &PObjBuildOptions,
) -> Result<BlockId, PObjBuildError> {
    if mesh.triangles.is_empty() {
        return Err(PObjBuildError::EmptyMesh);
    }
    if mesh.envelopes.len() > MAX_GX_ENVELOPES_PER_POBJ {
        return Err(PObjBuildError::TooManyEnvelopes {
            count: mesh.envelopes.len(),
            limit: MAX_GX_ENVELOPES_PER_POBJ,
        });
    }

    let has_envelopes = !mesh.envelopes.is_empty();
    let has_normals = mesh.vertices.iter().any(|v| v.normal.is_some());
    let has_colors = mesh.vertices.iter().any(|v| v.color0.is_some());
    let has_tex0 = mesh.vertices.iter().any(|v| v.tex0.is_some());

    // Validate indices and deduplicate vertex attribute entries by exact bit pattern.
    let mut pos_map: HashMap<[u32; 3], u16> = HashMap::new();
    let mut pos_buf: Vec<u8> = Vec::new();
    let mut nrm_map: HashMap<[u32; 3], u16> = HashMap::new();
    let mut nrm_buf: Vec<u8> = Vec::new();
    let mut clr_map: HashMap<[u8; 4], u16> = HashMap::new();
    let mut clr_buf: Vec<u8> = Vec::new();
    let mut tex_map: HashMap<[u32; 2], u16> = HashMap::new();
    let mut tex_buf: Vec<u8> = Vec::new();

    struct Corner {
        pn_mtx: u8,
        pos_idx: u16,
        nrm_idx: u16,
        clr_idx: u16,
        tex_idx: u16,
    }

    let mut corners = Vec::with_capacity(mesh.triangles.len() * 3);
    for tri in &mesh.triangles {
        for &vi in tri {
            let v = mesh.vertices.get(vi).ok_or(PObjBuildError::VertexIndexOutOfBounds {
                index: vi,
                vertex_count: mesh.vertices.len(),
            })?;
            if has_envelopes && usize::from(v.envelope_index) >= mesh.envelopes.len() {
                return Err(PObjBuildError::EnvelopeIndexOutOfBounds {
                    index: v.envelope_index,
                    envelope_count: mesh.envelopes.len(),
                });
            }

            let pos_key = v.position.map(f32::to_bits);
            let pos_idx = intern_f32_array(&mut pos_map, &mut pos_buf, pos_key)?;

            let nrm_idx = if has_normals {
                let n = v.normal.unwrap_or([0.0, 1.0, 0.0]).map(f32::to_bits);
                intern_f32_array(&mut nrm_map, &mut nrm_buf, n)?
            } else {
                0
            };

            let clr_idx = if has_colors {
                let c = v.color0.unwrap_or([255, 255, 255, 255]);
                if let Some(&idx) = clr_map.get(&c) {
                    idx
                } else {
                    let idx = u16::try_from(clr_map.len()).map_err(|_| PObjBuildError::IndexOverflow)?;
                    clr_buf.extend_from_slice(&c);
                    clr_map.insert(c, idx);
                    idx
                }
            } else {
                0
            };

            let tex_idx = if has_tex0 {
                let t = v.tex0.unwrap_or([0.0, 0.0]).map(f32::to_bits);
                intern_f32_array(&mut tex_map, &mut tex_buf, t)?
            } else {
                0
            };

            corners.push(Corner {
                pn_mtx: v.envelope_index.saturating_mul(3),
                pos_idx,
                nrm_idx,
                clr_idx,
                tex_idx,
            });
        }
    }

    // Choose Index8 vs Index16 per attribute based on unique count.
    let pos_type = index_type(pos_map.len());
    let nrm_type = index_type(nrm_map.len());
    let clr_type = index_type(clr_map.len());
    let tex_type = index_type(tex_map.len());

    // Emit GX_TRIANGLES display list (chunked to <= 65535 = 21845*3 vertices per command, padded to 32 bytes).
    let mut dl = Vec::new();
    const MAX_VERTS_PER_CMD: usize = 65_535;
    for chunk in corners.chunks(MAX_VERTS_PER_CMD) {
        dl.push(GxPrimitiveType::Triangles as u8);
        dl.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
        for c in chunk {
            if has_envelopes {
                dl.push(c.pn_mtx);
            }
            push_index(&mut dl, pos_type, c.pos_idx);
            if has_normals {
                push_index(&mut dl, nrm_type, c.nrm_idx);
            }
            if has_colors {
                push_index(&mut dl, clr_type, c.clr_idx);
            }
            if has_tex0 {
                push_index(&mut dl, tex_type, c.tex_idx);
            }
        }
    }
    let dl_padded = (dl.len() + 31) & !31;
    dl.resize(dl_padded, 0);
    let n_display = u16::try_from(dl.len() / 32).map_err(|_| PObjBuildError::IndexOverflow)?;
    let dl_block = graph.add_aligned_block(dl, 32);

    // Emit 32-byte-aligned vertex attribute buffers.
    let pos_block = graph.add_aligned_block(pos_buf, 32);
    let nrm_block = has_normals.then(|| graph.add_aligned_block(nrm_buf, 32));
    let clr_block = has_colors.then(|| graph.add_aligned_block(clr_buf, 32));
    let tex_block = has_tex0.then(|| graph.add_aligned_block(tex_buf, 32));

    // Build HSD_VtxDescList (0x18 bytes per entry + GX_VA_NULL terminator).
    type AttrEntry = (GxAttrName, GxAttrType, u32, u32, u8, u16, Option<BlockId>);
    let mut attr_entries: Vec<AttrEntry> = Vec::new();
    if has_envelopes {
        attr_entries.push((
            GxAttrName::PosNrmMtxIdx,
            GxAttrType::Direct,
            0,
            GxCompType::UInt8 as u32,
            0,
            0,
            None,
        ));
    }
    attr_entries.push((
        GxAttrName::Position,
        pos_type,
        1, // GX_POS_XYZ
        GxCompType::Float as u32,
        0,
        12,
        Some(pos_block),
    ));
    if let Some(nb) = nrm_block {
        attr_entries.push((
            GxAttrName::Normal,
            nrm_type,
            0, // GX_NRM_XYZ
            GxCompType::Float as u32,
            0,
            12,
            Some(nb),
        ));
    }
    if let Some(cb) = clr_block {
        attr_entries.push((
            GxAttrName::Color0,
            clr_type,
            1, // GX_CLR_RGBA
            GxCompTypeClr::Rgba8 as u32,
            0,
            4,
            Some(cb),
        ));
    }
    if let Some(tb) = tex_block {
        attr_entries.push((
            GxAttrName::Tex0,
            tex_type,
            1, // GX_TEX_ST
            GxCompType::Float as u32,
            0,
            8,
            Some(tb),
        ));
    }

    let vtx_desc_len = (attr_entries.len() + 1) * 0x18;
    let vtx_desc_block = graph.add_block(vec![0u8; vtx_desc_len]);
    {
        let blk = graph.block_mut(vtx_desc_block).expect("vtx_desc_block");
        for (idx, &(name, atype, cnt, ctype, scale, stride, buf_blk)) in attr_entries.iter().enumerate() {
            let base = idx * 0x18;
            blk.write_u32(base, name as u32);
            blk.write_u32(base + 0x04, atype as u32);
            blk.write_u32(base + 0x08, cnt);
            blk.write_u32(base + 0x0C, ctype);
            blk.write_u8(base + 0x10, scale);
            blk.write_u16(base + 0x12, stride);
            if let Some(target) = buf_blk {
                blk.set_reloc((base + 0x14) as u32, target, 0);
            }
        }
        // GX_VA_NULL terminator.
        let term = attr_entries.len() * 0x18;
        blk.write_u32(term, GxAttrName::Null as u32);
    }

    // Build optional HSD_EnvelopeDesc** table and weight lists.
    let (mode_flags, union_block) = if has_envelopes {
        let mut env_blocks = Vec::with_capacity(mesh.envelopes.len());
        for env in &mesh.envelopes {
            let len = (env.weights.len() + 1) * 8;
            let eb = graph.add_block(vec![0u8; len]);
            let blk = graph.block_mut(eb).expect("env_block");
            for (i, &(joint, weight)) in env.weights.iter().enumerate() {
                blk.set_reloc((i * 8) as u32, joint, 0);
                blk.write_f32(i * 8 + 4, weight);
            }
            env_blocks.push(eb);
        }
        let table_block = graph.add_block(vec![0u8; (env_blocks.len() + 1) * 4]);
        let tbl = graph.block_mut(table_block).expect("env_table");
        for (i, &eb) in env_blocks.iter().enumerate() {
            tbl.set_reloc((i * 4) as u32, eb, 0);
        }
        (pobj_flags::ENVELOPE, Some(table_block))
    } else {
        (pobj_flags::SKIN, mesh.bind_joint)
    };

    // Build HSD_PObjDesc (0x18 bytes).
    let pobj_block = graph.add_block(vec![0u8; 0x18]);
    {
        let blk = graph.block_mut(pobj_block).expect("pobj_block");
        if let Some(next) = options.next_pobj {
            blk.set_reloc(0x04, next, 0);
        }
        blk.set_reloc(0x08, vtx_desc_block, 0);
        blk.write_u16(0x0C, (options.cull_flags & pobj_flags::CULL_MASK) | mode_flags);
        blk.write_u16(0x0E, n_display);
        blk.set_reloc(0x10, dl_block, 0);
        if let Some(u) = union_block {
            blk.set_reloc(0x14, u, 0);
        }
    }

    Ok(pobj_block)
}

fn intern_f32_array<const N: usize>(
    map: &mut HashMap<[u32; N], u16>,
    buf: &mut Vec<u8>,
    key: [u32; N],
) -> Result<u16, PObjBuildError> {
    if let Some(&idx) = map.get(&key) {
        return Ok(idx);
    }
    let idx = u16::try_from(map.len()).map_err(|_| PObjBuildError::IndexOverflow)?;
    for bits in key {
        buf.extend_from_slice(&bits.to_be_bytes());
    }
    map.insert(key, idx);
    Ok(idx)
}

const fn index_type(unique_count: usize) -> GxAttrType {
    if unique_count <= 256 {
        GxAttrType::Index8
    } else {
        GxAttrType::Index16
    }
}

fn push_index(dl: &mut Vec<u8>, atype: GxAttrType, idx: u16) {
    match atype {
        GxAttrType::Index8 => dl.push(idx as u8),
        GxAttrType::Index16 => dl.extend_from_slice(&idx.to_be_bytes()),
        GxAttrType::None | GxAttrType::Direct => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DatFile;
    use crate::gx::display_list::decode_display_list;
    use crate::gx::vertex::decode_primitives;
    use crate::hsd::PObj;
    use crate::raw::graph::RootEntry;

    #[test]
    fn build_pobj_round_trips_through_display_list_and_vertex_decoder() {
        let mut graph = BlockGraph::new();
        let j0 = graph.add_block(vec![0u8; 0x40]);
        let j1 = graph.add_block(vec![0u8; 0x40]);

        let mesh = MeshInput {
            vertices: vec![
                MeshVertex {
                    position: [0.0, 0.0, 0.0],
                    normal: Some([0.0, 0.0, 1.0]),
                    tex0: Some([0.0, 0.0]),
                    color0: Some([255, 0, 0, 255]),
                    envelope_index: 0,
                },
                MeshVertex {
                    position: [1.0, 0.0, 0.0],
                    normal: Some([0.0, 0.0, 1.0]),
                    tex0: Some([1.0, 0.0]),
                    color0: Some([0, 255, 0, 255]),
                    envelope_index: 1,
                },
                MeshVertex {
                    position: [0.0, 1.0, 0.0],
                    normal: Some([0.0, 0.0, 1.0]),
                    tex0: Some([0.0, 1.0]),
                    color0: Some([0, 0, 255, 255]),
                    envelope_index: 0,
                },
            ],
            triangles: vec![[0, 1, 2]],
            envelopes: vec![
                EnvelopeSpec {
                    weights: vec![(j0, 1.0)],
                },
                EnvelopeSpec {
                    weights: vec![(j0, 0.5), (j1, 0.5)],
                },
            ],
            bind_joint: None,
        };

        let pobj_blk = build_pobj(&mut graph, &mesh, &PObjBuildOptions::default()).expect("build_pobj");
        graph.roots.push(RootEntry {
            name: "test_pobj".into(),
            block: pobj_blk,
            offset: 0,
        });

        let bytes = graph.to_bytes().expect("to_bytes");
        let dat = DatFile::parse(&bytes).expect("parse");
        let pobj_off = dat.roots[0].data_offset;
        let pobj = PObj::parse(&dat, pobj_off).expect("PObj::parse");

        let dl_off = pobj.display_list_offset.expect("dl offset");
        assert_eq!(dl_off % 32, 0, "display list must be 32-byte aligned");
        let groups = decode_display_list(&dat, dl_off, pobj.display_list_byte_len(), &pobj.attributes).expect("dl");
        let prim = decode_primitives(&dat, &pobj.attributes, &groups);
        assert_eq!(prim.triangles, vec![[0, 1, 2]]);
        assert_eq!(prim.vertices[0].position, [0.0, 0.0, 0.0]);
        assert_eq!(prim.vertices[1].position, [1.0, 0.0, 0.0]);
        assert_eq!(prim.vertices[1].pn_mtx_idx, 3);
        assert_eq!(prim.vertices[2].tex_coords[0], [0.0, 1.0]);
        assert_eq!(prim.vertices[2].color0, [0.0, 0.0, 1.0, 1.0]);

        let envs = pobj.parse_envelopes(&dat, 16, 64).expect("envelopes");
        assert_eq!(envs.len(), 2);
        assert_eq!(envs[1].weights.len(), 2);
        assert_eq!(envs[1].weights[0].weight, 0.5);
    }
}
