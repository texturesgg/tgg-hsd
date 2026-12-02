#![cfg(feature = "safety")]
//! Clean-room MEP-1 compliance test vectors (zero copyrighted assets).
//!
//! These synthetic fixtures mirror Section 7 of `MEP-1` (`open-protocol/mep-1.md`)
//! and pin exact SHA-256 digests and `.mep1` binary `FingerprintBundle` outputs so
//! any independent MEP-1 implementation can verify byte-for-byte conformance.

use tgg_hsd::raw::graph::{BlockSite, ExternSymbol};
use tgg_hsd::safety::{
    FingerprintBundle, GameplayFingerprint, SafetyVerdict, canonical_stem, check_archive, check_costume,
    fingerprint_archive, fingerprint_costume,
};
use tgg_hsd::{BlockGraph, Reloc, RootEntry};

const ONE_SCALE: [u8; 12] = [0x3F, 0x80, 0, 0, 0x3F, 0x80, 0, 0, 0x3F, 0x80, 0, 0];
const RENDER_FLAG_LIGHTING: u32 = 1 << 7;
const JOBJ_CLASSICAL_SCALE: u32 = 1 << 3;
const JOBJ_PTCL: u32 = 1 << 5;
const JOBJ_SPLINE: u32 = 1 << 14;
const REFTYPE_LIMIT: u32 = 0x2000_0000;
const REFTYPE_IKHINT: u32 = 0x4000_0000;

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Clone, Copy)]
struct CostumeSpec {
    root_flags: u32,
    child_flags: u32,
    child_y: f32,
    mesh_fill: u8,
    matanim_fill: u8,
    inv_bind_fill: Option<u8>,
    robj_limit: Option<u32>,
    robj_ik_hint: Option<[u8; 8]>,
    extra_root: bool,
    unrelocated_dobj: bool,
}

impl Default for CostumeSpec {
    fn default() -> Self {
        Self {
            root_flags: 0,
            child_flags: 0x0000_0010,
            child_y: 2.0,
            mesh_fill: 0x11,
            matanim_fill: 0x22,
            inv_bind_fill: None,
            robj_limit: None,
            robj_ik_hint: None,
            extra_root: false,
            unrelocated_dobj: false,
        }
    }
}

fn build_synthetic_costume(spec: CostumeSpec) -> Vec<u8> {
    let mut g = BlockGraph::new();

    let mut root_j = vec![0u8; 0x40];
    root_j[0x04..0x08].copy_from_slice(&spec.root_flags.to_be_bytes());
    root_j[0x20..0x2C].copy_from_slice(&ONE_SCALE);

    let mut child_j = vec![0u8; 0x40];
    child_j[0x04..0x08].copy_from_slice(&spec.child_flags.to_be_bytes());
    child_j[0x20..0x2C].copy_from_slice(&ONE_SCALE);
    child_j[0x30..0x34].copy_from_slice(&spec.child_y.to_be_bytes());
    if spec.unrelocated_dobj {
        child_j[0x10..0x14].copy_from_slice(&0x0000_0004u32.to_be_bytes());
    }

    let b_root = g.add_block(root_j);
    let b_child = g.add_block(child_j);
    let b_dobj = g.add_block(vec![spec.mesh_fill; 0x10]);
    let b_matanim = g.add_block(vec![spec.matanim_fill; 0x10]);

    g.block_mut(b_root).unwrap().relocs.push(Reloc {
        offset: 0x08,
        target: b_child,
        target_offset: 0,
    });
    if !spec.unrelocated_dobj {
        g.block_mut(b_child).unwrap().relocs.push(Reloc {
            offset: 0x10,
            target: b_dobj,
            target_offset: 0,
        });
    }
    if let Some(fill) = spec.inv_bind_fill {
        let b_inv = g.add_block(vec![fill; 0x30]);
        g.block_mut(b_child).unwrap().relocs.push(Reloc {
            offset: 0x38,
            target: b_inv,
            target_offset: 0,
        });
    }
    if let Some(word) = spec.robj_limit {
        let mut robj = vec![0u8; 0x0C];
        robj[0x04..0x08].copy_from_slice(&REFTYPE_LIMIT.to_be_bytes());
        robj[0x08..0x0C].copy_from_slice(&word.to_be_bytes());
        let b_robj = g.add_block(robj);
        g.block_mut(b_child).unwrap().relocs.push(Reloc {
            offset: 0x3C,
            target: b_robj,
            target_offset: 0,
        });
    } else if let Some(hint) = spec.robj_ik_hint {
        let b_hint = g.add_block(hint.to_vec());
        let mut robj = vec![0u8; 0x0C];
        robj[0x04..0x08].copy_from_slice(&REFTYPE_IKHINT.to_be_bytes());
        let b_robj = g.add_block(robj);
        g.block_mut(b_robj).unwrap().relocs.push(Reloc {
            offset: 0x08,
            target: b_hint,
            target_offset: 0,
        });
        g.block_mut(b_child).unwrap().relocs.push(Reloc {
            offset: 0x3C,
            target: b_robj,
            target_offset: 0,
        });
    }

    g.roots.push(RootEntry {
        name: "Test_joint".into(),
        block: b_root,
        offset: 0,
    });
    g.roots.push(RootEntry {
        name: "Test_matanim_joint".into(),
        block: b_matanim,
        offset: 0,
    });
    if spec.extra_root {
        let b_extra = g.add_block(vec![0u8; 0x10]);
        g.roots.push(RootEntry {
            name: "extra_data".into(),
            block: b_extra,
            offset: 0,
        });
    }

    g.to_bytes().unwrap()
}

