//! Particle texture graphic bank (`HSD_TEXGraphicBank` / `map_texg` / `Ef*Data.dat` `tex_bank`).
//!
//! Particle texture banks store relative offsets (no DAT relocations inside the bank) to
//! one or more [`TexGraphic`] groups, each holding one or more GX-encoded frames (plus
//! optional TLUT palettes for `CI4`/`CI8`/`CI14X2`).

use gx_texture::{DecodeError, EncodeError, PaletteError, PaletteFormat, TextureFormat, TextureSizeError};
use thiserror::Error;

use crate::raw::reader::read_u32_at;

/// Error parsing, decoding, or rebuilding a [`TexGraphicBank`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum TexGraphicError {
    /// Bank or group slice is truncated or out of bounds.
    #[error("particle texture bank is truncated or out of bounds")]
    OutOfBounds,
    /// Unrecognized GX texture format ID.
    #[error("unsupported GX texture format {0}")]
    UnsupportedTextureFormat(u32),
    /// Unrecognized GX palette format ID.
    #[error("unsupported GX palette format {0}")]
    UnsupportedPaletteFormat(u32),
    /// Invalid image dimensions or buffer size.
    #[error(transparent)]
    Size(#[from] TextureSizeError),
    /// Error decoding texels or palette.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// Error encoding texels.
    #[error(transparent)]
    Encode(#[from] EncodeError),
    /// Error quantizing a palette.
    #[error(transparent)]
    Palette(#[from] PaletteError),
}

/// One particle texture group (`HSD_TexGraphic`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexGraphic {
    /// GX texture format.
    pub format: TextureFormat,
    /// Raw `GXTlutFmt` field at `+0x08` (meaningful for paletted formats; preserved verbatim for non-paletted groups).
    pub palette_format_raw: u32,
    /// Frame width in texels.
    pub width: u16,
    /// Frame height in texels.
    pub height: u16,
    /// Raw `+0x14` palette count header (`0` in vanilla Melee means `image_count` palettes, or `1` when `palette_flags & 1 != 0`).
    pub palette_count_header: u16,
    /// Raw palette flags at `+0x16` (`bit 0`: single shared palette across all frames).
    pub palette_flags: u16,
    /// Raw GX-encoded texel buffers (one per frame).
    pub images: Vec<Vec<u8>>,
    /// Raw GX-encoded palette buffers (empty for non-paletted formats).
    pub palettes: Vec<Vec<u8>>,
}

impl TexGraphic {
    /// Returns the parsed [`PaletteFormat`] for this group (defaults to [`PaletteFormat::Rgb5a3`] if raw value is unrecognized).
    #[must_use]
    pub fn palette_format(&self) -> PaletteFormat {
        PaletteFormat::try_from(self.palette_format_raw).unwrap_or(PaletteFormat::Rgb5a3)
    }

    /// Decodes frame `index` to row-major RGBA8 (`width * height * 4` bytes).
    pub fn decode_rgba(&self, index: usize) -> Result<Vec<u8>, TexGraphicError> {
        let raw = self.images.get(index).ok_or(TexGraphicError::OutOfBounds)?;
        let palette = if self.format.palette_entries().is_some() {
            let pal_idx = if self.palette_flags & 1 != 0 { 0 } else { index };
            let pal_bytes = self
                .palettes
                .get(pal_idx)
                .or_else(|| self.palettes.first())
                .ok_or(TexGraphicError::OutOfBounds)?;
            let count = (pal_bytes.len() / 2) as u16;
            Some(gx_texture::decode_palette(pal_bytes, self.palette_format(), count)?)
        } else {
            None
        };
        Ok(gx_texture::decode(
            raw,
            self.width,
            self.height,
            self.format,
            palette.as_deref(),
        )?)
    }

    /// Replaces frame `index` with newly encoded RGBA8 pixels (using this group's format/size).
    ///
    /// For paletted formats with per-frame palettes (`palette_flags & 1 == 0`), rebuilds that
    /// frame's TLUT automatically. For shared-palette groups (`palette_flags & 1 != 0`), encodes
    /// against the existing shared palette (or rebuilds it if empty).
    pub fn replace_frame_rgba(&mut self, index: usize, rgba: &[u8]) -> Result<(), TexGraphicError> {
        if index >= self.images.len() {
            return Err(TexGraphicError::OutOfBounds);
        }
        if let Some(max_colors) = self.format.palette_entries() {
            let pal_fmt = self.palette_format();
            if self.palette_flags & 1 != 0 && !self.palettes.is_empty() {
                let count = (self.palettes[0].len() / 2) as u16;
                let colors = gx_texture::decode_palette(&self.palettes[0], pal_fmt, count)?;
                self.images[index] = gx_texture::encode(rgba, self.width, self.height, self.format, Some(&colors))?;
            } else {
                let built = gx_texture::build_palette(rgba, pal_fmt, max_colors)?;
                self.images[index] =
                    gx_texture::encode(rgba, self.width, self.height, self.format, Some(&built.colors))?;
                if self.palettes.len() <= index {
                    self.palettes.resize(index + 1, Vec::new());
                }
                self.palettes[index] = built.tlut_bytes;
            }
        } else {
            self.images[index] = gx_texture::encode(rgba, self.width, self.height, self.format, None)?;
        }
        Ok(())
    }
}

/// Particle texture bank (`map_texg` / `EffectDataTable::tex_bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexGraphicBank {
    /// Groups in slot order (`None` preserves null slots in the bank table).
    pub groups: Vec<Option<TexGraphic>>,
}

