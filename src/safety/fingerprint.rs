//! Clean-room MEP-1 gameplay fingerprinting for HSD `.dat` archives.
//!
//! Produces deterministic, one-way SHA-256 fingerprints over ONLY the
//! gameplay-bearing structure of a `.dat` archive (skeleton topology, joint rest
//! transforms, non-render flags, `RObj` constraints/IK, external symbols, and
//! Tier B non-draw objects). Display-only data (`DObj` meshes, textures,
//! palettes, inverse bind matrices, render-only flags, `_matanim_joint`,
//! `map_texg` pixel payloads) is excluded.
//!
//! Fingerprints contain zero copyrighted game bytes, making them safe to ship in
//! web browsers, Cloudflare Workers, and clean-room verification tools while
//! maintaining mathematical 1:1 equivalence with [`super::check_costume`] and
//! [`super::check_archive`].

use std::collections::{BTreeMap, HashMap, HashSet};

use thiserror::Error;

use crate::DatFile;
use crate::safety::SafetyVerdict;
use crate::safety::costume::{
    self, JOBJ_CLASSICAL_SCALE, JOBJ_PTCL, JOBJ_SPLINE, JOINT_SIZE, ONE_SCALE, REFTYPE_IKHINT, REFTYPE_JOBJ,
    REFTYPE_LIMIT, RENDER_FLAGS, ROBJ_DESC_SIZE, ROBJ_TYPE_MASK,
};
use crate::safety::looks::{self, JOINT_DOBJ, JOINT_ENVELOPE_MTX, JOINT_FLAGS};

const BUNDLE_MAGIC: &[u8; 4] = b"MEP1";
const BUNDLE_VERSION: u8 = 1;
const KIND_COSTUME: u8 = 1;
const KIND_ARCHIVE: u8 = 2;

/// Error computing or deserializing a clean-room MEP-1 fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum FingerprintError {
    /// Archive is not applicable to the requested tier (e.g., passing a stage to
    /// [`fingerprint_costume`]).
    #[error("archive is not applicable to this MEP-1 tier")]
    NotApplicable,
    /// Archive failed layout/structural validation.
    #[error("layout error: {reason}")]
    InvalidLayout {
        /// Short machine/human description matching [`SafetyVerdict::Gameplay::reason`].
        reason: String,
        /// Optional root or joint path.
        path: Option<String>,
    },
    /// Serialized fingerprint or bundle bytes were malformed or had an unknown version.
    #[error("invalid MEP-1 fingerprint encoding: {0}")]
    InvalidEncoding(&'static str),
}

/// Compact per-joint diagnostic tags (10 bytes per joint) for pinpointing which
/// joint and field differed when a [`CostumeFingerprint`] digest mismatches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JointDigest {
    /// 16-bit tag of masked joint flags (`+0x04`).
    pub flags_tag: u16,
    /// 16-bit tag of rest rotation/scale/translation (`+0x14..+0x38`).
    pub transform_tag: u16,
    /// 16-bit tag of joint class name string (`+0x00`).
    pub class_tag: u16,
    /// 16-bit tag of canonical `(child_id, next_id)` topology (`+0x08`, `+0x0C`).
    pub skeleton_tag: u16,
    /// 16-bit tag of canonicalized `RObj` chain (`+0x3C`).
    pub robj_tag: u16,
}

/// Clean-room MEP-1 Tier A (fighter costume) gameplay fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CostumeFingerprint {
    /// SHA-256 of the sorted public root symbol names.
    pub roots_hash: [u8; 32],
    /// Authoritative SHA-256 over the full canonical gameplay-bearing skeleton.
    pub digest: [u8; 32],
    /// Per-joint diagnostic tags in canonical DFS visit order.
    pub joints: Vec<JointDigest>,
}

/// Per-root canonical digest inside an [`ArchiveFingerprint`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RootDigest {
    /// Public root symbol name (e.g. `"coll_data"`, `"map_head"`).
    pub name: String,
    /// SHA-256 of the canonical gameplay-bearing object graph for this root.
    pub digest: [u8; 32],
}

/// Clean-room MEP-1 Tier B (general archive: stage, HUD, effect, menu) fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArchiveFingerprint {
    /// SHA-256 of the sorted external symbol multiset.
    pub externs_hash: [u8; 32],
    /// SHA-256 of the sorted public root symbol names.
    pub roots_hash: [u8; 32],
    /// Authoritative SHA-256 over externs, roots, and all non-draw root graphs.
    pub digest: [u8; 32],
    /// Per-non-draw-root digests in sorted root order.
    pub roots: Vec<RootDigest>,
}