#[derive(Clone, Copy)]
struct StageSpec {
    coll_fill: u8,
    image_fill: u8,
    joint_flags: u32,
    joint_x: f32,
    dobj_fill: u8,
    tex_bank_fmt: u32,
    tex_bank_pixel_fill: u8,
    extern_sym: Option<&'static str>,
}

impl Default for StageSpec {
    fn default() -> Self {
        Self {
            coll_fill: 0xAA,
            image_fill: 0x33,
            joint_flags: 0x0000_0010,
            joint_x: 1.0,
            dobj_fill: 0x44,
            tex_bank_fmt: 14, // CMPR
            tex_bank_pixel_fill: 0x55,
            extern_sym: None,
        }
    }
}

fn build_synthetic_stage(spec: StageSpec) -> Vec<u8> {
    let mut g = BlockGraph::new();

    let b_coll = g.add_block(vec![spec.coll_fill; 0x10]);
    if let Some(sym) = spec.extern_sym {
        g.externs.push(ExternSymbol {
            name: sym.into(),
            sites: vec![BlockSite {
                block: b_coll,
                offset: 0x0C,
            }],
        });
    }

    let b_img = g.add_block(vec![spec.image_fill; 0x10]);

    let mut joint = vec![0u8; 0x40];
    joint[0x04..0x08].copy_from_slice(&spec.joint_flags.to_be_bytes());
    joint[0x20..0x2C].copy_from_slice(&ONE_SCALE);
    joint[0x2C..0x30].copy_from_slice(&spec.joint_x.to_be_bytes());
    let b_joint = g.add_block(joint);
    let b_dobj = g.add_block(vec![spec.dobj_fill; 0x10]);
    g.block_mut(b_joint).unwrap().relocs.push(Reloc {
        offset: 0x10,
        target: b_dobj,
        target_offset: 0,
    });

    // Particle texture bank (`map_texg`): 1 group at +0x08, 0x18-byte header + 1 entry at +0x24 -> pixels at +0x28.
    let mut bank = vec![0u8; 0x38];
    bank[0x00..0x04].copy_from_slice(&1u32.to_be_bytes()); // group count = 1
    bank[0x04..0x08].copy_from_slice(&0x08u32.to_be_bytes()); // group 0 offset = +0x08
    bank[0x08..0x0C].copy_from_slice(&1u32.to_be_bytes()); // num = 1
    bank[0x0C..0x10].copy_from_slice(&spec.tex_bank_fmt.to_be_bytes()); // fmt = CMPR (14)
    bank[0x10..0x14].copy_from_slice(&8u32.to_be_bytes()); // width = 8
    bank[0x14..0x18].copy_from_slice(&8u32.to_be_bytes()); // height = 8
    bank[0x20..0x24].copy_from_slice(&0x20u32.to_be_bytes()); // entry 0 non-null offset
    bank[0x28..0x38].fill(spec.tex_bank_pixel_fill);
    let b_bank = g.add_block(bank);

    g.roots.push(RootEntry {
        name: "coll_data".into(),
        block: b_coll,
        offset: 0,
    });
    g.roots.push(RootEntry {
        name: "stage_image".into(),
        block: b_img,
        offset: 0,
    });
    g.roots.push(RootEntry {
        name: "stage_joint".into(),
        block: b_joint,
        offset: 0,
    });
    g.roots.push(RootEntry {
        name: "map_texg".into(),
        block: b_bank,
        offset: 0,
    });

    g.to_bytes().unwrap()
}

