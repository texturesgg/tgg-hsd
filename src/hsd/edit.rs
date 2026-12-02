//! Typed mutators for editing HSD descriptors and GX textures on a [`BlockGraph`].

use gx_texture::{EncodeError, PaletteError, PaletteFormat, TextureFormat};
use thiserror::Error;

use crate::hsd::mobj::Material;
use crate::{BlockGraph, BlockId};

/// Error applying a typed edit to a [`BlockGraph`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum EditError {
    /// No block in the graph corresponds to the given original data-section offset.
    #[error("data offset {offset:#010x} was not found in the block graph")]
    OffsetNotFound {
        /// Original data-section offset.
        offset: u32,
    },
    /// Target block does not have enough bytes for the descriptor being patched.
    #[error("{descriptor} at block {block:?}+{offset:#x} is truncated (need {need:#x}, len {len:#x})")]
    TruncatedDescriptor {
        /// Descriptor name.
        descriptor: &'static str,
        /// Target block.
        block: BlockId,
        /// Byte offset within `block`.
        offset: u32,
        /// Required byte size.
        need: usize,
        /// Actual block byte length.
        len: usize,
    },
    /// A paletted texture format was requested without a `TlutDesc` offset or `PaletteFormat`.
    #[error("paletted texture format {format:?} requires both a TlutDesc offset and PaletteFormat")]
    MissingPaletteTarget {
        /// Requested paletted format.
        format: TextureFormat,
    },
    /// Error encoding texels with [`gx_texture`].
    #[error(transparent)]
    Encode(#[from] EncodeError),
    /// Error building a palette with [`gx_texture`].
    #[error(transparent)]
    Palette(#[from] PaletteError),
}

/// Replaces an `ImageDesc`'s texel buffer (and optional `TlutDesc` palette) on `graph`
/// with newly encoded RGBA8 pixels, supporting arbitrary new dimensions and GX formats.
///
/// Allocates new 32-byte-aligned block(s) for the encoded texels (and palette, if paletted),
/// rewrites the descriptor fields (`width`, `height`, `format`, `mipmap = 0`), and updates
/// the descriptor's `data_ptr` relocation to point at the new block.
pub fn replace_image(
    graph: &mut BlockGraph,
    image_desc_offset: u32,
    rgba: &[u8],
    width: u16,
    height: u16,
    format: TextureFormat,
    palette: Option<(u32, PaletteFormat)>,
) -> Result<BlockId, EditError> {
    let (img_block, img_off) = graph
        .locate_original_offset(image_desc_offset)
        .ok_or(EditError::OffsetNotFound {
            offset: image_desc_offset,
        })?;
    let img_len = graph.block(img_block).map_or(0, |b| b.bytes.len());
    if (img_off as usize).saturating_add(0x18) > img_len {
        return Err(EditError::TruncatedDescriptor {
            descriptor: "ImageDesc",
            block: img_block,
            offset: img_off,
            need: 0x18,
            len: img_len,
        });
    }

    let (encoded_texels, built_palette) = if let Some(max_colors) = format.palette_entries() {
        let Some((tlut_off_orig, pal_fmt)) = palette else {
            return Err(EditError::MissingPaletteTarget { format });
        };
        let (tlut_block, tlut_off) = graph
            .locate_original_offset(tlut_off_orig)
            .ok_or(EditError::OffsetNotFound { offset: tlut_off_orig })?;
        let tlut_len = graph.block(tlut_block).map_or(0, |b| b.bytes.len());
        if (tlut_off as usize).saturating_add(0x0E) > tlut_len {
            return Err(EditError::TruncatedDescriptor {
                descriptor: "TlutDesc",
                block: tlut_block,
                offset: tlut_off,
                need: 0x0E,
                len: tlut_len,
            });
        }
        let built = gx_texture::build_palette(rgba, pal_fmt, max_colors)?;
        let texels = gx_texture::encode(rgba, width, height, format, Some(&built.colors))?;
        (texels, Some((tlut_block, tlut_off, pal_fmt, built)))
    } else {
        let texels = gx_texture::encode(rgba, width, height, format, None)?;
        (texels, None)
    };

    // Allocate 32-byte-aligned texel block and update ImageDesc.
    let texel_block = graph.add_aligned_block(encoded_texels, 32);
    let blk = graph.block_mut(img_block).expect("validated img_block");
    let base = img_off as usize;
    blk.bytes[base + 0x04..base + 0x06].copy_from_slice(&width.to_be_bytes());
    blk.bytes[base + 0x06..base + 0x08].copy_from_slice(&height.to_be_bytes());
    blk.bytes[base + 0x08..base + 0x0C].copy_from_slice(&format.to_gx().to_be_bytes());
    blk.bytes[base + 0x0C..base + 0x10].copy_from_slice(&0u32.to_be_bytes());
    blk.set_reloc(img_off, texel_block, 0);

    // If paletted, allocate 32-byte-aligned palette block and update TlutDesc.
    if let Some((tlut_block, tlut_off, pal_fmt, built)) = built_palette {
        let color_count = u16::try_from(built.colors.len()).unwrap_or(u16::MAX);
        let pal_block = graph.add_aligned_block(built.tlut_bytes, 32);
        let tblk = graph.block_mut(tlut_block).expect("validated tlut_block");
        let tbase = tlut_off as usize;
        tblk.bytes[tbase + 0x04..tbase + 0x08].copy_from_slice(&pal_fmt.to_gx().to_be_bytes());
        tblk.bytes[tbase + 0x0C..tbase + 0x0E].copy_from_slice(&color_count.to_be_bytes());
        tblk.set_reloc(tlut_off, pal_block, 0);
    }

    Ok(texel_block)
}

/// Updates an `HSD_Material` (`0x14` bytes) in-place on `graph`.
pub fn set_material_colors(graph: &mut BlockGraph, material_offset: u32, material: &Material) -> Result<(), EditError> {
    let (block, off) = graph
        .locate_original_offset(material_offset)
        .ok_or(EditError::OffsetNotFound {
            offset: material_offset,
        })?;
    let len = graph.block(block).map_or(0, |b| b.bytes.len());
    if (off as usize).saturating_add(0x14) > len {
        return Err(EditError::TruncatedDescriptor {
            descriptor: "Material",
            block,
            offset: off,
            need: 0x14,
            len,
        });
    }
    let blk = graph.block_mut(block).expect("validated block");
    let base = off as usize;
    blk.bytes[base..base + 4].copy_from_slice(&material.ambient);
    blk.bytes[base + 4..base + 8].copy_from_slice(&material.diffuse);
    blk.bytes[base + 8..base + 12].copy_from_slice(&material.specular);
    blk.bytes[base + 12..base + 16].copy_from_slice(&material.alpha.to_be_bytes());
    blk.bytes[base + 16..base + 20].copy_from_slice(&material.shininess.to_be_bytes());
    Ok(())
}

/// Updates a `JObj`'s rest transform (`rotation`, `scale`, `translation`) on `graph`.
pub fn set_jobj_transform(
    graph: &mut BlockGraph,
    jobj_offset: u32,
    rotation: [f32; 3],
    scale: [f32; 3],
    translation: [f32; 3],
) -> Result<(), EditError> {
    let (block, off) = graph
        .locate_original_offset(jobj_offset)
        .ok_or(EditError::OffsetNotFound { offset: jobj_offset })?;
    let len = graph.block(block).map_or(0, |b| b.bytes.len());
    if (off as usize).saturating_add(0x38) > len {
        return Err(EditError::TruncatedDescriptor {
            descriptor: "JObj",
            block,
            offset: off,
            need: 0x38,
            len,
        });
    }
    let blk = graph.block_mut(block).expect("validated block");
    let base = off as usize;
    for (i, v) in rotation.iter().enumerate() {
        blk.bytes[base + 0x14 + i * 4..base + 0x18 + i * 4].copy_from_slice(&v.to_be_bytes());
    }
    for (i, v) in scale.iter().enumerate() {
        blk.bytes[base + 0x20 + i * 4..base + 0x24 + i * 4].copy_from_slice(&v.to_be_bytes());
    }
    for (i, v) in translation.iter().enumerate() {
        blk.bytes[base + 0x2C + i * 4..base + 0x30 + i * 4].copy_from_slice(&v.to_be_bytes());
    }
    Ok(())
}

/// Replaces a `TlutDesc`'s palette entries on `graph` with `colors` encoded in `format`.
///
/// Allocates a new 32-byte-aligned palette block, updates `TlutDesc` format and `color_count`,
/// and points `TlutDesc.data_ptr` at the new block.
pub fn replace_palette(
    graph: &mut BlockGraph,
    tlut_desc_offset: u32,
    colors: &[[u8; 4]],
    format: PaletteFormat,
) -> Result<BlockId, EditError> {
    let (tlut_block, tlut_off) = graph
        .locate_original_offset(tlut_desc_offset)
        .ok_or(EditError::OffsetNotFound {
            offset: tlut_desc_offset,
        })?;
    let tlut_len = graph.block(tlut_block).map_or(0, |b| b.bytes.len());
    if (tlut_off as usize).saturating_add(0x0E) > tlut_len {
        return Err(EditError::TruncatedDescriptor {
            descriptor: "TlutDesc",
            block: tlut_block,
            offset: tlut_off,
            need: 0x0E,
            len: tlut_len,
        });
    }
    let mut encoded = Vec::with_capacity(colors.len() * 2);
    for &[r, g, b, a] in colors {
        let word: u16 = match format {
            PaletteFormat::Ia8 => {
                let luma = ((u16::from(r) * 77 + u16::from(g) * 150 + u16::from(b) * 29 + 128) >> 8) as u8;
                (u16::from(a) << 8) | u16::from(luma)
            }
            PaletteFormat::Rgb565 => {
                ((u16::from(r >> 3) & 0x1F) << 11) | ((u16::from(g >> 2) & 0x3F) << 5) | (u16::from(b >> 3) & 0x1F)
            }
            PaletteFormat::Rgb5a3 | _ => {
                if a >= 0xE0 {
                    0x8000
                        | ((u16::from(r >> 3) & 0x1F) << 10)
                        | ((u16::from(g >> 3) & 0x1F) << 5)
                        | (u16::from(b >> 3) & 0x1F)
                } else {
                    ((u16::from(a >> 5) & 0x07) << 12)
                        | ((u16::from(r >> 4) & 0x0F) << 8)
                        | ((u16::from(g >> 4) & 0x0F) << 4)
                        | (u16::from(b >> 4) & 0x0F)
                }
            }
        };
        encoded.extend_from_slice(&word.to_be_bytes());
    }
    let pal_block = graph.add_aligned_block(encoded, 32);
    let color_count = u16::try_from(colors.len()).unwrap_or(u16::MAX);
    let tblk = graph.block_mut(tlut_block).expect("validated tlut_block");
    let tbase = tlut_off as usize;
    tblk.bytes[tbase + 0x04..tbase + 0x08].copy_from_slice(&format.to_gx().to_be_bytes());
    tblk.bytes[tbase + 0x0C..tbase + 0x0E].copy_from_slice(&color_count.to_be_bytes());
    tblk.set_reloc(tlut_off, pal_block, 0);
    Ok(pal_block)
}

/// Replaces a particle texture bank (`map_texg` / `EffectDataTable::tex_bank`) block on `graph`
/// with a freshly serialized [`TexGraphicBank`](crate::hsd::TexGraphicBank).
pub fn replace_tex_bank(
    graph: &mut BlockGraph,
    tex_bank_offset: u32,
    bank: &crate::hsd::TexGraphicBank,
) -> Result<BlockId, EditError> {
    let (block, off) = graph
        .locate_original_offset(tex_bank_offset)
        .ok_or(EditError::OffsetNotFound {
            offset: tex_bank_offset,
        })?;
    if off != 0 {
        return Err(EditError::TruncatedDescriptor {
            descriptor: "TexGraphicBank",
            block,
            offset: off,
            need: 4,
            len: graph.block(block).map_or(0, |b| b.bytes.len()),
        });
    }
    let bytes = bank.to_bytes();
    let blk = graph.block_mut(block).expect("validated block");
    blk.bytes = bytes;
    blk.align = blk.align.max(32);
    Ok(block)
}

/// Appends a new `HSD_Material` (`0x14` bytes) block to `graph`.
pub fn add_material(graph: &mut BlockGraph, material: &Material) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x14]);
    let blk = graph.block_mut(id).expect("material block");
    blk.bytes[0..4].copy_from_slice(&material.ambient);
    blk.bytes[4..8].copy_from_slice(&material.diffuse);
    blk.bytes[8..12].copy_from_slice(&material.specular);
    blk.write_f32(0x0C, material.alpha);
    blk.write_f32(0x10, material.shininess);
    id
}