/// Either a Tier A costume fingerprint or a Tier B general archive fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GameplayFingerprint {
    /// MEP-1 Tier A costume fingerprint.
    Costume(CostumeFingerprint),
    /// MEP-1 Tier B general archive fingerprint.
    Archive(ArchiveFingerprint),
}

impl CostumeFingerprint {
    /// Verifies `modded` `.dat` bytes against this vanilla costume fingerprint.
    #[must_use]
    pub fn verify(&self, modded: &[u8]) -> SafetyVerdict {
        let Ok(dat) = DatFile::parse(modded) else {
            return SafetyVerdict::Gameplay {
                reason: "layout (not an archive)".into(),
                path: None,
            };
        };
        let modded_fp = match fingerprint_costume_dat(&dat) {
            Ok(fp) => fp,
            Err(FingerprintError::NotApplicable) => {
                return SafetyVerdict::Gameplay {
                    reason: "roots".into(),
                    path: None,
                };
            }
            Err(FingerprintError::InvalidLayout { reason, path }) => {
                return SafetyVerdict::Gameplay { reason, path };
            }
            Err(FingerprintError::InvalidEncoding(_)) => unreachable!(),
        };

        if modded_fp.roots_hash != self.roots_hash {
            return SafetyVerdict::Gameplay {
                reason: "roots".into(),
                path: None,
            };
        }
        if modded_fp.digest == self.digest {
            return SafetyVerdict::Cosmetic;
        }

        // Pinpoint the first joint and field that differed.
        for (idx, (v, m)) in self.joints.iter().zip(&modded_fp.joints).enumerate() {
            if v == m {
                continue;
            }
            if v.flags_tag != m.flags_tag {
                return SafetyVerdict::Gameplay {
                    reason: "joint flags".into(),
                    path: Some(format!("joint {idx}")),
                };
            }
            if v.transform_tag != m.transform_tag {
                return SafetyVerdict::Gameplay {
                    reason: "joint transforms".into(),
                    path: Some(format!("joint {idx}")),
                };
            }
            if v.class_tag != m.class_tag {
                return SafetyVerdict::Gameplay {
                    reason: "joint classes".into(),
                    path: Some(format!("joint {idx}")),
                };
            }
            if v.skeleton_tag != m.skeleton_tag {
                return SafetyVerdict::Gameplay {
                    reason: "skeleton".into(),
                    path: Some(format!("joint {idx}")),
                };
            }
            if v.robj_tag != m.robj_tag {
                return SafetyVerdict::Gameplay {
                    reason: "reference objects".into(),
                    path: Some(format!("joint {idx}")),
                };
            }
        }

        SafetyVerdict::Gameplay {
            reason: "skeleton".into(),
            path: None,
        }
    }
}

impl ArchiveFingerprint {
    /// Verifies `modded` `.dat` bytes against this vanilla general archive fingerprint.
    #[must_use]
    pub fn verify(&self, modded: &[u8]) -> SafetyVerdict {
        let Ok(dat) = DatFile::parse(modded) else {
            return SafetyVerdict::Gameplay {
                reason: "layout (not an archive)".into(),
                path: None,
            };
        };
        let modded_fp = match fingerprint_archive_dat(&dat) {
            Ok(fp) => fp,
            Err(FingerprintError::InvalidLayout { reason, path }) => {
                return SafetyVerdict::Gameplay { reason, path };
            }
            Err(FingerprintError::NotApplicable | FingerprintError::InvalidEncoding(_)) => {
                return SafetyVerdict::Gameplay {
                    reason: "layout".into(),
                    path: None,
                };
            }
        };

        if modded_fp.externs_hash != self.externs_hash {
            return SafetyVerdict::Gameplay {
                reason: "external symbols".into(),
                path: None,
            };
        }
        if modded_fp.roots_hash != self.roots_hash {
            return SafetyVerdict::Gameplay {
                reason: "roots".into(),
                path: None,
            };
        }
        if modded_fp.digest == self.digest {
            return SafetyVerdict::Cosmetic;
        }

        for (v, m) in self.roots.iter().zip(&modded_fp.roots) {
            if v.name != m.name {
                return SafetyVerdict::Gameplay {
                    reason: "roots".into(),
                    path: Some(v.name.clone()),
                };
            }
            if v.digest != m.digest {
                return SafetyVerdict::Gameplay {
                    reason: "gameplay data".into(),
                    path: Some(v.name.clone()),
                };
            }
        }

        SafetyVerdict::Gameplay {
            reason: "gameplay data".into(),
            path: None,
        }
    }
}

