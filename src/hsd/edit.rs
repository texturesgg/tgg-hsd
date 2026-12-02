//! Typed mutators and builders for editing HSD descriptors and GX textures on a [`BlockGraph`].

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
    /// At least one target descriptor offset is required.
    #[error("at least one target descriptor offset is required")]
    EmptyTargetList,
    /// A paletted texture format was requested without a palette target or existing colors.
    #[error("paletted texture format {format:?} requires ImagePalette::Rebuild or ImagePalette::Existing")]
    MissingPaletteTarget {
        /// Requested paletted format.
        format: TextureFormat,
    },
    /// A palette option was supplied for a non-paletted texture format.
    #[error("non-paletted texture format {format:?} does not accept a palette")]
    UnexpectedPalette {
        /// Requested non-paletted format.
        format: TextureFormat,
    },
    /// Error encoding texels with [`gx_texture`].
    #[error(transparent)]
    Encode(#[from] EncodeError),
    /// Error building a palette with [`gx_texture`].
    #[error(transparent)]
    Palette(#[from] PaletteError),
}

/// How [`replace_image`] and [`replace_images`] handle palettes for paletted (`CI4`, `CI8`) formats.
#[derive(Clone, Copy, Debug)]
pub enum ImagePalette<'a> {
    /// Non-paletted texture format (`CMPR`, `RGBA8`, `I4`, `I8`, `IA4`, `IA8`, `RGB565`, `RGB5A3`).
    None,
    /// Build a fresh palette from the image and write it to the `HSD_TlutDesc` at `tlut_desc_offset`.
    Rebuild {
        /// Original data-section offset of the `HSD_TlutDesc` to update.
        tlut_desc_offset: u32,
        /// Target GX palette format (`IA8`, `RGB565`, or `RGB5A3`).
        format: PaletteFormat,
        /// Optional upper bound on generated palette entries (clamped to the texture format's max).
        max_colors: Option<usize>,
    },
    /// Encode against an existing decoded RGBA8 palette without modifying any `HSD_TlutDesc`.
    /// Useful when a palette is shared across multiple textures and must stay locked.
    Existing(&'a [[u8; 4]]),
}

/// Outcome of [`replace_image`] or [`replace_images`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplaceImageResult {
    /// Block holding the newly encoded GX texel buffer.
    pub texel_block: BlockId,
    /// Block holding the newly written palette buffer, if [`ImagePalette::Rebuild`] was used.
    pub palette_block: Option<BlockId>,
    /// Number of colors written to the palette, if [`ImagePalette::Rebuild`] was used.
    pub palette_colors: usize,
    /// Number of encoded GX texel bytes written.
    pub texel_bytes: usize,
}

fn validate_descriptor(
    graph: &BlockGraph,
    descriptor: &'static str,
    offset: u32,
    need: usize,
) -> Result<(BlockId, u32), EditError> {
    let (block, off) = graph
        .locate_original_offset(offset)
        .ok_or(EditError::OffsetNotFound { offset })?;
    let len = graph.block(block).map_or(0, |b| b.bytes.len());
    if (off as usize).saturating_add(need) > len {
        return Err(EditError::TruncatedDescriptor {
            descriptor,
            block,
            offset: off,
            need,
            len,
        });
    }
    Ok((block, off))
}

fn write_image_desc_fields(
    graph: &mut BlockGraph,
    img_block: BlockId,
    img_off: u32,
    width: u16,
    height: u16,
    format: TextureFormat,
    texel_block: BlockId,
) {
    let blk = graph.block_mut(img_block).expect("validated img_block");
    let base = img_off as usize;
    blk.bytes[base + 0x04..base + 0x06].copy_from_slice(&width.to_be_bytes());
    blk.bytes[base + 0x06..base + 0x08].copy_from_slice(&height.to_be_bytes());
    blk.bytes[base + 0x08..base + 0x0C].copy_from_slice(&format.to_gx().to_be_bytes());
    blk.bytes[base + 0x0C..base + 0x10].copy_from_slice(&0u32.to_be_bytes());
    blk.set_reloc(img_off, texel_block, 0);
}

