//! HSD `.dat` archive header (first `0x20` bytes).

use crate::raw::reader::Reader;

/// Byte offset where the data section begins.
pub const DATA_SECTION_OFFSET: usize = 0x20;

/// HSD `.dat` file header (first `0x20` bytes).
///
/// Layout:
/// - `0x00`: `file_size` (`u32`)
/// - `0x04`: `data_size` (`u32`) — size of data section (starts at `0x20`)
/// - `0x08`: `reloc_count` (`u32`)
/// - `0x0C`: `root_count` (`u32`)
/// - `0x10`: `extern_count` (`u32`)
/// - `0x14`: `version` (`[u8; 4]`, typically zeroed)
/// - `0x18..0x20`: padding
///
/// [`Self::parse`] reads the stored fields without validating them against the
/// file length. [`DatFile::parse`](crate::DatFile::parse) validates all counts
/// and extents against the input slice and resource budgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatHeader {
    /// Total file size in bytes as recorded in the header.
    pub file_size: u32,
    /// Size of the data section in bytes.
    pub data_size: u32,
    /// Number of entries in the ordinary relocation table.
    pub reloc_count: u32,
    /// Number of entries in the public root table.
    pub root_count: u32,
    /// Number of entries in the external reference table.
    pub extern_count: u32,
    /// 4-byte version tag at offset `0x14` (typically `[0; 4]`).
    pub version: [u8; 4],
}

impl DatHeader {
    /// Parses the 32-byte header from `reader`.
    pub fn parse(reader: &mut Reader<'_>) -> Option<Self> {
        let file_size = reader.read_u32()?;
        let data_size = reader.read_u32()?;
        let reloc_count = reader.read_u32()?;
        let root_count = reader.read_u32()?;
        let extern_count = reader.read_u32()?;
        let version_bytes = reader.read_bytes(4)?;
        let version = [version_bytes[0], version_bytes[1], version_bytes[2], version_bytes[3]];

        Some(Self {
            file_size,
            data_size,
            reloc_count,
            root_count,
            extern_count,
            version,
        })
    }

    /// Byte offset of the relocation table in the raw file.
    #[must_use]
    pub fn reloc_table_offset(&self) -> usize {
        DATA_SECTION_OFFSET.saturating_add(self.data_size as usize)
    }

    /// Byte offset of the public root table in the raw file.
    #[must_use]
    pub fn root_table_offset(&self) -> usize {
        self.reloc_table_offset()
            .saturating_add((self.reloc_count as usize).saturating_mul(4))
    }

    /// Byte offset of the external reference table in the raw file.
    #[must_use]
    pub fn extern_table_offset(&self) -> usize {
        self.root_table_offset()
            .saturating_add((self.root_count as usize).saturating_mul(8))
    }

    /// Byte offset of the symbol string table in the raw file.
    #[must_use]
    pub fn symbol_table_offset(&self) -> usize {
        self.extern_table_offset()
            .saturating_add((self.extern_count as usize).saturating_mul(8))
    }
}