impl GameplayFingerprint {
    /// Verifies `modded` `.dat` bytes against this fingerprint.
    #[must_use]
    pub fn verify(&self, modded: &[u8]) -> SafetyVerdict {
        match self {
            Self::Costume(c) => c.verify(modded),
            Self::Archive(a) => a.verify(modded),
        }
    }
}

/// Computes a clean-room MEP-1 Tier A [`CostumeFingerprint`] from a `.dat` archive.
pub fn fingerprint_costume(bytes: &[u8]) -> Result<CostumeFingerprint, FingerprintError> {
    let dat = DatFile::parse(bytes).map_err(|_| FingerprintError::NotApplicable)?;
    fingerprint_costume_dat(&dat)
}

/// Computes a clean-room MEP-1 Tier B [`ArchiveFingerprint`] from a `.dat` archive.
pub fn fingerprint_archive(bytes: &[u8]) -> Result<ArchiveFingerprint, FingerprintError> {
    let dat = DatFile::parse(bytes).map_err(|_| FingerprintError::NotApplicable)?;
    fingerprint_archive_dat(&dat)
}

fn fingerprint_costume_dat(dat: &DatFile) -> Result<CostumeFingerprint, FingerprintError> {
    let Some((v_joints, names)) = costume::costume_roots(dat) else {
        return Err(FingerprintError::NotApplicable);
    };

    let mut roots_hasher = Sha256::new();
    roots_hasher.update_u32(names.len() as u32);
    for name in &names {
        roots_hasher.update_len_bytes(name.as_bytes());
    }
    let roots_hash = roots_hasher.finalize();

    let side = costume::Side::new(dat);
    let root_set: HashSet<u32> = v_joints.iter().copied().collect();
    let mut assigned: HashMap<u32, u32> = HashMap::new();
    let mut next_id: u32 = 0;
    let mut visited: HashSet<u32> = HashSet::new();
    let mut stack: Vec<u32> = Vec::with_capacity(v_joints.len());

    let intern = |offset: u32, assigned: &mut HashMap<u32, u32>, next_id: &mut u32| -> u32 {
        *assigned.entry(offset).or_insert_with(|| {
            let id = *next_id;
            *next_id += 1;
            id
        })
    };

    let mut master = Sha256::new();
    master.update(b"MEP1-COSTUME-V1\0");
    master.update(&roots_hash);
    master.update_u32(v_joints.len() as u32);
    for &root_off in &v_joints {
        let id = intern(root_off, &mut assigned, &mut next_id);
        master.update_u32(id);
        stack.push(root_off);
    }

    let mut joints = Vec::new();
    while let Some(a) = stack.pop() {
        let cid = intern(a, &mut assigned, &mut next_id);
        if !visited.insert(a) {
            master.update(&[0xFE]);
            master.update_u32(cid);
            continue;
        }
        let n = joints.len() as u32;
        let map_err = |why: String| {
            let path = if why.contains('(') || why == "skeleton" {
                None
            } else {
                Some(format!("joint {n}"))
            };
            FingerprintError::InvalidLayout { reason: why, path }
        };

        side.bytes(a, JOINT_SIZE).map_err(map_err)?;
        let fa = side.word(a + 4).map_err(map_err)?;
        let transform = side.bytes(a + 0x14, 0x24).map_err(map_err)?;
        let mut ignore = RENDER_FLAGS;
        if !root_set.contains(&a) && transform[0x0C..0x18] == ONE_SCALE {
            ignore |= JOBJ_CLASSICAL_SCALE;
        }
        if fa & (JOBJ_PTCL | JOBJ_SPLINE) != 0 {
            return Err(map_err("layout (a spline or particle joint)".into()));
        }
        let masked_flags = fa & !ignore;

        // Validate inverse bind (0x38) and DObj (0x10) pointers even though targets are ignored.
        side.ptr(a + 0x38).map_err(map_err)?;
        side.ptr(a + 0x10).map_err(map_err)?;

        let class_ptr = side.ptr(a).map_err(map_err)?;
        let class_bytes = if class_ptr != 0 {
            Some(side.cstr(class_ptr).map_err(map_err)?)
        } else {
            None
        };

        let mut child_next_ids = [u32::MAX; 2];
        for (slot, at) in [8_u32, 0xC].into_iter().enumerate() {
            let target = side.ptr(a + at).map_err(map_err)?;
            if target != 0 {
                let tid = intern(target, &mut assigned, &mut next_id);
                child_next_ids[slot] = tid;
                stack.push(target);
            }
        }

        // Canonicalize RObj chain.
        let mut robj_hasher = Sha256::new();
        let mut r = side.ptr(a + 0x3C).map_err(map_err)?;
        let mut steps = 0_u32;
        while r != 0 {
            steps += 1;
            if steps > 4096 {
                return Err(map_err("layout (a reference chain that doesn't end)".into()));
            }
            side.bytes(r, ROBJ_DESC_SIZE).map_err(map_err)?;
            let rf = side.word(r + 4).map_err(map_err)?;
            robj_hasher.update(&[1]);
            robj_hasher.update_u32(rf);
            match rf & ROBJ_TYPE_MASK {
                REFTYPE_JOBJ => {
                    let j = side.ptr(r + 8).map_err(map_err)?;
                    if j == 0 {
                        return Err(map_err("reference objects".into()));
                    }
                    let jid = intern(j, &mut assigned, &mut next_id);
                    robj_hasher.update_u32(jid);
                    stack.push(j);
                }
                REFTYPE_LIMIT => {
                    let w = side.word(r + 8).map_err(map_err)?;
                    robj_hasher.update_u32(w);
                }
                REFTYPE_IKHINT => {
                    let h = side.ptr(r + 8).map_err(map_err)?;
                    if h == 0 {
                        return Err(map_err("reference objects".into()));
                    }
                    let hint = side.bytes(h, 8).map_err(map_err)?;
                    robj_hasher.update(hint);
                }
                _ => return Err(map_err("layout (an expression reference object)".into())),
            }
            r = side.ptr(r).map_err(map_err)?;
        }
        robj_hasher.update(&[0]);
        let robj_digest = robj_hasher.finalize();

        // Update master canonical digest.
        master.update(&[0x01]);
        master.update_u32(cid);
        master.update_u32(masked_flags);
        master.update(transform);
        match class_bytes {
            Some(c) => {
                master.update(&[1]);
                master.update_len_bytes(c);
            }
            None => master.update(&[0]),
        }
        master.update_u32(child_next_ids[0]);
        master.update_u32(child_next_ids[1]);
        master.update(&robj_digest);

        // Compute per-field diagnostic 16-bit tags.
        let flags_tag = short_tag(&masked_flags.to_be_bytes());
        let transform_tag = short_tag(transform);
        let class_tag = match class_bytes {
            Some(c) => short_tag_prefixed(1, c),
            None => short_tag(&[0]),
        };
        let mut skel_buf = [0u8; 8];
        skel_buf[0..4].copy_from_slice(&child_next_ids[0].to_be_bytes());
        skel_buf[4..8].copy_from_slice(&child_next_ids[1].to_be_bytes());
        let skeleton_tag = short_tag(&skel_buf);
        let robj_tag = u16::from_be_bytes([robj_digest[0], robj_digest[1]]);

        joints.push(JointDigest {
            flags_tag,
            transform_tag,
            class_tag,
            skeleton_tag,
            robj_tag,
        });
    }

    Ok(CostumeFingerprint {
        roots_hash,
        digest: master.finalize(),
        joints,
    })
}

