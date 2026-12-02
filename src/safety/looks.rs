//! MEP-1 Tier B cosmetic-safety check for general HSD `.dat` archives
//! (stages, effects, HUD, menus, and costumes).
//!
//! Walks both archives from their public roots, pairing objects one-to-one.
//! Everything must match byte-for-byte (with pointer-following and external
//! symbol equality) except known draw-only roots/subtrees (`_image`, `_tlut`,
//! `_matanim_joint`, `_shapeanim_joint`, `map_plit`, stage lights/fog/material
//! animations), `HSD_Joint` meshes/render flags, and particle texture bank
//! pixel/palette payloads. Anything unrecognized fails closed as
//! [`SafetyVerdict::Gameplay`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::DatFile;
use crate::hsd::map_head::{GENERAL_POINTS_SIZE, MODEL_GROUP_SIZE, MapHead};
use crate::raw::reader::read_u32_at;
use crate::safety::SafetyVerdict;
use crate::safety::costume::{JOBJ_PTCL, JOBJ_SPLINE, RENDER_FLAGS};

/// Root suffixes whose subtrees only affect rendering.
const DRAW_ROOTS: &[&str] = &[
    "_image",
    "_tlut",
    "_tlut_desc",
    "_matanim_joint",
    "_shapeanim_joint",
    "_scene_lights",
];

/// Exact root names whose subtrees only affect rendering.
const EXACT_DRAW_ROOTS: &[&str] = &["map_plit"];

/// Exact root names whose payload is a null-terminated `DynamicModelDesc**` array
/// (in-game HUD roots in `IfAll.dat` / `IfAll.usd`).
const DYNAMIC_MODEL_LIST_ROOTS: &[&str] = &["Stc_scemdls", "Stc_rarwmdls", "lupe", "tdsce"];

const JOINT_ROOT: &str = "_joint";
const SCENE_DATA_ROOT: &str = "_scene_data";
const SCENE_MODELS_ROOT: &str = "_scene_models";
const QUAKE_MODEL_SET_ROOT: &str = "quake_model_set";
const ITEMDATA_ROOT: &str = "itemdata";
const STAGE_TEX_BANK: &str = "map_texg";
const EFFECT_TABLE: &str = "DataTable";
const EFFECT_TEX_BANK_OFFSET: u32 = 4;
const EFFECT_DESC_BASE_OFFSET: u32 = 8;
const EFFECT_DESC_SIZE: u32 = 0x14;

const MAP_HEAD_SIZE: u32 = 0x30;
const SCENE_DESC_SIZE: u32 = 0x10;
const SCENE_FOG_DESC_SIZE: u32 = 0x08;
const DYNAMIC_MODEL_DESC_SIZE: u32 = 0x10;
const GROUND_ITEM_DATA_SIZE: u32 = 0x08;
const ARTICLE_SIZE: u32 = 0x18;
const ITEM_STATE_DESC_SIZE: u32 = 0x10;
const ITEM_MODEL_DESC_SIZE: u32 = 0x10;
const JOINT_SIZE: u32 = 0x40;
pub(crate) const JOINT_FLAGS: u32 = 4;
const JOINT_CHILD: u32 = 8;
const JOINT_NEXT: u32 = 0xC;
pub(crate) const JOINT_DOBJ: u32 = 0x10;
pub(crate) const JOINT_ENVELOPE_MTX: u32 = 0x38;

/// Compares `modded` against `vanilla` as a general HSD archive.
#[must_use]
pub fn check(vanilla: &[u8], modded: &[u8]) -> SafetyVerdict {
    match compare(vanilla, modded) {
        Ok(()) => SafetyVerdict::Cosmetic,
        Err((reason, path)) => SafetyVerdict::Gameplay { reason, path },
    }
}

pub(crate) fn is_draw_root(name: &str) -> bool {
    EXACT_DRAW_ROOTS.contains(&name) || DRAW_ROOTS.iter().any(|suffix| name.ends_with(suffix))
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
        if is_draw_root(root) {
            continue;
        }
        cmp.stack.push((*at, *bt, root.clone()));
        cmp.run()?;
    }
    Ok(())
}

pub(crate) fn sorted_roots(dat: &DatFile) -> Vec<(String, u32)> {
    let mut roots: Vec<(String, u32)> = dat.roots.iter().map(|r| (r.name.clone(), r.data_offset)).collect();
    roots.sort();
    roots
}