#[test]
fn mep1_tier_a_costume_compliance_vectors() {
    let vanilla = build_synthetic_costume(CostumeSpec::default());
    let fp = fingerprint_costume(&vanilla).expect("fingerprint_costume");

    // Cosmetic mutations must pass both two-file check_costume and offline fingerprint verify.
    let cosmetic = build_synthetic_costume(CostumeSpec {
        child_flags: 0x0000_0010 | RENDER_FLAG_LIGHTING | JOBJ_CLASSICAL_SCALE,
        mesh_fill: 0xEE,
        matanim_fill: 0xFF,
        inv_bind_fill: Some(0x77),
        ..Default::default()
    });
    assert_eq!(check_costume(&vanilla, &cosmetic), SafetyVerdict::Cosmetic);
    assert_eq!(fp.verify(&cosmetic), SafetyVerdict::Cosmetic);

    // Gameplay-bearing mutations must fail closed with exact reasons and paths.
    let bad_transform = build_synthetic_costume(CostumeSpec {
        child_y: 2.5,
        ..Default::default()
    });
    assert_eq!(
        check_costume(&vanilla, &bad_transform),
        SafetyVerdict::Gameplay {
            reason: "joint transforms".into(),
            path: Some("joint 1".into()),
        }
    );
    assert_eq!(fp.verify(&bad_transform), check_costume(&vanilla, &bad_transform));

    let bad_root_classical = build_synthetic_costume(CostumeSpec {
        root_flags: JOBJ_CLASSICAL_SCALE,
        ..Default::default()
    });
    assert_eq!(
        check_costume(&vanilla, &bad_root_classical),
        SafetyVerdict::Gameplay {
            reason: "joint flags".into(),
            path: Some("joint 0".into()),
        }
    );
    assert_eq!(
        fp.verify(&bad_root_classical),
        check_costume(&vanilla, &bad_root_classical)
    );

    let bad_non_render_flag = build_synthetic_costume(CostumeSpec {
        child_flags: 0x0000_0010 | (1 << 15),
        ..Default::default()
    });
    assert_eq!(
        check_costume(&vanilla, &bad_non_render_flag),
        SafetyVerdict::Gameplay {
            reason: "joint flags".into(),
            path: Some("joint 1".into()),
        }
    );
    assert_eq!(
        fp.verify(&bad_non_render_flag),
        check_costume(&vanilla, &bad_non_render_flag)
    );

    for bad_flag in [JOBJ_PTCL, JOBJ_SPLINE] {
        let bad_union = build_synthetic_costume(CostumeSpec {
            child_flags: 0x0000_0010 | bad_flag,
            ..Default::default()
        });
        assert!(matches!(
            check_costume(&vanilla, &bad_union),
            SafetyVerdict::Gameplay { .. }
        ));
        assert!(matches!(fp.verify(&bad_union), SafetyVerdict::Gameplay { .. }));
    }

    let bad_extra_root = build_synthetic_costume(CostumeSpec {
        extra_root: true,
        ..Default::default()
    });
    assert_eq!(
        check_costume(&vanilla, &bad_extra_root),
        SafetyVerdict::Gameplay {
            reason: "roots".into(),
            path: None,
        }
    );
    assert_eq!(fp.verify(&bad_extra_root), check_costume(&vanilla, &bad_extra_root));

    let bad_ptr = build_synthetic_costume(CostumeSpec {
        unrelocated_dobj: true,
        ..Default::default()
    });
    assert_eq!(
        check_costume(&vanilla, &bad_ptr),
        SafetyVerdict::Gameplay {
            reason: "layout (a pointer that isn't one)".into(),
            path: None,
        }
    );
    assert_eq!(fp.verify(&bad_ptr), check_costume(&vanilla, &bad_ptr));

    // RObj limit and IK-hint mutations must fail closed.
    let v_limit = build_synthetic_costume(CostumeSpec {
        robj_limit: Some(0x3F80_0000),
        ..Default::default()
    });
    let m_limit = build_synthetic_costume(CostumeSpec {
        robj_limit: Some(0x4000_0000),
        ..Default::default()
    });
    let fp_limit = fingerprint_costume(&v_limit).unwrap();
    assert_eq!(
        check_costume(&v_limit, &m_limit),
        SafetyVerdict::Gameplay {
            reason: "reference objects".into(),
            path: Some("joint 1".into()),
        }
    );
    assert_eq!(fp_limit.verify(&m_limit), check_costume(&v_limit, &m_limit));

    let v_ik = build_synthetic_costume(CostumeSpec {
        robj_ik_hint: Some([1, 2, 3, 4, 5, 6, 7, 8]),
        ..Default::default()
    });
    let m_ik = build_synthetic_costume(CostumeSpec {
        robj_ik_hint: Some([1, 2, 3, 4, 5, 6, 7, 9]),
        ..Default::default()
    });
    let fp_ik = fingerprint_costume(&v_ik).unwrap();
    assert_eq!(
        check_costume(&v_ik, &m_ik),
        SafetyVerdict::Gameplay {
            reason: "reference objects".into(),
            path: Some("joint 1".into()),
        }
    );
    assert_eq!(fp_ik.verify(&m_ik), check_costume(&v_ik, &m_ik));
}

