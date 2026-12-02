//! Fighter Animation Archive (`PlXxAJ.dat`) bank scanner and rebuilder.
//!
//! Melee stores fighter action animations in non-HSD container files (`PlFxAJ.dat`,
//! `PlMsAJ.dat`, etc.) that concatenate 32-byte-aligned mini-HSD `.dat` archives
//! (each typically containing one `*_figatree` root). This module parses, inspects,
//! updates, and rebuilds those banks without requiring external offset tables.

use thiserror::Error;

use crate::raw::reader::read_u32_at;
use crate::{DatFile, DatParseError};

/// One mini-DAT entry inside a [`FighterAjBank`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AjEntry {
    /// Primary root symbol of the embedded `.dat` (e.g. `"PlyFox5K_Share_ACTION_Wait1_figatree"`).
    pub symbol: String,
    /// Original byte offset within the `PlXxAJ.dat` bank.
    pub offset: usize,
    /// Exact embedded `.dat` byte payload.
    pub data: Vec<u8>,
}

/// Offset/size entry returned by [`FighterAjBank::to_bytes`] for updating `PlXx.dat` subaction tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AjEntryLayout {
    /// Animation root symbol.
    pub symbol: String,
    /// Byte offset in the rebuilt `PlXxAJ.dat` buffer (32-byte aligned).
    pub offset: u32,
    /// Exact `.dat` byte length.
    pub size: u32,
}

/// Error parsing a `PlXxAJ.dat` animation bank.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AjBankError {
    /// Embedded `.dat` header declared a size extending past the bank.
    #[error("embedded DAT at bank offset {offset:#x} has invalid size {size} (bank len {bank_len})")]
    InvalidEntrySize {
        /// Byte offset of the entry inside the bank.
        offset: usize,
        /// Declared file size in the entry header.
        size: usize,
        /// Total length of the bank.
        bank_len: usize,
    },
    /// Embedded `.dat` failed HSD parsing.
    #[error("failed to parse embedded DAT at bank offset {offset:#x}: {source}")]
    EmbeddedDat {
        /// Byte offset of the entry inside the bank.
        offset: usize,
        /// Underlying DAT parse error.
        #[source]
        source: DatParseError,
    },
}

/// Parsed collection of 32-byte-aligned mini-DAT animations from a `PlXxAJ.dat` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FighterAjBank {
    /// Entries in bank order.
    pub entries: Vec<AjEntry>,
}

impl FighterAjBank {
    /// Scans a `PlXxAJ.dat` byte buffer into individual embedded `.dat` entries.
    pub fn parse(raw: &[u8]) -> Result<Self, AjBankError> {
        let mut entries = Vec::new();
        let mut pos = 0usize;

        while pos + 0x20 <= raw.len() {
            let size = read_u32_at(raw, pos).unwrap_or(0) as usize;
            if size == 0 || size == 0xFFFF_FFFF {
                break;
            }
            if size < 0x20 || pos.checked_add(size).is_none_or(|end| end > raw.len()) {
                return Err(AjBankError::InvalidEntrySize {
                    offset: pos,
                    size,
                    bank_len: raw.len(),
                });
            }
            let slice = &raw[pos..pos + size];
            let dat = DatFile::parse(slice).map_err(|source| AjBankError::EmbeddedDat { offset: pos, source })?;
            let symbol = dat.roots.first().map(|r| r.name.clone()).unwrap_or_default();
            entries.push(AjEntry {
                symbol,
                offset: pos,
                data: slice.to_vec(),
            });

            pos += size;
            let rem = pos % 0x20;
            if rem != 0 {
                pos += 0x20 - rem;
            }
        }

        Ok(Self { entries })
    }

    /// Finds an animation entry by its root symbol.
    #[must_use]
    pub fn get(&self, symbol: &str) -> Option<&AjEntry> {
        self.entries.iter().find(|e| e.symbol == symbol)
    }

    /// Parses the embedded [`DatFile`] for `symbol`, if present.
    pub fn parse_dat(&self, symbol: &str) -> Option<Result<DatFile, DatParseError>> {
        self.get(symbol).map(|e| DatFile::parse(&e.data))
    }

    /// Replaces an existing animation entry by symbol, or appends it if absent.
    pub fn set(&mut self, symbol: impl Into<String>, data: Vec<u8>) {
        let symbol = symbol.into();
        if let Some(existing) = self.entries.iter_mut().find(|e| e.symbol == symbol) {
            existing.data = data;
        } else {
            self.entries.push(AjEntry {
                symbol,
                offset: 0,
                data,
            });
        }
    }

    /// Removes an animation entry by symbol. Returns `true` if removed.
    pub fn remove(&mut self, symbol: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.symbol != symbol);
        self.entries.len() != before
    }

    /// Serializes all entries back into a 32-byte-aligned `PlXxAJ.dat` buffer
    /// (padded with `0xFF`, matching Melee's `PlXxAJ.dat` convention) and returns
    /// the new `(offset, size)` layout table.
    #[must_use]
    pub fn to_bytes(&self) -> (Vec<u8>, Vec<AjEntryLayout>) {
        let mut out = Vec::new();
        let mut layout = Vec::with_capacity(self.entries.len());

        for entry in &self.entries {
            let offset = out.len() as u32;
            let size = entry.data.len() as u32;
            out.extend_from_slice(&entry.data);
            let rem = out.len() % 0x20;
            if rem != 0 {
                out.resize(out.len() + (0x20 - rem), 0xFF);
            }
            layout.push(AjEntryLayout {
                symbol: entry.symbol.clone(),
                offset,
                size,
            });
        }

        (out, layout)
    }
}
