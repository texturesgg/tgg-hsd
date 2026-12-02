//! MEP-1 Tier B cosmetic-safety check for general HSD `.dat` archives
//! (stages, effects, HUD, menus, and costumes).
//!
//! Walks both archives from their public roots, pairing objects one-to-one.
//! Everything must match byte-for-byte (with pointer-following and external
//! symbol equality) except known draw-only roots, `HSD_Joint` meshes/render
//! flags, and particle texture bank pixel/palette payloads. Anything
//! unrecognized fails closed as [`SafetyVerdict::Gameplay`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::DatFile;
use crate::raw::reader::read_u32_at;
use crate::safety::SafetyVerdict;
use crate::safety::costume::{JOBJ_PTCL, JOBJ_SPLINE, RENDER_FLAGS};

/// Root suffixes whose subtrees only affect rendering.
const DRAW_ROOTS: &[&str] = &["_image", "_tlut", "_tlut_desc", "_matanim_joint", "_shapeanim_joint"];

const JOINT_ROOT: &str = "_joint";
const STAGE_TEX_BANK: &str = "map_texg";
const EFFECT_TABLE: &str = "DataTable";
const EFFECT_TEX_BANK_OFFSET: u32 = 4;

const JOINT_SIZE: u32 = 0x40;
const JOINT_FLAGS: u32 = 4;
const JOINT_CHILD: u32 = 8;
const JOINT_NEXT: u32 = 0xC;
const JOINT_DOBJ: u32 = 0x10;
const JOINT_ENVELOPE_MTX: u32 = 0x38;

/// Compares `modded` against `vanilla` as a general HSD archive.
#[must_use]
pub fn check(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    match compare(vanilla, modded) {
        Ok(()) => SafetyVerdict::Cosmetic,
        Err((reason, path)) => SafetyVerdict::Gameplay { reason, path },
    }
}

fn compare(vanilla: &[u8], modded: &[u8]) -> Result<(), (String, Option<String>)> {
    let a = DatFile::parse(vanilla).map_err(|_| ("layout (the disc's file isn't an archive)".into(), None))?;
    let b = DatFile::parse(modded).map_err(|_| ("layout (not an archive)".into(), None))?;

    let sa = Side::new(&a).map_err(|e| (e, None))?;
    let sb = Side::new(&b).map_err(|e| (e, None))?;

    fn ext_names<'a>(side: &'a Side<'_>) -> Vec<&'a str> {
        let mut names: Vec<&str> = side.externs.values().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
    if ext_names(&sa) != ext_names(&sb) {
        return Err(("external symbols".into(), None));
    }

    let (ra, rb) = (sorted_roots(&a), sorted_roots(&b));
    if ra.iter().map(|r| &r.0).ne(rb.iter().map(|r| &r.0)) {
        return Err(("roots".into(), None));
    }

    let mut cmp = Compare {
        a: sa,
        b: sb,
        pairs: HashMap::new(),
        reverse: HashMap::new(),
        stack: Vec::new(),
    };
    for ((root, at), (_, bt)) in ra.iter().zip(&rb) {
        if DRAW_ROOTS.iter().any(|suffix| root.ends_with(suffix)) {
            continue;
        }
        cmp.stack.push((*at, *bt, root.clone()));
        cmp.run()?;
    }
    Ok(())
}

fn sorted_roots(dat: &DatFile) -> Vec<(String, u32)> {
    let mut roots: Vec<(String, u32)> = dat.roots.iter().map(|r| (r.name.clone(), r.data_offset)).collect();
    roots.sort();
    roots
}

struct Side<'a> {
    data: &'a [u8],
    relocs: HashSet<u32>,
    externs: BTreeMap<u32, String>,
    bounds: BTreeSet<u32>,
    joints: HashSet<u32>,
    tex_banks: HashSet<u32>,
}