pub(crate) struct Side<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) relocs: HashSet<u32>,
    pub(crate) externs: BTreeMap<u32, String>,
    pub(crate) bounds: BTreeSet<u32>,
    pub(crate) joints: HashSet<u32>,
    pub(crate) draw_objects: HashSet<u32>,
    pub(crate) tex_banks: HashSet<u32>,
    pub(crate) known_sizes: HashMap<u32, u32>,
}

impl<'a> Side<'a> {
    pub(crate) fn new(dat: &'a DatFile) -> Result<Self, String> {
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

        let mut joints = HashSet::new();
        let mut joint_queue = Vec::new();
        let mut draw_objects = HashSet::new();
        let mut tex_banks = HashSet::new();
        let mut known_sizes = HashMap::new();

        let classify_dynamic_model = |md: u32,
                                      joint_queue: &mut Vec<u32>,
                                      draw_objects: &mut HashSet<u32>,
                                      known_sizes: &mut HashMap<u32, u32>| {
            if (md as usize).saturating_add(DYNAMIC_MODEL_DESC_SIZE as usize) > data.len() {
                return;
            }
            known_sizes.insert(md, DYNAMIC_MODEL_DESC_SIZE);
            if relocs.contains(&md)
                && let Some(j) = read_u32_at(data, md as usize)
            {
                joint_queue.push(j);
            }
            for draw_field in [0x08_u32, 0x0C] {
                if relocs.contains(&(md + draw_field))
                    && let Some(d) = read_u32_at(data, (md + draw_field) as usize)
                {
                    draw_objects.insert(d);
                }
            }
        };

        let classify_dynamic_model_list =
            |arr: u32,
             joint_queue: &mut Vec<u32>,
             draw_objects: &mut HashSet<u32>,
             known_sizes: &mut HashMap<u32, u32>| {
                for i in 0..4096_u32 {
                    let site = arr.saturating_add(i.saturating_mul(4));
                    let Some(word) = read_u32_at(data, site as usize) else {
                        break;
                    };
                    if word == 0 && !relocs.contains(&site) {
                        known_sizes.insert(arr, (i + 1).saturating_mul(4));
                        break;
                    }
                    if relocs.contains(&site) {
                        classify_dynamic_model(word, joint_queue, draw_objects, known_sizes);
                    }
                }
            };

        // 1. Classify known top-level roots.
        for root in &dat.roots {
            if is_draw_root(&root.name) {
                draw_objects.insert(root.data_offset);
            } else if root.name.ends_with(JOINT_ROOT) {
                joint_queue.push(root.data_offset);
            } else if root.name == STAGE_TEX_BANK {
                tex_banks.insert(root.data_offset);
            } else if root.name.ends_with(SCENE_DATA_ROOT) {
                // SceneDesc: { models: DynamicModelDesc**, cameras, lights: LightList**, fogs: SceneFogDesc* }.
                let sd = root.data_offset;
                if (sd as usize).saturating_add(SCENE_DESC_SIZE as usize) <= data.len() {
                    known_sizes.insert(sd, SCENE_DESC_SIZE);
                    if relocs.contains(&sd)
                        && let Some(models) = read_u32_at(data, sd as usize)
                    {
                        classify_dynamic_model_list(models, &mut joint_queue, &mut draw_objects, &mut known_sizes);
                    }
                    if relocs.contains(&(sd + 0x08))
                        && let Some(lights) = read_u32_at(data, (sd + 0x08) as usize)
                    {
                        draw_objects.insert(lights);
                    }
                    if relocs.contains(&(sd + 0x0C))
                        && let Some(fogs) = read_u32_at(data, (sd + 0x0C) as usize)
                        && (fogs as usize).saturating_add(SCENE_FOG_DESC_SIZE as usize) <= data.len()
                    {
                        known_sizes.insert(fogs, SCENE_FOG_DESC_SIZE);
                        if relocs.contains(&fogs)
                            && let Some(fog_desc) = read_u32_at(data, fogs as usize)
                        {
                            draw_objects.insert(fog_desc);
                        }
                    }
                }
            } else if root.name.ends_with(SCENE_MODELS_ROOT) || DYNAMIC_MODEL_LIST_ROOTS.contains(&root.name.as_str()) {
                classify_dynamic_model_list(root.data_offset, &mut joint_queue, &mut draw_objects, &mut known_sizes);
            } else if root.name == QUAKE_MODEL_SET_ROOT {
                classify_dynamic_model(root.data_offset, &mut joint_queue, &mut draw_objects, &mut known_sizes);
            } else if root.name == ITEMDATA_ROOT {
                // GroundItemData**: null-terminated array of { gr_itkind, Article* }.
                let arr = root.data_offset;
                for i in 0..4096_u32 {
                    let site = arr.saturating_add(i.saturating_mul(4));
                    let Some(word) = read_u32_at(data, site as usize) else {
                        break;
                    };
                    if word == 0 && !relocs.contains(&site) {
                        known_sizes.insert(arr, (i + 1).saturating_mul(4));
                        break;
                    }
                    if relocs.contains(&site)
                        && (word as usize).saturating_add(GROUND_ITEM_DATA_SIZE as usize) <= data.len()
                    {
                        known_sizes.insert(word, GROUND_ITEM_DATA_SIZE);
                        if relocs.contains(&(word + 0x04))
                            && let Some(article) = read_u32_at(data, (word + 0x04) as usize)
                            && (article as usize).saturating_add(ARTICLE_SIZE as usize) <= data.len()
                        {
                            known_sizes.insert(article, ARTICLE_SIZE);
                            if relocs.contains(&(article + 0x0C))
                                && let Some(states) = read_u32_at(data, (article + 0x0C) as usize)
                            {
                                let next_b = bounds.range(states + 1..).next().copied().unwrap_or(data.len() as u32);
                                let mut cur = states;
                                while cur.saturating_add(ITEM_STATE_DESC_SIZE) <= next_b {
                                    for draw_field in [0x04_u32, 0x08] {
                                        if relocs.contains(&(cur + draw_field))
                                            && let Some(d) = read_u32_at(data, (cur + draw_field) as usize)
                                        {
                                            draw_objects.insert(d);
                                        }
                                    }
                                    cur = cur.saturating_add(ITEM_STATE_DESC_SIZE);
                                }
                            }
                            if relocs.contains(&(article + 0x10))
                                && let Some(model_desc) = read_u32_at(data, (article + 0x10) as usize)
                                && (model_desc as usize).saturating_add(ITEM_MODEL_DESC_SIZE as usize) <= data.len()
                            {
                                known_sizes.insert(model_desc, ITEM_MODEL_DESC_SIZE);
                                if relocs.contains(&model_desc)
                                    && let Some(j) = read_u32_at(data, model_desc as usize)
                                {
                                    joint_queue.push(j);
                                }
                            }
                        }
                    }
                }
            } else if root.name.starts_with("eff") && root.name.ends_with(EFFECT_TABLE) {
                if relocs.contains(&(root.data_offset + EFFECT_TEX_BANK_OFFSET))
                    && let Some(t) = read_u32_at(data, (root.data_offset + EFFECT_TEX_BANK_OFFSET) as usize)
                {
                    tex_banks.insert(t);
                }
                // Walk embedded 0x14-byte EF_EffectDesc entries inside the EffectDataTable block.
                let next_bound = bounds
                    .range(root.data_offset + 1..)
                    .next()
                    .copied()
                    .unwrap_or(data.len() as u32);
                let mut cur = root.data_offset.saturating_add(EFFECT_DESC_BASE_OFFSET);
                while cur.saturating_add(EFFECT_DESC_SIZE) <= next_bound {
                    if relocs.contains(&(cur + 0x04))
                        && let Some(j) = read_u32_at(data, (cur + 0x04) as usize)
                    {
                        joint_queue.push(j);
                    }
                    for draw_field in [0x0C_u32, 0x10] {
                        if relocs.contains(&(cur + draw_field))
                            && let Some(d) = read_u32_at(data, (cur + draw_field) as usize)
                        {
                            draw_objects.insert(d);
                        }
                    }
                    cur = cur.saturating_add(EFFECT_DESC_SIZE);
                }
            }
        }

        // 2. Classify stage `map_head` model groups, general points, lights, fog, and shadow materials.
        if let Some(map_head) = MapHead::find(dat) {
            if let Some(root) = dat.roots.iter().find(|r| r.name == "map_head") {
                let mh = root.data_offset;
                if (mh as usize).saturating_add(MAP_HEAD_SIZE as usize) <= data.len() {
                    known_sizes.insert(mh, MAP_HEAD_SIZE);
                    // Shadow-receiving material list (+0x28: MObj**, +0x2C: count).
                    if relocs.contains(&(mh + 0x28))
                        && let (Some(mobj_list), Some(mobj_count)) = (
                            read_u32_at(data, (mh + 0x28) as usize),
                            read_u32_at(data, (mh + 0x2C) as usize),
                        )
                    {
                        for i in 0..mobj_count.min(4096) {
                            let site = mobj_list.saturating_add(i.saturating_mul(4));
                            if relocs.contains(&site)
                                && let Some(mobj) = read_u32_at(data, site as usize)
                            {
                                draw_objects.insert(mobj);
                            }
                        }
                    }
                    // Light overrides (+0x18) and ground shadows (+0x20): first word of each 8-byte entry is draw-only.
                    for (ptr_off, count_off) in [(0x18_u32, 0x1C_u32), (0x20, 0x24)] {
                        if relocs.contains(&(mh + ptr_off))
                            && let (Some(arr), Some(cnt)) = (
                                read_u32_at(data, (mh + ptr_off) as usize),
                                read_u32_at(data, (mh + count_off) as usize),
                            )
                        {
                            let next_b = bounds.range(arr + 1..).next().copied().unwrap_or(data.len() as u32);
                            let avail = next_b.saturating_sub(arr) / 8;
                            for i in 0..cnt.min(avail).min(4096) {
                                let site = arr.saturating_add(i.saturating_mul(8));
                                if relocs.contains(&site)
                                    && let Some(target) = read_u32_at(data, site as usize)
                                {
                                    draw_objects.insert(target);
                                }
                            }
                        }
                    }
                }
            }

            if let Ok(points) = map_head.general_points() {
                if let Some(root) = dat.roots.iter().find(|r| r.name == "map_head")
                    && relocs.contains(&root.data_offset)
                    && let Some(tbl) = read_u32_at(data, root.data_offset as usize)
                    && !points.is_empty()
                {
                    known_sizes.insert(tbl, (points.len() as u32).saturating_mul(GENERAL_POINTS_SIZE));
                }
                for gp in points {
                    if let Some(j) = gp.joint {
                        joint_queue.push(j);
                    }
                }
            }

            if let Ok(Some((tbl, count))) = map_head.model_group_table() {
                known_sizes.insert(tbl, (count as u32).saturating_mul(MODEL_GROUP_SIZE));
            }
            if let Ok(groups) = map_head.model_groups() {
                for g in groups {
                    if let Ok(Some(j)) = g.root() {
                        joint_queue.push(j);
                    }
                    for draw_ptr in [g.matanim_joint_bank(), g.shapeanim_joint_bank(), g.lights(), g.fog()] {
                        if let Ok(Some(ptr)) = draw_ptr {
                            draw_objects.insert(ptr);
                        }
                    }
                }
            }
        }

        // 3. Recursively mark child/next joints reachable from all discovered HSD_Joint roots.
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
            draw_objects,
            tex_banks,
            known_sizes,
        })
    }

    pub(crate) fn bytes(&self, at: u32, len: u32) -> Result<&'a [u8], String> {
        let end = at.checked_add(len).filter(|&e| e as usize <= self.data.len());
        match end {
            Some(end) => Ok(&self.data[at as usize..end as usize]),
            None => Err("layout (out of bounds)".into()),
        }
    }

    pub(crate) fn word(&self, at: u32) -> Result<u32, String> {
        read_u32_at(self.data, at as usize).ok_or_else(|| "layout (out of bounds)".into())
    }

    pub(crate) fn object_len(&self, at: u32) -> u32 {
        if self.joints.contains(&at) {
            return JOINT_SIZE;
        }
        if let Some(&len) = self.known_sizes.get(&at) {
            return len;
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

        let is_draw = self.a.draw_objects.contains(&a);
        if is_draw != self.b.draw_objects.contains(&b) {
            return Err("types".into());
        }
        if is_draw {
            return Ok(());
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
pub(crate) fn tex_group_entries(group: &[u8]) -> u32 {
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
