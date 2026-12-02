//! Bounded, loss-aware parsing and mutable block-graph serialization for raw HSD `.dat` archives.

pub mod graph;
pub mod header;
pub mod reader;
mod reloc;
pub mod root;

use std::collections::HashSet;

use header::{DATA_SECTION_OFFSET, DatHeader};
use reader::{Reader, read_u32_at};
use root::RootNode;
use thiserror::Error;

const MAX_RELOCATIONS: u32 = 1_000_000;
const MAX_NAMED_ROOTS: u32 = 65_536;
const MAX_EXTERNS: u32 = 65_536;
const MAX_EXTERN_FIXUP_SITES: usize = 1_000_000;
const MAX_ROOT_SYMBOL_BYTES: usize = 1024 * 1024;
const MAX_EXTERN_SYMBOL_BYTES: usize = 1024 * 1024;

/// Parsed HSD `.dat` archive.
///
/// The data section contains all structs (joints, meshes, materials, textures, etc.).
/// Pointers within the data section are big-endian `u32` offsets relative to the start
/// of the data section, listed in `relocation_sites`.
#[derive(Debug, Clone)]
pub struct DatFile {
    /// Raw data section bytes (starts at file offset `0x20`).
    pub data: Vec<u8>,
    /// Parsed header metadata.
    pub header: DatHeader,
    /// Sorted data-relative pointer-field sites from the ordinary relocation table.
    pub relocation_sites: Vec<u32>,
    /// Named root nodes (entry points into the archive).
    pub roots: Vec<RootNode>,
    /// Named extern references. Their `data_offset` values are fixup-chain head
    /// pointer-field sites, not object starts.
    pub externs: Vec<RootNode>,
}

/// Error resolving an ordinary relocated pointer field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DatPointerError {
    /// The 4-byte pointer field lies outside the data section.
    #[error("pointer field is out of bounds")]
    FieldOutOfBounds,
    /// A nonzero word is not listed in the relocation table.
    #[error("pointer field is not relocated")]
    MissingRelocation,
    /// The relocated target offset exceeds `data.len()`.
    #[error("pointer target is out of bounds")]
    TargetOutOfBounds,
}

/// Invalid external fixup-chain structure, distinct from ordinary relocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DatExternError {
    /// A fixup chain site lies outside the data section.
    #[error("external fixup field {site:#010x} is out of bounds")]
    FieldOutOfBounds {
        /// Data-relative offset of the invalid site.
        site: u32,
    },
    /// A fixup chain visits the same site more than once.
    #[error("repeated external fixup field {site:#010x}")]
    RepeatedSite {
        /// Data-relative offset of the repeated site.
        site: u32,
    },
    /// A fixup chain site is also listed in the ordinary relocation table.
    #[error("external fixup field {site:#010x} is also ordinarily relocated")]
    RelocationOverlap {
        /// Data-relative offset of the overlapping site.
        site: u32,
    },
    /// Total fixup sites across all extern chains exceeded the parser budget.
    #[error("DAT exceeds the external fixup site budget of {limit}")]
    LimitExceeded {
        /// Maximum allowed fixup sites.
        limit: usize,
    },
}

/// Error parsing a raw `.dat` archive.
#[derive(Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DatParseError {
    /// Input is shorter than the 32-byte header.
    #[error("file too small to contain HSD header")]
    TooSmall,
    /// Header could not be decoded.
    #[error("invalid or corrupt HSD header")]
    InvalidHeader,
    /// Header `file_size` does not equal the supplied slice length.
    #[error("declared DAT file size {declared} does not match input length {actual}")]
    FileSizeMismatch {
        /// Size declared in header bytes `0x00..0x04`.
        declared: u32,
        /// Actual byte length of the input slice.
        actual: usize,
    },
    /// Header table offsets/counts exceed the file bounds or symbol strings are invalid.
    #[error("header table counts exceed the file bounds")]
    InvalidTableLayout,
    /// The ordinary relocation table contains a duplicate site.
    #[error("duplicate ordinary relocation site")]
    DuplicateRelocationSite,
    /// An ordinary relocation site or its target is invalid.
    #[error("invalid ordinary relocation: {0}")]
    InvalidRelocation(#[source] DatPointerError),
    /// A table count or symbol byte total exceeded the parser budget.
    #[error("DAT exceeds the {resource} budget of {limit}")]
    ResourceLimit {
        /// Which bounded resource exceeded its limit.
        resource: DatResource,
        /// Maximum allowed count or byte budget.
        limit: usize,
    },
}