/// Appends a new `HSD_PEDesc` (`0x0C` bytes) block to `graph`.
pub fn add_pe_desc(graph: &mut BlockGraph, pe: &crate::hsd::PEDesc) -> BlockId {
    let bytes = vec![
        pe.flags,
        pe.ref0,
        pe.ref1,
        pe.dst_alpha,
        pe.blend_mode,
        pe.src_factor,
        pe.dst_factor,
        pe.logic_op,
        pe.z_compare,
        pe.alpha_compare0,
        pe.alpha_op,
        pe.alpha_compare1,
    ];
    graph.add_block(bytes)
}

/// Appends a new `HSD_ImageDesc` (`0x18` bytes) plus its 32-byte-aligned GX texel buffer
/// (and optional `HSD_TlutDesc` + palette block for paletted formats) to `graph`.
///
/// Returns `(image_desc_block, optional_tlut_desc_block)`.
pub fn add_image(
    graph: &mut BlockGraph,
    rgba: &[u8],
    width: u16,
    height: u16,
    format: TextureFormat,
    palette_format: Option<PaletteFormat>,
) -> Result<(BlockId, Option<BlockId>), EditError> {
    let (encoded_texels, tlut_block) = if let Some(max_colors) = format.palette_entries() {
        let Some(pal_fmt) = palette_format else {
            return Err(EditError::MissingPaletteTarget { format });
        };
        let built = gx_texture::build_palette(rgba, pal_fmt, max_colors)?;
        let texels = gx_texture::encode(rgba, width, height, format, Some(&built.colors))?;
        let pal_data = graph.add_aligned_block(built.tlut_bytes, 32);
        let tlut_desc = graph.add_block(vec![0u8; 0x10]);
        let color_count = u16::try_from(built.colors.len()).unwrap_or(u16::MAX);
        let tblk = graph.block_mut(tlut_desc).expect("tlut_desc");
        tblk.set_reloc(0x00, pal_data, 0);
        tblk.write_u32(0x04, pal_fmt.to_gx());
        tblk.write_u16(0x0C, color_count);
        (texels, Some(tlut_desc))
    } else {
        let texels = gx_texture::encode(rgba, width, height, format, None)?;
        (texels, None)
    };

    let texel_block = graph.add_aligned_block(encoded_texels, 32);
    let img_desc = graph.add_block(vec![0u8; 0x18]);
    let blk = graph.block_mut(img_desc).expect("img_desc");
    blk.set_reloc(0x00, texel_block, 0);
    blk.write_u16(0x04, width);
    blk.write_u16(0x06, height);
    blk.write_u32(0x08, format.to_gx());
    Ok((img_desc, tlut_block))
}