fn write_leaf_for_sites(graph: &mut BlockGraph, sites: &[(BlockId, u32)], bytes: Vec<u8>, align: u32) -> BlockId {
    // Reuse the existing pure-data leaf block in-place when every target site currently
    // points at the same block (at offset 0) and nothing else references, roots, or pins it.
    let mut existing: Option<BlockId> = None;
    let mut all_same = !sites.is_empty();
    for &(owner, off) in sites {
        match graph.block(owner).and_then(|b| b.reloc_at(off)) {
            Some(reloc) if reloc.target_offset == 0 => match existing {
                None => existing = Some(reloc.target),
                Some(prev) if prev == reloc.target => {}
                Some(_) => {
                    all_same = false;
                    break;
                }
            },
            _ => {
                all_same = false;
                break;
            }
        }
    }

    if all_same
        && let Some(old_block) = existing
        && graph.is_exclusively_owned_leaf(old_block, sites)
    {
        let blk = graph.block_mut(old_block).expect("validated old_block");
        blk.bytes = bytes;
        blk.align = blk.align.max(align);
        return old_block;
    }

    graph.add_aligned_block(bytes, align)
}

/// Updates an `HSD_ImageDesc` (`width`, `height`, `format`, `mipmap = 0`) and points
/// its `data_ptr` relocation at `texel_block`.
pub fn point_image_desc(
    graph: &mut BlockGraph,
    image_desc_offset: u32,
    width: u16,
    height: u16,
    format: TextureFormat,
    texel_block: BlockId,
) -> Result<(), EditError> {
    let (img_block, img_off) = validate_descriptor(graph, "ImageDesc", image_desc_offset, 0x18)?;
    write_image_desc_fields(graph, img_block, img_off, width, height, format, texel_block);
    Ok(())
}

/// Replaces one `HSD_ImageDesc`'s texel buffer (and optional `HSD_TlutDesc` palette) on `graph`
/// with newly encoded RGBA8 pixels, supporting arbitrary dimensions and GX formats.
///
/// Reuses the previous texel (and palette) block in-place when it is an unpinned pure-data
/// leaf exclusively referenced by the updated descriptor(s), avoiding archive bloat across
/// repeated edits; otherwise allocates fresh 32-byte-aligned block(s).
pub fn replace_image(
    graph: &mut BlockGraph,
    image_desc_offset: u32,
    rgba: &[u8],
    width: u16,
    height: u16,
    format: TextureFormat,
    palette: ImagePalette<'_>,
) -> Result<ReplaceImageResult, EditError> {
    replace_images(graph, &[image_desc_offset], rgba, width, height, format, palette)
}

/// Replaces the shared texel buffer of one or more `HSD_ImageDesc` descriptors on `graph`
/// with a single newly encoded GX texel buffer (and optional rebuilt `HSD_TlutDesc` palette).
///
/// All descriptors in `image_desc_offsets` are validated before any mutation occurs and
/// updated to point at the same 32-byte-aligned texel block.
pub fn replace_images(
    graph: &mut BlockGraph,
    image_desc_offsets: &[u32],
    rgba: &[u8],
    width: u16,
    height: u16,
    format: TextureFormat,
    palette: ImagePalette<'_>,
) -> Result<ReplaceImageResult, EditError> {
    if image_desc_offsets.is_empty() {
        return Err(EditError::EmptyTargetList);
    }

    let mut img_sites = Vec::with_capacity(image_desc_offsets.len());
    for &offset in image_desc_offsets {
        let site = validate_descriptor(graph, "ImageDesc", offset, 0x18)?;
        if !img_sites.contains(&site) {
            img_sites.push(site);
        }
    }

    let (encoded_texels, built_palette) = match (format.palette_entries(), palette) {
        (
            Some(max_entries),
            ImagePalette::Rebuild {
                tlut_desc_offset,
                format: pal_fmt,
                max_colors,
            },
        ) => {
            let (tlut_block, tlut_off) = validate_descriptor(graph, "TlutDesc", tlut_desc_offset, 0x0E)?;
            let cap = max_colors.map_or(max_entries, |c| c.min(max_entries));
            let built = gx_texture::build_palette(rgba, pal_fmt, cap)?;
            let texels = gx_texture::encode(rgba, width, height, format, Some(&built.colors))?;
            (texels, Some((tlut_block, tlut_off, pal_fmt, built)))
        }
        (Some(_), ImagePalette::Existing(colors)) => {
            let texels = gx_texture::encode(rgba, width, height, format, Some(colors))?;
            (texels, None)
        }
        (Some(_), ImagePalette::None) => {
            return Err(EditError::MissingPaletteTarget { format });
        }
        (None, ImagePalette::None) => {
            let texels = gx_texture::encode(rgba, width, height, format, None)?;
            (texels, None)
        }
        (None, ImagePalette::Rebuild { .. } | ImagePalette::Existing(_)) => {
            return Err(EditError::UnexpectedPalette { format });
        }
    };

    let texel_bytes = encoded_texels.len();
    let texel_block = write_leaf_for_sites(graph, &img_sites, encoded_texels, 32);
    for &(img_block, img_off) in &img_sites {
        write_image_desc_fields(graph, img_block, img_off, width, height, format, texel_block);
    }

    let (palette_block, palette_colors) = if let Some((tlut_block, tlut_off, pal_fmt, built)) = built_palette {
        let colors_len = built.colors.len();
        let color_count = u16::try_from(colors_len).unwrap_or(u16::MAX);
        let pal_block = write_leaf_for_sites(graph, &[(tlut_block, tlut_off)], built.tlut_bytes, 32);
        let tblk = graph.block_mut(tlut_block).expect("validated tlut_block");
        let tbase = tlut_off as usize;
        tblk.bytes[tbase + 0x04..tbase + 0x08].copy_from_slice(&pal_fmt.to_gx().to_be_bytes());
        tblk.bytes[tbase + 0x0C..tbase + 0x0E].copy_from_slice(&color_count.to_be_bytes());
        tblk.set_reloc(tlut_off, pal_block, 0);
        (Some(pal_block), colors_len)
    } else {
        (None, 0)
    };

    Ok(ReplaceImageResult {
        texel_block,
        palette_block,
        palette_colors,
        texel_bytes,
    })
}

