//! GX texture decoding for images stored in a [`DatFile`], delegating to [`gx_texture`].

use thiserror::Error;

use crate::DatFile;
use crate::hsd::tobj::{ImageDesc, TlutDesc};
pub use gx_texture::{DecodeError, PaletteFormat, TextureFormat, UnsupportedPaletteFormat, UnsupportedTextureFormat};

/// Error decoding a texture or palette stored in a [`DatFile`].
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextureReadError {
    /// Unrecognized `GXTexFmt` value.
    #[error(transparent)]
    Format(#[from] UnsupportedTextureFormat),
    /// Unrecognized `GXTlutFmt` value.
    #[error(transparent)]
    PaletteFormat(#[from] UnsupportedPaletteFormat),
    /// The `ImageDesc` has a null `data_ptr`.
    #[error("the image descriptor has no texel data")]
    NoImageData,
    /// The texel buffer runs past the end of the archive's data section.
    #[error("the texel data at {offset:#x} runs past the data section")]
    ImageOutOfBounds {
        /// Data-section offset of the texel buffer.
        offset: u32,
    },
    /// The `TlutDesc` has a null `data_ptr`.
    #[error("the palette descriptor has no color data")]
    NoPaletteData,
    /// The palette buffer runs past the end of the archive's data section.
    #[error("the palette data at {offset:#x} runs past the data section")]
    PaletteOutOfBounds {
        /// Data-section offset of the palette buffer.
        offset: u32,
    },
    /// Error returned by [`gx_texture`].
    #[error(transparent)]
    Decode(#[from] DecodeError),
}

/// Decodes an [`ImageDesc`] (and optional [`TlutDesc`] for paletted formats) to row-major RGBA8.
pub fn decode_image(dat: &DatFile, image: &ImageDesc, tlut: Option<&TlutDesc>) -> Result<Vec<u8>, TextureReadError> {
    let data_ptr = image.data_ptr.ok_or(TextureReadError::NoImageData)?;
    let format = TextureFormat::try_from(image.format)?;
    decode_texture(dat, data_ptr, image.width, image.height, format, tlut)
}

/// Decodes the image at `data_ptr` in `dat` to row-major RGBA8 (`width * height * 4` bytes).
pub fn decode_texture(
    dat: &DatFile,
    data_ptr: u32,
    width: u16,
    height: u16,
    format: TextureFormat,
    tlut: Option<&TlutDesc>,
) -> Result<Vec<u8>, TextureReadError> {
    let size = format.data_size(width, height).map_err(DecodeError::from)?;
    let raw = dat
        .data_slice(data_ptr, size)
        .ok_or(TextureReadError::ImageOutOfBounds { offset: data_ptr })?;
    let palette = match format.palette_entries() {
        Some(_) => {
            let tlut = tlut.ok_or(DecodeError::MissingPalette(format))?;
            Some(decode_palette(dat, tlut)?)
        }
        None => None,
    };
    Ok(gx_texture::decode(raw, width, height, format, palette.as_deref())?)
}

/// Decodes a [`TlutDesc`]'s palette entries to RGBA8.
pub fn decode_palette(dat: &DatFile, tlut: &TlutDesc) -> Result<Vec<[u8; 4]>, TextureReadError> {
    let format = PaletteFormat::try_from(tlut.format)?;
    let offset = tlut.data_ptr.ok_or(TextureReadError::NoPaletteData)?;
    let raw = dat
        .data_slice(offset, usize::from(tlut.color_count) * 2)
        .ok_or(TextureReadError::PaletteOutOfBounds { offset })?;
    Ok(gx_texture::decode_palette(raw, format, tlut.color_count)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dat(data: Vec<u8>) -> DatFile {
        DatFile::from_parts(data, Vec::new(), Vec::new())
    }

    #[test]
    fn decodability_matches_decoder_input_boundaries() {
        let valid = dat(vec![0; 32]);
        assert!(decode_texture(&valid, 0, 8, 8, TextureFormat::I4, None).is_ok());

        let truncated = dat(vec![0; 31]);
        assert_eq!(
            decode_texture(&truncated, 0, 8, 8, TextureFormat::I4, None),
            Err(TextureReadError::ImageOutOfBounds { offset: 0 })
        );

        let missing_palette = dat(vec![0; 32]);
        assert_eq!(
            decode_texture(&missing_palette, 0, 8, 8, TextureFormat::Ci4, None),
            Err(TextureReadError::Decode(DecodeError::MissingPalette(
                TextureFormat::Ci4
            )))
        );
    }
}