#[test]
fn mep1_tier_b_archive_compliance_vectors() {
    let vanilla = build_synthetic_stage(StageSpec::default());
    let fp = fingerprint_archive(&vanilla).expect("fingerprint_archive");

    // Cosmetic mutations (image root, joint render flags/DObj, particle pixel payload) pass.
    let cosmetic = build_synthetic_stage(StageSpec {
        image_fill: 0xCC,
        joint_flags: 0x0000_0010 | RENDER_FLAG_LIGHTING,
        dobj_fill: 0xDD,
        tex_bank_pixel_fill: 0xEE,
        ..Default::default()
    });
    assert_eq!(check_archive(&vanilla, &cosmetic), SafetyVerdict::Cosmetic);
    assert_eq!(fp.verify(&cosmetic), SafetyVerdict::Cosmetic);

    // Gameplay mutations fail closed with offending root path.
    let bad_coll = build_synthetic_stage(StageSpec {
        coll_fill: 0xAB,
        ..Default::default()
    });
    assert!(matches!(
        check_archive(&vanilla, &bad_coll),
        SafetyVerdict::Gameplay { path: Some(ref p), .. } if p == "coll_data"
    ));
    assert!(matches!(
        fp.verify(&bad_coll),
        SafetyVerdict::Gameplay { path: Some(ref p), .. } if p == "coll_data"
    ));

    let bad_joint = build_synthetic_stage(StageSpec {
        joint_x: 1.5,
        ..Default::default()
    });
    assert!(matches!(
        check_archive(&vanilla, &bad_joint),
        SafetyVerdict::Gameplay { path: Some(ref p), .. } if p == "stage_joint"
    ));
    assert!(matches!(
        fp.verify(&bad_joint),
        SafetyVerdict::Gameplay { path: Some(ref p), .. } if p == "stage_joint"
    ));

    let bad_bank_hdr = build_synthetic_stage(StageSpec {
        tex_bank_fmt: 6, // RGBA8 instead of CMPR
        ..Default::default()
    });
    assert!(matches!(
        check_archive(&vanilla, &bad_bank_hdr),
        SafetyVerdict::Gameplay { path: Some(ref p), .. } if p == "map_texg"
    ));
    assert!(matches!(
        fp.verify(&bad_bank_hdr),
        SafetyVerdict::Gameplay { path: Some(ref p), .. } if p == "map_texg"
    ));

    let bad_ext = build_synthetic_stage(StageSpec {
        extern_sym: Some("ext_sym"),
        ..Default::default()
    });
    assert_eq!(
        check_archive(&vanilla, &bad_ext),
        SafetyVerdict::Gameplay {
            reason: "external symbols".into(),
            path: None,
        }
    );
    assert_eq!(fp.verify(&bad_ext), check_archive(&vanilla, &bad_ext));
}