impl TexGraphicBank {
    /// Parses a [`TexGraphicBank`] from its contiguous byte slice inside a DAT data section.
    pub fn parse(raw: &[u8]) -> Result<Self, TexGraphicError> {
        let count = read_u32_at(raw, 0).ok_or(TexGraphicError::OutOfBounds)? as usize;
        if count > 0x10000 || 4 + count * 4 > raw.len() {
            return Err(TexGraphicError::OutOfBounds);
        }

        let mut groups = Vec::with_capacity(count);
        for g in 0..count {
            let group_off = read_u32_at(raw, 4 + g * 4).ok_or(TexGraphicError::OutOfBounds)? as usize;
            if group_off == 0 {
                groups.push(None);
                continue;
            }
            if group_off + 0x18 > raw.len() {
                return Err(TexGraphicError::OutOfBounds);
            }
            let image_count = read_u32_at(raw, group_off).ok_or(TexGraphicError::OutOfBounds)? as usize;
            let fmt_raw = read_u32_at(raw, group_off + 4).ok_or(TexGraphicError::OutOfBounds)?;
            let pal_fmt_raw = read_u32_at(raw, group_off + 8).ok_or(TexGraphicError::OutOfBounds)?;
            let width = u16::try_from(read_u32_at(raw, group_off + 0x0C).ok_or(TexGraphicError::OutOfBounds)?)
                .map_err(|_| TexGraphicError::OutOfBounds)?;
            let height = u16::try_from(read_u32_at(raw, group_off + 0x10).ok_or(TexGraphicError::OutOfBounds)?)
                .map_err(|_| TexGraphicError::OutOfBounds)?;
            let pal_num_u16 = u16::from_be_bytes([raw[group_off + 0x14], raw[group_off + 0x15]]);
            let pal_num = pal_num_u16 as usize;
            let palette_flags = u16::from_be_bytes([raw[group_off + 0x16], raw[group_off + 0x17]]);

            let format =
                TextureFormat::try_from(fmt_raw).map_err(|_| TexGraphicError::UnsupportedTextureFormat(fmt_raw))?;

            let image_size = format.data_size(width, height)?;
            let pal_count = match format.palette_entries() {
                None => 0,
                Some(_) if palette_flags & 1 != 0 => 1,
                Some(_) if pal_num != 0 => pal_num,
                Some(_) => image_count,
            };

            let table_end = group_off
                .checked_add(0x18)
                .and_then(|o| o.checked_add((image_count + pal_count).checked_mul(4)?))
                .ok_or(TexGraphicError::OutOfBounds)?;
            if table_end > raw.len() {
                return Err(TexGraphicError::OutOfBounds);
            }

            let mut images = Vec::with_capacity(image_count);
            for i in 0..image_count {
                let img_off = read_u32_at(raw, group_off + 0x18 + i * 4).ok_or(TexGraphicError::OutOfBounds)? as usize;
                let end = img_off.checked_add(image_size).ok_or(TexGraphicError::OutOfBounds)?;
                let slice = raw.get(img_off..end).ok_or(TexGraphicError::OutOfBounds)?;
                images.push(slice.to_vec());
            }

            let mut palettes = Vec::with_capacity(pal_count);
            if let Some(max_entries) = format.palette_entries() {
                let pal_bytes_len = max_entries * 2;
                for p in 0..pal_count {
                    let pal_off = read_u32_at(raw, group_off + 0x18 + (image_count + p) * 4)
                        .ok_or(TexGraphicError::OutOfBounds)? as usize;
                    let avail = raw.len().saturating_sub(pal_off);
                    let len = pal_bytes_len.min(avail);
                    if len == 0 {
                        return Err(TexGraphicError::OutOfBounds);
                    }
                    palettes.push(raw[pal_off..pal_off + len].to_vec());
                }
            }

            groups.push(Some(TexGraphic {
                format,
                palette_format_raw: pal_fmt_raw,
                width,
                height,
                palette_count_header: pal_num_u16,
                palette_flags,
                images,
                palettes,
            }));
        }

        Ok(Self { groups })
    }