/// Updates an `HSD_Material` (`0x14` bytes) in-place on `graph`.
pub fn set_material_colors(graph: &mut BlockGraph, material_offset: u32, material: &Material) -> Result<(), EditError> {
    let (block, off) = validate_descriptor(graph, "Material", material_offset, 0x14)?;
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
    let (block, off) = validate_descriptor(graph, "JObj", jobj_offset, 0x38)?;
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
/// Reuses the existing palette leaf block in-place when exclusively owned by this `TlutDesc`;
/// otherwise allocates a new 32-byte-aligned palette block. Updates `TlutDesc` format,
/// `color_count`, and `data_ptr`.
pub fn replace_palette(
    graph: &mut BlockGraph,
    tlut_desc_offset: u32,
    colors: &[[u8; 4]],
    format: PaletteFormat,
) -> Result<BlockId, EditError> {
    let (tlut_block, tlut_off) = validate_descriptor(graph, "TlutDesc", tlut_desc_offset, 0x0E)?;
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
    let pal_block = write_leaf_for_sites(graph, &[(tlut_block, tlut_off)], encoded, 32);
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

/// Specification for building a new `HSD_TObjDesc` (`0x5C` bytes) block via [`add_tobj`].
#[derive(Clone, Debug, PartialEq)]
pub struct TObjSpec {
    /// Optional next `TObj` in the material's texture chain (`+0x04`).
    pub next: Option<BlockId>,
    /// GX texture map ID (`+0x08`, e.g. `0` for `GX_TEXMAP0`).
    pub tex_map_id: u32,
    /// GX texture coordinate source (`+0x0C`, e.g. `4` for `GX_TG_TEX0`).
    pub tex_gen_src: u32,
    /// UV rotation (`+0x10..+0x1C`).
    pub rotation: [f32; 3],
    /// UV scale (`+0x1C..+0x28`, defaults to `[1.0, 1.0, 1.0]`).
    pub scale: [f32; 3],
    /// UV translation (`+0x28..+0x34`).
    pub translation: [f32; 3],
    /// S-axis wrap mode (`+0x34`, defaults to `1` = `GX_REPEAT`).
    pub wrap_s: u32,
    /// T-axis wrap mode (`+0x38`, defaults to `1` = `GX_REPEAT`).
    pub wrap_t: u32,
    /// S-axis repeat count (`+0x3C`, defaults to `1`).
    pub repeat_s: u8,
    /// T-axis repeat count (`+0x3D`, defaults to `1`).
    pub repeat_t: u8,
    /// Coordinate, light-map, and combiner flags (`+0x40`).
    pub flags: u32,
    /// Blend factor (`+0x44`, defaults to `1.0`).
    pub blending: f32,
    /// Magnification filter (`+0x48`, defaults to `1` = `GX_LINEAR`).
    pub mag_filter: u32,
    /// Optional `HSD_ImageDesc` block (`+0x4C`).
    pub image: Option<BlockId>,
    /// Optional `HSD_TlutDesc` block (`+0x50`).
    pub tlut: Option<BlockId>,
    /// Optional `HSD_TexLODDesc` block (`+0x54`).
    pub lod_desc: Option<BlockId>,
    /// Optional `HSD_TObjTevDesc` block (`+0x58`).
    pub tev_desc: Option<BlockId>,
}

impl Default for TObjSpec {
    fn default() -> Self {
        Self {
            next: None,
            tex_map_id: 0,
            tex_gen_src: 4, // GX_TG_TEX0
            rotation: [0.0; 3],
            scale: [1.0; 3],
            translation: [0.0; 3],
            wrap_s: 1, // GX_REPEAT
            wrap_t: 1, // GX_REPEAT
            repeat_s: 1,
            repeat_t: 1,
            flags: 0,
            blending: 1.0,
            mag_filter: 1, // GX_LINEAR
            image: None,
            tlut: None,
            lod_desc: None,
            tev_desc: None,
        }
    }
}

/// Specification for building a new `HSD_MObjDesc` (`0x18` bytes) block via [`add_mobj`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MObjSpec {
    /// Render mode flags (`+0x04`).
    pub render_flags: u32,
    /// Optional head `TObj` block (`+0x08`).
    pub tobj: Option<BlockId>,
    /// Optional `HSD_Material` block (`+0x0C`).
    pub material: Option<BlockId>,
    /// Optional `HSD_PEDesc` block (`+0x14`).
    pub pe_desc: Option<BlockId>,
}

/// Specification for building a new `HSD_DObjDesc` (`0x10` bytes) block via [`add_dobj`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DObjSpec {
    /// Optional next `DObj` in the joint's display-object list (`+0x04`).
    pub next: Option<BlockId>,
    /// Optional `MObj` block (`+0x08`).
    pub mobj: Option<BlockId>,
    /// Optional head `PObj` block (`+0x0C`).
    pub pobj: Option<BlockId>,
}

