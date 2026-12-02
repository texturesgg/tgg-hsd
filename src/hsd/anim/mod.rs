//! HSD animation descriptors (`AObj`, `FObj`, `AnimJoint`, `MatAnimJoint`, `ShapeAnimJoint`,
//! `FigaTree`), keyframe codec, and Melee `PlXxAJ.dat` fighter animation bank support.

pub mod aj;
pub mod fobj;

use std::collections::HashSet;

use thiserror::Error;

use crate::hsd::reader::{DescriptorParseError, DescriptorReader};
use crate::raw::reader::{read_u16_at, read_u32_at};
use crate::{BlockGraph, BlockId, DatFile, DatPointerError};

pub use aj::{AjBankError, AjEntry, AjEntryLayout, FighterAjBank};
pub use fobj::{
    EncodedFObj, FObjError, FracFormat, Interpolation, Keyframe, MAX_FOBJ_KEYS, cam_track, decode_keyframes,
    encode_keyframes, evaluate_track, joint_track, light_track, mat_track, tex_track,
};

/// Maximum `FObj` descriptors followed in a single linked chain.
pub const MAX_FOBJ_CHAIN: usize = 4096;
/// Maximum per-node track count entries allowed in a [`FigaTree`].
pub const MAX_FIGA_NODES: usize = 1024;
/// Maximum total tracks allowed in a [`FigaTree`].
pub const MAX_FIGA_TRACKS: usize = 16_384;

/// `HSD_AObjDesc.flags` bit constants.
#[allow(missing_docs)]
pub mod aobj_flags {
    pub const ANIM_REWINDED: u32 = 1 << 26;
    pub const FIRST_PLAY: u32 = 1 << 27;
    pub const NO_UPDATE: u32 = 1 << 28;
    pub const ANIM_LOOP: u32 = 1 << 29;
    pub const NO_ANIM: u32 = 1 << 30;
}

/// Animation Object (`HSD_AObjDesc`, `0x10` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct AObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Animation flags (`+0x00`, see [`aobj_flags`]).
    pub flags: u32,
    /// End frame (`+0x04`).
    pub end_frame: f32,
    /// Raw IEEE-754 bits of `end_frame` (`+0x04`).
    pub end_frame_bits: u32,
    /// Head of the [`FObj`] linked list (`+0x08`).
    pub fobj_ptr: Option<u32>,
    /// Optional target object ID pointer (`+0x0C`).
    pub obj_id_ptr: Option<u32>,
}

impl AObj {
    /// Parses an `AObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "AObj", offset).require_extent(0x10)?;
        let end_frame_bits = source.u32(0x04)?;
        Ok(Self {
            offset,
            flags: source.u32(0x00)?,
            end_frame: f32::from_bits(end_frame_bits),
            end_frame_bits,
            fobj_ptr: source.pointer("fobj", 0x08)?,
            obj_id_ptr: source.pointer("obj_id", 0x0C)?,
        })
    }

    /// Parses all [`FObj`] tracks attached to this `AObj`.
    pub fn fobjs(&self, dat: &DatFile) -> Result<Vec<FObj>, DescriptorParseError> {
        match self.fobj_ptr {
            Some(head) => FObj::parse_chain(dat, head),
            None => Ok(Vec::new()),
        }
    }
}

/// Function Object (`HSD_FObjDesc`, `0x14` bytes) — one animated scalar track.
#[derive(Debug, Clone, PartialEq)]
pub struct FObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next sibling `FObj` pointer (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Byte length of the packed keyframe stream (`+0x04`).
    pub data_length: u32,
    /// Start frame (`+0x08`).
    pub start_frame: f32,
    /// Raw IEEE-754 bits of `start_frame` (`+0x08`).
    pub start_frame_bits: u32,
    /// Target track ID (`+0x0C`, see [`joint_track`], [`mat_track`], [`tex_track`]).
    pub track_type: u8,
    /// Value quantization format + shift (`+0x0D`).
    pub frac_value: u8,
    /// Slope quantization format + shift (`+0x0E`).
    pub frac_slope: u8,
    /// Reserved byte (`+0x0F`).
    pub reserved: u8,
    /// Pointer to the packed keyframe stream (`+0x10`).
    pub packed_data_ptr: Option<u32>,
}

