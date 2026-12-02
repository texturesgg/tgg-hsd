//! MEP-1 Tier A cosmetic-safety check for fighter costume `.dat` archives.
//!
//! A costume archive (`PlMrNr.dat`, etc.) contains `*_joint` trees and
//! `*_matanim_joint` material animations, with no external references.
//! Simulation code reads the joint tree shape, non-render joint flags,
//! rest transforms, joint class names, and `RObj` constraints/IK. Meshes
//! (`DObj`), inverse bind matrices, render-only flags, and material animations
//! only affect rendering and may differ freely.

use std::collections::{HashMap, HashSet};

use crate::DatFile;
use crate::safety::SafetyVerdict;

/// Joint flags that only affect rendering (skinning mode, lighting, texgen,
/// specular, and render-pass bits).
pub(crate) const RENDER_FLAGS: u32 = 0b111 | (1 << 7) | (1 << 8) | (1 << 16) | (7 << 18) | (7 << 28);

/// `JOBJ_CLASSICAL_SCALE` (`1 << 3`): may differ on non-root joints whose rest
/// scale is `(1.0, 1.0, 1.0)`.
pub(crate) const JOBJ_CLASSICAL_SCALE: u32 = 1 << 3;

/// `(1.0, 1.0, 1.0)` in big-endian IEEE-754 `f32`.
pub(crate) const ONE_SCALE: [u8; 12] = [0x3F, 0x80, 0, 0, 0x3F, 0x80, 0, 0, 0x3F, 0x80, 0, 0];

pub(crate) const JOBJ_PTCL: u32 = 1 << 5;
pub(crate) const JOBJ_SPLINE: u32 = 1 << 14;

pub(crate) const ROBJ_TYPE_MASK: u32 = 0x7000_0000;
pub(crate) const REFTYPE_JOBJ: u32 = 0x1000_0000;
pub(crate) const REFTYPE_LIMIT: u32 = 0x2000_0000;
pub(crate) const REFTYPE_IKHINT: u32 = 0x4000_0000;

pub(crate) const JOINT_SIZE: u32 = 0x40;
pub(crate) const ROBJ_DESC_SIZE: u32 = 0xC;

const JOINT_ROOT: &str = "_joint";
const MATANIM_ROOT: &str = "_matanim_joint";

/// Compares `modded` against `vanilla` as a fighter costume archive.
#[must_use]
pub fn check(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    let Ok(vanilla) = DatFile::parse(vanilla) else {
        return SafetyVerdict::NotApplicable;
    };
    let Some((v_joints, names)) = costume_roots(&vanilla) else {
        return SafetyVerdict::NotApplicable;
    };
    let modded = match DatFile::parse(modded) {
        Ok(dat) => dat,
        Err(_) => {
            return SafetyVerdict::Gameplay {
                reason: "layout (not an archive)".into(),
                path: None,
            };
        }
    };
    let Some((m_joints, m_names)) = costume_roots(&modded) else {
        return SafetyVerdict::Gameplay {
            reason: "roots".into(),
            path: None,
        };
    };
    if names != m_names {
        return SafetyVerdict::Gameplay {
            reason: "roots".into(),
            path: None,
        };
    }

    let mut cmp = Compare {
        a: Side::new(&vanilla),
        b: Side::new(&modded),
        pairs: HashMap::new(),
        reverse: HashMap::new(),
        roots: v_joints.iter().copied().collect(),
        stack: v_joints.into_iter().zip(m_joints).collect(),
        seen: 0,
    };
    match cmp.run() {
        Ok(()) => SafetyVerdict::Cosmetic,
        Err((reason, path)) => SafetyVerdict::Gameplay { reason, path },
    }
}

pub(crate) fn costume_roots(dat: &DatFile) -> Option<(Vec<u32>, Vec<String>)> {
    if !dat.externs.is_empty() {
        return None;
    }
    let mut joints = Vec::new();
    let mut names = Vec::new();
    for root in &dat.roots {
        if root.name.ends_with(MATANIM_ROOT) {
            // Render-only.
        } else if root.name.ends_with(JOINT_ROOT) {
            joints.push((root.name.clone(), root.data_offset));
        } else {
            return None;
        }
        names.push(root.name.clone());
    }
    if joints.is_empty() {
        return None;
    }
    joints.sort();
    names.sort();
    Some((joints.into_iter().map(|(_, off)| off).collect(), names))
}

pub(crate) struct Side<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) relocs: HashSet<u32>,
}

impl<'a> Side<'a> {
    pub(crate) fn new(dat: &'a DatFile) -> Self {
        Self {
            data: &dat.data,
            relocs: dat.relocation_sites.iter().copied().collect(),
        }
    }

