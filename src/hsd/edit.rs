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