fn fingerprint_archive_dat(dat: &DatFile) -> Result<ArchiveFingerprint, FingerprintError> {
    let side = looks::Side::new(dat).map_err(|reason| FingerprintError::InvalidLayout { reason, path: None })?;

    let mut ext_names: Vec<&str> = side.externs.values().map(String::as_str).collect();
    ext_names.sort_unstable();
    let mut ext_hasher = Sha256::new();
    ext_hasher.update_u32(ext_names.len() as u32);
    for name in &ext_names {
        ext_hasher.update_len_bytes(name.as_bytes());
    }
    let externs_hash = ext_hasher.finalize();

    let sorted_roots = looks::sorted_roots(dat);
    let mut roots_hasher = Sha256::new();
    roots_hasher.update_u32(sorted_roots.len() as u32);
    for (name, _) in &sorted_roots {
        roots_hasher.update_len_bytes(name.as_bytes());
    }
    let roots_hash = roots_hasher.finalize();

    let mut master = Sha256::new();
    master.update(b"MEP1-ARCHIVE-V1\0");
    master.update(&externs_hash);
    master.update(&roots_hash);

    let mut assigned: HashMap<u32, u32> = HashMap::new();
    let mut next_id: u32 = 0;
    let mut visited: HashSet<u32> = HashSet::new();
    let mut root_digests = Vec::new();

    for (root_name, root_off) in &sorted_roots {
        if looks::is_draw_root(root_name) {
            continue;
        }
        let mut root_hasher = Sha256::new();
        root_hasher.update_len_bytes(root_name.as_bytes());

        let rid = *assigned.entry(*root_off).or_insert_with(|| {
            let id = next_id;
            next_id += 1;
            id
        });
        root_hasher.update_u32(rid);

        let mut stack = vec![*root_off];
        while let Some(at) = stack.pop() {
            let cid = *assigned.entry(at).or_insert_with(|| {
                let id = next_id;
                next_id += 1;
                id
            });
            if !visited.insert(at) {
                root_hasher.update(&[0xFE]);
                root_hasher.update_u32(cid);
                continue;
            }
            let map_err = |reason: String| FingerprintError::InvalidLayout {
                reason,
                path: Some(root_name.clone()),
            };

            root_hasher.update_u32(cid);

            if side.tex_banks.contains(&at) {
                root_hasher.update(&[0x03]);
                hash_tex_bank(&side, at, &mut root_hasher).map_err(map_err)?;
                continue;
            }
            if side.draw_objects.contains(&at) {
                root_hasher.update(&[0x02]);
                continue;
            }

            let is_joint = side.joints.contains(&at);
            root_hasher.update(&[if is_joint { 0x01 } else { 0x00 }]);
            let len = side.object_len(at);
            root_hasher.update_u32(len);

            let mut skip = HashSet::new();
            if is_joint {
                let flags = side.word(at + JOINT_FLAGS).map_err(map_err)?;
                root_hasher.update_u32(flags & !RENDER_FLAGS);
                skip.insert(JOINT_FLAGS);
                if flags & (JOBJ_PTCL | JOBJ_SPLINE) == 0 {
                    skip.insert(JOINT_DOBJ);
                }
                skip.insert(JOINT_ENVELOPE_MTX);
            }

            let bytes = side.bytes(at, len).map_err(map_err)?;
            let mut i = 0_u32;
            while i < len {
                if skip.contains(&i) {
                    i += 4;
                    continue;
                }
                if let Some(ext_sym) = side.externs.get(&(at + i)) {
                    root_hasher.update(&[0xE0]);
                    root_hasher.update_len_bytes(ext_sym.as_bytes());
                    i += 4;
                    continue;
                }
                if side.relocs.contains(&(at + i)) {
                    let target = side.word(at + i).map_err(map_err)?;
                    let tid = *assigned.entry(target).or_insert_with(|| {
                        let id = next_id;
                        next_id += 1;
                        id
                    });
                    root_hasher.update(&[0xD0]);
                    root_hasher.update_u32(tid);
                    stack.push(target);
                    i += 4;
                    continue;
                }
                root_hasher.update(&[0xB0, bytes[i as usize]]);
                i += 1;
            }
        }

        let r_digest = root_hasher.finalize();
        master.update_len_bytes(root_name.as_bytes());
        master.update(&r_digest);
        root_digests.push(RootDigest {
            name: root_name.clone(),
            digest: r_digest,
        });
    }

    Ok(ArchiveFingerprint {
        externs_hash,
        roots_hash,
        digest: master.finalize(),
        roots: root_digests,
    })
}

