//! GX geometry & `HSD_PObjDesc` builder for authoring meshes on a [`BlockGraph`].
//!
//! Emits 32-byte-aligned vertex attribute buffers, a 32-byte-aligned display list
//! (`GX_TRIANGLESTRIP` batches for connected strips plus `GX_TRIANGLES` for isolated
//! triangles, or raw `GX_TRIANGLES` when [`PObjBuildOptions::stripify`] is `false`),
//! a `GX_VA_NULL`-terminated `HSD_VtxDescList`, optional `HSD_EnvelopeDesc` weight chains,
//! and the owning `HSD_PObjDesc` block.

use std::collections::HashMap;

use thiserror::Error;

use crate::gx::{GxAttrName, GxAttrType, GxCompType, GxCompTypeClr, GxPrimitiveType};
use crate::hsd::pobj::flags as pobj_flags;
use crate::{BlockGraph, BlockId};

/// Maximum distinct envelope matrices per GX `PObj` (`PNMTXIDX` `0, 3, ..., 27`).
pub const MAX_GX_ENVELOPES_PER_POBJ: usize = 10;

/// One input vertex for [`build_pobj`] and [`build_pobj_chain`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    /// Vertex position `[x, y, z]`.
    pub position: [f32; 3],
    /// Optional vertex normal `[x, y, z]`.
    pub normal: Option<[f32; 3]>,
    /// Optional `TEX0` coordinate `[u, v]`.
    pub tex0: Option<[f32; 2]>,
    /// Optional `TEX1..=TEX7` coordinates (`tex_coords_extra[0]` is `TEX1`, etc.).
    pub tex_coords_extra: [Option<[f32; 2]>; 7],
    /// Optional `CLR0` vertex color `[r, g, b, a]`.
    pub color0: Option<[u8; 4]>,
    /// Optional `CLR1` vertex color `[r, g, b, a]`.
    pub color1: Option<[u8; 4]>,
    /// Envelope index (`0..envelopes.len()`) when building an enveloped `PObj`, or
    /// `0`/`1` when using `POBJ_SKIN` with `bind_joint` (`0` = owning `JObj`, `1` = `bind_joint`).
    pub envelope_index: u8,
}

impl Default for MeshVertex {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            normal: None,
            tex0: None,
            tex_coords_extra: [None; 7],
            color0: None,
            color1: None,
            envelope_index: 0,
        }
    }
}

impl MeshVertex {
    /// Returns the UV coordinate for `set` (`0..=7`), if populated.
    #[must_use]
    pub const fn tex_coord(&self, set: usize) -> Option<[f32; 2]> {
        match set {
            0 => self.tex0,
            1..=7 => self.tex_coords_extra[set - 1],
            _ => None,
        }
    }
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
    ///
    /// When set on a `SKIN` `PObj`, `build_pobj` emits `GX_VA_PNMTXIDX`: if every vertex has
    /// `envelope_index == 0`, vertices bind to `GX_PNMTX1` (`3`, i.e. `bind_joint`); if any
    /// vertex sets `envelope_index == 1`, vertices with `0` use `GX_PNMTX0` (the owning `JObj`)
    /// and vertices with `1` use `GX_PNMTX1` (`bind_joint`).
    pub bind_joint: Option<BlockId>,
}

/// Build options for [`build_pobj`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PObjBuildOptions {
    /// `PObj` culling flags (`pobj::flags::CULLFRONT`, `CULLBACK`, or `0`).
    pub cull_flags: u16,
    /// Optional `next` `PObj` block to link at `+0x04`.
    pub next_pobj: Option<BlockId>,
    /// Pack connected triangles into lossless `GX_TRIANGLESTRIP` batches (default: `true`).
    ///
    /// Set to `false` to emit raw `GX_TRIANGLES` in input order (for example, when preserving
    /// back-to-front draw order on translucent meshes).
    pub stripify: bool,
}