/// Appends a new `HSD_TObjDesc` (`0x5C` bytes) block to `graph`.
#[allow(clippy::too_many_arguments)]
pub fn add_tobj(
    graph: &mut BlockGraph,
    next: Option<BlockId>,
    tex_map_id: u32,
    tex_gen_src: u32,
    wrap_s: u32,
    wrap_t: u32,
    flags: u32,
    blending: f32,
    image: Option<BlockId>,
    tlut: Option<BlockId>,
) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x5C]);
    let blk = graph.block_mut(id).expect("tobj block");
    if let Some(n) = next {
        blk.set_reloc(0x04, n, 0);
    }
    blk.write_u32(0x08, tex_map_id);
    blk.write_u32(0x0C, tex_gen_src);
    // Default UV scale = (1, 1, 1).
    blk.write_f32(0x1C, 1.0);
    blk.write_f32(0x20, 1.0);
    blk.write_f32(0x24, 1.0);
    blk.write_u32(0x34, wrap_s);
    blk.write_u32(0x38, wrap_t);
    blk.write_u8(0x3C, 1);
    blk.write_u8(0x3D, 1);
    blk.write_u32(0x40, flags);
    blk.write_f32(0x44, blending);
    blk.write_u32(0x48, 1); // GX_LINEAR
    if let Some(img) = image {
        blk.set_reloc(0x4C, img, 0);
    }
    if let Some(tl) = tlut {
        blk.set_reloc(0x50, tl, 0);
    }
    id
}

