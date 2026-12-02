//! Public root and external reference table entries.

use crate::raw::reader::Reader;

/// A named root or extern entry in a `.dat` archive.
///
/// Table entries are 8 bytes each:
/// - `u32 data_offset` (offset within the data section)
/// - `u32 symbol_offset` (offset within the symbol string table)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootNode {
    /// Data-relative offset from the table entry.
    ///
    /// For a public root, this is where the root object starts. For an extern
    /// entry in [`DatFile::externs`](crate::DatFile::externs), this is the
    /// first pointer-field site in the external-reference fixup chain.
    pub data_offset: u32,
    /// Symbol name (e.g. `"scene_data"`, `"map_head"`, fighter joint names).
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RootTableError {
    InvalidLayout,
    SymbolBudget,
}

/// Parses one root or extern table while bounding copied symbol bytes.
pub(crate) fn parse_root_table(
    raw: &[u8],
    table_offset: usize,
    symbol_table_offset: usize,
    count: u32,
    max_symbol_bytes: usize,
) -> Result<Vec<RootNode>, RootTableError> {
    let mut reader = Reader::new(raw);
    let mut roots = Vec::with_capacity((count as usize).min(raw.len() / 8));
    let mut symbol_bytes = 0usize;

    for i in 0..count as usize {
        let entry_offset = i
            .checked_mul(8)
            .and_then(|relative| table_offset.checked_add(relative))
            .ok_or(RootTableError::InvalidLayout)?;
        reader.seek(entry_offset);
        let data_offset = reader.read_u32().ok_or(RootTableError::InvalidLayout)?;
        let symbol_offset = reader.read_u32().ok_or(RootTableError::InvalidLayout)?;
        let symbol_offset = symbol_table_offset
            .checked_add(symbol_offset as usize)
            .ok_or(RootTableError::InvalidLayout)?;
        let name = reader
            .read_cstring_at(symbol_offset)
            .ok_or(RootTableError::InvalidLayout)?;
        symbol_bytes = symbol_bytes
            .checked_add(name.len())
            .filter(|total| *total <= max_symbol_bytes)
            .ok_or(RootTableError::SymbolBudget)?;

        roots.push(RootNode {
            data_offset,
            name: name.to_string(),
        });
    }

    Ok(roots)
}

/// Parses the external reference table (identical 8-byte record layout).
pub(crate) fn parse_extern_table(
    raw: &[u8],
    extern_table_offset: usize,
    symbol_table_offset: usize,
    count: u32,
    max_symbol_bytes: usize,
) -> Result<Vec<RootNode>, RootTableError> {
    parse_root_table(raw, extern_table_offset, symbol_table_offset, count, max_symbol_bytes)
}