fn hash_tex_bank(side: &looks::Side<'_>, at: u32, h: &mut Sha256) -> Result<(), String> {
    let n = side.word(at)?;
    if n > 0x10000 {
        return Err("particle textures".into());
    }
    h.update_u32(n);
    for g in 0..n {
        let off = side.word(at + 4 + g * 4)?;
        if off == 0 {
            h.update(&[0]);
            continue;
        }
        h.update(&[1]);
        let ga = at
            .checked_add(off)
            .ok_or_else(|| "layout (out of bounds)".to_string())?;
        let hdr = side.bytes(ga, 0x18)?;
        h.update(hdr);
        let entries = looks::tex_group_entries(hdr);
        if entries > 0x10000 {
            return Err("particle textures".into());
        }
        h.update_u32(entries);
        for e in 0..entries {
            let entry = side.word(ga + 0x18 + e * 4)?;
            h.update(&[u8::from(entry != 0)]);
        }
    }
    Ok(())
}

/// Deduplicated clean-room bundle of vanilla MEP-1 fingerprints keyed by lowercase
/// disc filename stem (e.g. `"plfxnr"` for `PlFxNr.dat`, `"grnba"` for `GrNBa.dat`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FingerprintBundle {
    /// Map from canonical lowercase stem (e.g. `"plfxnr"`, `"grnba"`) to index in `fingerprints`.
    pub entries: BTreeMap<String, usize>,
    /// Deduplicated gameplay fingerprints.
    pub fingerprints: Vec<GameplayFingerprint>,
}