/// Appends a new `HSD_MObjDesc` (`0x18` bytes) block to `graph`.
pub fn add_mobj(
    graph: &mut BlockGraph,
    render_flags: u32,
    tobj: Option<BlockId>,
    material: Option<BlockId>,
    pe_desc: Option<BlockId>,
) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x18]);
    let blk = graph.block_mut(id).expect("mobj block");
    blk.write_u32(0x04, render_flags);
    if let Some(t) = tobj {
        blk.set_reloc(0x08, t, 0);
    }
    if let Some(m) = material {
        blk.set_reloc(0x0C, m, 0);
    }
    if let Some(pe) = pe_desc {
        blk.set_reloc(0x14, pe, 0);
    }
    id
}

/// Appends a new `HSD_DObjDesc` (`0x10` bytes) block to `graph`.
pub fn add_dobj(
    graph: &mut BlockGraph,
    next: Option<BlockId>,
    mobj: Option<BlockId>,
    pobj: Option<BlockId>,
) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x10]);
    let blk = graph.block_mut(id).expect("dobj block");
    if let Some(n) = next {
        blk.set_reloc(0x04, n, 0);
    }
    if let Some(m) = mobj {
        blk.set_reloc(0x08, m, 0);
    }
    if let Some(p) = pobj {
        blk.set_reloc(0x0C, p, 0);
    }
    id
}