impl FObj {
    /// Parses a single `FObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "FObj", offset).require_extent(0x14)?;
        let start_frame_bits = source.u32(0x08)?;
        Ok(Self {
            offset,
            next_ptr: source.pointer("next", 0x00)?,
            data_length: source.u32(0x04)?,
            start_frame: f32::from_bits(start_frame_bits),
            start_frame_bits,
            track_type: source.u8(0x0C)?,
            frac_value: source.u8(0x0D)?,
            frac_slope: source.u8(0x0E)?,
            reserved: source.u8(0x0F)?,
            packed_data_ptr: source.pointer("packed_data", 0x10)?,
        })
    }

    /// Parses a linked list of `FObj` descriptors starting at `head_offset`, stopping on cycles
    /// or [`MAX_FOBJ_CHAIN`].
    pub fn parse_chain(dat: &DatFile, head_offset: u32) -> Result<Vec<Self>, DescriptorParseError> {
        let mut out = Vec::new();
        let mut cur = Some(head_offset);
        let mut seen = HashSet::new();
        while let Some(off) = cur {
            if out.len() >= MAX_FOBJ_CHAIN || !seen.insert(off) {
                break;
            }
            let fobj = Self::parse(dat, off)?;
            cur = fobj.next_ptr;
            out.push(fobj);
        }
        Ok(out)
    }

    /// Returns the bounded packed keyframe byte slice for this `FObj`, if present and in bounds.
    #[must_use]
    pub fn packed_data<'a>(&self, dat: &'a DatFile) -> Option<&'a [u8]> {
        let start = self.packed_data_ptr? as usize;
        let end = start.checked_add(self.data_length as usize)?;
        dat.data.get(start..end)
    }

    /// Decodes this track's keyframes (returns an empty `Vec` if `packed_data_ptr` is null).
    pub fn decode_keyframes(&self, dat: &DatFile) -> Result<Vec<Keyframe>, FObjError> {
        let Some(bytes) = self.packed_data(dat) else {
            return Ok(Vec::new());
        };
        if self.track_type == joint_track::PTCL {
            return Ok(Vec::new());
        }
        decode_keyframes(bytes, self.frac_value, self.frac_slope, self.start_frame)
    }
}

/// Joint animation tree node (`HSD_AnimJoint`, `0x14` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimJoint {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// First child `AnimJoint` (`+0x00`).
    pub child_ptr: Option<u32>,
    /// Next sibling `AnimJoint` (`+0x04`).
    pub next_ptr: Option<u32>,
    /// Optional `AObj` for this joint (`+0x08`).
    pub aobj_ptr: Option<u32>,
    /// Optional `RObjAnimJoint` chain (`+0x0C`).
    pub robj_anim_ptr: Option<u32>,
    /// Joint animation flags (`+0x10`).
    pub flags: u32,
}

impl AnimJoint {
    /// Parses an `AnimJoint` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "AnimJoint", offset).require_extent(0x14)?;
        Ok(Self {
            offset,
            child_ptr: source.pointer("child", 0x00)?,
            next_ptr: source.pointer("next", 0x04)?,
            aobj_ptr: source.pointer("aobj", 0x08)?,
            robj_anim_ptr: source.pointer("robj_anim", 0x0C)?,
            flags: source.u32(0x10)?,
        })
    }
}

/// Reference-object animation list node (`HSD_RObjAnimJoint`, `0x08` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RObjAnimJoint {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next `RObjAnimJoint` (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Optional `AObj` (`+0x04`).
    pub aobj_ptr: Option<u32>,
}

impl RObjAnimJoint {
    /// Parses an `RObjAnimJoint` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "RObjAnimJoint", offset).require_extent(0x08)?;
        Ok(Self {
            offset,
            next_ptr: source.pointer("next", 0x00)?,
            aobj_ptr: source.pointer("aobj", 0x04)?,
        })
    }
}

