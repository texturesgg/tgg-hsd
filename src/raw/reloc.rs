use crate::raw::header::DatHeader;
use crate::raw::reader::Reader;

/// Parses the ordinary relocation table and returns the sites sorted ascending.
///
/// Each entry is a data-relative pointer-field site. The `u32` stored at that
/// site is the data-relative pointer target, including target zero.
pub(crate) fn parse_relocation_sites(raw: &[u8], header: &DatHeader) -> Option<Vec<u32>> {
    let mut reader = Reader::new(raw);
    reader.seek(header.reloc_table_offset());
    let count = header.reloc_count as usize;
    let mut sites = Vec::with_capacity(count.min(reader.remaining() / 4));
    for _ in 0..count {
        sites.push(reader.read_u32()?);
    }

    sites.sort_unstable();
    Some(sites)
}