impl FingerprintBundle {
    /// Creates an empty [`FingerprintBundle`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a vanilla archive fingerprint under `file_name`, deduplicating identical fingerprints.
    pub fn insert(&mut self, file_name: &str, fp: GameplayFingerprint) {
        let key = canonical_stem(file_name);
        let idx = if let Some(pos) = self.fingerprints.iter().position(|existing| existing == &fp) {
            pos
        } else {
            let pos = self.fingerprints.len();
            self.fingerprints.push(fp);
            pos
        };
        self.entries.insert(key, idx);
    }

    /// Looks up a fingerprint by disc filename (case-insensitive, ignoring `.dat`/`.usd` extension).
    #[must_use]
    pub fn get(&self, file_name: &str) -> Option<&GameplayFingerprint> {
        let key = canonical_stem(file_name);
        self.entries.get(&key).and_then(|&idx| self.fingerprints.get(idx))
    }

    /// Verifies `modded` bytes against the vanilla fingerprint registered for `file_name`.
    /// Returns [`SafetyVerdict::NotApplicable`] if `file_name` is not in the bundle.
    #[must_use]
    pub fn verify_file(&self, file_name: &str, modded: &[u8]) -> SafetyVerdict {
        match self.get(file_name) {
            Some(fp) => fp.verify(modded),
            None => SafetyVerdict::NotApplicable,
        }
    }

    /// Attempts to identify a renamed `.dat` by matching its sorted public root symbol hash
    /// against entries in this bundle.
    ///
    /// Returns `Some((stem, verdict))` only when a single unique fingerprint in the bundle has
    /// the exact same sorted root symbol set; returns `None` if ambiguous or unmatched.
    #[must_use]
    pub fn verify_by_roots(&self, modded: &[u8]) -> Option<(String, SafetyVerdict)> {
        let dat = DatFile::parse(modded).ok()?;
        let mut names: Vec<&str> = dat.roots.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        let mut h = Sha256::new();
        h.update_u32(names.len() as u32);
        for name in &names {
            h.update_len_bytes(name.as_bytes());
        }
        let target_roots_hash = h.finalize();

        let mut matched_idx: Option<usize> = None;
        let mut matched_stem: Option<&str> = None;
        for (stem, &idx) in &self.entries {
            let fp = self.fingerprints.get(idx)?;
            let fp_roots = match fp {
                GameplayFingerprint::Costume(c) => &c.roots_hash,
                GameplayFingerprint::Archive(a) => &a.roots_hash,
            };
            if fp_roots == &target_roots_hash {
                match matched_idx {
                    None => {
                        matched_idx = Some(idx);
                        matched_stem = Some(stem.as_str());
                    }
                    Some(prev) if prev == idx => {}
                    Some(_) => return None, // Ambiguous: two different gameplay baselines share root names.
                }
            }
        }
        let idx = matched_idx?;
        let stem = matched_stem?.to_owned();
        Some((stem, self.fingerprints[idx].verify(modded)))
    }

    /// Serializes this bundle into the compact `MEP1` binary format, pruning any unreferenced
    /// fingerprints left behind by overwritten keys.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut compact_fps: Vec<&GameplayFingerprint> = Vec::new();
        let mut remap: HashMap<usize, u32> = HashMap::new();
        let mut compact_entries: Vec<(&str, u32)> = Vec::with_capacity(self.entries.len());
        for (key, &old_idx) in &self.entries {
            if let Some(fp) = self.fingerprints.get(old_idx) {
                let new_idx = *remap.entry(old_idx).or_insert_with(|| {
                    let id = compact_fps.len() as u32;
                    compact_fps.push(fp);
                    id
                });
                compact_entries.push((key.as_str(), new_idx));
            }
        }

        let mut out = Vec::new();
        out.extend_from_slice(BUNDLE_MAGIC);
        out.push(BUNDLE_VERSION);
        write_u32(&mut out, compact_fps.len() as u32);
        for fp in compact_fps {
            write_fingerprint(&mut out, fp);
        }
        write_u32(&mut out, compact_entries.len() as u32);
        for (key, idx) in compact_entries {
            write_str(&mut out, key);
            write_u32(&mut out, idx);
        }
        out
    }

    /// Deserializes a [`FingerprintBundle`] from `MEP1` binary bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FingerprintError> {
        let mut r = BinReader::new(bytes);
        let magic = r.take(4)?;
        if magic != BUNDLE_MAGIC {
            return Err(FingerprintError::InvalidEncoding("bad magic"));
        }
        let version = r.u8()?;
        if version != BUNDLE_VERSION {
            return Err(FingerprintError::InvalidEncoding("unsupported version"));
        }
        let fp_count = r.u32()? as usize;
        let mut fingerprints = Vec::with_capacity(fp_count.min(1024));
        for _ in 0..fp_count {
            fingerprints.push(read_fingerprint(&mut r)?);
        }
        let entry_count = r.u32()? as usize;
        let mut entries = BTreeMap::new();
        for _ in 0..entry_count {
            let key = r.string()?;
            let idx = r.u32()? as usize;
            if idx >= fingerprints.len() {
                return Err(FingerprintError::InvalidEncoding("entry index out of bounds"));
            }
            entries.insert(key, idx);
        }
        if !r.is_empty() {
            return Err(FingerprintError::InvalidEncoding("trailing bytes"));
        }
        Ok(Self { entries, fingerprints })
    }
}