/// Material animation joint tree node (`HSD_MatAnimJoint`, `0x0C` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatAnimJoint {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// First child `MatAnimJoint` (`+0x00`).
    pub child_ptr: Option<u32>,
    /// Next sibling `MatAnimJoint` (`+0x04`).
    pub next_ptr: Option<u32>,
    /// Head of the [`MatAnim`] linked list (`+0x08`).
    pub mat_anim_ptr: Option<u32>,
}

impl MatAnimJoint {
    /// Parses a `MatAnimJoint` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "MatAnimJoint", offset).require_extent(0x0C)?;
        Ok(Self {
            offset,
            child_ptr: source.pointer("child", 0x00)?,
            next_ptr: source.pointer("next", 0x04)?,
            mat_anim_ptr: source.pointer("mat_anim", 0x08)?,
        })
    }
}

/// Material animation entry (`HSD_MatAnim`, `0x10` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatAnim {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next sibling `MatAnim` (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Optional material `AObj` (`+0x04`).
    pub aobj_ptr: Option<u32>,
    /// Head of the [`TexAnim`] linked list (`+0x08`).
    pub tex_anim_ptr: Option<u32>,
    /// Optional render animation (`HSD_RenderAnim`) pointer (`+0x0C`).
    pub render_anim_ptr: Option<u32>,
}

impl MatAnim {
    /// Parses a `MatAnim` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "MatAnim", offset).require_extent(0x10)?;
        Ok(Self {
            offset,
            next_ptr: source.pointer("next", 0x00)?,
            aobj_ptr: source.pointer("aobj", 0x04)?,
            tex_anim_ptr: source.pointer("tex_anim", 0x08)?,
            render_anim_ptr: source.pointer("render_anim", 0x0C)?,
        })
    }
}

/// Texture animation entry (`HSD_TexAnim`, `0x18` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexAnim {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next sibling `TexAnim` (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Target `GXTexMapID` (`+0x04`).
    pub texture_map_id: u32,
    /// Optional texture `AObj` (`+0x08`).
    pub aobj_ptr: Option<u32>,
    /// Pointer to `image_count` `ImageDesc*` pointers (`+0x0C`).
    pub image_table_ptr: Option<u32>,
    /// Pointer to `tlut_count` `TlutDesc*` pointers (`+0x10`).
    pub tlut_table_ptr: Option<u32>,
    /// Number of entries in `image_table_ptr` (`+0x14`).
    pub image_count: u16,
    /// Number of entries in `tlut_table_ptr` (`+0x16`).
    pub tlut_count: u16,
}

impl TexAnim {
    /// Parses a `TexAnim` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "TexAnim", offset).require_extent(0x18)?;
        Ok(Self {
            offset,
            next_ptr: source.pointer("next", 0x00)?,
            texture_map_id: source.u32(0x04)?,
            aobj_ptr: source.pointer("aobj", 0x08)?,
            image_table_ptr: source.pointer("image_table", 0x0C)?,
            tlut_table_ptr: source.pointer("tlut_table", 0x10)?,
            image_count: source.u16(0x14)?,
            tlut_count: source.u16(0x16)?,
        })
    }
}

/// Shape (morph-target) animation joint tree node (`HSD_ShapeAnimJoint`, `0x0C` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeAnimJoint {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// First child `ShapeAnimJoint` (`+0x00`).
    pub child_ptr: Option<u32>,
    /// Next sibling `ShapeAnimJoint` (`+0x04`).
    pub next_ptr: Option<u32>,
    /// Head of the [`ShapeAnimDObj`] list (`+0x08`).
    pub shape_anim_dobj_ptr: Option<u32>,
}

impl ShapeAnimJoint {
    /// Parses a `ShapeAnimJoint` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "ShapeAnimJoint", offset).require_extent(0x0C)?;
        Ok(Self {
            offset,
            child_ptr: source.pointer("child", 0x00)?,
            next_ptr: source.pointer("next", 0x04)?,
            shape_anim_dobj_ptr: source.pointer("shape_anim_dobj", 0x08)?,
        })
    }
}

/// Per-DObj shape animation link (`HSD_ShapeAnimDObj`, `0x08` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeAnimDObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next `ShapeAnimDObj` (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Head of the [`ShapeAnim`] list (`+0x04`).
    pub shape_anim_ptr: Option<u32>,
}

