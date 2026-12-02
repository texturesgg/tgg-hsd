//! Reference Object (`HSD_RObjDesc`, `0x0C` bytes) for IK hints, joint constraints, and limits.

use crate::DatFile;
use crate::hsd::reader::{DescriptorParseError, DescriptorReader};

/// Maximum `RObj` nodes followed in a single linked chain.
pub const MAX_ROBJ_CHAIN: usize = 4096;

/// `HSD_RObjDesc.flags` masks and reference types.
#[allow(missing_docs)]
pub mod flags {
    pub const TYPE_MASK: u32 = 0x7000_0000;
    pub const REFTYPE_EXP: u32 = 0x0000_0000;
    pub const REFTYPE_JOBJ: u32 = 0x1000_0000;
    pub const REFTYPE_LIMIT: u32 = 0x2000_0000;
    pub const REFTYPE_BYTECODE: u32 = 0x3000_0000;
    pub const REFTYPE_IKHINT: u32 = 0x4000_0000;
    pub const SUBTYPE_MASK: u32 = 0x0FFF_FFFF;

    pub const LIMIT_MIN_ROTX: u32 = 1;
    pub const LIMIT_MAX_ROTX: u32 = 2;
    pub const LIMIT_MIN_ROTY: u32 = 3;
    pub const LIMIT_MAX_ROTY: u32 = 4;
    pub const LIMIT_MIN_ROTZ: u32 = 5;
    pub const LIMIT_MAX_ROTZ: u32 = 6;
    pub const LIMIT_MIN_TRAX: u32 = 7;
    pub const LIMIT_MAX_TRAX: u32 = 8;
    pub const LIMIT_MIN_TRAY: u32 = 9;
    pub const LIMIT_MAX_TRAY: u32 = 10;
    pub const LIMIT_MIN_TRAZ: u32 = 11;
    pub const LIMIT_MAX_TRAZ: u32 = 12;
}

/// Union payload of an [`RObj`] selected by `flags & flags::TYPE_MASK`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RObjKind {
    /// Expression descriptor pointer (`REFTYPE_EXP`).
    Exp(Option<u32>),
    /// Referenced joint descriptor pointer (`REFTYPE_JOBJ`).
    Joint(Option<u32>),
    /// Scalar joint limit value (`REFTYPE_LIMIT`).
    Limit(f32),
    /// Bytecode expression descriptor pointer (`REFTYPE_BYTECODE`).
    ByteCodeExp(Option<u32>),
    /// Inverse-kinematics hint (`REFTYPE_IKHINT`, `HSD_IKHintDesc`).
    IkHint {
        /// Data-section offset of the `HSD_IKHintDesc`.
        desc_offset: u32,
        /// Bone length (`+0x00`).
        bone_length: f32,
        /// Rotation hint around X (`+0x04`).
        rotate_x: f32,
    },
    /// Unrecognized reference type with raw 32-bit word at `+0x08`.
    Unknown(u32),
}

/// Reference Object (`HSD_RObjDesc`).
#[derive(Debug, Clone, PartialEq)]
pub struct RObj {
    /// Data-section offset of this descriptor.
    pub offset: u32,
    /// Next `RObj` in the linked list (`+0x00`).
    pub next_ptr: Option<u32>,
    /// Type + subtype flags (`+0x04`).
    pub flags: u32,
    /// Decoded union payload (`+0x08`).
    pub kind: RObjKind,
}