/// Specification for building a new `HSD_JObjDesc` (`0x40` bytes) block via [`add_jobj`].
#[derive(Clone, Debug, PartialEq)]
pub struct JObjSpec {
    /// Joint flags (`+0x04`).
    pub flags: u32,
    /// Optional first child joint (`+0x08`).
    pub child: Option<BlockId>,
    /// Optional next sibling joint (`+0x0C`).
    pub next: Option<BlockId>,
    /// Optional head `DObj` (or spline/ptcl union) block (`+0x10`).
    pub dobj: Option<BlockId>,
    /// Local Euler XYZ rotation in radians (`+0x14..+0x20`).
    pub rotation: [f32; 3],
    /// Local scale (`+0x20..+0x2C`, defaults to `[1.0, 1.0, 1.0]`).
    pub scale: [f32; 3],
    /// Local translation (`+0x2C..+0x38`).
    pub translation: [f32; 3],
    /// Optional 3x4 row-major inverse bind matrix block (`+0x38`).
    pub inverse_bind: Option<BlockId>,
    /// Optional `RObj` chain block (`+0x3C`).
    pub robj: Option<BlockId>,
}

impl Default for JObjSpec {
    fn default() -> Self {
        Self {
            flags: 0,
            child: None,
            next: None,
            dobj: None,
            rotation: [0.0; 3],
            scale: [1.0; 3],
            translation: [0.0; 3],
            inverse_bind: None,
            robj: None,
        }
    }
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

/// Appends a new `HSD_TObjTevDesc` (`0x20` bytes) block to `graph`.
pub fn add_tobj_tev_desc(graph: &mut BlockGraph, tev: &crate::hsd::TObjTevDesc) -> BlockId {
    let mut bytes = Vec::with_capacity(0x20);
    bytes.push(tev.color_op);
    bytes.push(tev.alpha_op);
    bytes.push(tev.color_bias);
    bytes.push(tev.alpha_bias);
    bytes.push(tev.color_scale);
    bytes.push(tev.alpha_scale);
    bytes.push(tev.color_clamp);
    bytes.push(tev.alpha_clamp);
    bytes.extend_from_slice(&tev.color_inputs);
    bytes.extend_from_slice(&tev.alpha_inputs);
    bytes.extend_from_slice(&tev.konst);
    bytes.extend_from_slice(&tev.tev0);
    bytes.extend_from_slice(&tev.tev1);
    bytes.extend_from_slice(&tev.active.to_be_bytes());
    graph.add_block(bytes)
}

fn patch_descriptor_pointer(
    graph: &mut BlockGraph,
    descriptor: &'static str,
    descriptor_offset: u32,
    descriptor_size: usize,
    field_offset: u32,
    target: Option<BlockId>,
) -> Result<(), EditError> {
    let (block, off) = validate_descriptor(graph, descriptor, descriptor_offset, descriptor_size)?;
    let blk = graph.block_mut(block).expect("validated block");
    let site = off + field_offset;
    if let Some(target_block) = target {
        blk.set_reloc(site, target_block, 0);
    } else {
        blk.clear_reloc(site);
        let s = site as usize;
        blk.bytes[s..s + 4].fill(0);
    }
    Ok(())
}

/// Sets or clears a `JObj`'s `DObj` pointer (`+0x10`) on `graph`.
pub fn set_jobj_dobj(graph: &mut BlockGraph, jobj_offset: u32, dobj: Option<BlockId>) -> Result<(), EditError> {
    patch_descriptor_pointer(graph, "JObj", jobj_offset, 0x40, 0x10, dobj)
}

/// Sets or clears a `DObj`'s `next` pointer (`+0x04`) on `graph`.
pub fn set_dobj_next(graph: &mut BlockGraph, dobj_offset: u32, next: Option<BlockId>) -> Result<(), EditError> {
    patch_descriptor_pointer(graph, "DObj", dobj_offset, 0x10, 0x04, next)
}

/// Sets or clears a `DObj`'s `MObj` pointer (`+0x08`) on `graph`.
pub fn set_dobj_mobj(graph: &mut BlockGraph, dobj_offset: u32, mobj: Option<BlockId>) -> Result<(), EditError> {
    patch_descriptor_pointer(graph, "DObj", dobj_offset, 0x10, 0x08, mobj)
}

/// Sets or clears a `DObj`'s `PObj` pointer (`+0x0C`) on `graph`.
pub fn set_dobj_pobj(graph: &mut BlockGraph, dobj_offset: u32, pobj: Option<BlockId>) -> Result<(), EditError> {
    patch_descriptor_pointer(graph, "DObj", dobj_offset, 0x10, 0x0C, pobj)
}

/// Sets or clears an `MObj`'s `TObj` pointer (`+0x08`) on `graph`.
pub fn set_mobj_tobj(graph: &mut BlockGraph, mobj_offset: u32, tobj: Option<BlockId>) -> Result<(), EditError> {
    patch_descriptor_pointer(graph, "MObj", mobj_offset, 0x18, 0x08, tobj)
}

/// Sets or clears a `TObj`'s `next` pointer (`+0x04`) on `graph`.
pub fn set_tobj_next(graph: &mut BlockGraph, tobj_offset: u32, next: Option<BlockId>) -> Result<(), EditError> {
    patch_descriptor_pointer(graph, "TObj", tobj_offset, 0x5C, 0x04, next)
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
        if palette_format.is_some() {
            return Err(EditError::UnexpectedPalette { format });
        }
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
pub fn add_tobj(graph: &mut BlockGraph, spec: &TObjSpec) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x5C]);
    let blk = graph.block_mut(id).expect("tobj block");
    if let Some(n) = spec.next {
        blk.set_reloc(0x04, n, 0);
    }
    blk.write_u32(0x08, spec.tex_map_id);
    blk.write_u32(0x0C, spec.tex_gen_src);
    for (i, v) in spec.rotation.iter().enumerate() {
        blk.write_f32(0x10 + i * 4, *v);
    }
    for (i, v) in spec.scale.iter().enumerate() {
        blk.write_f32(0x1C + i * 4, *v);
    }
    for (i, v) in spec.translation.iter().enumerate() {
        blk.write_f32(0x28 + i * 4, *v);
    }
    blk.write_u32(0x34, spec.wrap_s);
    blk.write_u32(0x38, spec.wrap_t);
    blk.write_u8(0x3C, spec.repeat_s);
    blk.write_u8(0x3D, spec.repeat_t);
    blk.write_u32(0x40, spec.flags);
    blk.write_f32(0x44, spec.blending);
    blk.write_u32(0x48, spec.mag_filter);
    if let Some(img) = spec.image {
        blk.set_reloc(0x4C, img, 0);
    }
    if let Some(tl) = spec.tlut {
        blk.set_reloc(0x50, tl, 0);
    }
    if let Some(lod) = spec.lod_desc {
        blk.set_reloc(0x54, lod, 0);
    }
    if let Some(tev) = spec.tev_desc {
        blk.set_reloc(0x58, tev, 0);
    }
    id
}

