//! Generates a clean-room MEP-1 `FingerprintBundle` binary file (`.mep1`) from a
//! user-supplied GameCube Melee ISO.
//!
//! The output contains ONLY one-way SHA-256 digests and public archive names —
//! zero Nintendo assets or game bytes.
//!
//! Usage:
//! ```bash
//! cargo run --release --features safety --example gen_melee_fingerprints -- \
//!   "/path/to/Melee.iso" /tmp/melee-ntsc-102.mep1 [--all]
//! ```
//! By default, emits fingerprints for Melee's moddable catalog files (costumes
//! `Pl*.dat` excluding `Pl*AJ.dat`, stages `Gr*.dat`/`Gr*.usd`, HUD/menu
//! `If*.usd`/`Mn*.usd`, and effects `Ef*.dat`). Pass `--all` to include every
//! HSD archive on the disc.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use tgg_hsd::DatFile;
use tgg_hsd::safety::{FingerprintBundle, GameplayFingerprint, fingerprint_archive, fingerprint_costume};

fn read_be_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn read_fst(iso: &mut File) -> Vec<(String, u64, usize)> {
    let mut hdr = [0u8; 0x440];
    iso.seek(SeekFrom::Start(0)).unwrap();
    iso.read_exact(&mut hdr).unwrap();
    let fst_off = u64::from(read_be_u32(&hdr, 0x424));
    let fst_size = read_be_u32(&hdr, 0x428) as usize;
    let mut fst = vec![0u8; fst_size];
    iso.seek(SeekFrom::Start(fst_off)).unwrap();
    iso.read_exact(&mut fst).unwrap();
    let total_entries = read_be_u32(&fst, 8) as usize;
    let str_table = total_entries * 12;
    let mut out = Vec::new();
    for i in 1..total_entries {
        let base = i * 12;
        if fst[base] != 0 {
            continue;
        }
        let name_off = str_table + (read_be_u32(&fst, base) & 0x00FF_FFFF) as usize;
        let name_end = fst[name_off..]
            .iter()
            .position(|&b| b == 0)
            .map_or(fst.len(), |p| name_off + p);
        let name = String::from_utf8_lossy(&fst[name_off..name_end]).into_owned();
        let file_off = u64::from(read_be_u32(&fst, base + 4));
        let file_len = read_be_u32(&fst, base + 8) as usize;
        out.push((name, file_off, file_len));
    }
    out
}

fn is_catalog_file(name: &str) -> bool {
    let is_dat = name.ends_with(".dat") || name.ends_with(".usd");
    if !is_dat {
        return false;
    }
    if name.ends_with("AJ.dat") {
        return false;
    }
    // Prefer NTSC `.usd` when both `.dat` and `.usd` exist; `canonical_stem` keys by stem.
    name.starts_with("Pl")
        || name.starts_with("Gr")
        || name.starts_with("If")
        || name.starts_with("Mn")
        || name.starts_with("Ef")
        || name.starts_with("Ty")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: gen_melee_fingerprints <melee.iso> <output.mep1> [--all]");
        std::process::exit(1);
    }
    let iso_path = &args[1];
    let out_path = &args[2];
    let include_all = args.iter().any(|a| a == "--all");

    let mut file = File::open(iso_path).expect("open ISO");
    let mut entries = read_fst(&mut file);
    // Process `.dat` before `.usd` so NTSC `.usd` overrides Japanese `.dat` for the same stem
    // (e.g., `IfAll.usd` over `IfAll.dat`, `MnSlChr.usd` over `MnSlChr.dat`, `GrPs.usd` over `GrPs.dat`).
    entries.sort_by_key(|(name, _, _)| (u8::from(name.ends_with(".usd")), name.clone()));

    let mut bundle = FingerprintBundle::new();
    let mut costumes = 0usize;
    let mut archives = 0usize;

    for (name, offset, size) in entries {
        if !(name.ends_with(".dat") || name.ends_with(".usd")) {
            continue;
        }
        if !include_all && !is_catalog_file(&name) {
            continue;
        }
        let mut raw = vec![0u8; size];
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut raw).unwrap();
        if DatFile::parse(&raw).is_err() {
            continue;
        }
        if let Ok(cfp) = fingerprint_costume(&raw) {
            bundle.insert(&name, GameplayFingerprint::Costume(cfp));
            costumes += 1;
        } else if let Ok(afp) = fingerprint_archive(&raw) {
            bundle.insert(&name, GameplayFingerprint::Archive(afp));
            archives += 1;
        }
    }

    let bytes = bundle.to_bytes();
    std::fs::write(out_path, &bytes).expect("write output bundle");
    eprintln!(
        "Wrote {} ({} bytes): {} entries ({} unique fingerprints; {} costume + {} archive inputs)",
        out_path,
        bytes.len(),
        bundle.entries.len(),
        bundle.fingerprints.len(),
        costumes,
        archives
    );
}