/// Normalizes a disc filename (e.g. `"/PlFxNr.dat"`, `"GrNBa.usd"`, `"PlFxNr"`) to its lowercase
/// stem (`"plfxnr"`, `"grnba"`).
#[must_use]
pub fn canonical_stem(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = base.split_once('.').map_or(base, |(s, _)| s);
    stem.to_ascii_lowercase()
}

fn write_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u16(out, s.len() as u16);
    out.extend_from_slice(s.as_bytes());
}

fn write_fingerprint(out: &mut Vec<u8>, fp: &GameplayFingerprint) {
    match fp {
        GameplayFingerprint::Costume(c) => {
            out.push(KIND_COSTUME);
            out.extend_from_slice(&c.roots_hash);
            out.extend_from_slice(&c.digest);
            write_u16(out, c.joints.len() as u16);
            for j in &c.joints {
                write_u16(out, j.flags_tag);
                write_u16(out, j.transform_tag);
                write_u16(out, j.class_tag);
                write_u16(out, j.skeleton_tag);
                write_u16(out, j.robj_tag);
            }
        }
        GameplayFingerprint::Archive(a) => {
            out.push(KIND_ARCHIVE);
            out.extend_from_slice(&a.externs_hash);
            out.extend_from_slice(&a.roots_hash);
            out.extend_from_slice(&a.digest);
            write_u16(out, a.roots.len() as u16);
            for r in &a.roots {
                write_str(out, &r.name);
                out.extend_from_slice(&r.digest);
            }
        }
    }
}

fn read_fingerprint(r: &mut BinReader<'_>) -> Result<GameplayFingerprint, FingerprintError> {
    match r.u8()? {
        KIND_COSTUME => {
            let roots_hash = r.hash32()?;
            let digest = r.hash32()?;
            let count = r.u16()? as usize;
            let mut joints = Vec::with_capacity(count.min(4096));
            for _ in 0..count {
                joints.push(JointDigest {
                    flags_tag: r.u16()?,
                    transform_tag: r.u16()?,
                    class_tag: r.u16()?,
                    skeleton_tag: r.u16()?,
                    robj_tag: r.u16()?,
                });
            }
            Ok(GameplayFingerprint::Costume(CostumeFingerprint {
                roots_hash,
                digest,
                joints,
            }))
        }
        KIND_ARCHIVE => {
            let externs_hash = r.hash32()?;
            let roots_hash = r.hash32()?;
            let digest = r.hash32()?;
            let count = r.u16()? as usize;
            let mut roots = Vec::with_capacity(count.min(4096));
            for _ in 0..count {
                let name = r.string()?;
                let r_digest = r.hash32()?;
                roots.push(RootDigest { name, digest: r_digest });
            }
            Ok(GameplayFingerprint::Archive(ArchiveFingerprint {
                externs_hash,
                roots_hash,
                digest,
                roots,
            }))
        }
        _ => Err(FingerprintError::InvalidEncoding("unknown fingerprint kind")),
    }
}