    pub(crate) fn bytes(&self, at: u32, len: u32) -> Result<&'a [u8], String> {
        let end = at.checked_add(len).filter(|&e| e as usize <= self.data.len());
        match end {
            Some(end) => Ok(&self.data[at as usize..end as usize]),
            None => Err("layout (out of bounds)".into()),
        }
    }

    pub(crate) fn word(&self, at: u32) -> Result<u32, String> {
        let b = self.bytes(at, 4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn ptr(&self, at: u32) -> Result<u32, String> {
        let target = self.word(at)?;
        if target == 0 {
            return Ok(0);
        }
        if !self.relocs.contains(&at) || target as usize >= self.data.len() {
            return Err("layout (a pointer that isn't one)".into());
        }
        Ok(target)
    }

    pub(crate) fn cstr(&self, at: u32) -> Result<&'a [u8], String> {
        let rest = self
            .data
            .get(at as usize..)
            .ok_or_else(|| "layout (out of bounds)".to_string())?;
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| "layout (unterminated name)".to_string())?;
        Ok(&rest[..end])
    }
}

struct Compare<'a> {
    a: Side<'a>,
    b: Side<'a>,
    pairs: HashMap<u32, u32>,
    reverse: HashMap<u32, u32>,
    stack: Vec<(u32, u32)>,
    roots: HashSet<u32>,
    seen: u32,
}

fn same_pointer(a: u32, b: u32) -> bool {
    (a == 0) == (b == 0)
}