impl Default for PObjBuildOptions {
    fn default() -> Self {
        Self {
            cull_flags: pobj_flags::CULLBACK,
            next_pobj: None,
            stripify: true,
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
    let has_bind_joint = !has_envelopes && mesh.bind_joint.is_some();
    let emit_pn_mtx = has_envelopes || has_bind_joint;
    let shared_skin_mode = has_bind_joint && mesh.vertices.iter().any(|v| v.envelope_index == 1);
    let has_normals = mesh.vertices.iter().any(|v| v.normal.is_some());
    let has_color0 = mesh.vertices.iter().any(|v| v.color0.is_some());
    let has_color1 = mesh.vertices.iter().any(|v| v.color1.is_some());
    let has_tex: [bool; 8] = std::array::from_fn(|set| mesh.vertices.iter().any(|v| v.tex_coord(set).is_some()));

    // Validate indices and deduplicate vertex attribute entries by exact bit pattern.
    let mut pos_map: HashMap<[u32; 3], u16> = HashMap::new();
    let mut pos_buf: Vec<u8> = Vec::new();
    let mut nrm_map: HashMap<[u32; 3], u16> = HashMap::new();
    let mut nrm_buf: Vec<u8> = Vec::new();
    let mut clr0_map: HashMap<[u8; 4], u16> = HashMap::new();
    let mut clr0_buf: Vec<u8> = Vec::new();
    let mut clr1_map: HashMap<[u8; 4], u16> = HashMap::new();
    let mut clr1_buf: Vec<u8> = Vec::new();
    let mut tex_maps: [HashMap<[u32; 2], u16>; 8] = std::array::from_fn(|_| HashMap::new());
    let mut tex_bufs: [Vec<u8>; 8] = std::array::from_fn(|_| Vec::new());

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct Corner {
        pn_mtx: u8,
        pos_idx: u16,
        nrm_idx: u16,
        clr0_idx: u16,
        clr1_idx: u16,
        tex_idx: [u16; 8],
    }

    let mut unique_corners: Vec<Corner> = Vec::new();
    let mut corner_map: HashMap<Corner, u32> = HashMap::new();
    let mut indexed_tris: Vec<[u32; 3]> = Vec::with_capacity(mesh.triangles.len());
    for tri in &mesh.triangles {
        let mut tri_corners = [0u32; 3];
        for (slot, &vi) in tri.iter().enumerate() {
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
            if has_bind_joint && v.envelope_index > 1 {
                return Err(PObjBuildError::EnvelopeIndexOutOfBounds {
                    index: v.envelope_index,
                    envelope_count: 2,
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

            let clr0_idx = if has_color0 {
                intern_color(&mut clr0_map, &mut clr0_buf, v.color0.unwrap_or([255, 255, 255, 255]))?
            } else {
                0
            };

            let clr1_idx = if has_color1 {
                intern_color(&mut clr1_map, &mut clr1_buf, v.color1.unwrap_or([255, 255, 255, 255]))?
            } else {
                0
            };

            let mut tex_idx = [0u16; 8];
            for set in 0..8 {
                if has_tex[set] {
                    let t = v.tex_coord(set).unwrap_or([0.0, 0.0]).map(f32::to_bits);
                    tex_idx[set] = intern_f32_array(&mut tex_maps[set], &mut tex_bufs[set], t)?;
                }
            }

            let pn_mtx = if has_envelopes {
                v.envelope_index.saturating_mul(3)
            } else if has_bind_joint {
                if shared_skin_mode {
                    v.envelope_index.saturating_mul(3)
                } else {
                    3 // GX_PNMTX1 -> bind_joint
                }
            } else {
                0
            };

            let corner = Corner {
                pn_mtx,
                pos_idx,
                nrm_idx,
                clr0_idx,
                clr1_idx,
                tex_idx,
            };
            let cid = *corner_map.entry(corner).or_insert_with(|| {
                let id = unique_corners.len() as u32;
                unique_corners.push(corner);
                id
            });
            tri_corners[slot] = cid;
        }
        indexed_tris.push(tri_corners);
    }

    // Choose Index8 vs Index16 per attribute based on unique count.
    let pos_type = index_type(pos_map.len());
    let nrm_type = index_type(nrm_map.len());
    let clr0_type = index_type(clr0_map.len());
    let clr1_type = index_type(clr1_map.len());
    let tex_types: [GxAttrType; 8] = std::array::from_fn(|set| index_type(tex_maps[set].len()));

    let corner_bytes = usize::from(emit_pn_mtx)
        + index_byte_len(pos_type)
        + if has_normals { index_byte_len(nrm_type) } else { 0 }
        + if has_color0 { index_byte_len(clr0_type) } else { 0 }
        + if has_color1 { index_byte_len(clr1_type) } else { 0 }
        + (0..8)
            .filter(|&set| has_tex[set])
            .map(|set| index_byte_len(tex_types[set]))
            .sum::<usize>();

    let write_corner = |dl: &mut Vec<u8>, c: &Corner| {
        if emit_pn_mtx {
            dl.push(c.pn_mtx);
        }
        push_index(dl, pos_type, c.pos_idx);
        if has_normals {
            push_index(dl, nrm_type, c.nrm_idx);
        }
        if has_color0 {
            push_index(dl, clr0_type, c.clr0_idx);
        }
        if has_color1 {
            push_index(dl, clr1_type, c.clr1_idx);
        }
        for set in 0..8 {
            if has_tex[set] {
                push_index(dl, tex_types[set], c.tex_idx[set]);
            }
        }
    };

    // Emit display list (chunked to <= 65535 vertices per command, padded to 32 bytes).
    let mut dl = Vec::new();
    const MAX_VERTS_PER_CMD: usize = 65_535;
    if options.stripify {
        let (strips, isolated_tris) = stripify_triangles(&indexed_tris, corner_bytes, MAX_VERTS_PER_CMD);
        for strip in &strips {
            dl.push(GxPrimitiveType::TriangleStrip as u8);
            dl.extend_from_slice(&(strip.len() as u16).to_be_bytes());
            for &cid in strip {
                write_corner(&mut dl, &unique_corners[cid as usize]);
            }
        }
        for chunk in isolated_tris.chunks(MAX_VERTS_PER_CMD / 3) {
            dl.push(GxPrimitiveType::Triangles as u8);
            dl.extend_from_slice(&((chunk.len() * 3) as u16).to_be_bytes());
            for tri in chunk {
                for &cid in tri {
                    write_corner(&mut dl, &unique_corners[cid as usize]);
                }
            }
        }
    } else {
        for chunk in indexed_tris.chunks(MAX_VERTS_PER_CMD / 3) {
            dl.push(GxPrimitiveType::Triangles as u8);
            dl.extend_from_slice(&((chunk.len() * 3) as u16).to_be_bytes());
            for tri in chunk {
                for &cid in tri {
                    write_corner(&mut dl, &unique_corners[cid as usize]);
                }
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
    let clr0_block = has_color0.then(|| graph.add_aligned_block(clr0_buf, 32));
    let clr1_block = has_color1.then(|| graph.add_aligned_block(clr1_buf, 32));
    let tex_blocks: [Option<BlockId>; 8] = std::array::from_fn(|set| {
        has_tex[set].then(|| graph.add_aligned_block(std::mem::take(&mut tex_bufs[set]), 32))
    });

    // Build HSD_VtxDescList (0x18 bytes per entry + GX_VA_NULL terminator).
    type AttrEntry = (GxAttrName, GxAttrType, u32, u32, u8, u16, Option<BlockId>);
    let mut attr_entries: Vec<AttrEntry> = Vec::new();
    if emit_pn_mtx {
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
    if let Some(cb) = clr0_block {
        attr_entries.push((
            GxAttrName::Color0,
            clr0_type,
            1, // GX_CLR_RGBA
            GxCompTypeClr::Rgba8 as u32,
            0,
            4,
            Some(cb),
        ));
    }
    if let Some(cb) = clr1_block {
        attr_entries.push((
            GxAttrName::Color1,
            clr1_type,
            1, // GX_CLR_RGBA
            GxCompTypeClr::Rgba8 as u32,
            0,
            4,
            Some(cb),
        ));
    }
    const TEX_ATTR_NAMES: [GxAttrName; 8] = [
        GxAttrName::Tex0,
        GxAttrName::Tex1,
        GxAttrName::Tex2,
        GxAttrName::Tex3,
        GxAttrName::Tex4,
        GxAttrName::Tex5,
        GxAttrName::Tex6,
        GxAttrName::Tex7,
    ];
    for set in 0..8 {
        if let Some(tb) = tex_blocks[set] {
            attr_entries.push((
                TEX_ATTR_NAMES[set],
                tex_types[set],
                1, // GX_TEX_ST
                GxCompType::Float as u32,
                0,
                8,
                Some(tb),
            ));
        }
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

/// Encodes `mesh` into one or more linked `HSD_PObjDesc` blocks on `graph`, automatically
/// splitting triangles across batches when `mesh.envelopes.len()` exceeds the GX hardware
/// limit of [`MAX_GX_ENVELOPES_PER_POBJ`] (10).
///
/// Returns the head [`BlockId`] of the linked `PObj` chain (with the tail pointing to
/// `options.next_pobj`).
pub fn build_pobj_chain(
    graph: &mut BlockGraph,
    mesh: &MeshInput,
    options: &PObjBuildOptions,
) -> Result<BlockId, PObjBuildError> {
    if mesh.triangles.is_empty() {
        return Err(PObjBuildError::EmptyMesh);
    }
    if mesh.envelopes.len() <= MAX_GX_ENVELOPES_PER_POBJ {
        return build_pobj(graph, mesh, options);
    }

    // Validate every triangle vertex & envelope index upfront before mutating `graph`.
    for tri in &mesh.triangles {
        for &vi in tri {
            let v = mesh.vertices.get(vi).ok_or(PObjBuildError::VertexIndexOutOfBounds {
                index: vi,
                vertex_count: mesh.vertices.len(),
            })?;
            if usize::from(v.envelope_index) >= mesh.envelopes.len() {
                return Err(PObjBuildError::EnvelopeIndexOutOfBounds {
                    index: v.envelope_index,
                    envelope_count: mesh.envelopes.len(),
                });
            }
        }
    }

    // Greedy bin packing: keep each batch's distinct envelope set <= MAX_GX_ENVELOPES_PER_POBJ.
    struct Batch {
        env_indices: Vec<u8>,
        triangles: Vec<[usize; 3]>,
    }

    let mut batches: Vec<Batch> = Vec::new();
    for &tri in &mesh.triangles {
        let mut tri_envs = [0u8; 3];
        let mut tri_env_len = 0usize;
        for vi in tri {
            let e = mesh.vertices[vi].envelope_index;
            if !tri_envs[..tri_env_len].contains(&e) {
                tri_envs[tri_env_len] = e;
                tri_env_len += 1;
            }
        }

        // Pick the existing batch needing the fewest additional envelope slots (best-fit).
        let mut best_batch: Option<(usize, usize)> = None;
        for (bi, batch) in batches.iter().enumerate() {
            let added = tri_envs[..tri_env_len]
                .iter()
                .filter(|e| !batch.env_indices.contains(e))
                .count();
            if batch.env_indices.len() + added <= MAX_GX_ENVELOPES_PER_POBJ {
                if added == 0 {
                    best_batch = Some((bi, 0));
                    break;
                }
                if best_batch.is_none_or(|(_, best_added)| added < best_added) {
                    best_batch = Some((bi, added));
                }
            }
        }

        let target = if let Some((bi, _)) = best_batch {
            &mut batches[bi]
        } else {
            batches.push(Batch {
                env_indices: Vec::with_capacity(MAX_GX_ENVELOPES_PER_POBJ),
                triangles: Vec::new(),
            });
            batches.last_mut().expect("pushed batch")
        };

        for &e in &tri_envs[..tri_env_len] {
            if !target.env_indices.contains(&e) {
                target.env_indices.push(e);
            }
        }
        target.triangles.push(tri);
    }

    // Emit PObjs in reverse order so each points cleanly to `next`.
    let mut next_pobj = options.next_pobj;
    for batch in batches.into_iter().rev() {
        let mut env_remap = [0u8; 256];
        let mut sub_envs = Vec::with_capacity(batch.env_indices.len());
        for (local_idx, &global_env) in batch.env_indices.iter().enumerate() {
            env_remap[usize::from(global_env)] = local_idx as u8;
            sub_envs.push(mesh.envelopes[usize::from(global_env)].clone());
        }

        let mut vtx_remap: HashMap<usize, usize> = HashMap::new();
        let mut sub_verts = Vec::new();
        let mut sub_tris = Vec::with_capacity(batch.triangles.len());
        for tri in batch.triangles {
            let mut remapped = [0usize; 3];
            for (slot, vi) in tri.into_iter().enumerate() {
                let local_vi = *vtx_remap.entry(vi).or_insert_with(|| {
                    let mut v = mesh.vertices[vi];
                    v.envelope_index = env_remap[usize::from(v.envelope_index)];
                    let id = sub_verts.len();
                    sub_verts.push(v);
                    id
                });
                remapped[slot] = local_vi;
            }
            sub_tris.push(remapped);
        }

        let sub_mesh = MeshInput {
            vertices: sub_verts,
            triangles: sub_tris,
            envelopes: sub_envs,
            bind_joint: None,
        };
        let sub_opts = PObjBuildOptions {
            cull_flags: options.cull_flags,
            next_pobj,
            stripify: options.stripify,
        };
        next_pobj = Some(build_pobj(graph, &sub_mesh, &sub_opts)?);
    }

    Ok(next_pobj.expect("non-empty mesh produces at least one PObj"))
}

fn intern_color(map: &mut HashMap<[u8; 4], u16>, buf: &mut Vec<u8>, key: [u8; 4]) -> Result<u16, PObjBuildError> {
    if let Some(&idx) = map.get(&key) {
        return Ok(idx);
    }
    let idx = u16::try_from(map.len()).map_err(|_| PObjBuildError::IndexOverflow)?;
    buf.extend_from_slice(&key);
    map.insert(key, idx);
    Ok(idx)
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

const fn index_byte_len(atype: GxAttrType) -> usize {
    match atype {
        GxAttrType::Index8 => 1,
        GxAttrType::Index16 => 2,
        GxAttrType::None | GxAttrType::Direct => 0,
    }
}

fn push_index(dl: &mut Vec<u8>, atype: GxAttrType, idx: u16) {
    match atype {
        GxAttrType::Index8 => dl.push(idx as u8),
        GxAttrType::Index16 => dl.extend_from_slice(&idx.to_be_bytes()),
        GxAttrType::None | GxAttrType::Direct => {}
    }
}

/// Lossless, deterministic greedy half-edge stripifier for `GX_TRIANGLESTRIP`.
///
/// Emits un-stitched strips whenever a strip strictly beats `GX_TRIANGLES` in byte length
/// (`3 + (T + 2) * corner_bytes < 3 * T * corner_bytes`), and places remaining triangles into
/// `isolated_tris` for a single batched `GX_TRIANGLES` command. Never introduces degenerate
/// stitching triangles and preserves exact oriented triangle winding for every input triangle.
fn stripify_triangles(
    tris: &[[u32; 3]],
    corner_bytes: usize,
    max_verts_per_strip: usize,
) -> (Vec<Vec<u32>>, Vec<[u32; 3]>) {
    let n = tris.len();
    if n < 2 {
        return (Vec::new(), tris.to_vec());
    }

    // Directed half-edge map: `(u, v)` -> list of `(tri_idx, third_vertex)` where
    // triangle `tri_idx` has cyclic winding `(u, v, third_vertex)`.
    let mut edge_map: HashMap<(u32, u32), Vec<(usize, u32)>> = HashMap::with_capacity(n * 3);
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        edge_map.entry((a, b)).or_default().push((ti, c));
        edge_map.entry((b, c)).or_default().push((ti, a));
        edge_map.entry((c, a)).or_default().push((ti, b));
    }

    // Count opposite-edge unused neighbors per triangle and bucket by `deg.min(3)`.
    let mut deg: Vec<usize> = vec![0; n];
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        let mut count = 0usize;
        for rev in [(b, a), (c, b), (a, c)] {
            if let Some(list) = edge_map.get(&rev) {
                count += list.iter().filter(|&&(nbr, _)| nbr != ti).count();
            }
        }
        deg[ti] = count;
    }

    let mut buckets: [Vec<usize>; 4] = std::array::from_fn(|_| Vec::new());
    for ti in (0..n).rev() {
        buckets[deg[ti].min(3)].push(ti);
    }

    let mut used = vec![false; n];
    let mut strips: Vec<Vec<u32>> = Vec::new();
    let mut isolated: Vec<[u32; 3]> = Vec::new();

    let mark_used = |ti: usize,
                     used: &mut [bool],
                     deg: &mut [usize],
                     buckets: &mut [Vec<usize>; 4],
                     edge_map: &HashMap<(u32, u32), Vec<(usize, u32)>>| {
        used[ti] = true;
        let [a, b, c] = tris[ti];
        for rev in [(b, a), (c, b), (a, c)] {
            if let Some(list) = edge_map.get(&rev) {
                for &(nbr, _) in list {
                    if nbr != ti && !used[nbr] {
                        let new_deg = deg[nbr].saturating_sub(1);
                        deg[nbr] = new_deg;
                        buckets[new_deg.min(3)].push(nbr);
                    }
                }
            }
        }
    };

    let pick_edge_neighbor = |edge: (u32, u32),
                              exclude: usize,
                              used: &[bool],
                              deg: &[usize],
                              edge_map: &HashMap<(u32, u32), Vec<(usize, u32)>>|
     -> Option<(usize, u32)> {
        let list = edge_map.get(&edge)?;
        let mut best: Option<(usize, u32, usize)> = None;
        for &(nbr, third) in list {
            if nbr != exclude && !used[nbr] {
                let d = deg[nbr];
                if best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((nbr, third, d));
                }
            }
        }
        best.map(|(nbr, third, _)| (nbr, third))
    };

    let extend_strip = |strip: &mut Vec<u32>,
                        used: &mut [bool],
                        deg: &mut [usize],
                        buckets: &mut [Vec<usize>; 4],
                        edge_map: &HashMap<(u32, u32), Vec<(usize, u32)>>| {
        while strip.len() < max_verts_per_strip {
            let k = strip.len() - 2; // index of the next triangle to emit
            let prev2 = strip[k];
            let prev1 = strip[k + 1];
            // Even triangle index emits (prev2, prev1, next); odd emits (prev1, prev2, next).
            let lookup = if k.is_multiple_of(2) {
                (prev2, prev1)
            } else {
                (prev1, prev2)
            };
            let Some((nbr, next_v)) = pick_edge_neighbor(lookup, usize::MAX, used, deg, edge_map) else {
                break;
            };
            mark_used(nbr, used, deg, buckets, edge_map);
            strip.push(next_v);
        }
    };

    loop {
        // Pop the lowest-degree unused seed triangle (deterministic order).
        let mut seed: Option<usize> = None;
        for (bucket_deg, bucket) in buckets.iter_mut().enumerate() {
            while let Some(ti) = bucket.pop() {
                if !used[ti] && deg[ti].min(3) == bucket_deg {
                    seed = Some(ti);
                    break;
                }
            }
            if seed.is_some() {
                break;
            }
        }
        let Some(ti) = seed else {
            break;
        };

        if deg[ti] == 0 {
            used[ti] = true;
            isolated.push(tris[ti]);
            continue;
        }

        // Choose the cyclic rotation of `tris[ti]` whose first exit edge `(v2, v1)` leads to
        // the lowest-degree unused neighbor.
        let [a, b, c] = tris[ti];
        let rotations = [[a, b, c], [b, c, a], [c, a, b]];
        let mut best_rot = rotations[0];
        let mut best_deg = usize::MAX;
        for rot in rotations {
            if let Some((nbr, _)) = pick_edge_neighbor((rot[2], rot[1]), ti, &used, &deg, &edge_map)
                && deg[nbr] < best_deg
            {
                best_deg = deg[nbr];
                best_rot = rot;
            }
        }

        mark_used(ti, &mut used, &mut deg, &mut buckets, &edge_map);
        let mut strip = Vec::with_capacity(8);
        strip.extend_from_slice(&best_rot);
        extend_strip(&mut strip, &mut used, &mut deg, &mut buckets, &edge_map);

        // A strip with an even vertex count is reversible without changing any triangle's
        // cyclic winding, letting us extend from the opposite end too.
        if strip.len().is_multiple_of(2) && strip.len() < max_verts_per_strip {
            let before = strip.len();
            strip.reverse();
            extend_strip(&mut strip, &mut used, &mut deg, &mut buckets, &edge_map);
            if strip.len() == before {
                strip.reverse();
            }
        }

        let tri_count = strip.len() - 2;
        // Emit as GX_TRIANGLESTRIP only when strictly smaller than GX_TRIANGLES:
        // 3 + (T + 2) * B < 3 * T * B  <=>  3 < (2 * T - 2) * B.
        if 3 < (2 * tri_count - 2).saturating_mul(corner_bytes) {
            strips.push(strip);
        } else {
            for i in 0..tri_count {
                if i.is_multiple_of(2) {
                    isolated.push([strip[i], strip[i + 1], strip[i + 2]]);
                } else {
                    isolated.push([strip[i + 1], strip[i], strip[i + 2]]);
                }
            }
        }
    }

    (strips, isolated)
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
                    ..Default::default()
                },
                MeshVertex {
                    position: [1.0, 0.0, 0.0],
                    normal: Some([0.0, 0.0, 1.0]),
                    tex0: Some([1.0, 0.0]),
                    color0: Some([0, 255, 0, 255]),
                    envelope_index: 1,
                    ..Default::default()
                },
                MeshVertex {
                    position: [0.0, 1.0, 0.0],
                    normal: Some([0.0, 0.0, 1.0]),
                    tex0: Some([0.0, 1.0]),
                    color0: Some([0, 0, 255, 255]),
                    envelope_index: 0,
                    ..Default::default()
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

    #[test]
    fn build_pobj_skin_bind_joint_emits_pnmtx1() {
        let mut graph = BlockGraph::new();
        let bone = graph.add_block(vec![0u8; 0x40]);
        let mesh = MeshInput {
            vertices: vec![
                MeshVertex {
                    position: [0.0, 0.0, 0.0],
                    ..Default::default()
                },
                MeshVertex {
                    position: [1.0, 0.0, 0.0],
                    ..Default::default()
                },
                MeshVertex {
                    position: [0.0, 1.0, 0.0],
                    ..Default::default()
                },
            ],
            triangles: vec![[0, 1, 2]],
            envelopes: Vec::new(),
            bind_joint: Some(bone),
        };
        let pobj_blk = build_pobj(&mut graph, &mesh, &PObjBuildOptions::default()).unwrap();
        graph.set_root("skin_pobj", pobj_blk, 0);

        let dat = DatFile::parse(&graph.to_bytes().unwrap()).unwrap();
        let pobj = PObj::parse(&dat, dat.roots[0].data_offset).unwrap();
        assert_eq!(pobj_flags::pobj_type(pobj.flags), pobj_flags::SKIN);
        assert!(pobj.skin_joint_ptr().is_some());
        let groups = decode_display_list(
            &dat,
            pobj.display_list_offset.unwrap(),
            pobj.display_list_byte_len(),
            &pobj.attributes,
        )
        .unwrap();
        let prim = decode_primitives(&dat, &pobj.attributes, &groups);
        assert_eq!(
            prim.vertices.iter().map(|v| v.pn_mtx_idx).collect::<Vec<_>>(),
            vec![3, 3, 3]
        );
    }

    #[test]
    fn build_pobj_chain_splits_over_10_envelopes_into_linked_pobjs() {
        let mut graph = BlockGraph::new();
        let joints: Vec<BlockId> = (0..14).map(|_| graph.add_block(vec![0u8; 0x40])).collect();
        let envelopes: Vec<EnvelopeSpec> = joints
            .iter()
            .map(|&j| EnvelopeSpec {
                weights: vec![(j, 1.0)],
            })
            .collect();
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        for i in 0..14u8 {
            let base = vertices.len();
            let x = f32::from(i);
            vertices.push(MeshVertex {
                position: [x, 0.0, 0.0],
                envelope_index: i,
                ..Default::default()
            });
            vertices.push(MeshVertex {
                position: [x + 1.0, 0.0, 0.0],
                envelope_index: i,
                ..Default::default()
            });
            vertices.push(MeshVertex {
                position: [x, 1.0, 0.0],
                envelope_index: i,
                ..Default::default()
            });
            triangles.push([base, base + 1, base + 2]);
        }
        let mesh = MeshInput {
            vertices,
            triangles,
            envelopes,
            bind_joint: None,
        };
        let head = build_pobj_chain(&mut graph, &mesh, &PObjBuildOptions::default()).unwrap();
        graph.set_root("chain", head, 0);

        let dat = DatFile::parse(&graph.to_bytes().unwrap()).unwrap();
        let mut cur = Some(dat.roots[0].data_offset);
        let mut pobj_count = 0usize;
        let mut total_tris = 0usize;
        while let Some(off) = cur {
            let pobj = PObj::parse(&dat, off).unwrap();
            let envs = pobj.parse_envelopes(&dat, 16, 64).unwrap();
            assert!(!envs.is_empty() && envs.len() <= MAX_GX_ENVELOPES_PER_POBJ);
            let groups = decode_display_list(
                &dat,
                pobj.display_list_offset.unwrap(),
                pobj.display_list_byte_len(),
                &pobj.attributes,
            )
            .unwrap();
            let prim = decode_primitives(&dat, &pobj.attributes, &groups);
            total_tris += prim.triangles.len();
            pobj_count += 1;
            cur = pobj.next_ptr;
        }
        assert_eq!(pobj_count, 2);
        assert_eq!(total_tris, 14);
    }

    type VertexKey = ([u32; 3], [u32; 3], [u32; 2], [u8; 4], u16);

    fn canonical_oriented_tri(tri: [VertexKey; 3]) -> [VertexKey; 3] {
        let r0 = [tri[0], tri[1], tri[2]];
        let r1 = [tri[1], tri[2], tri[0]];
        let r2 = [tri[2], tri[0], tri[1]];
        r0.min(r1).min(r2)
    }

    fn decoded_oriented_tris(dat: &DatFile, pobj: &PObj) -> Vec<[VertexKey; 3]> {
        let groups = decode_display_list(
            dat,
            pobj.display_list_offset.unwrap(),
            pobj.display_list_byte_len(),
            &pobj.attributes,
        )
        .unwrap();
        let prim = decode_primitives(dat, &pobj.attributes, &groups);
        let key = |i: usize| -> VertexKey {
            let v = &prim.vertices[i];
            (
                v.position.map(f32::to_bits),
                v.normal.map(f32::to_bits),
                v.tex_coords[0].map(f32::to_bits),
                v.color0.map(|c| (c * 255.0).round() as u8),
                v.pn_mtx_idx,
            )
        };
        let mut tris: Vec<[VertexKey; 3]> = prim
            .triangles
            .iter()
            .map(|&[a, b, c]| canonical_oriented_tri([key(a), key(b), key(c)]))
            .collect();
        tris.sort();
        tris
    }

    #[test]
    fn stripify_grid_emits_triangle_strips_and_preserves_exact_winding() {
        let grid = 8usize;
        let mut vertices = Vec::new();
        for y in 0..=grid {
            for x in 0..=grid {
                vertices.push(MeshVertex {
                    position: [x as f32, y as f32, 0.0],
                    normal: Some([0.0, 0.0, 1.0]),
                    tex0: Some([x as f32 / grid as f32, y as f32 / grid as f32]),
                    color0: Some([200, (x * 20) as u8, (y * 20) as u8, 255]),
                    ..Default::default()
                });
            }
        }
        let stride = grid + 1;
        let mut triangles = Vec::new();
        for y in 0..grid {
            for x in 0..grid {
                let v00 = y * stride + x;
                let v10 = v00 + 1;
                let v01 = v00 + stride;
                let v11 = v01 + 1;
                // Consistent CW/manifold orientation across shared diagonal (v10 <-> v01).
                triangles.push([v00, v10, v01]);
                triangles.push([v01, v10, v11]);
            }
        }
        let mesh = MeshInput {
            vertices,
            triangles,
            envelopes: Vec::new(),
            bind_joint: None,
        };

        let mut g_strip = BlockGraph::new();
        let p_strip_blk = build_pobj(&mut g_strip, &mesh, &PObjBuildOptions::default()).unwrap();
        g_strip.set_root("p", p_strip_blk, 0);
        let dat_strip = DatFile::parse(&g_strip.to_bytes().unwrap()).unwrap();
        let pobj_strip = PObj::parse(&dat_strip, dat_strip.roots[0].data_offset).unwrap();

        let mut g_raw = BlockGraph::new();
        let raw_opts = PObjBuildOptions {
            stripify: false,
            ..Default::default()
        };
        let p_raw_blk = build_pobj(&mut g_raw, &mesh, &raw_opts).unwrap();
        g_raw.set_root("p", p_raw_blk, 0);
        let dat_raw = DatFile::parse(&g_raw.to_bytes().unwrap()).unwrap();
        let pobj_raw = PObj::parse(&dat_raw, dat_raw.roots[0].data_offset).unwrap();

        let strip_groups = decode_display_list(
            &dat_strip,
            pobj_strip.display_list_offset.unwrap(),
            pobj_strip.display_list_byte_len(),
            &pobj_strip.attributes,
        )
        .unwrap();
        assert!(
            strip_groups
                .iter()
                .any(|g| g.primitive_type == GxPrimitiveType::TriangleStrip),
            "grid mesh should emit GX_TRIANGLESTRIP commands"
        );
        assert!(
            pobj_strip.display_list_byte_len() < pobj_raw.display_list_byte_len(),
            "stripified DL ({} B) should be smaller than GX_TRIANGLES DL ({} B)",
            pobj_strip.display_list_byte_len(),
            pobj_raw.display_list_byte_len()
        );

        let tris_strip = decoded_oriented_tris(&dat_strip, &pobj_strip);
        let tris_raw = decoded_oriented_tris(&dat_raw, &pobj_raw);
        assert_eq!(tris_strip.len(), mesh.triangles.len());
        assert_eq!(tris_strip, tris_raw);

        // Verify byte-for-byte determinism across runs.
        let mut g_strip2 = BlockGraph::new();
        let p_strip2 = build_pobj(&mut g_strip2, &mesh, &PObjBuildOptions::default()).unwrap();
        g_strip2.set_root("p", p_strip2, 0);
        assert_eq!(g_strip.to_bytes().unwrap(), g_strip2.to_bytes().unwrap());
    }

    #[test]
    fn stripify_handles_non_manifold_double_sided_isolated_and_degenerate_tris() {
        let vertices: Vec<MeshVertex> = (0..10)
            .map(|i| MeshVertex {
                position: [i as f32, (i % 3) as f32, (i / 3) as f32],
                normal: Some([0.0, 1.0, 0.0]),
                ..Default::default()
            })
            .collect();
        let triangles = vec![
            // Connected 4-triangle strip (closed/middle-seeded test too).
            [0, 1, 2],
            [2, 1, 3],
            [2, 3, 4],
            [4, 3, 5],
            // Non-manifold T-junction sharing edge (2, 1) and duplicate triangle.
            [2, 1, 6],
            [0, 1, 2],
            // Back-to-back double-sided triangle.
            [0, 2, 1],
            // Isolated triangle.
            [7, 8, 9],
            // Degenerate triangle.
            [6, 6, 7],
        ];
        let mesh = MeshInput {
            vertices,
            triangles,
            envelopes: Vec::new(),
            bind_joint: None,
        };

        let mut g_strip = BlockGraph::new();
        let ps = build_pobj(&mut g_strip, &mesh, &PObjBuildOptions::default()).unwrap();
        g_strip.set_root("p", ps, 0);
        let dat_strip = DatFile::parse(&g_strip.to_bytes().unwrap()).unwrap();
        let pobj_strip = PObj::parse(&dat_strip, dat_strip.roots[0].data_offset).unwrap();

        let mut g_raw = BlockGraph::new();
        let pr = build_pobj(
            &mut g_raw,
            &mesh,
            &PObjBuildOptions {
                stripify: false,
                ..Default::default()
            },
        )
        .unwrap();
        g_raw.set_root("p", pr, 0);
        let dat_raw = DatFile::parse(&g_raw.to_bytes().unwrap()).unwrap();
        let pobj_raw = PObj::parse(&dat_raw, dat_raw.roots[0].data_offset).unwrap();

        assert!(pobj_strip.display_list_byte_len() <= pobj_raw.display_list_byte_len());
        assert_eq!(
            decoded_oriented_tris(&dat_strip, &pobj_strip),
            decoded_oriented_tris(&dat_raw, &pobj_raw)
        );
    }

    #[test]
    fn stripify_reverses_even_strip_to_merge_closed_ring() {
        // 4-quad closed cylinder ring (every triangle has degree 2, so starting anywhere
        // needs reverse-and-extend to capture triangles in both directions).
        let mut tris = Vec::new();
        let segs = 4u32;
        for i in 0..segs {
            let next = (i + 1) % segs;
            let b0 = i * 2;
            let t0 = i * 2 + 1;
            let b1 = next * 2;
            let t1 = next * 2 + 1;
            tris.push([b0, t0, b1]);
            tris.push([b1, t0, t1]);
        }
        let (strips, isolated) = stripify_triangles(&tris, 4, 65_535);
        assert!(isolated.is_empty());
        assert_eq!(strips.len(), 1, "closed quad ring should pack into 1 strip");
        assert_eq!(strips[0].len(), 10, "8 connected triangles = 10 strip vertices");
    }
}