impl ShapeAnimDObj {
    /// Parses a `ShapeAnimDObj` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "ShapeAnimDObj", offset).require_extent(0x08)?;
        Ok(Self {
            offset,
            next_ptr: source.pointer("next", 0x00)?,
            shape_anim_ptr: source.pointer("shape_anim", 0x04)?,
        })
    }
}

/// Per-PObj shape animation node (`HSD_ShapeAnim`, `0x08` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeAnim {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next `ShapeAnim` (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Optional `AObj` (`+0x04`).
    pub aobj_ptr: Option<u32>,
}

impl ShapeAnim {
    /// Parses a `ShapeAnim` at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "ShapeAnim", offset).require_extent(0x08)?;
        Ok(Self {
            offset,
            next_ptr: source.pointer("next", 0x00)?,
            aobj_ptr: source.pointer("aobj", 0x04)?,
        })
    }
}

/// Compact skeletal animation tree (`HSD_FigaTree`, `0x14` bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct FigaTree {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Tree type (`+0x00`, normally `1`).
    pub tree_type: u32,
    /// Flags (`+0x04`).
    pub flags: u32,
    /// Total animation length in frames (`+0x08`).
    pub end_frame: f32,
    /// Data-section offset of the `-1`-terminated per-joint track count array (`+0x0C`).
    pub nodes_offset: u32,
    /// Data-section offset of the flat `0x0C`-byte [`FigaTrack`] descriptor array (`+0x10`).
    pub tracks_offset: u32,
    /// Track count per DFS skeleton node (excluding the `-1` terminator).
    pub track_counts: Vec<u8>,
    /// Flattened list of tracks across all nodes.
    pub tracks: Vec<FigaTrack>,
}

/// One `0x0C`-byte track descriptor inside a [`FigaTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigaTrack {
    /// Zero-based index into `FigaTree::track_counts` (the owning joint in DFS preorder).
    pub node_index: usize,
    /// Data-section offset of this `0x0C`-byte track entry.
    pub descriptor_offset: u32,
    /// Data-section offset of the packed keyframe bytes.
    pub packed_data_offset: u32,
    /// Byte length of the packed keyframe stream (`+0x00`).
    pub length: u16,
    /// Start frame (`+0x02`).
    pub start_frame: u16,
    /// Track ID (`+0x04`, see [`joint_track`]).
    pub track_type: u8,
    /// Value quantization byte (`+0x05`).
    pub frac_value: u8,
    /// Slope quantization byte (`+0x06`).
    pub frac_slope: u8,
    /// Reserved byte (`+0x07`).
    pub reserved: u8,
}

impl FigaTrack {
    /// Returns the bounded packed keyframe byte slice for this track.
    #[must_use]
    pub fn packed_data<'a>(&self, dat: &'a DatFile) -> Option<&'a [u8]> {
        let start = self.packed_data_offset as usize;
        let end = start.checked_add(usize::from(self.length))?;
        dat.data.get(start..end)
    }

    /// Decodes this track's keyframes.
    pub fn decode_keyframes(&self, dat: &DatFile) -> Result<Vec<Keyframe>, FObjError> {
        let Some(bytes) = self.packed_data(dat) else {
            return Ok(Vec::new());
        };
        if self.track_type == joint_track::PTCL {
            return Ok(Vec::new());
        }
        decode_keyframes(bytes, self.frac_value, self.frac_slope, f32::from(self.start_frame))
    }
}

/// Resource limits for [`FigaTree::parse_with_limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FigaTreeLimits {
    /// Maximum per-node track count entries allowed.
    pub max_nodes: usize,
    /// Maximum total tracks across all nodes allowed.
    pub max_tracks: usize,
}

impl Default for FigaTreeLimits {
    fn default() -> Self {
        Self {
            max_nodes: MAX_FIGA_NODES,
            max_tracks: MAX_FIGA_TRACKS,
        }
    }
}

