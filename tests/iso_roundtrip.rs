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

        while let Some(j_off) = stack.pop() {
            if !seen_jobj.insert(j_off) {
                continue;
            }
            let jobj = JObj::parse(&dat, j_off).unwrap_or_else(|e| panic!("{name} JObj@{j_off:#x}: {e}"));
            jobj_count += 1;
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
        "iso_hsd: parsed {jobj_count} JObjs, {dobj_count} DObjs, {pobj_count} PObjs; \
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
    use tgg_hsd::hsd::{DObj, ImageDesc, JObj, MObj, PObj, TObj, replace_image};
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
    replace_image(&mut graph, img_desc_off, &rgba, 64, 64, TextureFormat::Cmpr, None).unwrap();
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
    use tgg_hsd::hsd::{DObj, JObj, MObj, MapHead, TObj, replace_image, set_jobj_transform};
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
    replace_image(&mut graph, img_desc_off, &rgba, 64, 64, TextureFormat::Cmpr, None).unwrap();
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
    use tgg_hsd::hsd::{DObj, JObj, MObj, TObj, replace_image, set_jobj_transform};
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
    replace_image(&mut hud_graph, hud_img, &rgba, 32, 32, TextureFormat::Cmpr, None).unwrap();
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
    replace_image(&mut ef_graph, ef_img, &rgba, 32, 32, TextureFormat::Cmpr, None).unwrap();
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