/// Appends a new `HSD_JObjDesc` (`0x40` bytes) block to `graph`.
#[allow(clippy::too_many_arguments)]
pub fn add_jobj(
    graph: &mut BlockGraph,
    flags: u32,
    child: Option<BlockId>,
    next: Option<BlockId>,
    dobj: Option<BlockId>,
    rotation: [f32; 3],
    scale: [f32; 3],
    translation: [f32; 3],
    inverse_bind: Option<BlockId>,
    robj: Option<BlockId>,
) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x40]);
    let blk = graph.block_mut(id).expect("jobj block");
    blk.write_u32(0x04, flags);
    if let Some(c) = child {
        blk.set_reloc(0x08, c, 0);
    }
    if let Some(n) = next {
        blk.set_reloc(0x0C, n, 0);
    }
    if let Some(d) = dobj {
        blk.set_reloc(0x10, d, 0);
    }
    for (i, v) in rotation.iter().enumerate() {
        blk.write_f32(0x14 + i * 4, *v);
    }
    for (i, v) in scale.iter().enumerate() {
        blk.write_f32(0x20 + i * 4, *v);
    }
    for (i, v) in translation.iter().enumerate() {
        blk.write_f32(0x2C + i * 4, *v);
    }
    if let Some(inv) = inverse_bind {
        blk.set_reloc(0x38, inv, 0);
    }
    if let Some(r) = robj {
        blk.set_reloc(0x3C, r, 0);
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gx::texture::decode_image;
    use crate::hsd::ImageDesc;
    use crate::{DatFile, Reloc, RootEntry};

    #[test]
    fn replace_image_resizes_and_changes_format() {
        // Build a tiny archive with an 8x8 I4 ImageDesc.
        let mut g = BlockGraph::new();
        let mut img_desc = vec![0u8; 0x18];
        img_desc[0x04..0x06].copy_from_slice(&8u16.to_be_bytes());
        img_desc[0x06..0x08].copy_from_slice(&8u16.to_be_bytes());
        img_desc[0x08..0x0C].copy_from_slice(&TextureFormat::I4.to_gx().to_be_bytes());
        let b_desc = g.add_block(img_desc);
        let b_tex = g.add_aligned_block(vec![0u8; 32], 32);
        g.block_mut(b_desc).unwrap().relocs.push(Reloc {
            offset: 0,
            target: b_tex,
            target_offset: 0,
        });
        g.roots.push(RootEntry {
            name: "test_image".into(),
            block: b_desc,
            offset: 0,
        });

        let orig_bytes = g.to_bytes().unwrap();
        let orig_dat = DatFile::parse(&orig_bytes).unwrap();
        let mut edit_graph = BlockGraph::from_dat(&orig_dat).unwrap();

        // Replace 8x8 I4 with 16x16 RGBA8 solid green.
        let rgba: Vec<u8> = [0u8, 255, 0, 255].repeat(16 * 16);
        replace_image(&mut edit_graph, 0, &rgba, 16, 16, TextureFormat::Rgba8, None).expect("replace_image");

        let new_bytes = edit_graph.to_bytes().unwrap();
        let new_dat = DatFile::parse(&new_bytes).unwrap();
        let parsed = ImageDesc::parse(&new_dat, 0).unwrap();
        assert_eq!(parsed.width, 16);
        assert_eq!(parsed.height, 16);
        assert_eq!(parsed.format, TextureFormat::Rgba8.to_gx());
        let decoded = decode_image(&new_dat, &parsed, None).unwrap();
        assert_eq!(decoded, rgba);
    }
}