/// Bounded resource tracked by [`DatParseError::ResourceLimit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DatResource {
    /// Entries in the ordinary relocation table.
    Relocations,
    /// Entries in the public root table.
    NamedRoots,
    /// Entries in the external reference table.
    Externs,
    /// Bytes of root names copied out of the symbol table.
    RootSymbolBytes,
    /// Bytes of extern names copied out of the symbol table.
    ExternSymbolBytes,
}

impl std::fmt::Display for DatResource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Relocations => "relocation",
            Self::NamedRoots => "named root",
            Self::Externs => "extern",
            Self::RootSymbolBytes => "root symbol byte",
            Self::ExternSymbolBytes => "extern symbol byte",
        })
    }
}

impl DatFile {
    /// Builds a `DatFile` from raw parts with no externs, sorting `relocation_sites`.
    #[must_use]
    pub fn from_parts(data: Vec<u8>, roots: Vec<RootNode>, mut relocation_sites: Vec<u32>) -> Self {
        relocation_sites.sort_unstable();
        let data_size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        Self {
            header: DatHeader {
                file_size: data_size.saturating_add(DATA_SECTION_OFFSET as u32),
                data_size,
                reloc_count: relocation_sites.len() as u32,
                root_count: roots.len() as u32,
                extern_count: 0,
                version: [0; 4],
            },
            data,
            relocation_sites,
            roots,
            externs: Vec::new(),
        }
    }

    /// Parses a `.dat` archive from raw bytes.
    ///
    /// The declared `file_size` must match `raw.len()`.
    pub fn parse(raw: &[u8]) -> Result<Self, DatParseError> {
        if raw.len() < DATA_SECTION_OFFSET {
            return Err(DatParseError::TooSmall);
        }

        let mut reader = Reader::new(raw);
        let header = DatHeader::parse(&mut reader).ok_or(DatParseError::InvalidHeader)?;
        if header.file_size as usize != raw.len() {
            return Err(DatParseError::FileSizeMismatch {
                declared: header.file_size,
                actual: raw.len(),
            });
        }
        for (resource, count, limit) in [
            (DatResource::Relocations, header.reloc_count, MAX_RELOCATIONS),
            (DatResource::NamedRoots, header.root_count, MAX_NAMED_ROOTS),
            (DatResource::Externs, header.extern_count, MAX_EXTERNS),
        ] {
            if count > limit {
                return Err(DatParseError::ResourceLimit {
                    resource,
                    limit: limit as usize,
                });
            }
        }

        let data_end = (DATA_SECTION_OFFSET as u64)
            .checked_add(header.data_size as u64)
            .ok_or(DatParseError::InvalidTableLayout)?;
        let reloc_end = data_end
            .checked_add((header.reloc_count as u64).saturating_mul(4))
            .ok_or(DatParseError::InvalidTableLayout)?;
        let root_end = reloc_end
            .checked_add((header.root_count as u64).saturating_mul(8))
            .ok_or(DatParseError::InvalidTableLayout)?;
        let tables_end = root_end
            .checked_add((header.extern_count as u64).saturating_mul(8))
            .ok_or(DatParseError::InvalidTableLayout)?;
        if tables_end > raw.len() as u64 {
            return Err(DatParseError::InvalidTableLayout);
        }

        let data = raw[DATA_SECTION_OFFSET..DATA_SECTION_OFFSET + header.data_size as usize].to_vec();

        let relocation_sites = reloc::parse_relocation_sites(raw, &header).ok_or(DatParseError::InvalidTableLayout)?;
        if relocation_sites.windows(2).any(|sites| sites[0] == sites[1]) {
            return Err(DatParseError::DuplicateRelocationSite);
        }
        for &site in &relocation_sites {
            let target = read_u32_at(&data, site as usize)
                .ok_or(DatPointerError::FieldOutOfBounds)
                .map_err(DatParseError::InvalidRelocation)?;
            if target as usize > data.len() {
                return Err(DatParseError::InvalidRelocation(DatPointerError::TargetOutOfBounds));
            }
        }

        let roots = root::parse_root_table(
            raw,
            header.root_table_offset(),
            header.symbol_table_offset(),
            header.root_count,
            MAX_ROOT_SYMBOL_BYTES,
        )
        .map_err(|error| match error {
            root::RootTableError::InvalidLayout => DatParseError::InvalidTableLayout,
            root::RootTableError::SymbolBudget => DatParseError::ResourceLimit {
                resource: DatResource::RootSymbolBytes,
                limit: MAX_ROOT_SYMBOL_BYTES,
            },
        })?;

        let externs = root::parse_extern_table(
            raw,
            header.extern_table_offset(),
            header.symbol_table_offset(),
            header.extern_count,
            MAX_EXTERN_SYMBOL_BYTES,
        )
        .map_err(|error| match error {
            root::RootTableError::InvalidLayout => DatParseError::InvalidTableLayout,
            root::RootTableError::SymbolBudget => DatParseError::ResourceLimit {
                resource: DatResource::ExternSymbolBytes,
                limit: MAX_EXTERN_SYMBOL_BYTES,
            },
        })?;

        Ok(Self {
            data,
            header,
            relocation_sites,
            roots,
            externs,
        })
    }