#[test]
fn mep1_golden_fingerprint_bundle_vectors() {
    assert_eq!(canonical_stem("/PlFxNr.dat"), "plfxnr");
    assert_eq!(canonical_stem(r"C:\mods\GrNBa.usd"), "grnba");

    let costume = build_synthetic_costume(CostumeSpec::default());
    let stage = build_synthetic_stage(StageSpec::default());

    let c_fp = fingerprint_costume(&costume).unwrap();
    let s_fp = fingerprint_archive(&stage).unwrap();

    let mut bundle = FingerprintBundle::new();
    bundle.insert("PlTest.dat", GameplayFingerprint::Costume(c_fp.clone()));
    bundle.insert("GrTest.dat", GameplayFingerprint::Archive(s_fp.clone()));
    let encoded = bundle.to_bytes();
    let decoded = FingerprintBundle::from_bytes(&encoded).unwrap();
    assert_eq!(decoded.to_bytes(), encoded);
    assert_eq!(decoded.get("pltest"), Some(&GameplayFingerprint::Costume(c_fp.clone())));
    assert_eq!(decoded.get("grtest"), Some(&GameplayFingerprint::Archive(s_fp.clone())));

    assert_eq!(decoded.verify_file("pltest.dat", &costume), SafetyVerdict::Cosmetic);
    assert_eq!(decoded.verify_file("GRTEST.USD", &stage), SafetyVerdict::Cosmetic);
    assert_eq!(
        decoded.verify_by_roots(&costume),
        Some(("pltest".into(), SafetyVerdict::Cosmetic))
    );
    assert_eq!(
        decoded.verify_by_roots(&stage),
        Some(("grtest".into(), SafetyVerdict::Cosmetic))
    );

    // Pinned golden digests matching MEP-1 Draft v0 Section 7 clean-room conformance vectors.
    assert_eq!(costume.len(), 246);
    assert_eq!(
        hex(&c_fp.roots_hash),
        "18443e93ebba48ec09ff0b70bd9dfbec71f374a01c0aedfb2afebdb72605b91d"
    );
    assert_eq!(
        hex(&c_fp.digest),
        "6218fcee57cb5aea862d551fd7eede9a787409f7c87cbd20e6501b37ee7e5836"
    );
    assert_eq!(c_fp.joints.len(), 2);
    assert_eq!(
        (
            c_fp.joints[0].flags_tag,
            c_fp.joints[0].transform_tag,
            c_fp.joints[0].class_tag,
            c_fp.joints[0].skeleton_tag,
            c_fp.joints[0].robj_tag,
        ),
        (0xdf3f, 0x7b18, 0x6e34, 0x1022, 0x6e34)
    );
    assert_eq!(
        (
            c_fp.joints[1].flags_tag,
            c_fp.joints[1].transform_tag,
            c_fp.joints[1].class_tag,
            c_fp.joints[1].skeleton_tag,
            c_fp.joints[1].robj_tag,
        ),
        (0x5085, 0x71a0, 0x6e34, 0x12a3, 0x6e34)
    );

    assert_eq!(stage.len(), 279);
    assert_eq!(
        hex(&s_fp.externs_hash),
        "df3f619804a92fdb4057192dc43dd748ea778adc52bc498ce80524c014b81119"
    );
    assert_eq!(
        hex(&s_fp.roots_hash),
        "066a4752c0d36b99ae092675eb9d4101872f3830515d940a00efc3fa0b2fdf36"
    );
    assert_eq!(
        hex(&s_fp.digest),
        "a9006e456fc9979ac3d9d536357bace62b4b9da2c0131c32e677319e38bacd62"
    );
    assert_eq!(s_fp.roots.len(), 3);
    assert_eq!(s_fp.roots[0].name, "coll_data");
    assert_eq!(
        hex(&s_fp.roots[0].digest),
        "fb388abd9ba9c2a03d0c9f6bf4c06dd70530568b366a0409f52e33ffc08a022b"
    );
    assert_eq!(s_fp.roots[1].name, "map_texg");
    assert_eq!(
        hex(&s_fp.roots[1].digest),
        "d52249a8b7d377b875e0d79651208e42aa10f5991fd6c62935fb9dfbd15994bd"
    );
    assert_eq!(s_fp.roots[2].name, "stage_joint");
    assert_eq!(
        hex(&s_fp.roots[2].digest),
        "164382e5ab4c8a909778267294e83a31aa9e8ebba4980bc320d10be8bd4d645e"
    );

    assert_eq!(encoded.len(), 353);
    assert_eq!(
        hex(&encoded),
        concat!(
            "4d455031010000000202df3f619804a92fdb4057192dc43dd748ea778adc52bc",
            "498ce80524c014b81119066a4752c0d36b99ae092675eb9d4101872f3830515d",
            "940a00efc3fa0b2fdf36a9006e456fc9979ac3d9d536357bace62b4b9da2c013",
            "1c32e677319e38bacd6200030009636f6c6c5f64617461fb388abd9ba9c2a03d",
            "0c9f6bf4c06dd70530568b366a0409f52e33ffc08a022b00086d61705f746578",
            "67d52249a8b7d377b875e0d79651208e42aa10f5991fd6c62935fb9dfbd15994",
            "bd000b73746167655f6a6f696e74164382e5ab4c8a909778267294e83a31aa9e",
            "8ebba4980bc320d10be8bd4d645e0118443e93ebba48ec09ff0b70bd9dfbec71",
            "f374a01c0aedfb2afebdb72605b91d6218fcee57cb5aea862d551fd7eede9a78",
            "7409f7c87cbd20e6501b37ee7e58360002df3f7b186e3410226e34508571a06e",
            "3412a36e34000000020006677274657374000000000006706c7465737400000001"
        )
    );
}