struct BinReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn is_empty(&self) -> bool {
        self.pos == self.bytes.len()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FingerprintError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(FingerprintError::InvalidEncoding("truncated"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or(FingerprintError::InvalidEncoding("truncated"))?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, FingerprintError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, FingerprintError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, FingerprintError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn hash32(&mut self) -> Result<[u8; 32], FingerprintError> {
        let mut out = [0u8; 32];
        out.copy_from_slice(self.take(32)?);
        Ok(out)
    }

    fn string(&mut self) -> Result<String, FingerprintError> {
        let len = self.u16()? as usize;
        let b = self.take(len)?;
        std::str::from_utf8(b)
            .map(str::to_owned)
            .map_err(|_| FingerprintError::InvalidEncoding("invalid utf-8"))
    }
}

fn short_tag(bytes: &[u8]) -> u16 {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    u16::from_be_bytes([d[0], d[1]])
}

fn short_tag_prefixed(prefix: u8, bytes: &[u8]) -> u16 {
    let mut h = Sha256::new();
    h.update(&[prefix]);
    h.update(bytes);
    let d = h.finalize();
    u16::from_be_bytes([d[0], d[1]])
}

// ---------------------------------------------------------------------------
// Minimal zero-dependency FIPS 180-4 SHA-256 (zero unsafe)
// ---------------------------------------------------------------------------

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len += data.len() as u64;
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            if data.len() < need {
                self.buf[self.buf_len..self.buf_len + data.len()].copy_from_slice(data);
                self.buf_len += data.len();
                return;
            }
            self.buf[self.buf_len..64].copy_from_slice(&data[..need]);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
            data = &data[need..];
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn update_u32(&mut self, v: u32) {
        self.update(&v.to_be_bytes());
    }

    fn update_len_bytes(&mut self, bytes: &[u8]) {
        self.update_u32(bytes.len() as u32);
        self.update(bytes);
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let zeros = [0u8; 64];
            let pad = 64 - self.buf_len;
            self.update(&zeros[..pad]);
        }
        let zeros = [0u8; 56];
        let pad = 56 - self.buf_len;
        self.update(&zeros[..pad]);
        self.update(&bit_len.to_be_bytes());
        let mut out = [0u8; 32];
        for (i, &w) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let next = [a, b, c, d, e, f, g, h];
        for (slot, add) in self.state.iter_mut().zip(next) {
            *slot = slot.wrapping_add(add);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockGraph, Reloc, RootEntry};

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn sha256_matches_nist_test_vectors() {
        let hash = |s: &[u8]| {
            let mut h = Sha256::new();
            h.update(s);
            hex(&h.finalize())
        };
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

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
    fn costume_fingerprint_matches_two_file_check_and_pinpoints_diffs() {
        let vanilla = make_costume(1, 2.0, 0x10, false);
        let fp = fingerprint_costume(&vanilla).unwrap();
        assert_eq!(fp.verify(&make_costume(9, 2.0, 0x10, false)), SafetyVerdict::Cosmetic);
        assert_eq!(
            fp.verify(&make_costume(1, 2.0, 0x10 | 0x80 | 0b111, false)),
            SafetyVerdict::Cosmetic
        );

        let one_scale_fp = fingerprint_costume(&make_costume(1, 2.0, 0x10, true)).unwrap();
        assert_eq!(
            one_scale_fp.verify(&make_costume(1, 2.0, 0x18, true)),
            SafetyVerdict::Cosmetic
        );

        assert_eq!(
            fp.verify(&make_costume(1, 2.5, 0x10, false)),
            SafetyVerdict::Gameplay {
                reason: "joint transforms".into(),
                path: Some("joint 1".into()),
            }
        );
        assert_eq!(
            fp.verify(&make_costume(1, 2.0, 0x10 | 0x8000, false)),
            SafetyVerdict::Gameplay {
                reason: "joint flags".into(),
                path: Some("joint 1".into()),
            }
        );
    }

    #[test]
    fn archive_fingerprint_and_bundle_round_trip_cleanly() {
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

        let vanilla_stage = build(0x11, 0x22);
        let vanilla_costume = make_costume(1, 2.0, 0x10, false);

        let mut bundle = FingerprintBundle::new();
        bundle.insert(
            "GrNBa.dat",
            GameplayFingerprint::Archive(fingerprint_archive(&vanilla_stage).unwrap()),
        );
        bundle.insert(
            "PlFxNr.dat",
            GameplayFingerprint::Costume(fingerprint_costume(&vanilla_costume).unwrap()),
        );
        bundle.insert(
            "PlFxOr.dat",
            GameplayFingerprint::Costume(fingerprint_costume(&vanilla_costume).unwrap()),
        );
        // Deduplication: two costumes with the same skeleton share one fingerprint slot.
        assert_eq!(bundle.fingerprints.len(), 2);

        let encoded = bundle.to_bytes();
        let decoded = FingerprintBundle::from_bytes(&encoded).unwrap();
        assert_eq!(decoded, bundle);

        assert_eq!(
            decoded.verify_file("grnba.usd", &build(0x99, 0x22)),
            SafetyVerdict::Cosmetic
        );
        assert_eq!(
            decoded.verify_file("GrNBa.dat", &build(0x11, 0x33)),
            SafetyVerdict::Gameplay {
                reason: "gameplay data".into(),
                path: Some("coll_data".into()),
            }
        );
        assert_eq!(
            decoded.verify_file("PlFxOr.dat", &make_costume(7, 2.0, 0x10, false)),
            SafetyVerdict::Cosmetic
        );
        assert_eq!(
            decoded.verify_file("Unknown.dat", &vanilla_stage),
            SafetyVerdict::NotApplicable
        );
    }
}