/// Error parsing a [`FigaTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum FigaTreeError {
    /// Header or sub-table out of bounds.
    #[error("FigaTree data out of bounds")]
    OutOfBounds,
    /// Pointer resolution failed.
    #[error("FigaTree pointer error at {offset:#x}: {source}")]
    Pointer {
        /// Pointer field offset.
        offset: u32,
        /// Underlying pointer error.
        #[source]
        source: DatPointerError,
    },
    /// Per-node count list missing `-1` (`0xFF`) terminator.
    #[error("FigaTree node count list is unterminated")]
    UnterminatedNodeList,
    /// Negative count other than `-1` encountered.
    #[error("FigaTree node {index} has invalid negative track count {value}")]
    InvalidNodeCount {
        /// Node ordinal.
        index: usize,
        /// Signed byte value.
        value: i8,
    },
    /// Exceeded [`FigaTreeLimits::max_nodes`] or [`FigaTreeLimits::max_tracks`].
    #[error("FigaTree exceeded {kind} limit ({limit})")]
    LimitExceeded {
        /// Resource kind.
        kind: &'static str,
        /// Limit.
        limit: usize,
    },
}

impl FigaTree {
    /// Parses a [`FigaTree`] at `offset` in `dat` using [`FigaTreeLimits::default`].
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, FigaTreeError> {
        Self::parse_with_limits(dat, offset, FigaTreeLimits::default())
    }

    /// Parses a [`FigaTree`] at `offset` in `dat`, enforcing `limits`.
    pub fn parse_with_limits(dat: &DatFile, offset: u32, limits: FigaTreeLimits) -> Result<Self, FigaTreeError> {
        let start = offset as usize;
        let end = start.checked_add(0x14).ok_or(FigaTreeError::OutOfBounds)?;
        if end > dat.data.len() {
            return Err(FigaTreeError::OutOfBounds);
        }

        let tree_type = read_u32_at(&dat.data, start).ok_or(FigaTreeError::OutOfBounds)?;
        let flags = read_u32_at(&dat.data, start + 4).ok_or(FigaTreeError::OutOfBounds)?;
        let end_frame = f32::from_bits(read_u32_at(&dat.data, start + 8).ok_or(FigaTreeError::OutOfBounds)?);

        let nodes_field = offset.checked_add(0x0C).ok_or(FigaTreeError::OutOfBounds)?;
        let tracks_field = offset.checked_add(0x10).ok_or(FigaTreeError::OutOfBounds)?;
        let nodes_offset = dat
            .resolve_required_pointer(nodes_field)
            .map_err(|source| FigaTreeError::Pointer {
                offset: nodes_field,
                source,
            })?;
        let tracks_offset = dat
            .resolve_required_pointer(tracks_field)
            .map_err(|source| FigaTreeError::Pointer {
                offset: tracks_field,
                source,
            })?;

        let mut track_counts = Vec::new();
        let mut terminated = false;
        for &raw in dat.data.get(nodes_offset as usize..).unwrap_or_default() {
            let signed = raw as i8;
            if signed == -1 {
                terminated = true;
                break;
            }
            if signed < 0 {
                return Err(FigaTreeError::InvalidNodeCount {
                    index: track_counts.len(),
                    value: signed,
                });
            }
            if track_counts.len() >= limits.max_nodes {
                return Err(FigaTreeError::LimitExceeded {
                    kind: "node",
                    limit: limits.max_nodes,
                });
            }
            track_counts.push(raw);
        }
        if !terminated {
            return Err(FigaTreeError::UnterminatedNodeList);
        }

        let total_tracks = track_counts.iter().try_fold(0usize, |sum, &c| {
            sum.checked_add(usize::from(c)).ok_or(FigaTreeError::OutOfBounds)
        })?;
        if total_tracks > limits.max_tracks {
            return Err(FigaTreeError::LimitExceeded {
                kind: "track",
                limit: limits.max_tracks,
            });
        }
        let tracks_bytes = total_tracks.checked_mul(0x0C).ok_or(FigaTreeError::OutOfBounds)?;
        let tracks_bytes_end = (tracks_offset as usize)
            .checked_add(tracks_bytes)
            .ok_or(FigaTreeError::OutOfBounds)?;
        if tracks_bytes_end > dat.data.len() {
            return Err(FigaTreeError::OutOfBounds);
        }

        let mut tracks = Vec::with_capacity(total_tracks);
        let mut idx = 0usize;
        for (node_index, &count) in track_counts.iter().enumerate() {
            for _ in 0..count {
                let desc_off = tracks_offset as usize + idx * 0x0C;
                let length = read_u16_at(&dat.data, desc_off).ok_or(FigaTreeError::OutOfBounds)?;
                let start_frame = read_u16_at(&dat.data, desc_off + 2).ok_or(FigaTreeError::OutOfBounds)?;
                let track_type = dat.data[desc_off + 4];
                let frac_value = dat.data[desc_off + 5];
                let frac_slope = dat.data[desc_off + 6];
                let reserved = dat.data[desc_off + 7];
                let ptr_field = u32::try_from(desc_off)
                    .ok()
                    .and_then(|o| o.checked_add(8))
                    .ok_or(FigaTreeError::OutOfBounds)?;
                let packed_data_offset =
                    dat.resolve_required_pointer(ptr_field)
                        .map_err(|source| FigaTreeError::Pointer {
                            offset: ptr_field,
                            source,
                        })?;
                let packed_end = (packed_data_offset as usize)
                    .checked_add(usize::from(length))
                    .ok_or(FigaTreeError::OutOfBounds)?;
                if packed_end > dat.data.len() {
                    return Err(FigaTreeError::OutOfBounds);
                }

                tracks.push(FigaTrack {
                    node_index,
                    descriptor_offset: desc_off as u32,
                    packed_data_offset,
                    length,
                    start_frame,
                    track_type,
                    frac_value,
                    frac_slope,
                    reserved,
                });
                idx += 1;
            }
        }

        Ok(Self {
            offset,
            tree_type,
            flags,
            end_frame,
            nodes_offset,
            tracks_offset,
            track_counts,
            tracks,
        })
    }
}