    /// Serializes the entire [`TexGraphicBank`] back into a 32-byte-aligned byte buffer.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let count = self.groups.len();
        let header_len = align_up(4 + count * 4, 32);
        let mut out = vec![0u8; header_len];
        out[0..4].copy_from_slice(&(count as u32).to_be_bytes());

        for (g_idx, group) in self.groups.iter().enumerate() {
            let Some(group) = group else {
                continue;
            };
            let pad = align_up(out.len(), 32);
            out.resize(pad, 0);
            let group_off = out.len();
            out[4 + g_idx * 4..8 + g_idx * 4].copy_from_slice(&(group_off as u32).to_be_bytes());

            let img_count = group.images.len();
            let pal_count = group.palettes.len();
            let group_hdr_len = align_up(0x18 + (img_count + pal_count) * 4, 32);
            out.resize(group_off + group_hdr_len, 0);

            out[group_off..group_off + 4].copy_from_slice(&(img_count as u32).to_be_bytes());
            out[group_off + 4..group_off + 8].copy_from_slice(&group.format.to_gx().to_be_bytes());
            out[group_off + 8..group_off + 12].copy_from_slice(&group.palette_format_raw.to_be_bytes());
            out[group_off + 12..group_off + 16].copy_from_slice(&u32::from(group.width).to_be_bytes());
            out[group_off + 16..group_off + 20].copy_from_slice(&u32::from(group.height).to_be_bytes());
            out[group_off + 20..group_off + 22].copy_from_slice(&group.palette_count_header.to_be_bytes());
            out[group_off + 22..group_off + 24].copy_from_slice(&group.palette_flags.to_be_bytes());

            for (i, img) in group.images.iter().enumerate() {
                let p = align_up(out.len(), 32);
                out.resize(p, 0);
                let off = out.len();
                out[group_off + 0x18 + i * 4..group_off + 0x1C + i * 4].copy_from_slice(&(off as u32).to_be_bytes());
                out.extend_from_slice(img);
            }
            for (p_idx, pal) in group.palettes.iter().enumerate() {
                let p = align_up(out.len(), 32);
                out.resize(p, 0);
                let off = out.len();
                let slot = group_off + 0x18 + (img_count + p_idx) * 4;
                out[slot..slot + 4].copy_from_slice(&(off as u32).to_be_bytes());
                out.extend_from_slice(pal);
            }
        }
        let final_len = align_up(out.len(), 32);
        out.resize(final_len, 0);
        out
    }
}

const fn align_up(value: usize, align: usize) -> usize {
    (value + align - 1) & !(align - 1)
}
