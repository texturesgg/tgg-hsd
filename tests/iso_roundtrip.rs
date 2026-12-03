//! Full vanilla Melee NTSC 1.02 ISO round-trip test for `DatFile` and `BlockGraph`.
//!
//! Run with:
//! `TGG_MELEE_ISO=/path/to/melee.iso cargo test --release --test iso_roundtrip -- --ignored --nocapture`

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use tgg_hsd::{BlockGraph, DatFile};

fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_cstr(buf: &[u8], off: usize) -> &str {
    let tail = &buf[off..];
    let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
    std::str::from_utf8(&tail[..end]).unwrap_or("<non-utf8>")
}

/// Lists all `(name, offset, size)` files in a GameCube GCM/ISO FST.
fn list_iso_files(file: &mut File) -> Vec<(String, u64, usize)> {
    let mut header = [0u8; 0x440];
    file.seek(SeekFrom::Start(0)).unwrap();
    file.read_exact(&mut header).unwrap();

    let fst_offset = read_u32_be(&header, 0x424) as u64;
    let fst_size = read_u32_be(&header, 0x428) as usize;

    let mut fst = vec![0u8; fst_size];
    file.seek(SeekFrom::Start(fst_offset)).unwrap();
    file.read_exact(&mut fst).unwrap();

    let total_entries = read_u32_be(&fst, 8) as usize;
    let string_table_offset = total_entries * 12;

    let mut out = Vec::new();
    for idx in 1..total_entries {
        let base = idx * 12;
        let flags_and_name = read_u32_be(&fst, base);
        let is_dir = (flags_and_name >> 24) != 0;
        if is_dir {
            continue;
        }
        let name_off = (flags_and_name & 0x00FF_FFFF) as usize;
        let name = read_cstr(&fst, string_table_offset + name_off).to_string();
        let data_off = read_u32_be(&fst, base + 4) as u64;
        let data_len = read_u32_be(&fst, base + 8) as usize;
        out.push((name, data_off, data_len));
    }
    out
}

#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn round_trip_all_vanilla_melee_dats() {
    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let entries = list_iso_files(&mut file);

    let mut tested = 0usize;
    let mut skipped_non_dat = 0usize;
    let mut total_blocks = 0usize;
    let mut total_relocs = 0usize;
    let mut total_externs = 0usize;

    for (name, offset, size) in entries {
        if !name.ends_with(".dat") && !name.ends_with(".usd") {
            continue;
        }
        let mut raw = vec![0u8; size];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut raw).unwrap();

        let Ok(dat) = DatFile::parse(&raw) else {
            // Some .dat/.usd files on disc (e.g. PlXxAJ.dat animation banks) are raw
            // non-HSD containers rather than HSD archives.
            skipped_non_dat += 1;
            continue;
        };

        let graph = BlockGraph::from_dat(&dat).unwrap_or_else(|e| panic!("{name}: BlockGraph::from_dat failed: {e}"));
        let serialized = graph
            .to_bytes()
            .unwrap_or_else(|e| panic!("{name}: BlockGraph::to_bytes failed: {e}"));
        let reparsed =
            DatFile::parse(&serialized).unwrap_or_else(|e| panic!("{name}: reparsed DatFile::parse failed: {e}"));

        assert_eq!(dat.data, reparsed.data, "{name}: data section diverged");
        assert_eq!(
            dat.relocation_sites, reparsed.relocation_sites,
            "{name}: relocation sites diverged"
        );
        assert_eq!(dat.roots, reparsed.roots, "{name}: roots diverged");
        assert_eq!(dat.externs, reparsed.externs, "{name}: externs diverged");
        assert_eq!(
            dat.external_fixup_sites(),
            reparsed.external_fixup_sites(),
            "{name}: external fixup sites diverged"
        );

        tested += 1;
        total_blocks += graph.blocks.len();
        total_relocs += dat.relocation_sites.len();
        total_externs += dat.externs.len();
    }

    assert!(tested > 500, "expected >500 HSD archives in Melee ISO, got {tested}");
    eprintln!(
        "iso_roundtrip: {tested} HSD archives round-tripped byte-identically \
         ({skipped_non_dat} non-HSD .dat/.usd skipped, {total_blocks} blocks, \
         {total_relocs} relocs, {total_externs} externs)"
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn safety_verifies_vanilla_melee_costumes_and_archives() {
    use std::collections::HashMap;
    use tgg_hsd::safety::{SafetyVerdict, check_archive, check_costume};

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let entries = list_iso_files(&mut file);

    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    let mut self_checked = 0usize;

    for (name, offset, size) in entries {
        if !name.ends_with(".dat") && !name.ends_with(".usd") {
            continue;
        }
        let mut raw = vec![0u8; size];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut raw).unwrap();

        if DatFile::parse(&raw).is_err() {
            continue;
        }
        assert_eq!(
            check_archive(&raw, &raw),
            SafetyVerdict::Cosmetic,
            "{name}: self-check failed"
        );
        self_checked += 1;
        if matches!(name.as_str(), "PlFxNr.dat" | "PlFcNr.dat" | "PlMsNr.dat") {
            files.insert(name, raw);
        }
    }

    for costume_name in ["PlFxNr.dat", "PlFcNr.dat", "PlMsNr.dat"] {
        let raw = files
            .get(costume_name)
            .unwrap_or_else(|| panic!("missing {costume_name}"));
        assert_eq!(
            check_costume(raw, raw),
            SafetyVerdict::Cosmetic,
            "costume self-check {costume_name} failed"
        );
    }

    // Mutate a joint transform in PlFxNr.dat via BlockGraph -> must fail Tier A.
    let fox = &files["PlFxNr.dat"];
    let dat = DatFile::parse(fox).unwrap();
    let mut graph = BlockGraph::from_dat(&dat).unwrap();
    let joint_root = graph
        .roots
        .iter()
        .find(|r| r.name.ends_with("_joint"))
        .expect("fox joint root")
        .block;
    graph.block_mut(joint_root).unwrap().bytes[0x2C..0x30].copy_from_slice(&99.0f32.to_be_bytes());
    let bad_fox = graph.to_bytes().unwrap();
    assert!(matches!(
        check_costume(fox, &bad_fox),
        SafetyVerdict::Gameplay { reason, .. } if reason == "joint transforms"
    ));

    // Cross-character costumes must fail Tier A.
    assert!(matches!(
        check_costume(&files["PlFxNr.dat"], &files["PlMsNr.dat"]),
        SafetyVerdict::Gameplay { .. }
    ));

    eprintln!("iso_safety: {self_checked} vanilla archives self-checked + costume checks verified");
}