/// Appends a new `HSD_FObjDesc` (`0x14` bytes) and its packed keyframe buffer onto `graph`.
pub fn add_fobj(
    graph: &mut BlockGraph,
    next: Option<BlockId>,
    track_type: u8,
    start_frame: f32,
    encoded: &EncodedFObj,
) -> BlockId {
    let data_blk = (!encoded.data.is_empty()).then(|| graph.add_aligned_block(encoded.data.clone(), 4));
    let fobj_blk = graph.add_aligned_block(vec![0u8; 0x14], 4);
    let b = graph.block_mut(fobj_blk).expect("fobj_blk");
    if let Some(n) = next {
        b.set_reloc(0x00, n, 0);
    }
    b.write_u32(0x04, encoded.data.len() as u32);
    b.write_f32(0x08, start_frame);
    b.write_u8(0x0C, track_type);
    b.write_u8(0x0D, encoded.frac_value);
    b.write_u8(0x0E, encoded.frac_slope);
    if let Some(d) = data_blk {
        b.set_reloc(0x10, d, 0);
    }
    fobj_blk
}

/// Appends a new `HSD_AObjDesc` (`0x10` bytes) onto `graph`.
pub fn add_aobj(
    graph: &mut BlockGraph,
    flags: u32,
    end_frame: f32,
    fobj: Option<BlockId>,
    obj_id: Option<BlockId>,
) -> BlockId {
    let blk = graph.add_aligned_block(vec![0u8; 0x10], 4);
    let b = graph.block_mut(blk).expect("aobj");
    b.write_u32(0x00, flags);
    b.write_f32(0x04, end_frame);
    if let Some(f) = fobj {
        b.set_reloc(0x08, f, 0);
    }
    if let Some(o) = obj_id {
        b.set_reloc(0x0C, o, 0);
    }
    blk
}

/// Appends a new `HSD_AnimJoint` (`0x14` bytes) onto `graph`.
pub fn add_anim_joint(
    graph: &mut BlockGraph,
    child: Option<BlockId>,
    next: Option<BlockId>,
    aobj: Option<BlockId>,
    robj_anim: Option<BlockId>,
    flags: u32,
) -> BlockId {
    let blk = graph.add_aligned_block(vec![0u8; 0x14], 4);
    let b = graph.block_mut(blk).expect("anim_joint");
    if let Some(c) = child {
        b.set_reloc(0x00, c, 0);
    }
    if let Some(n) = next {
        b.set_reloc(0x04, n, 0);
    }
    if let Some(a) = aobj {
        b.set_reloc(0x08, a, 0);
    }
    if let Some(r) = robj_anim {
        b.set_reloc(0x0C, r, 0);
    }
    b.write_u32(0x10, flags);
    blk
}