impl RObj {
    /// Parses one `RObj` descriptor at `offset` in `dat`.
    pub fn parse(dat: &DatFile, offset: u32) -> Result<Self, DescriptorParseError> {
        let source = DescriptorReader::new(dat, "RObj", offset).require_extent(0x0C)?;
        let next_ptr = source.pointer("next", 0x00)?;
        let raw_flags = source.u32(0x04)?;

        let kind = match raw_flags & flags::TYPE_MASK {
            flags::REFTYPE_EXP => RObjKind::Exp(source.pointer("exp", 0x08)?),
            flags::REFTYPE_JOBJ => RObjKind::Joint(source.pointer("joint", 0x08)?),
            flags::REFTYPE_LIMIT => RObjKind::Limit(source.f32(0x08)?),
            flags::REFTYPE_BYTECODE => RObjKind::ByteCodeExp(source.pointer("bytecode", 0x08)?),
            flags::REFTYPE_IKHINT => {
                if let Some(hint_off) = source.pointer("ik_hint", 0x08)? {
                    let hint = DescriptorReader::new(dat, "IKHintDesc", hint_off).require_extent(0x08)?;
                    RObjKind::IkHint {
                        desc_offset: hint_off,
                        bone_length: hint.f32(0x00)?,
                        rotate_x: hint.f32(0x04)?,
                    }
                } else {
                    RObjKind::Unknown(0)
                }
            }
            _ => RObjKind::Unknown(source.u32(0x08)?),
        };

        Ok(Self {
            offset,
            next_ptr,
            flags: raw_flags,
            kind,
        })
    }

    /// Parses a full linked list of `RObj` descriptors starting at `head_offset`,
    /// stopping on cycles or [`MAX_ROBJ_CHAIN`].
    pub fn parse_chain(dat: &DatFile, head_offset: u32) -> Result<Vec<Self>, DescriptorParseError> {
        let mut out = Vec::new();
        let mut cur = Some(head_offset);
        let mut seen = std::collections::HashSet::new();
        while let Some(off) = cur {
            if out.len() >= MAX_ROBJ_CHAIN || !seen.insert(off) {
                break;
            }
            let robj = Self::parse(dat, off)?;
            cur = robj.next_ptr;
            out.push(robj);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockGraph;

    #[test]
    fn parse_chain_reads_joint_limit_and_ik_hint_nodes() {
        let mut g = BlockGraph::new();
        let target_jobj = g.add_block(vec![0u8; 0x40]);
        let ik_hint = g.add_block(vec![0u8; 0x08]);
        g.block_mut(ik_hint).unwrap().write_f32(0, 12.5);
        g.block_mut(ik_hint).unwrap().write_f32(4, 0.75);

        let r2 = g.add_block(vec![0u8; 0x0C]);
        g.block_mut(r2).unwrap().write_u32(4, flags::REFTYPE_IKHINT);
        g.block_mut(r2).unwrap().set_reloc(8, ik_hint, 0);

        let r1 = g.add_block(vec![0u8; 0x0C]);
        g.block_mut(r1).unwrap().set_reloc(0, r2, 0);
        g.block_mut(r1)
            .unwrap()
            .write_u32(4, flags::REFTYPE_LIMIT | flags::LIMIT_MIN_ROTZ);
        g.block_mut(r1).unwrap().write_f32(8, -1.5);

        let r0 = g.add_block(vec![0u8; 0x0C]);
        g.block_mut(r0).unwrap().set_reloc(0, r1, 0);
        g.block_mut(r0).unwrap().write_u32(4, flags::REFTYPE_JOBJ | 1);
        g.block_mut(r0).unwrap().set_reloc(8, target_jobj, 0);
        g.set_root("robj_head", r0, 0);

        let bytes = g.to_bytes().unwrap();
        let dat = DatFile::parse(&bytes).unwrap();
        let chain = RObj::parse_chain(&dat, dat.roots[0].data_offset).unwrap();
        assert_eq!(chain.len(), 3);
        assert!(matches!(chain[0].kind, RObjKind::Joint(Some(_))));
        assert_eq!(chain[1].kind, RObjKind::Limit(-1.5));
        assert!(matches!(
            chain[2].kind,
            RObjKind::IkHint {
                bone_length,
                rotate_x,
                ..
            } if bone_length == 12.5 && rotate_x == 0.75
        ));
    }
}