#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn parse_hsd_descriptors_and_decode_textures_across_melee_iso() {
    use std::collections::HashSet;
    use tgg_hsd::gx::texture::decode_image;
    use tgg_hsd::hsd::{DObj, JObj, MObj, PObj, TObj};

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let entries = list_iso_files(&mut file);

    let mut jobj_count = 0usize;
    let mut robj_count = 0usize;
    let mut dobj_count = 0usize;
    let mut pobj_count = 0usize;
    let mut decoded_textures = 0usize;

    for (name, offset, size) in entries {
        if !name.ends_with(".dat") && !name.ends_with(".usd") {
            continue;
        }
        let mut raw = vec![0u8; size];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut raw).unwrap();
        let Ok(dat) = DatFile::parse(&raw) else {
            continue;
        };

        let mut seen_jobj = HashSet::new();
        let mut stack: Vec<u32> = dat
            .roots
            .iter()
            .filter(|r| {
                r.name.ends_with("_joint")
                    && !r.name.ends_with("_matanim_joint")
                    && !r.name.ends_with("_shapeanim_joint")
                    && !r.name.ends_with("_animjoint")
            })
            .map(|r| r.data_offset)
            .collect();

        if let Some(mh) = tgg_hsd::hsd::MapHead::find(&dat)
            && let Ok(groups) = mh.model_groups()
        {
            for g in groups {
                if let Ok(Some(j)) = g.root() {
                    stack.push(j);
                }
            }
        }
        for r in &dat.roots {
            if r.name.ends_with("_scene_data")
                && let Ok(sc) = tgg_hsd::hsd::SceneDesc::parse(&dat, r.data_offset)
                && let Ok(models) = sc.models(&dat)
            {
                for m in models {
                    if let Some(j) = m.joint_ptr {
                        stack.push(j);
                    }
                }
            }
        }

        while let Some(j_off) = stack.pop() {
            if !seen_jobj.insert(j_off) {
                continue;
            }
            let jobj = JObj::parse(&dat, j_off).unwrap_or_else(|e| panic!("{name} JObj@{j_off:#x}: {e}"));
            jobj_count += 1;
            if let Some(r_off) = jobj.robj_ptr {
                robj_count += tgg_hsd::hsd::RObj::parse_chain(&dat, r_off)
                    .unwrap_or_else(|e| panic!("{name} RObj@{r_off:#x}: {e}"))
                    .len();
            }
            if let Some(c) = jobj.child_ptr {
                stack.push(c);
            }
            if let Some(n) = jobj.next_ptr {
                stack.push(n);
            }

            let mut d_cur = jobj.dobj_ptr;
            let mut seen_dobj = HashSet::new();
            while let Some(d_off) = d_cur {
                if !seen_dobj.insert(d_off) {
                    break;
                }
                let dobj = DObj::parse(&dat, d_off).unwrap_or_else(|e| panic!("{name} DObj@{d_off:#x}: {e}"));
                dobj_count += 1;

                if let Some(m_off) = dobj.mobj_ptr {
                    let mobj = MObj::parse(&dat, m_off).unwrap_or_else(|e| panic!("{name} MObj@{m_off:#x}: {e}"));
                    let mut t_cur = mobj.tobj_ptr;
                    let mut seen_tobj = HashSet::new();
                    while let Some(t_off) = t_cur {
                        if !seen_tobj.insert(t_off) {
                            break;
                        }
                        let tobj = TObj::parse(&dat, t_off).unwrap_or_else(|e| panic!("{name} TObj@{t_off:#x}: {e}"));
                        if let Some(ref img) = tobj.image
                            && img.data_ptr.is_some()
                            && img.width > 0
                            && img.height > 0
                        {
                            let rgba = decode_image(&dat, img, tobj.tlut.as_ref())
                                .unwrap_or_else(|e| panic!("{name} TObj@{t_off:#x} decode_image: {e}"));
                            assert_eq!(rgba.len(), usize::from(img.width) * usize::from(img.height) * 4);
                            decoded_textures += 1;
                        }
                        t_cur = tobj.next_ptr;
                    }
                }

                let mut p_cur = dobj.pobj_ptr;
                let mut seen_pobj = HashSet::new();
                while let Some(p_off) = p_cur {
                    if !seen_pobj.insert(p_off) {
                        break;
                    }
                    let pobj = PObj::parse(&dat, p_off).unwrap_or_else(|e| panic!("{name} PObj@{p_off:#x}: {e}"));
                    pobj_count += 1;
                    p_cur = pobj.next_ptr;
                }

                d_cur = dobj.next_ptr;
            }
        }
    }

    assert!(jobj_count > 10_000, "expected >10k JObjs, got {jobj_count}");
    assert!(decoded_textures > 500, "expected >500 textures, got {decoded_textures}");
    eprintln!(
        "iso_hsd: parsed {jobj_count} JObjs, {robj_count} RObjs, {dobj_count} DObjs, {pobj_count} PObjs; \
         decoded {decoded_textures} GX textures"
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn replace_fox_texture_resizes_and_stays_mep1_cosmetic() {
    use tgg_hsd::gx::TextureFormat;
    use tgg_hsd::gx::display_list::decode_display_list;
    use tgg_hsd::gx::texture::decode_image;
    use tgg_hsd::hsd::{DObj, ImageDesc, ImagePalette, JObj, MObj, PObj, TObj, replace_image};
    use tgg_hsd::safety::{SafetyVerdict, check_costume};

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let (_, offset, size) = list_iso_files(&mut file)
        .into_iter()
        .find(|(n, _, _)| n == "PlFxNr.dat")
        .expect("PlFxNr.dat in ISO");
    let mut vanilla = vec![0u8; size];
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.read_exact(&mut vanilla).unwrap();

    let dat = DatFile::parse(&vanilla).unwrap();
    let root_off = dat
        .roots
        .iter()
        .find(|r| r.name.ends_with("_joint") && !r.name.ends_with("_matanim_joint"))
        .unwrap()
        .data_offset;

    // Walk Fox's JObj tree to find the first ImageDesc and decode all PObj display lists.
    let mut first_image_desc: Option<u32> = None;
    let mut total_prim_groups = 0usize;
    let mut stack = vec![root_off];
    while let Some(j_off) = stack.pop() {
        let jobj = JObj::parse(&dat, j_off).unwrap();
        if let Some(c) = jobj.child_ptr {
            stack.push(c);
        }
        if let Some(n) = jobj.next_ptr {
            stack.push(n);
        }
        let mut d_cur = jobj.dobj_ptr;
        while let Some(d_off) = d_cur {
            let dobj = DObj::parse(&dat, d_off).unwrap();
            if first_image_desc.is_none()
                && let Some(m_off) = dobj.mobj_ptr
            {
                let mobj = MObj::parse(&dat, m_off).unwrap();
                if let Some(t_off) = mobj.tobj_ptr {
                    let tobj = TObj::parse(&dat, t_off).unwrap();
                    if tobj.image_ptr.is_some() {
                        first_image_desc = tobj.image_ptr;
                    }
                }
            }
            let mut p_cur = dobj.pobj_ptr;
            while let Some(p_off) = p_cur {
                let pobj = PObj::parse(&dat, p_off).unwrap();
                if let Some(dl_off) = pobj.display_list_offset {
                    let groups = decode_display_list(&dat, dl_off, pobj.display_list_byte_len(), &pobj.attributes)
                        .unwrap_or_else(|e| panic!("PlFxNr PObj@{p_off:#x} dl: {e}"));
                    total_prim_groups += groups.len();
                }
                p_cur = pobj.next_ptr;
            }
            d_cur = dobj.next_ptr;
        }
    }
    let img_desc_off = first_image_desc.expect("Fox has at least one ImageDesc");
    assert!(total_prim_groups > 50, "expected >50 primitive groups in Fox");

    // Replace that texture with a brand-new 64x64 CMPR texture via BlockGraph.
    let mut graph = BlockGraph::from_dat(&dat).unwrap();
    let rgba: Vec<u8> = [255u8, 64, 0, 255].repeat(64 * 64);
    replace_image(
        &mut graph,
        img_desc_off,
        &rgba,
        64,
        64,
        TextureFormat::Cmpr,
        ImagePalette::None,
    )
    .unwrap();
    let modded = graph.to_bytes().unwrap();

    // Must still be MEP-1 Tier A cosmetic-safe!
    assert_eq!(check_costume(&vanilla, &modded), SafetyVerdict::Cosmetic);

    // Re-parse and verify the resized 64x64 CMPR texture decodes cleanly.
    let modded_dat = DatFile::parse(&modded).unwrap();
    let new_img = ImageDesc::parse(&modded_dat, img_desc_off).unwrap();
    assert_eq!((new_img.width, new_img.height), (64, 64));
    assert_eq!(new_img.format, TextureFormat::Cmpr.to_gx());
    let decoded = decode_image(&modded_dat, &new_img, None).unwrap();
    assert_eq!(decoded.len(), 64 * 64 * 4);
    eprintln!(
        "iso_edit: replaced PlFxNr ImageDesc@{img_desc_off:#x} -> 64x64 CMPR, \
         MEP-1 Cosmetic=true, decoded {total_prim_groups} Fox display-list primitive groups"
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn replace_battlefield_stage_texture_stays_mep1_cosmetic() {
    use tgg_hsd::gx::TextureFormat;
    use tgg_hsd::hsd::{DObj, ImagePalette, JObj, MObj, MapHead, TObj, replace_image, set_jobj_transform};
    use tgg_hsd::safety::{SafetyVerdict, check_archive};

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let (_, offset, size) = list_iso_files(&mut file)
        .into_iter()
        .find(|(n, _, _)| n == "GrNBa.dat")
        .expect("GrNBa.dat in ISO");
    let mut vanilla = vec![0u8; size];
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.read_exact(&mut vanilla).unwrap();

    let dat = DatFile::parse(&vanilla).unwrap();
    let map_head = MapHead::find(&dat).expect("GrNBa has map_head");
    let groups = map_head.model_groups().unwrap();

    // Find the first stage model JObj + ImageDesc.
    let mut first_joint: Option<u32> = None;
    let mut first_image_desc: Option<u32> = None;
    for g in groups {
        let Some(root_j) = g.root().unwrap() else {
            continue;
        };
        if first_joint.is_none() {
            first_joint = Some(root_j);
        }
        let mut stack = vec![root_j];
        while let Some(j_off) = stack.pop() {
            let jobj = JObj::parse(&dat, j_off).unwrap();
            if let Some(c) = jobj.child_ptr {
                stack.push(c);
            }
            if let Some(n) = jobj.next_ptr {
                stack.push(n);
            }
            let mut d_cur = jobj.dobj_ptr;
            while let Some(d_off) = d_cur {
                let dobj = DObj::parse(&dat, d_off).unwrap();
                if first_image_desc.is_none()
                    && let Some(m_off) = dobj.mobj_ptr
                {
                    let mobj = MObj::parse(&dat, m_off).unwrap();
                    if let Some(t_off) = mobj.tobj_ptr {
                        let tobj = TObj::parse(&dat, t_off).unwrap();
                        if tobj.image_ptr.is_some() {
                            first_image_desc = tobj.image_ptr;
                        }
                    }
                }
                d_cur = dobj.next_ptr;
            }
        }
    }
    let img_desc_off = first_image_desc.expect("GrNBa has at least one ImageDesc");
    let joint_off = first_joint.expect("GrNBa has at least one stage JObj");

    // 1. Replace a stage texture with a 64x64 CMPR texture -> MUST stay MEP-1 Cosmetic!
    let mut graph = BlockGraph::from_dat(&dat).unwrap();
    let rgba: Vec<u8> = [32u8, 128, 255, 255].repeat(64 * 64);
    replace_image(
        &mut graph,
        img_desc_off,
        &rgba,
        64,
        64,
        TextureFormat::Cmpr,
        ImagePalette::None,
    )
    .unwrap();
    let modded = graph.to_bytes().unwrap();
    assert_eq!(check_archive(&vanilla, &modded), SafetyVerdict::Cosmetic);

    // 2. Mutating a stage JObj transform -> MUST fail as Gameplay!
    let mut bad_graph = BlockGraph::from_dat(&dat).unwrap();
    set_jobj_transform(&mut bad_graph, joint_off, [0.0; 3], [1.0; 3], [10.0, 0.0, 0.0]).unwrap();
    let bad_stage = bad_graph.to_bytes().unwrap();
    assert!(matches!(
        check_archive(&vanilla, &bad_stage),
        SafetyVerdict::Gameplay { .. }
    ));

    eprintln!(
        "iso_stage: replaced GrNBa ImageDesc@{img_desc_off:#x} -> 64x64 CMPR (Cosmetic=true) + \
         rejected JObj@{joint_off:#x} transform edit"
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn replace_hud_and_effect_textures_stay_mep1_cosmetic() {
    use tgg_hsd::gx::TextureFormat;
    use tgg_hsd::hsd::{DObj, ImagePalette, JObj, MObj, TObj, replace_image, set_jobj_transform};
    use tgg_hsd::safety::{SafetyVerdict, check_archive};

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let entries = list_iso_files(&mut file);

    let read_entry = |f: &mut File, target: &str| -> Vec<u8> {
        let (_, offset, size) = entries
            .iter()
            .find(|(n, _, _)| n == target)
            .unwrap_or_else(|| panic!("{target} in ISO"));
        let mut buf = vec![0u8; *size];
        f.seek(SeekFrom::Start(*offset)).unwrap();
        f.read_exact(&mut buf).unwrap();
        buf
    };

    let find_first_image_under_joint = |dat: &DatFile, root_j: u32| -> Option<u32> {
        let mut stack = vec![root_j];
        while let Some(j_off) = stack.pop() {
            let Ok(jobj) = JObj::parse(dat, j_off) else {
                continue;
            };
            if let Some(c) = jobj.child_ptr {
                stack.push(c);
            }
            if let Some(n) = jobj.next_ptr {
                stack.push(n);
            }
            let mut d_cur = jobj.dobj_ptr;
            while let Some(d_off) = d_cur {
                let Ok(dobj) = DObj::parse(dat, d_off) else {
                    break;
                };
                if let Some(m_off) = dobj.mobj_ptr
                    && let Ok(mobj) = MObj::parse(dat, m_off)
                    && let Some(t_off) = mobj.tobj_ptr
                    && let Ok(tobj) = TObj::parse(dat, t_off)
                    && let Some(img) = tobj.image_ptr
                {
                    return Some(img);
                }
                d_cur = dobj.next_ptr;
            }
        }
        None
    };

    // 1. IfAll.usd (in-game HUD): SceneDesc + DynamicModelDesc** roots -> JObj -> ImageDesc.
    let ifall_vanilla = read_entry(&mut file, "IfAll.usd");
    let ifall_dat = DatFile::parse(&ifall_vanilla).unwrap();
    let mut hud_pair = None;
    for root in &ifall_dat.roots {
        let models_arr = if root.name.ends_with("_scene_data") {
            let Some(m) = ifall_dat.resolve_pointer(root.data_offset).unwrap() else {
                continue;
            };
            m
        } else {
            root.data_offset
        };
        for i in 0..64_u32 {
            let Ok(Some(md)) = ifall_dat.resolve_pointer(models_arr + i * 4) else {
                break;
            };
            if let Ok(Some(j)) = ifall_dat.resolve_pointer(md)
                && let Some(img) = find_first_image_under_joint(&ifall_dat, j)
            {
                hud_pair = Some((j, img));
                break;
            }
        }
        if hud_pair.is_some() {
            break;
        }
    }
    let (hud_joint, hud_img) = hud_pair.expect("HUD ImageDesc");

    let mut hud_graph = BlockGraph::from_dat(&ifall_dat).unwrap();
    let rgba: Vec<u8> = [255u8, 220, 40, 255].repeat(32 * 32);
    replace_image(
        &mut hud_graph,
        hud_img,
        &rgba,
        32,
        32,
        TextureFormat::Cmpr,
        ImagePalette::None,
    )
    .unwrap();
    let ifall_modded = hud_graph.to_bytes().unwrap();
    assert_eq!(check_archive(&ifall_vanilla, &ifall_modded), SafetyVerdict::Cosmetic);

    let mut bad_hud = BlockGraph::from_dat(&ifall_dat).unwrap();
    set_jobj_transform(&mut bad_hud, hud_joint, [0.0; 3], [1.0; 3], [99.0, 0.0, 0.0]).unwrap();
    assert!(matches!(
        check_archive(&ifall_vanilla, &bad_hud.to_bytes().unwrap()),
        SafetyVerdict::Gameplay { .. }
    ));

    // 2. EfCoData.dat (common effects): EffectDataTable -> EF_EffectDesc -> JObj -> ImageDesc.
    let ef_vanilla = read_entry(&mut file, "EfCoData.dat");
    let ef_dat = DatFile::parse(&ef_vanilla).unwrap();
    let ef_root = ef_dat
        .roots
        .iter()
        .find(|r| r.name == "effCommonDataTable")
        .expect("EfCoData.dat has effCommonDataTable");
    let mut ef_pair = None;
    let mut cur = ef_root.data_offset + 8;
    while (cur as usize) + 0x14 <= ef_dat.data.len() {
        if let Ok(Some(j)) = ef_dat.resolve_pointer(cur + 4)
            && let Some(img) = find_first_image_under_joint(&ef_dat, j)
        {
            ef_pair = Some((j, img));
            break;
        }
        cur += 0x14;
    }
    let (ef_joint, ef_img) = ef_pair.expect("EfCoData has an effect JObj with an ImageDesc");

    let mut ef_graph = BlockGraph::from_dat(&ef_dat).unwrap();
    replace_image(
        &mut ef_graph,
        ef_img,
        &rgba,
        32,
        32,
        TextureFormat::Cmpr,
        ImagePalette::None,
    )
    .unwrap();
    let ef_modded = ef_graph.to_bytes().unwrap();
    assert_eq!(check_archive(&ef_vanilla, &ef_modded), SafetyVerdict::Cosmetic);

    let mut bad_ef = BlockGraph::from_dat(&ef_dat).unwrap();
    set_jobj_transform(&mut bad_ef, ef_joint, [0.0; 3], [1.0; 3], [5.0, 0.0, 0.0]).unwrap();
    assert!(matches!(
        check_archive(&ef_vanilla, &bad_ef.to_bytes().unwrap()),
        SafetyVerdict::Gameplay { .. }
    ));

    eprintln!(
        "iso_hud_ef: replaced IfAll.usd ImageDesc@{hud_img:#x} and EfCoData.dat ImageDesc@{ef_img:#x} \
         -> 32x32 CMPR (Cosmetic=true) + rejected JObj transform edits"
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn slice4_scene_descriptors_tex_bank_and_pobj_authoring_on_iso() {
    use tgg_hsd::gx::TextureFormat;
    use tgg_hsd::gx::display_list::decode_display_list;
    use tgg_hsd::gx::encode::{EnvelopeSpec, MeshInput, MeshVertex, PObjBuildOptions, build_pobj};
    use tgg_hsd::gx::vertex::decode_primitives;
    use tgg_hsd::hsd::{
        CObj, DObjSpec, FogDesc, JObj, LObj, MObjSpec, MapHead, Material, PObj, RObj, SceneDesc, TObjSpec,
        TexGraphicBank, add_dobj, add_image, add_material, add_mobj, add_tobj, replace_tex_bank,
    };
    use tgg_hsd::safety::{SafetyVerdict, check_archive, check_costume};

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let entries = list_iso_files(&mut file);

    let read_entry = |f: &mut File, target: &str| -> Vec<u8> {
        let (_, offset, size) = entries
            .iter()
            .find(|(n, _, _)| n == target)
            .unwrap_or_else(|| panic!("{target} in ISO"));
        let mut buf = vec![0u8; *size];
        f.seek(SeekFrom::Start(*offset)).unwrap();
        f.read_exact(&mut buf).unwrap();
        buf
    };

    // 1. Parse SceneDesc + CObj + LObj in IfAll.usd.
    let ifall = DatFile::parse(&read_entry(&mut file, "IfAll.usd")).unwrap();
    let sc_root = ifall.roots.iter().find(|r| r.name == "ScInfDmg_scene_data").unwrap();
    let scene = SceneDesc::parse(&ifall, sc_root.data_offset).unwrap();
    let models = scene.models(&ifall).unwrap();
    assert!(!models.is_empty());
    if let Some(cam_tbl) = scene.cameras_ptr
        && let Ok(Some(cam_ptr)) = ifall.resolve_pointer(cam_tbl)
    {
        let _cobj = CObj::parse(&ifall, cam_ptr).expect("CObj::parse");
    }
    if let Some(l_tbl) = scene.lights_ptr
        && let Ok(Some(l_ptr)) = ifall.resolve_pointer(l_tbl)
    {
        let _lobj = LObj::parse(&ifall, l_ptr).expect("LObj::parse");
    }

    // 2. Parse GrNBa.dat FogDesc + TexGraphicBank (`map_texg`), edit a frame, verify MEP-1 Cosmetic.
    let grnba_vanilla = read_entry(&mut file, "GrNBa.dat");
    let grnba = DatFile::parse(&grnba_vanilla).unwrap();
    let map_head = MapHead::find(&grnba).unwrap();
    let mut fog_count = 0usize;
    for g in map_head.model_groups().unwrap() {
        if let Ok(Some(fog_off)) = g.fog() {
            let _fog = FogDesc::parse(&grnba, fog_off).expect("FogDesc::parse");
            fog_count += 1;
        }
    }

    let texg_root = grnba.roots.iter().find(|r| r.name == "map_texg").expect("map_texg");
    let mut grnba_graph = BlockGraph::from_dat(&grnba).unwrap();
    let (texg_blk, texg_off) = grnba_graph.locate_original_offset(texg_root.data_offset).unwrap();
    assert_eq!(texg_off, 0);
    let mut bank = TexGraphicBank::parse(&grnba_graph.block(texg_blk).unwrap().bytes).expect("TexGraphicBank::parse");
    let mut edited_texg = false;
    for slot in &mut bank.groups {
        if let Some(g) = slot
            && !g.images.is_empty()
        {
            let orig_rgba = g.decode_rgba(0).expect("decode_rgba");
            assert_eq!(orig_rgba.len(), usize::from(g.width) * usize::from(g.height) * 4);
            let tinted: Vec<u8> = [255u8, 64, 180, 255].repeat(usize::from(g.width) * usize::from(g.height));
            g.replace_frame_rgba(0, &tinted).expect("replace_frame_rgba");
            edited_texg = true;
            break;
        }
    }
    assert!(edited_texg, "GrNBa map_texg had at least one image");
    replace_tex_bank(&mut grnba_graph, texg_root.data_offset, &bank).unwrap();
    let grnba_modded = grnba_graph.to_bytes().unwrap();
    assert_eq!(check_archive(&grnba_vanilla, &grnba_modded), SafetyVerdict::Cosmetic);

    // 3. Parse Fox RObjs + replace a DObj mesh with a freshly authored enveloped PObj -> MEP-1 Cosmetic!
    let fox_vanilla = read_entry(&mut file, "PlFxNr.dat");
    let fox = DatFile::parse(&fox_vanilla).unwrap();
    let root_j_off = fox
        .roots
        .iter()
        .find(|r| r.name.ends_with("_joint") && !r.name.ends_with("_matanim_joint"))
        .unwrap()
        .data_offset;
    let mut robj_count = 0usize;
    let mut mesh_joint_off = None;
    let mut stack = vec![root_j_off];
    while let Some(j_off) = stack.pop() {
        let j = JObj::parse(&fox, j_off).unwrap();
        if let Some(r_off) = j.robj_ptr {
            robj_count += RObj::parse_chain(&fox, r_off).expect("RObj::parse_chain").len();
        }
        if mesh_joint_off.is_none() && j.dobj_ptr.is_some() {
            mesh_joint_off = Some(j_off);
        }
        if let Some(c) = j.child_ptr {
            stack.push(c);
        }
        if let Some(n) = j.next_ptr {
            stack.push(n);
        }
    }
    let target_j_off = mesh_joint_off.expect("Fox joint with DObj");

    let mut fox_graph = BlockGraph::from_dat(&fox).unwrap();
    let (j_blk, j_off) = fox_graph.locate_original_offset(target_j_off).unwrap();
    assert_eq!(j_off, 0);
    let mesh = MeshInput {
        vertices: vec![
            MeshVertex {
                position: [0.0, 0.0, 0.0],
                normal: Some([0.0, 0.0, 1.0]),
                tex0: Some([0.0, 0.0]),
                color0: None,
                envelope_index: 0,
                ..Default::default()
            },
            MeshVertex {
                position: [2.0, 0.0, 0.0],
                normal: Some([0.0, 0.0, 1.0]),
                tex0: Some([1.0, 0.0]),
                color0: None,
                envelope_index: 0,
                ..Default::default()
            },
            MeshVertex {
                position: [0.0, 2.0, 0.0],
                normal: Some([0.0, 0.0, 1.0]),
                tex0: Some([0.0, 1.0]),
                color0: None,
                envelope_index: 0,
                ..Default::default()
            },
        ],
        triangles: vec![[0, 1, 2]],
        envelopes: vec![EnvelopeSpec {
            weights: vec![(j_blk, 1.0)],
        }],
        bind_joint: None,
    };
    let new_pobj = build_pobj(&mut fox_graph, &mesh, &PObjBuildOptions::default()).unwrap();
    let rgba: Vec<u8> = [40u8, 220, 120, 255].repeat(16 * 16);
    let (img_blk, tlut_blk) = add_image(&mut fox_graph, &rgba, 16, 16, TextureFormat::Cmpr, None).unwrap();
    let tobj_blk = add_tobj(
        &mut fox_graph,
        &TObjSpec {
            flags: 0x0004_0000,
            image: Some(img_blk),
            tlut: tlut_blk,
            ..Default::default()
        },
    );
    let mat_blk = add_material(&mut fox_graph, &Material::default());
    let mobj_blk = add_mobj(
        &mut fox_graph,
        &MObjSpec {
            render_flags: 0x15,
            tobj: Some(tobj_blk),
            material: Some(mat_blk),
            ..Default::default()
        },
    );
    let dobj_blk = add_dobj(
        &mut fox_graph,
        &DObjSpec {
            mobj: Some(mobj_blk),
            pobj: Some(new_pobj),
            ..Default::default()
        },
    );
    fox_graph.block_mut(j_blk).unwrap().set_reloc(0x10, dobj_blk, 0);

    let fox_modded = fox_graph.to_bytes().unwrap();
    assert_eq!(check_costume(&fox_vanilla, &fox_modded), SafetyVerdict::Cosmetic);

    // Re-parse our authored PObj and decode vertices cleanly!
    let fox_re = DatFile::parse(&fox_modded).unwrap();
    let j_re = JObj::parse(&fox_re, target_j_off).unwrap();
    let d_re = tgg_hsd::hsd::DObj::parse(&fox_re, j_re.dobj_ptr.unwrap()).unwrap();
    let p_re = PObj::parse(&fox_re, d_re.pobj_ptr.unwrap()).unwrap();
    let dl = decode_display_list(
        &fox_re,
        p_re.display_list_offset.unwrap(),
        p_re.display_list_byte_len(),
        &p_re.attributes,
    )
    .unwrap();
    let prim = decode_primitives(&fox_re, &p_re.attributes, &dl);
    assert_eq!(prim.triangles.len(), 1);
    assert_eq!(prim.vertices[1].position, [2.0, 0.0, 0.0]);

    eprintln!(
        "iso_slice4: parsed IfAll SceneDesc ({} models), GrNBa ({fog_count} fogs + map_texg edited -> Cosmetic), \
         PlFxNr ({robj_count} RObjs + authored new enveloped PObj/DObj/MObj/TObj -> Cosmetic)",
        models.len()
    );
}

#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn slice5_animations_and_fighter_aj_banks_across_melee_iso() {
    use std::collections::HashSet;
    use tgg_hsd::hsd::anim::{
        AObj, AnimJoint, FigaTree, FighterAjBank, MatAnim, MatAnimJoint, TexAnim, evaluate_track,
    };

    let iso_path = PathBuf::from(std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO"));
    let mut file = File::open(&iso_path).expect("open ISO");
    let entries = list_iso_files(&mut file);

    let mut aj_banks = 0usize;
    let mut aj_entries = 0usize;
    let mut figatrees = 0usize;
    let mut figa_tracks = 0usize;
    let mut figa_keys = 0usize;
    let mut anim_joints = 0usize;
    let mut mat_anim_joints = 0usize;
    let mut fobj_tracks = 0usize;
    let mut fobj_keys = 0usize;

    for (name, offset, size) in &entries {
        if !(name.ends_with(".dat") || name.ends_with(".usd")) {
            continue;
        }
        let mut raw = vec![0u8; *size];
        file.seek(SeekFrom::Start(*offset)).unwrap();
        file.read_exact(&mut raw).unwrap();

        // 1. Pl*AJ.dat fighter animation banks (non-HSD concatenated mini-DATs).
        if name.starts_with("Pl") && name.ends_with("AJ.dat") {
            let bank = FighterAjBank::parse(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!bank.entries.is_empty(), "{name} should have animations");
            aj_banks += 1;
            aj_entries += bank.entries.len();

            for entry in &bank.entries {
                let dat = DatFile::parse(&entry.data)
                    .unwrap_or_else(|e| panic!("{name}::{} DatFile::parse: {e}", entry.symbol));
                for root in &dat.roots {
                    if root.name.ends_with("_figatree") {
                        let tree = FigaTree::parse(&dat, root.data_offset)
                            .unwrap_or_else(|e| panic!("{name}::{} FigaTree: {e}", root.name));
                        figatrees += 1;
                        figa_tracks += tree.tracks.len();
                        for track in &tree.tracks {
                            let keys = track
                                .decode_keyframes(&dat)
                                .unwrap_or_else(|e| panic!("{name}::{} track {}: {e}", root.name, track.track_type));
                            if !keys.is_empty() {
                                let _ = evaluate_track(&keys, tree.end_frame * 0.5);
                            }
                            figa_keys += keys.len();
                        }
                    }
                }
            }

            // Verify bank rebuild produces a valid re-parseable Pl*AJ.dat with identical entry count.
            if name == "PlFxAJ.dat" {
                let (rebuilt, layout) = bank.to_bytes();
                assert_eq!(layout.len(), bank.entries.len());
                let reparsed = FighterAjBank::parse(&rebuilt).expect("reparse rebuilt PlFxAJ");
                assert_eq!(reparsed.entries.len(), bank.entries.len());
            }
            continue;
        }

        // 2. Standard HSD archives: AnimJoint + MatAnimJoint + AObj + FObj.
        let Ok(dat) = DatFile::parse(&raw) else {
            continue;
        };

        let mut aj_stack: Vec<u32> = dat
            .roots
            .iter()
            .filter(|r| r.name.ends_with("_animjoint"))
            .map(|r| r.data_offset)
            .collect();
        let mut seen_aj = HashSet::new();
        while let Some(off) = aj_stack.pop() {
            if !seen_aj.insert(off) {
                continue;
            }
            let node = AnimJoint::parse(&dat, off).unwrap_or_else(|e| panic!("{name} AnimJoint@{off:#x}: {e}"));
            anim_joints += 1;
            if let Some(a_off) = node.aobj_ptr {
                let aobj = AObj::parse(&dat, a_off).unwrap_or_else(|e| panic!("{name} AObj@{a_off:#x}: {e}"));
                for fobj in aobj.fobjs(&dat).unwrap() {
                    let keys = fobj
                        .decode_keyframes(&dat)
                        .unwrap_or_else(|e| panic!("{name} FObj@{:#x}: {e}", fobj.offset));
                    fobj_tracks += 1;
                    fobj_keys += keys.len();
                }
            }
            if let Some(c) = node.child_ptr {
                aj_stack.push(c);
            }
            if let Some(n) = node.next_ptr {
                aj_stack.push(n);
            }
        }

        let mut maj_stack: Vec<u32> = dat
            .roots
            .iter()
            .filter(|r| r.name.ends_with("_matanim_joint"))
            .map(|r| r.data_offset)
            .collect();
        let mut seen_maj = HashSet::new();
        while let Some(off) = maj_stack.pop() {
            if !seen_maj.insert(off) {
                continue;
            }
            let node = MatAnimJoint::parse(&dat, off).unwrap_or_else(|e| panic!("{name} MatAnimJoint@{off:#x}: {e}"));
            mat_anim_joints += 1;
            let mut ma_cur = node.mat_anim_ptr;
            let mut seen_ma = HashSet::new();
            while let Some(ma_off) = ma_cur {
                if !seen_ma.insert(ma_off) {
                    break;
                }
                let ma = MatAnim::parse(&dat, ma_off).unwrap_or_else(|e| panic!("{name} MatAnim@{ma_off:#x}: {e}"));
                if let Some(a_off) = ma.aobj_ptr {
                    let aobj = AObj::parse(&dat, a_off).unwrap();
                    for fobj in aobj.fobjs(&dat).unwrap() {
                        let keys = fobj.decode_keyframes(&dat).unwrap();
                        fobj_tracks += 1;
                        fobj_keys += keys.len();
                    }
                }
                let mut ta_cur = ma.tex_anim_ptr;
                let mut seen_ta = HashSet::new();
                while let Some(ta_off) = ta_cur {
                    if !seen_ta.insert(ta_off) {
                        break;
                    }
                    let ta = TexAnim::parse(&dat, ta_off).unwrap();
                    if let Some(a_off) = ta.aobj_ptr {
                        let aobj = AObj::parse(&dat, a_off).unwrap();
                        for fobj in aobj.fobjs(&dat).unwrap() {
                            let keys = fobj.decode_keyframes(&dat).unwrap();
                            fobj_tracks += 1;
                            fobj_keys += keys.len();
                        }
                    }
                    ta_cur = ta.next_ptr;
                }
                ma_cur = ma.next_ptr;
            }
            if let Some(c) = node.child_ptr {
                maj_stack.push(c);
            }
            if let Some(n) = node.next_ptr {
                maj_stack.push(n);
            }
        }
    }

    assert!(aj_banks >= 25, "expected >=25 fighter AJ banks, got {aj_banks}");
    assert!(
        figatrees > 5000,
        "expected >5000 FigaTrees across Melee ISO, got {figatrees}"
    );
    assert!(
        figa_keys > 100_000,
        "expected >100k decoded FigaTree keys, got {figa_keys}"
    );
    eprintln!(
        "iso_slice5: {aj_banks} Pl*AJ banks ({aj_entries} entries, {figatrees} FigaTrees, \
         {figa_tracks} tracks, {figa_keys} keys) + {anim_joints} AnimJoints, {mat_anim_joints} MatAnimJoints \
         ({fobj_tracks} FObjs, {fobj_keys} keys)"
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn fingerprints_match_two_file_safety_across_melee_iso() {
    use tgg_hsd::gx::TextureFormat;
    use tgg_hsd::hsd::{DObj, ImagePalette, JObj, MObj, MapHead, TObj, replace_image, set_jobj_transform};
    use tgg_hsd::safety::{
        FingerprintBundle, GameplayFingerprint, SafetyVerdict, check_archive, check_costume, fingerprint_archive,
        fingerprint_costume,
    };

    let iso_path = std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO");
    let mut file = File::open(&iso_path).unwrap();
    let entries = list_iso_files(&mut file);

    let mut bundle = FingerprintBundle::new();
    let mut costume_count = 0usize;
    let mut archive_count = 0usize;
    let mut fox_raw = None;
    let mut battlefield_raw = None;

    for (name, offset, size) in &entries {
        if !(name.ends_with(".dat") || name.ends_with(".usd")) {
            continue;
        }
        let mut raw = vec![0u8; *size];
        file.seek(SeekFrom::Start(*offset)).unwrap();
        file.read_exact(&mut raw).unwrap();
        if DatFile::parse(&raw).is_err() {
            continue;
        }
        if name == "PlFxNr.dat" {
            fox_raw = Some(raw.clone());
        } else if name == "GrNBa.dat" {
            battlefield_raw = Some(raw.clone());
        }

        if let Ok(cfp) = fingerprint_costume(&raw) {
            assert_eq!(check_costume(&raw, &raw), SafetyVerdict::Cosmetic);
            assert_eq!(cfp.verify(&raw), SafetyVerdict::Cosmetic);
            bundle.insert(name, GameplayFingerprint::Costume(cfp));
            costume_count += 1;
        } else if let Ok(afp) = fingerprint_archive(&raw) {
            assert_eq!(check_archive(&raw, &raw), SafetyVerdict::Cosmetic);
            assert_eq!(afp.verify(&raw), SafetyVerdict::Cosmetic);
            bundle.insert(name, GameplayFingerprint::Archive(afp));
            archive_count += 1;
        }
    }

    let encoded = bundle.to_bytes();
    let decoded = FingerprintBundle::from_bytes(&encoded).expect("round-trip bundle");
    assert_eq!(decoded.entries.len(), bundle.entries.len());
    assert_eq!(decoded.to_bytes(), encoded);

    // 1. Fox costume: resized texture stays Cosmetic; joint transform edit fails as Gameplay.
    let fox_bytes = fox_raw.expect("PlFxNr.dat");
    let fox_dat = DatFile::parse(&fox_bytes).unwrap();
    let mut fox_img = None;
    let mut fox_joint = None;
    let mut stack: Vec<u32> = fox_dat
        .roots
        .iter()
        .filter(|r| r.name.ends_with("_joint") && !r.name.ends_with("_matanim_joint"))
        .map(|r| r.data_offset)
        .collect();
    while let Some(j_off) = stack.pop() {
        let j = JObj::parse(&fox_dat, j_off).unwrap();
        if fox_joint.is_none() {
            fox_joint = Some(j_off);
        }
        if fox_img.is_none()
            && let Some(d_off) = j.dobj_ptr
            && let Ok(d) = DObj::parse(&fox_dat, d_off)
            && let Some(m_off) = d.mobj_ptr
            && let Ok(m) = MObj::parse(&fox_dat, m_off)
            && let Some(t_off) = m.tobj_ptr
            && let Ok(t) = TObj::parse(&fox_dat, t_off)
            && let Some(i_off) = t.image_ptr
        {
            fox_img = Some(i_off);
        }
        if let Some(c) = j.child_ptr {
            stack.push(c);
        }
        if let Some(n) = j.next_ptr {
            stack.push(n);
        }
    }

    let mut fox_graph = BlockGraph::from_dat(&fox_dat).unwrap();
    let rgba = vec![200u8; 64 * 64 * 4];
    replace_image(
        &mut fox_graph,
        fox_img.unwrap(),
        &rgba,
        64,
        64,
        TextureFormat::Cmpr,
        ImagePalette::None,
    )
    .unwrap();
    let fox_cosmetic = fox_graph.to_bytes().unwrap();
    assert_eq!(check_costume(&fox_bytes, &fox_cosmetic), SafetyVerdict::Cosmetic);
    assert_eq!(
        decoded.verify_file("PlFxNr.dat", &fox_cosmetic),
        SafetyVerdict::Cosmetic
    );

    let mut fox_bad = BlockGraph::from_dat(&fox_dat).unwrap();
    set_jobj_transform(
        &mut fox_bad,
        fox_joint.unwrap(),
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [1.0, 0.0, 0.0],
    )
    .unwrap();
    let fox_gameplay = fox_bad.to_bytes().unwrap();
    assert_eq!(
        check_costume(&fox_bytes, &fox_gameplay),
        decoded.verify_file("PlFxNr.dat", &fox_gameplay)
    );
    assert!(matches!(
        decoded.verify_file("PlFxNr.dat", &fox_gameplay),
        SafetyVerdict::Gameplay { reason, path: Some(_) } if reason == "joint transforms"
    ));

    // 2. Battlefield stage: resized texture stays Cosmetic; joint transform edit fails as Gameplay.
    let stage_bytes = battlefield_raw.expect("GrNBa.dat");
    let stage_dat = DatFile::parse(&stage_bytes).unwrap();
    let mh = MapHead::find(&stage_dat).unwrap();
    let mut stage_img = None;
    let mut stage_joint = None;
    for g in mh.model_groups().unwrap() {
        if let Ok(Some(root_j)) = g.root() {
            let mut s = vec![root_j];
            while let Some(j_off) = s.pop() {
                let j = JObj::parse(&stage_dat, j_off).unwrap();
                if stage_joint.is_none() {
                    stage_joint = Some(j_off);
                }
                if stage_img.is_none()
                    && let Some(d_off) = j.dobj_ptr
                    && let Ok(d) = DObj::parse(&stage_dat, d_off)
                    && let Some(m_off) = d.mobj_ptr
                    && let Ok(m) = MObj::parse(&stage_dat, m_off)
                    && let Some(t_off) = m.tobj_ptr
                    && let Ok(t) = TObj::parse(&stage_dat, t_off)
                    && let Some(i_off) = t.image_ptr
                {
                    stage_img = Some(i_off);
                }
                if let Some(c) = j.child_ptr {
                    s.push(c);
                }
                if let Some(n) = j.next_ptr {
                    s.push(n);
                }
            }
        }
    }

    let mut stage_graph = BlockGraph::from_dat(&stage_dat).unwrap();
    replace_image(
        &mut stage_graph,
        stage_img.unwrap(),
        &rgba,
        64,
        64,
        TextureFormat::Cmpr,
        ImagePalette::None,
    )
    .unwrap();
    let stage_cosmetic = stage_graph.to_bytes().unwrap();
    assert_eq!(check_archive(&stage_bytes, &stage_cosmetic), SafetyVerdict::Cosmetic);
    assert_eq!(
        decoded.verify_file("GrNBa.dat", &stage_cosmetic),
        SafetyVerdict::Cosmetic
    );

    let mut stage_bad = BlockGraph::from_dat(&stage_dat).unwrap();
    set_jobj_transform(
        &mut stage_bad,
        stage_joint.unwrap(),
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [10.0, 0.0, 0.0],
    )
    .unwrap();
    let stage_gameplay = stage_bad.to_bytes().unwrap();
    assert!(!check_archive(&stage_bytes, &stage_gameplay).is_cosmetic());
    assert!(matches!(
        decoded.verify_file("GrNBa.dat", &stage_gameplay),
        SafetyVerdict::Gameplay { path: Some(p), .. } if p == "map_head"
    ));

    eprintln!(
        "iso_fingerprints: {costume_count} costumes + {archive_count} archives -> {} entries ({} unique fingerprints), {} bytes encoded",
        bundle.entries.len(),
        bundle.fingerprints.len(),
        encoded.len()
    );
}

#[cfg(feature = "safety")]
#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn deduplicate_buffers_preserves_melee_stages_and_costumes() {
    use tgg_hsd::safety::{SafetyVerdict, check_archive, check_costume};

    let iso_path = std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO");
    let mut file = File::open(&iso_path).unwrap();
    let entries = list_iso_files(&mut file);

    let read_named = |file: &mut File, target: &str| -> Vec<u8> {
        let (_, offset, size) = entries
            .iter()
            .find(|(n, _, _)| n == target)
            .unwrap_or_else(|| panic!("missing ISO entry {target}"));
        let mut raw = vec![0u8; *size];
        file.seek(SeekFrom::Start(*offset)).unwrap();
        file.read_exact(&mut raw).unwrap();
        raw
    };

    for name in ["GrPs.dat", "GrPs.usd", "GrNBa.dat", "GrSt.dat", "GrIz.dat"] {
        let bytes = read_named(&mut file, name);
        let dat = DatFile::parse(&bytes).unwrap();
        let mut graph = BlockGraph::from_dat(&dat).unwrap();
        let merged = graph.deduplicate_buffers();
        assert_eq!(merged, 0, "{name}: untouched original blocks must not be merged");
        let rebuilt = graph.to_bytes().unwrap();
        assert_eq!(
            check_archive(&bytes, &rebuilt),
            SafetyVerdict::Cosmetic,
            "{name} must stay MEP-1 Cosmetic after deduplicate_buffers()"
        );
    }
    for name in ["PlFxNr.dat", "PlMrNr.dat"] {
        let bytes = read_named(&mut file, name);
        let dat = DatFile::parse(&bytes).unwrap();
        let mut graph = BlockGraph::from_dat(&dat).unwrap();
        assert_eq!(graph.deduplicate_buffers(), 0);
        let rebuilt = graph.to_bytes().unwrap();
        assert_eq!(check_costume(&bytes, &rebuilt), SafetyVerdict::Cosmetic);
    }
}

#[test]
#[ignore = "requires TGG_MELEE_ISO pointing to a clean GameCube Melee ISO"]
fn build_pobj_stripify_roundtrips_melee_meshes_losslessly() {
    use std::collections::HashSet;
    use tgg_hsd::gx::display_list::decode_display_list;
    use tgg_hsd::gx::encode::{EnvelopeSpec, MeshInput, MeshVertex, PObjBuildOptions, build_pobj};
    use tgg_hsd::gx::vertex::decode_primitives;
    use tgg_hsd::hsd::{DObj, JObj, MapHead, PObj, find_model_roots, pobj as pobj_mod};

    let iso_path = std::env::var("TGG_MELEE_ISO").expect("set TGG_MELEE_ISO to a clean Melee ISO");
    let mut file = File::open(&iso_path).unwrap();
    let entries = list_iso_files(&mut file);

    type VertexKey = ([u32; 3], [u32; 3], [u32; 2], [u8; 4], u16);
    let canonical_tri = |tri: [VertexKey; 3]| -> [VertexKey; 3] {
        let r0 = [tri[0], tri[1], tri[2]];
        let r1 = [tri[1], tri[2], tri[0]];
        let r2 = [tri[2], tri[0], tri[1]];
        r0.min(r1).min(r2)
    };

    for name in ["PlFxNr.dat", "PlMrNr.dat", "GrPs.dat"] {
        let (_, offset, size) = entries
            .iter()
            .find(|(n, _, _)| n == name)
            .unwrap_or_else(|| panic!("missing ISO entry {name}"));
        let mut raw = vec![0u8; *size];
        file.seek(SeekFrom::Start(*offset)).unwrap();
        file.read_exact(&mut raw).unwrap();

        let dat = DatFile::parse(&raw).unwrap();
        let mut root_jobjs: Vec<u32> = find_model_roots(&dat).into_iter().map(|(_, off)| off).collect();
        if let Some(map_head) = MapHead::find(&dat)
            && let Ok(groups) = map_head.model_groups()
        {
            root_jobjs.extend(groups.into_iter().filter_map(|g| g.root().ok().flatten()));
        }

        let mut seen_jobj = HashSet::new();
        let mut stack = root_jobjs;
        let mut pobj_count = 0usize;
        let mut tri_count = 0usize;
        let mut vanilla_dl_bytes = 0usize;
        let mut raw_dl_bytes = 0usize;
        let mut strip_dl_bytes = 0usize;

        while let Some(j_off) = stack.pop() {
            if !seen_jobj.insert(j_off) {
                continue;
            }
            let Ok(j) = JObj::parse(&dat, j_off) else {
                continue;
            };
            if let Some(c) = j.child_ptr {
                stack.push(c);
            }
            if let Some(n) = j.next_ptr {
                stack.push(n);
            }
            let mut cur_d = j.dobj_ptr;
            while let Some(d_off) = cur_d {
                let Ok(d) = DObj::parse(&dat, d_off) else {
                    break;
                };
                let mut cur_p = d.pobj_ptr;
                while let Some(p_off) = cur_p {
                    let Ok(p) = PObj::parse(&dat, p_off) else {
                        break;
                    };
                    cur_p = p.next_ptr;
                    if pobj_mod::flags::pobj_type(p.flags) == pobj_mod::flags::SHAPEANIM {
                        continue;
                    }
                    let Some(dl_off) = p.display_list_offset else {
                        continue;
                    };
                    let Ok(groups) = decode_display_list(&dat, dl_off, p.display_list_byte_len(), &p.attributes) else {
                        continue;
                    };
                    let mut prim = decode_primitives(&dat, &p.attributes, &groups);
                    prim.strip_degenerate_triangles();
                    if prim.triangles.is_empty() {
                        continue;
                    }

                    let env_count = if p.has_envelope() {
                        p.parse_envelopes(&dat, 16, 64).map(|e| e.len()).unwrap_or(0)
                    } else {
                        0
                    };
                    if env_count > 10 {
                        continue;
                    }

                    let has_nrm = p
                        .attributes
                        .iter()
                        .any(|a| a.attr_name == tgg_hsd::gx::GxAttrName::Normal);
                    let has_tex0 = p
                        .attributes
                        .iter()
                        .any(|a| a.attr_name == tgg_hsd::gx::GxAttrName::Tex0);
                    let has_clr0 = p
                        .attributes
                        .iter()
                        .any(|a| a.attr_name == tgg_hsd::gx::GxAttrName::Color0);

                    let vertices: Vec<MeshVertex> = prim
                        .vertices
                        .iter()
                        .map(|v| MeshVertex {
                            position: v.position,
                            normal: has_nrm.then_some(v.normal),
                            tex0: has_tex0.then_some(v.tex_coords[0]),
                            color0: has_clr0.then_some(v.color0.map(|c| (c * 255.0).round() as u8)),
                            envelope_index: if env_count > 0 { (v.pn_mtx_idx / 3) as u8 } else { 0 },
                            ..Default::default()
                        })
                        .collect();

                    let build_and_decode = |stripify: bool| -> (usize, Vec<[VertexKey; 3]>) {
                        let mut g = BlockGraph::new();
                        let dummy_joint = g.add_block(vec![0u8; 0x40]);
                        let envelopes: Vec<EnvelopeSpec> = (0..env_count)
                            .map(|_| EnvelopeSpec {
                                weights: vec![(dummy_joint, 1.0)],
                            })
                            .collect();
                        let mesh = MeshInput {
                            vertices: vertices.clone(),
                            triangles: prim.triangles.clone(),
                            envelopes,
                            bind_joint: None,
                        };
                        let pobj_blk = build_pobj(
                            &mut g,
                            &mesh,
                            &PObjBuildOptions {
                                stripify,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                        g.set_root("p", pobj_blk, 0);
                        let out = DatFile::parse(&g.to_bytes().unwrap()).unwrap();
                        let out_p = PObj::parse(&out, out.roots[0].data_offset).unwrap();
                        let out_groups = decode_display_list(
                            &out,
                            out_p.display_list_offset.unwrap(),
                            out_p.display_list_byte_len(),
                            &out_p.attributes,
                        )
                        .unwrap();
                        let out_prim = decode_primitives(&out, &out_p.attributes, &out_groups);
                        let key = |idx: usize| -> VertexKey {
                            let v = &out_prim.vertices[idx];
                            (
                                v.position.map(f32::to_bits),
                                v.normal.map(f32::to_bits),
                                v.tex_coords[0].map(f32::to_bits),
                                v.color0.map(|c| (c * 255.0).round() as u8),
                                v.pn_mtx_idx,
                            )
                        };
                        let mut tris: Vec<[VertexKey; 3]> = out_prim
                            .triangles
                            .iter()
                            .map(|&[a, b, c]| canonical_tri([key(a), key(b), key(c)]))
                            .collect();
                        tris.sort();
                        (out_p.display_list_byte_len(), tris)
                    };

                    let (dl_raw, tris_raw) = build_and_decode(false);
                    let (dl_strip, tris_strip) = build_and_decode(true);
                    assert_eq!(
                        tris_strip.len(),
                        prim.triangles.len(),
                        "{name} PObj {p_off:#x}: stripifier must not drop or add degenerate triangles"
                    );
                    assert_eq!(
                        tris_strip, tris_raw,
                        "{name} PObj {p_off:#x}: stripified oriented triangles must match GX_TRIANGLES exactly"
                    );
                    assert!(
                        dl_strip <= dl_raw,
                        "{name} PObj {p_off:#x}: stripified DL ({dl_strip} B) exceeded GX_TRIANGLES ({dl_raw} B)"
                    );

                    pobj_count += 1;
                    tri_count += prim.triangles.len();
                    vanilla_dl_bytes += p.display_list_byte_len();
                    raw_dl_bytes += dl_raw;
                    strip_dl_bytes += dl_strip;
                }
                cur_d = d.next_ptr;
            }
        }

        assert!(pobj_count > 0, "{name} should have PObjs");
        assert!(
            strip_dl_bytes < raw_dl_bytes,
            "{name}: expected stripification to save display-list bytes"
        );
        eprintln!(
            "stripify {name}: {pobj_count} PObjs, {tri_count} tris | DL bytes: vanilla={vanilla_dl_bytes} B, \
             GX_TRIANGLES={raw_dl_bytes} B, GX_TRIANGLESTRIP={strip_dl_bytes} B ({:.1}% saved vs TRIANGLES)",
            (1.0 - strip_dl_bytes as f64 / raw_dl_bytes as f64) * 100.0
        );
    }
}