impl<'a> Side<'a> {
    fn new(dat: &'a DatFile) -> Result<Self, String> {
        let data = &dat.data;
        let relocs: HashSet<u32> = dat.relocation_sites.iter().copied().collect();

        // Map every external fixup site to its symbol name.
        let mut externs = BTreeMap::new();
        for ext in &dat.externs {
            let mut site = ext.data_offset;
            while site != u32::MAX {
                let next =
                    read_u32_at(data, site as usize).ok_or_else(|| "layout (extern out of bounds)".to_string())?;
                if relocs.contains(&site) {
                    return Err("layout (extern overlaps relocation)".into());
                }
                if externs.insert(site, ext.name.clone()).is_some() {
                    return Err("layout (repeated extern site)".into());
                }
                site = next;
            }
        }

        let mut bounds: BTreeSet<u32> = BTreeSet::new();
        for root in &dat.roots {
            bounds.insert(root.data_offset);
        }
        for &r in &relocs {
            if let Some(t) = read_u32_at(data, r as usize) {
                bounds.insert(t);
            }
        }
        bounds.insert(data.len() as u32);

        // Identify known HSD_Joint roots and particle texture banks.
        let mut joints = HashSet::new();
        let mut joint_queue = Vec::new();
        let mut tex_banks = HashSet::new();

        for root in &dat.roots {
            if root.name.ends_with(JOINT_ROOT) && !DRAW_ROOTS.iter().any(|s| root.name.ends_with(s)) {
                joint_queue.push(root.data_offset);
            } else if root.name == STAGE_TEX_BANK {
                tex_banks.insert(root.data_offset);
            } else if root.name.ends_with(EFFECT_TABLE)
                && relocs.contains(&(root.data_offset + EFFECT_TEX_BANK_OFFSET))
                && let Some(t) = read_u32_at(data, (root.data_offset + EFFECT_TEX_BANK_OFFSET) as usize)
            {
                tex_banks.insert(t);
            }
        }

        // Recursively mark child/next joints reachable from *_joint roots.
        while let Some(j) = joint_queue.pop() {
            if (j as usize).saturating_add(JOINT_SIZE as usize) > data.len() || !joints.insert(j) {
                continue;
            }
            for field in [JOINT_CHILD, JOINT_NEXT] {
                let site = j + field;
                if relocs.contains(&site)
                    && let Some(target) = read_u32_at(data, site as usize)
                {
                    joint_queue.push(target);
                }
            }
        }

        Ok(Self {
            data,
            relocs,
            externs,
            bounds,
            joints,
            tex_banks,
        })
    }

    fn bytes(&self, at: u32, len: u32) -> Result<&'a [u8], String> {
        let end = at.checked_add(len).filter(|&e| e as usize <= self.data.len());
        match end {
            Some(end) => Ok(&self.data[at as usize..end as usize]),
            None => Err("layout (out of bounds)".into()),
        }
    }

    fn word(&self, at: u32) -> Result<u32, String> {
        read_u32_at(self.data, at as usize).ok_or_else(|| "layout (out of bounds)".into())
    }

    fn object_len(&self, at: u32) -> u32 {
        if self.joints.contains(&at) {
            return JOINT_SIZE;
        }
        let next = self.bounds.range(at + 1..).next().copied();
        next.unwrap_or(self.data.len() as u32).saturating_sub(at)
    }
}

struct Compare<'a> {
    a: Side<'a>,
    b: Side<'a>,
    pairs: HashMap<u32, u32>,
    reverse: HashMap<u32, u32>,
    stack: Vec<(u32, u32, String)>,
}