/// Appends a new `HSD_MObjDesc` (`0x18` bytes) block to `graph`.
pub fn add_mobj(graph: &mut BlockGraph, spec: &MObjSpec) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x18]);
    let blk = graph.block_mut(id).expect("mobj block");
    blk.write_u32(0x04, spec.render_flags);
    if let Some(t) = spec.tobj {
        blk.set_reloc(0x08, t, 0);
    }
    if let Some(m) = spec.material {
        blk.set_reloc(0x0C, m, 0);
    }
    if let Some(pe) = spec.pe_desc {
        blk.set_reloc(0x14, pe, 0);
    }
    id
}

/// Appends a new `HSD_DObjDesc` (`0x10` bytes) block to `graph`.
pub fn add_dobj(graph: &mut BlockGraph, spec: &DObjSpec) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x10]);
    let blk = graph.block_mut(id).expect("dobj block");
    if let Some(n) = spec.next {
        blk.set_reloc(0x04, n, 0);
    }
    if let Some(m) = spec.mobj {
        blk.set_reloc(0x08, m, 0);
    }
    if let Some(p) = spec.pobj {
        blk.set_reloc(0x0C, p, 0);
    }
    id
}

/// Appends a new `HSD_JObjDesc` (`0x40` bytes) block to `graph`.
pub fn add_jobj(graph: &mut BlockGraph, spec: &JObjSpec) -> BlockId {
    let id = graph.add_block(vec![0u8; 0x40]);
    let blk = graph.block_mut(id).expect("jobj block");
    blk.write_u32(0x04, spec.flags);
    if let Some(c) = spec.child {
        blk.set_reloc(0x08, c, 0);
    }
    if let Some(n) = spec.next {
        blk.set_reloc(0x0C, n, 0);
    }
    if let Some(d) = spec.dobj {
        blk.set_reloc(0x10, d, 0);
    }
    for (i, v) in spec.rotation.iter().enumerate() {
        blk.write_f32(0x14 + i * 4, *v);
    }
    for (i, v) in spec.scale.iter().enumerate() {
        blk.write_f32(0x20 + i * 4, *v);
    }
    for (i, v) in spec.translation.iter().enumerate() {
        blk.write_f32(0x2C + i * 4, *v);
    }
    if let Some(inv) = spec.inverse_bind {
        blk.set_reloc(0x38, inv, 0);
    }
    if let Some(r) = spec.robj {
        blk.set_reloc(0x3C, r, 0);
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gx::texture::decode_image;
    use crate::hsd::{DObj, ImageDesc, JObj, MObj, TObj, TlutDesc};
    use crate::{DatFile, Reloc, RootEntry};

    #[test]
    fn replace_image_resizes_changes_format_and_reuses_leaf_block() {
        let mut g = BlockGraph::new();
        let rgba4: Vec<u8> = [10, 20, 30, 255].repeat(8 * 8);
        let (b_desc, _) = add_image(&mut g, &rgba4, 8, 8, TextureFormat::I4, None).unwrap();
        g.set_root("test_image", b_desc, 0);

        let orig_bytes = g.to_bytes().unwrap();
        let orig_dat = DatFile::parse(&orig_bytes).unwrap();
        let mut edit_graph = BlockGraph::from_dat(&orig_dat).unwrap();
        let blocks_before = edit_graph.blocks.len();

        let img_off = orig_dat.roots[0].data_offset;
        // Replace 8x8 I4 with 16x16 RGBA8 solid green -> reuses exclusive texel leaf block.
        let rgba: Vec<u8> = [0u8, 255, 0, 255].repeat(16 * 16);
        let res = replace_image(
            &mut edit_graph,
            img_off,
            &rgba,
            16,
            16,
            TextureFormat::Rgba8,
            ImagePalette::None,
        )
        .expect("replace_image");
        assert_eq!(
            edit_graph.blocks.len(),
            blocks_before,
            "should reuse texel block in-place"
        );
        assert_eq!(res.texel_bytes, 16 * 16 * 4);
        assert_eq!(res.palette_block, None);

        let new_bytes = edit_graph.to_bytes().unwrap();
        let new_dat = DatFile::parse(&new_bytes).unwrap();
        let parsed = ImageDesc::parse(&new_dat, new_dat.roots[0].data_offset).unwrap();
        assert_eq!(parsed.width, 16);
        assert_eq!(parsed.height, 16);
        assert_eq!(parsed.format, TextureFormat::Rgba8.to_gx());
        assert_eq!(decode_image(&new_dat, &parsed, None).unwrap(), rgba);

        // Shrink back to 8x8 I4: file size returns to original size (no leaked dead blocks).
        let mut edit_graph2 = BlockGraph::from_dat(&new_dat).unwrap();
        replace_image(
            &mut edit_graph2,
            new_dat.roots[0].data_offset,
            &rgba4,
            8,
            8,
            TextureFormat::I4,
            ImagePalette::None,
        )
        .expect("shrink back");
        let shrunk_bytes = edit_graph2.to_bytes().unwrap();
        assert_eq!(shrunk_bytes.len(), orig_bytes.len());
    }

    #[test]
    fn replace_images_updates_shared_descriptors_and_supports_palette_modes() {
        let mut g = BlockGraph::new();
        let init_rgba: Vec<u8> = [255, 0, 0, 255].repeat(8 * 8);
        let (img1, tlut1) = add_image(
            &mut g,
            &init_rgba,
            8,
            8,
            TextureFormat::Ci8,
            Some(PaletteFormat::Rgb5a3),
        )
        .unwrap();
        let tlut1 = tlut1.unwrap();
        // Second ImageDesc pointing to the same texel block as img1.
        let shared_texel = g.block(img1).unwrap().reloc_at(0).unwrap().target;
        let mut img2_bytes = vec![0u8; 0x18];
        img2_bytes[0x04..0x06].copy_from_slice(&8u16.to_be_bytes());
        img2_bytes[0x06..0x08].copy_from_slice(&8u16.to_be_bytes());
        img2_bytes[0x08..0x0C].copy_from_slice(&TextureFormat::Ci8.to_gx().to_be_bytes());
        let img2 = g.add_block(img2_bytes);
        g.block_mut(img2).unwrap().relocs.push(Reloc {
            offset: 0,
            target: shared_texel,
            target_offset: 0,
        });
        g.roots.push(RootEntry {
            name: "img1".into(),
            block: img1,
            offset: 0,
        });
        g.roots.push(RootEntry {
            name: "img2".into(),
            block: img2,
            offset: 0,
        });
        g.roots.push(RootEntry {
            name: "tlut1".into(),
            block: tlut1,
            offset: 0,
        });

        let orig = g.to_bytes().unwrap();
        let dat = DatFile::parse(&orig).unwrap();
        let off1 = dat.roots[0].data_offset;
        let off2 = dat.roots[1].data_offset;
        let tlut_off = dat.roots[2].data_offset;

        // 1. Replacing only img1 leaves img2 untouched (allocates a fresh block rather than clobbering shared).
        let mut g_split = BlockGraph::from_dat(&dat).unwrap();
        let green: Vec<u8> = [0, 255, 0, 255].repeat(16 * 16);
        let locked_palette = [[255, 0, 0, 255], [0, 255, 0, 255]];
        let split_res = replace_image(
            &mut g_split,
            off1,
            &green,
            16,
            16,
            TextureFormat::Ci8,
            ImagePalette::Existing(&locked_palette),
        )
        .unwrap();
        assert_eq!(split_res.palette_block, None);
        let split_dat = DatFile::parse(&g_split.to_bytes().unwrap()).unwrap();
        let p1 = ImageDesc::parse(&split_dat, split_dat.roots[0].data_offset).unwrap();
        let p2 = ImageDesc::parse(&split_dat, split_dat.roots[1].data_offset).unwrap();
        assert_eq!((p1.width, p1.height), (16, 16));
        assert_eq!((p2.width, p2.height), (8, 8));
        assert_ne!(p1.data_ptr, p2.data_ptr);

        // 2. Replacing both img1 and img2 together with Rebuild reuses both texel and palette blocks in-place.
        let mut g_both = BlockGraph::from_dat(&dat).unwrap();
        let blocks_before = g_both.blocks.len();
        let blue: Vec<u8> = [0, 0, 255, 255].repeat(16 * 16);
        let res = replace_images(
            &mut g_both,
            &[off1, off2],
            &blue,
            16,
            16,
            TextureFormat::Ci8,
            ImagePalette::Rebuild {
                tlut_desc_offset: tlut_off,
                format: PaletteFormat::Rgb5a3,
                max_colors: Some(16),
            },
        )
        .unwrap();
        assert_eq!(g_both.blocks.len(), blocks_before);
        assert!(res.palette_block.is_some());
        assert_eq!(res.palette_colors, 1);

        let rebuilt_dat = DatFile::parse(&g_both.to_bytes().unwrap()).unwrap();
        let r1 = ImageDesc::parse(&rebuilt_dat, rebuilt_dat.roots[0].data_offset).unwrap();
        let r2 = ImageDesc::parse(&rebuilt_dat, rebuilt_dat.roots[1].data_offset).unwrap();
        let rt = TlutDesc::parse(&rebuilt_dat, rebuilt_dat.roots[2].data_offset).unwrap();
        assert_eq!((r1.width, r1.height), (16, 16));
        assert_eq!((r2.width, r2.height), (16, 16));
        assert_eq!(r1.data_ptr, r2.data_ptr);
        assert_eq!(rt.color_count, 1);
        assert_eq!(decode_image(&rebuilt_dat, &r1, Some(&rt)).unwrap(), blue);
    }

    #[test]
    fn spec_builders_round_trip_scene_hierarchy() {
        let mut g = BlockGraph::new();
        let rgba: Vec<u8> = [200, 100, 50, 255].repeat(4 * 4);
        let (img, _) = add_image(&mut g, &rgba, 4, 4, TextureFormat::Rgba8, None).unwrap();
        let tobj = add_tobj(
            &mut g,
            &TObjSpec {
                image: Some(img),
                ..Default::default()
            },
        );
        let mat = add_material(&mut g, &Material::default());
        let mobj = add_mobj(
            &mut g,
            &MObjSpec {
                tobj: Some(tobj),
                material: Some(mat),
                ..Default::default()
            },
        );
        let dobj = add_dobj(
            &mut g,
            &DObjSpec {
                mobj: Some(mobj),
                ..Default::default()
            },
        );
        let jobj = add_jobj(
            &mut g,
            &JObjSpec {
                dobj: Some(dobj),
                translation: [1.0, 2.0, 3.0],
                ..Default::default()
            },
        );
        g.set_root("Test_joint", jobj, 0);

        let dat = DatFile::parse(&g.to_bytes().unwrap()).unwrap();
        let parsed_jobj = JObj::parse(&dat, dat.roots[0].data_offset).unwrap();
        assert_eq!(parsed_jobj.translation, [1.0, 2.0, 3.0]);
        assert_eq!(parsed_jobj.scale, [1.0, 1.0, 1.0]);
        let parsed_dobj = DObj::parse(&dat, parsed_jobj.dobj_ptr.unwrap()).unwrap();
        let parsed_mobj = MObj::parse(&dat, parsed_dobj.mobj_ptr.unwrap()).unwrap();
        assert_eq!(parsed_mobj.material.unwrap(), Material::default());
        let parsed_tobj = TObj::parse(&dat, parsed_mobj.tobj_ptr.unwrap()).unwrap();
        let parsed_img = parsed_tobj.image.unwrap();
        assert_eq!((parsed_img.width, parsed_img.height), (4, 4));
        assert_eq!(decode_image(&dat, &parsed_img, None).unwrap(), rgba);

        // Typed pointer mutators can clear and rebind descriptor pointers without raw offsets.
        let mut edit = BlockGraph::from_dat(&dat).unwrap();
        let j_off = dat.roots[0].data_offset;
        set_jobj_dobj(&mut edit, j_off, None).unwrap();
        let cleared = DatFile::parse(&edit.to_bytes().unwrap()).unwrap();
        assert_eq!(
            JObj::parse(&cleared, cleared.roots[0].data_offset).unwrap().dobj_ptr,
            None
        );
    }
}