/// Specification for one authored [`FigaTree`] track.
#[derive(Debug, Clone)]
pub struct FigaTrackInput {
    /// Track type ID (see [`joint_track`]).
    pub track_type: u8,
    /// Start frame.
    pub start_frame: u16,
    /// Encoded keyframe data.
    pub encoded: EncodedFObj,
}

/// Appends a complete [`FigaTree`] (`0x14` header + `-1`-terminated node table + track array +
/// packed keyframe buffers) onto `graph`, returning the `FigaTree` root [`BlockId`].
pub fn add_figa_tree(
    graph: &mut BlockGraph,
    flags: u32,
    end_frame: f32,
    node_tracks: &[Vec<FigaTrackInput>],
) -> BlockId {
    let mut node_bytes = Vec::with_capacity(node_tracks.len() + 1);
    let mut total_tracks = 0usize;
    for tracks in node_tracks {
        let c = tracks.len().min(127);
        node_bytes.push(c as u8);
        total_tracks += c;
    }
    node_bytes.push(0xFF); // -1 terminator
    let nodes_blk = graph.add_aligned_block(node_bytes, 4);

    let mut data_blocks = Vec::with_capacity(total_tracks);
    for tracks in node_tracks {
        for t in tracks.iter().take(127) {
            let db = graph.add_aligned_block(t.encoded.data.clone(), 4);
            data_blocks.push((t, db));
        }
    }

    let tracks_blk = graph.add_aligned_block(vec![0u8; total_tracks.max(1) * 0x0C], 4);
    {
        let b = graph.block_mut(tracks_blk).expect("tracks_blk");
        for (i, (t, db)) in data_blocks.iter().enumerate() {
            let base = i * 0x0C;
            b.write_u16(base, t.encoded.data.len() as u16);
            b.write_u16(base + 2, t.start_frame);
            b.write_u8(base + 4, t.track_type);
            b.write_u8(base + 5, t.encoded.frac_value);
            b.write_u8(base + 6, t.encoded.frac_slope);
            b.set_reloc((base + 8) as u32, *db, 0);
        }
    }

    let tree_blk = graph.add_aligned_block(vec![0u8; 0x14], 4);
    let tb = graph.block_mut(tree_blk).expect("tree_blk");
    tb.write_u32(0x00, 1); // tree_type = 1
    tb.write_u32(0x04, flags);
    tb.write_f32(0x08, end_frame);
    tb.set_reloc(0x0C, nodes_blk, 0);
    tb.set_reloc(0x10, tracks_blk, 0);
    tree_blk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_figa_tree_round_trips_and_evaluates() {
        let mut g = BlockGraph::new();
        let keys = vec![
            Keyframe {
                frame: 0.0,
                value: 0.0,
                slope: 0.0,
                interpolation: Interpolation::Linear,
            },
            Keyframe {
                frame: 10.0,
                value: 10.0,
                slope: 0.0,
                interpolation: Interpolation::Linear,
            },
        ];
        let enc = encode_keyframes(&keys, 0.001);
        let tree_blk = add_figa_tree(
            &mut g,
            0,
            10.0,
            &[
                vec![FigaTrackInput {
                    track_type: joint_track::ROTX,
                    start_frame: 0,
                    encoded: enc,
                }],
                vec![],
            ],
        );
        g.set_root("Test_figatree", tree_blk, 0);

        let bytes = g.to_bytes().unwrap();
        let dat = DatFile::parse(&bytes).unwrap();
        let tree = FigaTree::parse(&dat, dat.roots[0].data_offset).unwrap();
        assert_eq!(tree.end_frame, 10.0);
        assert_eq!(tree.track_counts, vec![1, 0]);
        assert_eq!(tree.tracks.len(), 1);
        let decoded = tree.tracks[0].decode_keyframes(&dat).unwrap();
        assert!((evaluate_track(&decoded, 5.0).unwrap() - 5.0).abs() < 1e-2);
    }
}