impl Compare<'_> {
    fn run(&mut self) -> Result<(), (String, Option<String>)> {
        while let Some((a, b, root)) = self.stack.pop() {
            if self.pairs.get(&a) == Some(&b) && self.reverse.get(&b) == Some(&a) {
                continue;
            }
            if self.pairs.contains_key(&a) || self.reverse.contains_key(&b) {
                return Err(("layout".into(), Some(root)));
            }
            self.pairs.insert(a, b);
            self.reverse.insert(b, a);
            self.object(a, b, &root).map_err(|why| (why, Some(root)))?;
        }
        Ok(())
    }

    fn object(&mut self, a: u32, b: u32, root: &str) -> Result<(), String> {
        let bank = self.a.tex_banks.contains(&a);
        if bank != self.b.tex_banks.contains(&b) {
            return Err("particle textures".into());
        }
        if bank {
            return self.tex_bank(a, b);
        }

        let is_joint = self.a.joints.contains(&a);
        if is_joint != self.b.joints.contains(&b) {
            return Err("types".into());
        }

        let len = self.a.object_len(a);
        if len != self.b.object_len(b) {
            return Err("sizes".into());
        }

        let mut skip = HashSet::new();
        if is_joint {
            let (fa, fb) = (self.a.word(a + JOINT_FLAGS)?, self.b.word(b + JOINT_FLAGS)?);
            if fa & !RENDER_FLAGS != fb & !RENDER_FLAGS {
                return Err("joint flags".into());
            }
            skip.insert(JOINT_FLAGS);
            if fa & (JOBJ_PTCL | JOBJ_SPLINE) == 0 {
                skip.insert(JOINT_DOBJ);
            }
            skip.insert(JOINT_ENVELOPE_MTX);
        }
        self.region(a, b, len, &skip, root)
    }

    fn region(&mut self, a: u32, b: u32, len: u32, skip: &HashSet<u32>, root: &str) -> Result<(), String> {
        let (da, db) = (self.a.bytes(a, len)?, self.b.bytes(b, len)?);
        let mut i = 0;
        while i < len {
            if skip.contains(&i) {
                i += 4;
                continue;
            }
            let (ea, eb) = (self.a.externs.get(&(a + i)), self.b.externs.get(&(b + i)));
            if ea.is_some() || eb.is_some() {
                if ea != eb {
                    return Err("external symbols".into());
                }
                i += 4;
                continue;
            }
            let (pa, pb) = (self.a.relocs.contains(&(a + i)), self.b.relocs.contains(&(b + i)));
            if pa || pb {
                if pa != pb {
                    return Err("pointers".into());
                }
                let (ta, tb) = (self.a.word(a + i)?, self.b.word(b + i)?);
                self.stack.push((ta, tb, root.to_owned()));
                i += 4;
                continue;
            }
            if da[i as usize] != db[i as usize] {
                return Err(format!("data at +{i:#X}"));
            }
            i += 1;
        }
        Ok(())
    }

    fn tex_bank(&mut self, a: u32, b: u32) -> Result<(), String> {
        let n = self.a.word(a)?;
        if n != self.b.word(b)? || n > 0x10000 {
            return Err("particle textures".into());
        }
        for g in 0..n {
            let (oa, ob) = (self.a.word(a + 4 + g * 4)?, self.b.word(b + 4 + g * 4)?);
            if (oa == 0) != (ob == 0) {
                return Err("particle textures".into());
            }
            if oa == 0 {
                continue;
            }
            let (ga, gb) = (a + oa, b + ob);
            let hdr_a = self.a.bytes(ga, 0x18)?;
            if hdr_a != self.b.bytes(gb, 0x18)? {
                return Err(format!("particle texture group {g}"));
            }
            let entries = tex_group_entries(hdr_a);
            if entries > 0x10000 {
                return Err("particle textures".into());
            }
            for e in 0..entries {
                let (ia, ib) = (self.a.word(ga + 0x18 + e * 4)?, self.b.word(gb + 0x18 + e * 4)?);
                if (ia == 0) != (ib == 0) {
                    return Err(format!("particle texture group {g}"));
                }
            }
        }
        Ok(())
    }
}

/// Computes the number of image + palette table entries in a particle texture group header.
fn tex_group_entries(group: &[u8]) -> u32 {
    let w = |at: usize| u32::from_be_bytes([group[at], group[at + 1], group[at + 2], group[at + 3]]);
    let h = |at: usize| u16::from_be_bytes([group[at], group[at + 1]]);
    let (num, fmt, palnum, palflag) = (w(0), w(4), h(0x14), h(0x16));
    if !(8..=10).contains(&fmt) {
        num
    } else if palflag & 1 != 0 {
        num + 1
    } else if palnum != 0 {
        num + u32::from(palnum)
    } else {
        num * 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockGraph, RootEntry};

    #[test]
    fn draw_root_may_differ_while_gameplay_root_must_match() {
        let build = |img_byte: u8, col_byte: u8| {
            let mut g = BlockGraph::new();
            let b_img = g.add_block(vec![img_byte; 16]);
            let b_col = g.add_block(vec![col_byte; 16]);
            g.roots.push(RootEntry {
                name: "stage_image".into(),
                block: b_img,
                offset: 0,
            });
            g.roots.push(RootEntry {
                name: "coll_data".into(),
                block: b_col,
                offset: 0,
            });
            g.to_bytes().unwrap()
        };

        let vanilla = build(0x11, 0x22);
        assert_eq!(check(&vanilla, &build(0x99, 0x22)), SafetyVerdict::Cosmetic);
        assert!(matches!(
            check(&vanilla, &build(0x11, 0x33)),
            SafetyVerdict::Gameplay { path: Some(p), .. } if p == "coll_data"
        ));
    }
}