impl Compare<'_> {
    fn run(&mut self) -> Result<(), (String, Option<String>)> {
        while let Some((a, b)) = self.stack.pop() {
            if self.pairs.get(&a) == Some(&b) && self.reverse.get(&b) == Some(&a) {
                continue;
            }
            if self.pairs.contains_key(&a) || self.reverse.contains_key(&b) {
                return Err(("skeleton".into(), None));
            }
            self.pairs.insert(a, b);
            self.reverse.insert(b, a);
            let n = self.seen;
            self.seen += 1;
            self.joint(a, b).map_err(|why| {
                if why.contains('(') || why == "skeleton" {
                    (why, None)
                } else {
                    (why, Some(format!("joint {n}")))
                }
            })?;
        }
        Ok(())
    }

    fn joint(&mut self, a: u32, b: u32) -> Result<(), String> {
        self.a.bytes(a, JOINT_SIZE)?;
        self.b.bytes(b, JOINT_SIZE)?;
        let (fa, fb) = (self.a.word(a + 4)?, self.b.word(b + 4)?);
        let mut ignore = RENDER_FLAGS;
        if !self.roots.contains(&a) && self.a.bytes(a + 0x20, 12)? == ONE_SCALE {
            ignore |= JOBJ_CLASSICAL_SCALE;
        }
        if fa & !ignore != fb & !ignore {
            return Err("joint flags".into());
        }
        if fa & (JOBJ_PTCL | JOBJ_SPLINE) != 0 {
            return Err("layout (a spline or particle joint)".into());
        }
        // Rotation, scale, and position.
        if self.a.bytes(a + 0x14, 0x24)? != self.b.bytes(b + 0x14, 0x24)? {
            return Err("joint transforms".into());
        }
        // Inverse bind matrix (0x38) only skins meshes.
        self.a.ptr(a + 0x38)?;
        self.b.ptr(b + 0x38)?;
        let (ca, cb) = (self.a.ptr(a)?, self.b.ptr(b)?);
        if !same_pointer(ca, cb) || (ca != 0 && self.a.cstr(ca)? != self.b.cstr(cb)?) {
            return Err("joint classes".into());
        }
        // Display objects (0x10) only draw.
        self.a.ptr(a + 0x10)?;
        self.b.ptr(b + 0x10)?;
        for at in [8, 0xC] {
            let (ca, cb) = (self.a.ptr(a + at)?, self.b.ptr(b + at)?);
            if !same_pointer(ca, cb) {
                return Err("skeleton".into());
            }
            if ca != 0 {
                self.stack.push((ca, cb));
            }
        }
        let (ra, rb) = (self.a.ptr(a + 0x3C)?, self.b.ptr(b + 0x3C)?);
        self.robjs(ra, rb)
    }

    fn robjs(&mut self, mut a: u32, mut b: u32) -> Result<(), String> {
        let mut steps = 0;
        while a != 0 || b != 0 {
            if !same_pointer(a, b) {
                return Err("reference objects".into());
            }
            steps += 1;
            if steps > 4096 {
                return Err("layout (a reference chain that doesn't end)".into());
            }
            self.a.bytes(a, ROBJ_DESC_SIZE)?;
            self.b.bytes(b, ROBJ_DESC_SIZE)?;
            let (fa, fb) = (self.a.word(a + 4)?, self.b.word(b + 4)?);
            if fa != fb {
                return Err("reference objects".into());
            }
            match fa & ROBJ_TYPE_MASK {
                REFTYPE_JOBJ => {
                    let (ja, jb) = (self.a.ptr(a + 8)?, self.b.ptr(b + 8)?);
                    if ja == 0 || jb == 0 {
                        return Err("reference objects".into());
                    }
                    self.stack.push((ja, jb));
                }
                REFTYPE_LIMIT => {
                    if self.a.word(a + 8)? != self.b.word(b + 8)? {
                        return Err("reference objects".into());
                    }
                }
                REFTYPE_IKHINT => {
                    let (ha, hb) = (self.a.ptr(a + 8)?, self.b.ptr(b + 8)?);
                    if ha == 0 || hb == 0 || self.a.bytes(ha, 8)? != self.b.bytes(hb, 8)? {
                        return Err("reference objects".into());
                    }
                }
                _ => return Err("layout (an expression reference object)".into()),
            }
            a = self.a.ptr(a)?;
            b = self.b.ptr(b)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockGraph, Reloc, RootEntry};

    fn make_costume(mesh: u8, child_x: f32, flags: u32, one_scale: bool) -> Vec<u8> {
        let mut g = BlockGraph::new();
        let root_joint = vec![0u8; 0x40];
        let mut child_joint = vec![0u8; 0x40];
        child_joint[4..8].copy_from_slice(&flags.to_be_bytes());
        if one_scale {
            child_joint[0x20..0x2C].copy_from_slice(&ONE_SCALE);
        }
        child_joint[0x2C..0x30].copy_from_slice(&child_x.to_be_bytes());
        let dobj = vec![0u8; 0x10];
        let tex = vec![mesh; 0x10];

        let b_root = g.add_block(root_joint);
        let b_child = g.add_block(child_joint);
        let b_dobj = g.add_block(dobj);
        let b_tex = g.add_block(tex);

        g.block_mut(b_root).unwrap().relocs.push(Reloc {
            offset: 8,
            target: b_child,
            target_offset: 0,
        });
        g.block_mut(b_child).unwrap().relocs.push(Reloc {
            offset: 0x10,
            target: b_dobj,
            target_offset: 0,
        });
        g.block_mut(b_dobj).unwrap().relocs.push(Reloc {
            offset: 8,
            target: b_tex,
            target_offset: 0,
        });
        g.roots.push(RootEntry {
            name: "PlyXx5K_Share_joint".into(),
            block: b_root,
            offset: 0,
        });
        g.roots.push(RootEntry {
            name: "PlyXx5K_Share_matanim_joint".into(),
            block: b_root,
            offset: 0,
        });
        g.to_bytes().unwrap()
    }

    #[test]
    fn cosmetic_changes_pass() {
        let vanilla = make_costume(1, 2.0, 0x10, false);
        assert_eq!(
            check(&vanilla, &make_costume(1, 2.0, 0x10, false)),
            SafetyVerdict::Cosmetic
        );
        // Mesh/texture bytes and render-only flags may differ.
        assert_eq!(
            check(&vanilla, &make_costume(9, 2.0, 0x10, false)),
            SafetyVerdict::Cosmetic
        );
        assert_eq!(
            check(&vanilla, &make_costume(1, 2.0, 0x10 | 0x80, false)),
            SafetyVerdict::Cosmetic
        );
        assert_eq!(
            check(&vanilla, &make_costume(1, 2.0, 0x10 | 0b111, false)),
            SafetyVerdict::Cosmetic
        );
        // JOBJ_CLASSICAL_SCALE may differ on non-root joints with scale (1, 1, 1).
        assert_eq!(
            check(&make_costume(1, 2.0, 0x10, true), &make_costume(1, 2.0, 0x18, true)),
            SafetyVerdict::Cosmetic
        );
    }

    #[test]
    fn gameplay_changes_are_rejected() {
        let vanilla = make_costume(1, 2.0, 0x10, false);
        assert!(matches!(
            check(&vanilla, &make_costume(1, 2.5, 0x10, false)),
            SafetyVerdict::Gameplay { reason, .. } if reason == "joint transforms"
        ));
        assert!(matches!(
            check(&vanilla, &make_costume(1, 2.0, 0x10 | 0x8000, false)),
            SafetyVerdict::Gameplay { reason, .. } if reason == "joint flags"
        ));
        // Classical scale with non-1 scale is rejected.
        assert!(matches!(
            check(&vanilla, &make_costume(1, 2.0, 0x18, false)),
            SafetyVerdict::Gameplay { reason, .. } if reason == "joint flags"
        ));
        assert!(matches!(check(&vanilla, &[1, 2, 3]), SafetyVerdict::Gameplay { .. }));
        assert_eq!(check(&[1, 2, 3], &vanilla), SafetyVerdict::NotApplicable);
    }
}