    /// Reads a big-endian `u32` from the data section at `offset`.
    #[must_use]
    pub fn read_u32(&self, offset: u32) -> Option<u32> {
        read_u32_at(&self.data, offset as usize)
    }

    /// Resolves an ordinary nullable pointer field from the data section.
    pub fn resolve_pointer(&self, offset: u32) -> Result<Option<u32>, DatPointerError> {
        let value = self.read_u32(offset).ok_or(DatPointerError::FieldOutOfBounds)?;
        if self.relocation_sites.binary_search(&offset).is_err() {
            return if value == 0 {
                Ok(None)
            } else {
                Err(DatPointerError::MissingRelocation)
            };
        }
        if value as usize > self.data.len() {
            return Err(DatPointerError::TargetOutOfBounds);
        }
        Ok(Some(value))
    }

    /// Resolves a required ordinary relocated pointer field.
    pub fn resolve_required_pointer(&self, offset: u32) -> Result<u32, DatPointerError> {
        self.resolve_pointer(offset)?.ok_or(DatPointerError::MissingRelocation)
    }

    /// Walks all declared external fixup chains and returns every site offset.
    pub fn external_fixup_sites(&self) -> Result<HashSet<u32>, DatExternError> {
        let mut sites = HashSet::new();
        for external in &self.externs {
            let mut site = external.data_offset;
            while site != u32::MAX {
                let next = self.read_u32(site).ok_or(DatExternError::FieldOutOfBounds { site })?;
                if self.relocation_sites.binary_search(&site).is_ok() {
                    return Err(DatExternError::RelocationOverlap { site });
                }
                if sites.len() >= MAX_EXTERN_FIXUP_SITES && !sites.contains(&site) {
                    return Err(DatExternError::LimitExceeded {
                        limit: MAX_EXTERN_FIXUP_SITES,
                    });
                }
                if !sites.insert(site) {
                    return Err(DatExternError::RepeatedSite { site });
                }
                site = next;
            }
        }
        Ok(sites)
    }

    /// Reads a big-endian `f32` from the data section at `offset`.
    #[must_use]
    pub fn read_f32(&self, offset: u32) -> Option<f32> {
        reader::read_f32_at(&self.data, offset as usize)
    }

    /// Reads a big-endian `u16` from the data section at `offset`.
    #[must_use]
    pub fn read_u16(&self, offset: u32) -> Option<u16> {
        reader::read_u16_at(&self.data, offset as usize)
    }

    /// Reads a `u8` from the data section at `offset`.
    #[must_use]
    pub fn read_u8(&self, offset: u32) -> Option<u8> {
        self.data.get(offset as usize).copied()
    }

    /// Returns a subslice of the data section.
    #[must_use]
    pub fn data_slice(&self, offset: u32, len: usize) -> Option<&[u8]> {
        let start = offset as usize;
        let end = start.checked_add(len)?;
        self.data.get(start..end)
    }
}

impl std::fmt::Display for DatFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "=== HSD .dat File ===")?;
        writeln!(f, "  File size:    {} bytes", self.header.file_size)?;
        writeln!(f, "  Data size:    {} bytes", self.header.data_size)?;
        writeln!(f, "  Reloc count:  {}", self.header.reloc_count)?;
        writeln!(f, "  Root count:   {}", self.header.root_count)?;
        writeln!(f, "  Extern count: {}", self.header.extern_count)?;
        writeln!(f, "  Roots:")?;
        for root in &self.roots {
            writeln!(f, "    0x{:08X}: {}", root.data_offset, root.name)?;
        }
        Ok(())
    }
}
