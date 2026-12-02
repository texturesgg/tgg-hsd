//! Mutable HSD `.dat` block graph and deterministic relocator.
//!
//! [`BlockGraph`] splits a [`DatFile`]'s data section into blocks at every
//! ordinary relocation target and public root offset, preserving:
//! - untouched and opaque structs byte-for-byte,
//! - first-class external fixup chains separate from ordinary relocations,
//! - orphan blocks (never silently dropped),
//! - per-block alignment and contiguous-layout pinning.

use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::raw::header::DATA_SECTION_OFFSET;
use crate::raw::reader::read_u32_at;
use crate::raw::{DatExternError, DatFile};

/// Index of a [`Block`] within a [`BlockGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub usize);

/// An ordinary relocated pointer field inside a [`Block`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reloc {
    /// Byte offset of the 4-byte pointer field within the owning block.
    pub offset: u32,
    /// Target block.
    pub target: BlockId,
    /// Byte offset within the target block (usually `0`).
    pub target_offset: u32,
}

/// A 4-byte pointer-field site inside a [`Block`], used by external fixup chains.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockSite {
    /// Owning block.
    pub block: BlockId,
    /// Byte offset of the 4-byte pointer field within `block`.
    pub offset: u32,
}

/// A named external symbol and the ordered list of sites in its fixup chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternSymbol {
    /// Symbol name in the archive's string table.
    pub name: String,
    /// Ordered pointer-field sites linked by the intrusive fixup chain.
    pub sites: Vec<BlockSite>,
}

/// A named public root pointing to a block and byte offset within it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootEntry {
    /// Symbol name in the archive's string table.
    pub name: String,
    /// Target block.
    pub block: BlockId,
    /// Byte offset within `block` (usually `0`).
    pub offset: u32,
}

/// One contiguous byte slice in a [`BlockGraph`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Raw payload bytes.
    pub bytes: Vec<u8>,
    /// Required byte alignment when laid out (power of two; `0` or `1` means unaligned).
    pub align: u32,
    /// When `true`, the serializer places this block immediately after the previous
    /// block with no alignment padding (for trailing arrays / `HSD_ShapeSetDesc`).
    pub pin_to_prev: bool,
    /// Ordinary relocated pointer fields inside `bytes`.
    pub relocs: Vec<Reloc>,
    /// Original data-section offset when imported via [`BlockGraph::from_dat`], or `None` for newly added blocks.
    pub original_offset: Option<u32>,
    /// Original byte length when imported via [`BlockGraph::from_dat`], preserved across
    /// in-place mutations so [`BlockGraph::locate_original_offset`] never shadows later blocks.
    pub original_len: u32,
}

impl Block {
    /// Creates a new block with the given bytes and alignment.
    #[must_use]
    pub fn new(bytes: Vec<u8>, align: u32) -> Self {
        Self {
            bytes,
            align,
            pin_to_prev: false,
            relocs: Vec::new(),
            original_offset: None,
            original_len: 0,
        }
    }

    /// Sets or replaces the ordinary relocation at `offset` within this block.
    pub fn set_reloc(&mut self, offset: u32, target: BlockId, target_offset: u32) {
        if let Some(existing) = self.relocs.iter_mut().find(|r| r.offset == offset) {
            existing.target = target;
            existing.target_offset = target_offset;
        } else {
            self.relocs.push(Reloc {
                offset,
                target,
                target_offset,
            });
        }
    }

    /// Returns the ordinary relocation at `offset`, if present.
    #[must_use]
    pub fn reloc_at(&self, offset: u32) -> Option<Reloc> {
        self.relocs.iter().copied().find(|r| r.offset == offset)
    }

    /// Removes the ordinary relocation at `offset` and zeroes the 4-byte slot if in bounds.
    /// Returns `true` if a relocation was removed.
    pub fn clear_reloc(&mut self, offset: u32) -> bool {
        let before = self.relocs.len();
        self.relocs.retain(|r| r.offset != offset);
        if self.relocs.len() != before {
            if let Some(slot) = self.bytes.get_mut(offset as usize..offset as usize + 4) {
                slot.fill(0);
            }
            true
        } else {
            false
        }
    }

    /// Reads one `u8` at `offset`.
    #[must_use]
    pub fn read_u8(&self, offset: usize) -> Option<u8> {
        self.bytes.get(offset).copied()
    }

    /// Reads a big-endian `u16` at `offset`.
    #[must_use]
    pub fn read_u16(&self, offset: usize) -> Option<u16> {
        let b = self.bytes.get(offset..offset.checked_add(2)?)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    /// Reads a big-endian `u32` at `offset`.
    #[must_use]
    pub fn read_u32(&self, offset: usize) -> Option<u32> {
        read_u32_at(&self.bytes, offset)
    }

    /// Reads a big-endian `f32` at `offset`.
    #[must_use]
    pub fn read_f32(&self, offset: usize) -> Option<f32> {
        let b = self.bytes.get(offset..offset.checked_add(4)?)?;
        Some(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Writes one `u8` at `offset`, returning `false` if out of bounds.
    pub fn write_u8(&mut self, offset: usize, value: u8) -> bool {
        let Some(slot) = self.bytes.get_mut(offset) else {
            return false;
        };
        *slot = value;
        true
    }

    /// Writes a big-endian `u16` at `offset`, returning `false` if out of bounds.
    pub fn write_u16(&mut self, offset: usize, value: u16) -> bool {
        let Some(end) = offset.checked_add(2) else {
            return false;
        };
        let Some(slot) = self.bytes.get_mut(offset..end) else {
            return false;
        };
        slot.copy_from_slice(&value.to_be_bytes());
        true
    }

    /// Writes a big-endian `u32` at `offset`, returning `false` if out of bounds.
    pub fn write_u32(&mut self, offset: usize, value: u32) -> bool {
        let Some(end) = offset.checked_add(4) else {
            return false;
        };
        let Some(slot) = self.bytes.get_mut(offset..end) else {
            return false;
        };
        slot.copy_from_slice(&value.to_be_bytes());
        true
    }

    /// Writes a big-endian `f32` at `offset`, returning `false` if out of bounds.
    pub fn write_f32(&mut self, offset: usize, value: f32) -> bool {
        self.write_u32(offset, value.to_bits())
    }
}

/// Error serializing a [`BlockGraph`] back into a `.dat` byte stream.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum SerializeError {
    /// A block's `align` is not a power of two (and not `0`).
    #[error("block {block:?} has non-power-of-two alignment {align}")]
    InvalidAlignment {
        /// Offending block.
        block: BlockId,
        /// Invalid alignment value.
        align: u32,
    },
    /// A relocation, root, or extern references a `BlockId` that does not exist.
    #[error("invalid block reference {block:?}")]
    InvalidBlock {
        /// Missing block ID.
        block: BlockId,
    },
    /// A 4-byte relocation or extern site does not fit inside its block.
    #[error("pointer site at offset {offset:#x} in block {block:?} is out of bounds (len {len:#x})")]
    SiteOutOfBounds {
        /// Owning block.
        block: BlockId,
        /// Byte offset of the 4-byte site.
        offset: u32,
        /// Byte length of the block.
        len: usize,
    },
    /// A relocation target or root offset exceeds its target block's length.
    #[error("target offset {offset:#x} in block {block:?} exceeds block length {len:#x}")]
    TargetOutOfBounds {
        /// Target block.
        block: BlockId,
        /// Byte offset within the target block.
        offset: u32,
        /// Byte length of the target block.
        len: usize,
    },
    /// Two ordinary relocations target the exact same data-section byte offset.
    #[error("duplicate ordinary relocation site at data offset {site:#010x}")]
    DuplicateRelocSite {
        /// Conflicting data-relative offset.
        site: u32,
    },
    /// An external fixup site overlaps an ordinary relocation site or another extern site.
    #[error("external fixup site at data offset {site:#010x} overlaps an existing relocation or extern site")]
    ExternSiteConflict {
        /// Conflicting data-relative offset.
        site: u32,
    },
    /// A root or extern symbol name contains an interior NUL byte.
    #[error("symbol name {name:?} contains an interior NUL byte")]
    InteriorNulSymbol {
        /// Invalid symbol name.
        name: String,
    },
    /// Output size exceeds the 32-bit HSD `.dat` header limit.
    #[error("serialized archive exceeds 32-bit HSD file size limit")]
    SizeOverflow,
}

/// Mutable representation of an HSD `.dat` archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockGraph {
    /// Ordered blocks forming the data section.
    pub blocks: Vec<Block>,
    /// Public roots exported by the archive.
    pub roots: Vec<RootEntry>,
    /// External symbol fixup chains.
    pub externs: Vec<ExternSymbol>,
    /// 4-byte version tag preserved in header bytes `0x14..0x18`.
    pub version: [u8; 4],
}

impl BlockGraph {
    /// Creates an empty `BlockGraph`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Splits a parsed [`DatFile`] losslessly into a mutable [`BlockGraph`].
    ///
    /// Every ordinary relocation target and every in-bounds public root starts a
    /// block boundary. Untouched blocks keep `align = 1` so serializing an
    /// unmodified graph reproduces every data offset, relocation, root, and
    /// extern chain identically.
    pub fn from_dat(dat: &DatFile) -> Result<Self, DatExternError> {
        let data_len = dat.data.len();

        let mut split_points: Vec<usize> = Vec::with_capacity(dat.relocation_sites.len() + dat.roots.len() + 2);
        split_points.push(0);
        split_points.push(data_len);

        let mut needs_eof_block = false;
        for &site in &dat.relocation_sites {
            if let Some(target) = read_u32_at(&dat.data, site as usize) {
                let target_usize = target as usize;
                if target_usize < data_len {
                    split_points.push(target_usize);
                } else if target_usize == data_len {
                    needs_eof_block = true;
                }
            }
        }
        for root in &dat.roots {
            let offset = root.data_offset as usize;
            if offset < data_len {
                split_points.push(offset);
            } else if offset == data_len {
                needs_eof_block = true;
            }
        }

        split_points.sort_unstable();
        split_points.dedup();

        // Build contiguous non-empty blocks covering 0..data_len.
        let mut block_starts: Vec<usize> = Vec::with_capacity(split_points.len());
        let mut blocks: Vec<Block> = Vec::with_capacity(split_points.len());
        for window in split_points.windows(2) {
            let start = window[0];
            let end = window[1];
            block_starts.push(start);
            let mut block = Block::new(dat.data[start..end].to_vec(), 1);
            block.original_offset = u32::try_from(start).ok();
            block.original_len = u32::try_from(end - start).unwrap_or(u32::MAX);
            blocks.push(block);
        }

        // If any root or relocation targets `data_len` (one-past-end) or `data_len == 0`
        // with a reference to 0, append a 0-length sentinel block at `data_len`.
        if needs_eof_block {
            block_starts.push(data_len);
            let mut block = Block::new(Vec::new(), 1);
            block.original_offset = u32::try_from(data_len).ok();
            block.original_len = 0;
            blocks.push(block);
        }

        let locate_exact = |offset: usize| -> Option<(BlockId, u32)> {
            match block_starts.binary_search(&offset) {
                Ok(idx) => Some((BlockId(idx), 0)),
                Err(idx) if idx > 0 => {
                    let prev = idx - 1;
                    let rel = offset - block_starts[prev];
                    Some((BlockId(prev), rel as u32))
                }
                Err(_) => None,
            }
        };

        // Attach ordinary relocations to their owning blocks.
        for &site in &dat.relocation_sites {
            let site_usize = site as usize;
            let Some((owner, rel_offset)) = locate_exact(site_usize) else {
                continue;
            };
            let Some(target) = read_u32_at(&dat.data, site_usize) else {
                continue;
            };
            let Some((target_block, target_offset)) = locate_exact(target as usize) else {
                continue;
            };
            blocks[owner.0].relocs.push(Reloc {
                offset: rel_offset,
                target: target_block,
                target_offset,
            });
        }

        // Build roots.
        let mut roots = Vec::with_capacity(dat.roots.len());
        for root in &dat.roots {
            if let Some((block, offset)) = locate_exact(root.data_offset as usize) {
                roots.push(RootEntry {
                    name: root.name.clone(),
                    block,
                    offset,
                });
            }
        }

        // Walk and validate external fixup chains into first-class ExternSymbol entries.
        let mut seen_extern_sites = HashSet::new();
        let mut externs = Vec::with_capacity(dat.externs.len());
        for ext in &dat.externs {
            let mut sites = Vec::new();
            let mut site = ext.data_offset;
            while site != u32::MAX {
                let next = dat.read_u32(site).ok_or(DatExternError::FieldOutOfBounds { site })?;
                if dat.relocation_sites.binary_search(&site).is_ok() {
                    return Err(DatExternError::RelocationOverlap { site });
                }
                if !seen_extern_sites.insert(site) {
                    return Err(DatExternError::RepeatedSite { site });
                }
                let (block, offset) = locate_exact(site as usize).ok_or(DatExternError::FieldOutOfBounds { site })?;
                sites.push(BlockSite { block, offset });
                site = next;
            }
            externs.push(ExternSymbol {
                name: ext.name.clone(),
                sites,
            });
        }

        Ok(Self {
            blocks,
            roots,
            externs,
            version: dat.header.version,
        })
    }

    /// Appends a new 4-byte-aligned block and returns its [`BlockId`].
    pub fn add_block(&mut self, bytes: Vec<u8>) -> BlockId {
        self.add_aligned_block(bytes, 4)
    }

    /// Appends a new block with explicit alignment (e.g. `32` for GX buffers) and returns its [`BlockId`].
    pub fn add_aligned_block(&mut self, bytes: Vec<u8>, align: u32) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(Block::new(bytes, align));
        id
    }

    /// Returns a shared reference to `id`, if it exists.
    #[must_use]
    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.get(id.0)
    }

    /// Returns a mutable reference to `id`, if it exists.
    #[must_use]
    pub fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.blocks.get_mut(id.0)
    }

    /// Removes any ordinary relocation at `(block, offset)` and zeroes its 4-byte slot.
    /// Returns `true` if a relocation was removed.
    pub fn clear_reloc(&mut self, block: BlockId, offset: u32) -> bool {
        self.blocks.get_mut(block.0).is_some_and(|b| b.clear_reloc(offset))
    }

    /// Sets or clears the `pin_to_prev` contiguous-layout flag on `block`.
    /// Returns `true` if `block` exists.
    pub fn set_pin_to_prev(&mut self, block: BlockId, pinned: bool) -> bool {
        let Some(blk) = self.blocks.get_mut(block.0) else {
            return false;
        };
        blk.pin_to_prev = pinned;
        true
    }

    /// Finds the `(BlockId, offset_in_block)` corresponding to an original data-section
    /// offset from the [`DatFile`] this graph was imported from.
    #[must_use]
    pub fn locate_original_offset(&self, data_offset: u32) -> Option<(BlockId, u32)> {
        for (idx, block) in self.blocks.iter().enumerate() {
            let Some(start) = block.original_offset else {
                continue;
            };
            let end = start.saturating_add(block.original_len);
            if data_offset >= start && (data_offset < end || (data_offset == start && block.original_len == 0)) {
                return Some((BlockId(idx), data_offset - start));
            }
        }
        None
    }

    /// Looks up a public root by symbol name.
    #[must_use]
    pub fn root(&self, name: &str) -> Option<&RootEntry> {
        self.roots.iter().find(|r| r.name == name)
    }

    /// Inserts or replaces a public root symbol pointing to `(block, offset)`.
    pub fn set_root(&mut self, name: impl Into<String>, block: BlockId, offset: u32) {
        let name = name.into();
        if let Some(existing) = self.roots.iter_mut().find(|r| r.name == name) {
            existing.block = block;
            existing.offset = offset;
        } else {
            self.roots.push(RootEntry { name, block, offset });
        }
    }

    /// Removes all public roots named `name`, returning `true` if any were removed.
    pub fn remove_root(&mut self, name: &str) -> bool {
        let before = self.roots.len();
        self.roots.retain(|r| r.name != name);
        self.roots.len() != before
    }

    /// Returns every `(owner_block, field_offset)` holding an ordinary relocation into `target`.
    #[must_use]
    pub fn blocks_referencing(&self, target: BlockId) -> Vec<(BlockId, u32)> {
        let mut refs = Vec::new();
        for (idx, block) in self.blocks.iter().enumerate() {
            for reloc in &block.relocs {
                if reloc.target == target {
                    refs.push((BlockId(idx), reloc.offset));
                }
            }
        }
        refs
    }

    /// Returns `true` if `target` is an unpinned pure-data leaf block whose only
    /// references across the graph are ordinary relocations at `allowed_sites`
    /// (with `target_offset == 0`), with no public roots or external fixup sites
    /// pointing to it and no outgoing relocations of its own.
    #[must_use]
    pub fn is_exclusively_owned_leaf(&self, target: BlockId, allowed_sites: &[(BlockId, u32)]) -> bool {
        let Some(block) = self.blocks.get(target.0) else {
            return false;
        };
        if !block.relocs.is_empty() || block.pin_to_prev {
            return false;
        }
        if self.blocks.get(target.0 + 1).is_some_and(|next| next.pin_to_prev) {
            return false;
        }
        if self.roots.iter().any(|root| root.block == target) {
            return false;
        }
        if self
            .externs
            .iter()
            .any(|ext| ext.sites.iter().any(|site| site.block == target))
        {
            return false;
        }
        for (idx, owner) in self.blocks.iter().enumerate() {
            for reloc in &owner.relocs {
                if reloc.target == target
                    && (reloc.target_offset != 0 || !allowed_sites.contains(&(BlockId(idx), reloc.offset)))
                {
                    return false;
                }
            }
        }
        true
    }

    /// Explicitly removes blocks unreachable from any public root or external fixup site,
    /// returning the number of blocks removed.
    ///
    /// Contiguous `pin_to_prev` chains are treated as atomic groups: if any block in a
    /// pinned chain is reachable, the entire chain is retained.
    ///
    /// Note: fighter subaction scripts and un-relocated offset tables can reference blocks
    /// without ordinary relocations; only call this on archives where all live references
    /// are represented by roots, externs, and ordinary relocations.
    pub fn gc_unreachable(&mut self) -> usize {
        let n = self.blocks.len();
        if n == 0 {
            return 0;
        }

        let mut alive = vec![false; n];
        let mut stack = Vec::new();

        let mark = |idx: usize, alive: &mut [bool], stack: &mut Vec<usize>, blocks: &[Block]| {
            if idx >= blocks.len() || alive[idx] {
                return;
            }
            // Walk back to the start of any pin_to_prev chain, then mark the whole chain.
            let mut start = idx;
            while start > 0 && blocks[start].pin_to_prev {
                start -= 1;
            }
            let mut cur = start;
            loop {
                if !alive[cur] {
                    alive[cur] = true;
                    stack.push(cur);
                }
                if cur + 1 < blocks.len() && blocks[cur + 1].pin_to_prev {
                    cur += 1;
                } else {
                    break;
                }
            }
        };

        for root in &self.roots {
            mark(root.block.0, &mut alive, &mut stack, &self.blocks);
        }
        for ext in &self.externs {
            for site in &ext.sites {
                mark(site.block.0, &mut alive, &mut stack, &self.blocks);
            }
        }

        while let Some(idx) = stack.pop() {
            for reloc in &self.blocks[idx].relocs {
                mark(reloc.target.0, &mut alive, &mut stack, &self.blocks);
            }
        }

        let mut remap: Vec<Option<BlockId>> = vec![None; n];
        let mut new_blocks = Vec::with_capacity(n);
        for (old_idx, block) in self.blocks.drain(..).enumerate() {
            if alive[old_idx] {
                remap[old_idx] = Some(BlockId(new_blocks.len()));
                new_blocks.push(block);
            }
        }

        let removed = n - new_blocks.len();
        for block in &mut new_blocks {
            for reloc in &mut block.relocs {
                if let Some(mapped) = remap.get(reloc.target.0).and_then(|m| *m) {
                    reloc.target = mapped;
                }
            }
        }
        for root in &mut self.roots {
            if let Some(mapped) = remap.get(root.block.0).and_then(|m| *m) {
                root.block = mapped;
            }
        }
        for ext in &mut self.externs {
            for site in &mut ext.sites {
                if let Some(mapped) = remap.get(site.block.0).and_then(|m| *m) {
                    site.block = mapped;
                }
            }
        }

        self.blocks = new_blocks;
        removed
    }

    /// Explicitly deduplicates identical newly added pure-data leaf blocks using exact
    /// byte equality (never lossy hashing), rewriting all relocations to the canonical
    /// block and removing duplicate blocks. Returns the number of blocks removed.
    ///
    /// Never merges or modifies blocks that:
    /// - originated from [`BlockGraph::from_dat`] (`original_offset.is_some()`), because
    ///   original archives may contain contiguous C arrays or un-relocated interior tables
    ///   (such as stage `map_head` tables) whose layout must remain intact,
    /// - are not referenced by any ordinary relocation,
    /// - contain any ordinary relocations,
    /// - are referenced by a public root or external fixup site,
    /// - participate in a `pin_to_prev` chain, or
    /// - are empty.
    pub fn deduplicate_buffers(&mut self) -> usize {
        let n = self.blocks.len();
        if n == 0 {
            return 0;
        }

        let mut protected = vec![false; n];
        let mut referenced = vec![false; n];
        for block in &self.blocks {
            for reloc in &block.relocs {
                if reloc.target.0 < n {
                    referenced[reloc.target.0] = true;
                }
            }
        }
        for root in &self.roots {
            if root.block.0 < n {
                protected[root.block.0] = true;
            }
        }
        for ext in &self.externs {
            for site in &ext.sites {
                if site.block.0 < n {
                    protected[site.block.0] = true;
                }
            }
        }
        for (idx, block) in self.blocks.iter().enumerate() {
            if block.pin_to_prev {
                protected[idx] = true;
                if idx > 0 {
                    protected[idx - 1] = true;
                }
            }
        }

        let mut canonical_by_bytes: HashMap<Vec<u8>, usize> = HashMap::new();
        let mut redirect: Vec<usize> = (0..n).collect();
        let mut any_merged = false;

        for idx in 0..n {
            if protected[idx]
                || self.blocks[idx].original_offset.is_some()
                || !referenced[idx]
                || !self.blocks[idx].relocs.is_empty()
                || self.blocks[idx].bytes.is_empty()
            {
                continue;
            }
            if let Some(&canon) = canonical_by_bytes.get(&self.blocks[idx].bytes) {
                // Keep the stricter alignment on the canonical block.
                self.blocks[canon].align = self.blocks[canon].align.max(self.blocks[idx].align);
                redirect[idx] = canon;
                any_merged = true;
            } else {
                canonical_by_bytes.insert(self.blocks[idx].bytes.clone(), idx);
            }
        }

        if !any_merged {
            return 0;
        }

        for block in &mut self.blocks {
            for reloc in &mut block.relocs {
                if reloc.target.0 < n {
                    reloc.target = BlockId(redirect[reloc.target.0]);
                }
            }
        }

        let mut remap: Vec<Option<BlockId>> = vec![None; n];
        let mut new_blocks = Vec::with_capacity(n);
        for (old_idx, block) in self.blocks.drain(..).enumerate() {
            if redirect[old_idx] == old_idx {
                remap[old_idx] = Some(BlockId(new_blocks.len()));
                new_blocks.push(block);
            }
        }

        let removed = n - new_blocks.len();
        for block in &mut new_blocks {
            for reloc in &mut block.relocs {
                if let Some(mapped) = remap.get(reloc.target.0).and_then(|m| *m) {
                    reloc.target = mapped;
                }
            }
        }
        for root in &mut self.roots {
            if let Some(mapped) = remap.get(root.block.0).and_then(|m| *m) {
                root.block = mapped;
            }
        }
        for ext in &mut self.externs {
            for site in &mut ext.sites {
                if let Some(mapped) = remap.get(site.block.0).and_then(|m| *m) {
                    site.block = mapped;
                }
            }
        }

        self.blocks = new_blocks;
        removed
    }

    /// Serializes the graph into a complete HSD `.dat` byte vector.
    pub fn to_bytes(&self) -> Result<Vec<u8>, SerializeError> {
        // 1. Lay out blocks and compute their data-section offsets.
        let mut data = Vec::new();
        let mut block_offsets = Vec::with_capacity(self.blocks.len());

        for (idx, block) in self.blocks.iter().enumerate() {
            let id = BlockId(idx);
            let align = if block.align == 0 { 1 } else { block.align };
            if !align.is_power_of_two() {
                return Err(SerializeError::InvalidAlignment {
                    block: id,
                    align: block.align,
                });
            }
            if !block.pin_to_prev && align > 1 {
                let align_usize = align as usize;
                let rem = data.len() % align_usize;
                if rem != 0 {
                    data.resize(data.len() + (align_usize - rem), 0);
                }
            }
            let start = u32::try_from(data.len()).map_err(|_| SerializeError::SizeOverflow)?;
            block_offsets.push(start);
            data.extend_from_slice(&block.bytes);
        }
        let data_size = u32::try_from(data.len()).map_err(|_| SerializeError::SizeOverflow)?;

        // 2. Patch ordinary relocations and collect sorted relocation sites.
        let mut reloc_sites: Vec<u32> = Vec::new();
        for (idx, block) in self.blocks.iter().enumerate() {
            let owner = BlockId(idx);
            let owner_base = block_offsets[idx];
            for reloc in &block.relocs {
                let Some(target_base) = block_offsets.get(reloc.target.0).copied() else {
                    return Err(SerializeError::InvalidBlock { block: reloc.target });
                };
                let target_len = self.blocks[reloc.target.0].bytes.len();
                if (reloc.target_offset as usize) > target_len {
                    return Err(SerializeError::TargetOutOfBounds {
                        block: reloc.target,
                        offset: reloc.target_offset,
                        len: target_len,
                    });
                }
                let end = (reloc.offset as usize).checked_add(4);
                if end.is_none_or(|e| e > block.bytes.len()) {
                    return Err(SerializeError::SiteOutOfBounds {
                        block: owner,
                        offset: reloc.offset,
                        len: block.bytes.len(),
                    });
                }
                let site_addr = owner_base
                    .checked_add(reloc.offset)
                    .ok_or(SerializeError::SizeOverflow)?;
                let target_addr = target_base
                    .checked_add(reloc.target_offset)
                    .ok_or(SerializeError::SizeOverflow)?;
                data[site_addr as usize..site_addr as usize + 4].copy_from_slice(&target_addr.to_be_bytes());
                reloc_sites.push(site_addr);
            }
        }
        reloc_sites.sort_unstable();
        for pair in reloc_sites.windows(2) {
            if pair[0] == pair[1] {
                return Err(SerializeError::DuplicateRelocSite { site: pair[0] });
            }
        }

        // 3. Validate and patch external fixup chains.
        let mut used_extern_sites = HashSet::new();
        let mut extern_heads: Vec<(u32, &str)> = Vec::with_capacity(self.externs.len());
        for ext in &self.externs {
            if ext.name.as_bytes().contains(&0) {
                return Err(SerializeError::InteriorNulSymbol { name: ext.name.clone() });
            }
            let mut resolved_sites = Vec::with_capacity(ext.sites.len());
            for &site in &ext.sites {
                let Some(base) = block_offsets.get(site.block.0).copied() else {
                    return Err(SerializeError::InvalidBlock { block: site.block });
                };
                let len = self.blocks[site.block.0].bytes.len();
                let end = (site.offset as usize).checked_add(4);
                if end.is_none_or(|e| e > len) {
                    return Err(SerializeError::SiteOutOfBounds {
                        block: site.block,
                        offset: site.offset,
                        len,
                    });
                }
                let addr = base.checked_add(site.offset).ok_or(SerializeError::SizeOverflow)?;
                if reloc_sites.binary_search(&addr).is_ok() || !used_extern_sites.insert(addr) {
                    return Err(SerializeError::ExternSiteConflict { site: addr });
                }
                resolved_sites.push(addr);
            }

            let head = resolved_sites.first().copied().unwrap_or(u32::MAX);
            for (i, &addr) in resolved_sites.iter().enumerate() {
                let next = resolved_sites.get(i + 1).copied().unwrap_or(u32::MAX);
                data[addr as usize..addr as usize + 4].copy_from_slice(&next.to_be_bytes());
            }
            extern_heads.push((head, ext.name.as_str()));
        }

        // 4. Resolve public roots.
        let mut root_entries: Vec<(u32, &str)> = Vec::with_capacity(self.roots.len());
        for root in &self.roots {
            if root.name.as_bytes().contains(&0) {
                return Err(SerializeError::InteriorNulSymbol {
                    name: root.name.clone(),
                });
            }
            let Some(base) = block_offsets.get(root.block.0).copied() else {
                return Err(SerializeError::InvalidBlock { block: root.block });
            };
            let len = self.blocks[root.block.0].bytes.len();
            if (root.offset as usize) > len {
                return Err(SerializeError::TargetOutOfBounds {
                    block: root.block,
                    offset: root.offset,
                    len,
                });
            }
            let addr = base.checked_add(root.offset).ok_or(SerializeError::SizeOverflow)?;
            root_entries.push((addr, root.name.as_str()));
        }

        // 5. Build deduplicated symbol string table.
        let mut symbol_table = Vec::new();
        let mut symbol_offsets: HashMap<&str, u32> = HashMap::new();

        let mut root_records = Vec::with_capacity(root_entries.len());
        for (addr, name) in root_entries {
            let sym_off = if let Some(&off) = symbol_offsets.get(name) {
                off
            } else {
                let off = u32::try_from(symbol_table.len()).map_err(|_| SerializeError::SizeOverflow)?;
                symbol_table.extend_from_slice(name.as_bytes());
                symbol_table.push(0);
                symbol_offsets.insert(name, off);
                off
            };
            root_records.push((addr, sym_off));
        }

        let mut extern_records = Vec::with_capacity(extern_heads.len());
        for (head, name) in extern_heads {
            let sym_off = if let Some(&off) = symbol_offsets.get(name) {
                off
            } else {
                let off = u32::try_from(symbol_table.len()).map_err(|_| SerializeError::SizeOverflow)?;
                symbol_table.extend_from_slice(name.as_bytes());
                symbol_table.push(0);
                symbol_offsets.insert(name, off);
                off
            };
            extern_records.push((head, sym_off));
        }

        // 6. Assemble final archive bytes.
        let reloc_count = u32::try_from(reloc_sites.len()).map_err(|_| SerializeError::SizeOverflow)?;
        let root_count = u32::try_from(root_records.len()).map_err(|_| SerializeError::SizeOverflow)?;
        let extern_count = u32::try_from(extern_records.len()).map_err(|_| SerializeError::SizeOverflow)?;

        let total_len = DATA_SECTION_OFFSET
            .checked_add(data.len())
            .and_then(|n| n.checked_add(reloc_sites.len() * 4))
            .and_then(|n| n.checked_add(root_records.len() * 8))
            .and_then(|n| n.checked_add(extern_records.len() * 8))
            .and_then(|n| n.checked_add(symbol_table.len()))
            .ok_or(SerializeError::SizeOverflow)?;
        let file_size = u32::try_from(total_len).map_err(|_| SerializeError::SizeOverflow)?;

        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(&file_size.to_be_bytes());
        out.extend_from_slice(&data_size.to_be_bytes());
        out.extend_from_slice(&reloc_count.to_be_bytes());
        out.extend_from_slice(&root_count.to_be_bytes());
        out.extend_from_slice(&extern_count.to_be_bytes());
        out.extend_from_slice(&self.version);
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&data);
        for site in reloc_sites {
            out.extend_from_slice(&site.to_be_bytes());
        }
        for (addr, sym_off) in root_records {
            out.extend_from_slice(&addr.to_be_bytes());
            out.extend_from_slice(&sym_off.to_be_bytes());
        }
        for (head, sym_off) in extern_records {
            out.extend_from_slice(&head.to_be_bytes());
            out.extend_from_slice(&sym_off.to_be_bytes());
        }
        out.extend_from_slice(&symbol_table);

        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DatFile;

    #[test]
    fn round_trip_synthetic_archive_with_relocs_roots_and_externs() {
        let mut graph = BlockGraph::new();
        let b0 = graph.add_block(vec![0u8; 16]);
        let b1 = graph.add_aligned_block(vec![0xAA; 32], 32);
        let b2 = graph.add_block(vec![0xBB; 12]);

        // Ordinary reloc at b0+0 -> b1+0, and b0+4 -> b2+4.
        graph.block_mut(b0).unwrap().relocs.push(Reloc {
            offset: 0,
            target: b1,
            target_offset: 0,
        });
        graph.block_mut(b0).unwrap().relocs.push(Reloc {
            offset: 4,
            target: b2,
            target_offset: 4,
        });

        // External fixup chain across two sites: b0+8 -> b2+0 -> u32::MAX.
        graph.externs.push(ExternSymbol {
            name: "ext_sym".to_string(),
            sites: vec![BlockSite { block: b0, offset: 8 }, BlockSite { block: b2, offset: 0 }],
        });
        graph.roots.push(RootEntry {
            name: "root_a".to_string(),
            block: b0,
            offset: 0,
        });

        let bytes = graph.to_bytes().expect("serialize");
        let parsed = DatFile::parse(&bytes).expect("parse");

        // b0 at 0x00 (len 16), padded to 0x20 for b1 (len 32), b2 at 0x40 (len 12).
        assert_eq!(parsed.resolve_pointer(0), Ok(Some(0x20)));
        assert_eq!(parsed.resolve_pointer(4), Ok(Some(0x44)));
        assert_eq!(parsed.roots.len(), 1);
        assert_eq!(parsed.roots[0].name, "root_a");
        assert_eq!(parsed.roots[0].data_offset, 0);
        assert_eq!(parsed.externs.len(), 1);
        assert_eq!(parsed.externs[0].name, "ext_sym");
        assert_eq!(parsed.externs[0].data_offset, 8);
        assert_eq!(parsed.read_u32(8), Some(0x40));
        assert_eq!(parsed.read_u32(0x40), Some(u32::MAX));

        // Round-trip through from_dat -> to_bytes must be byte-identical.
        let graph2 = BlockGraph::from_dat(&parsed).expect("from_dat");
        let bytes2 = graph2.to_bytes().expect("re-serialize");
        assert_eq!(bytes, bytes2);
    }

    #[test]
    fn resizing_block_shifts_downstream_relocs_roots_and_externs() {
        let mut graph = BlockGraph::new();
        let b0 = graph.add_block(vec![0u8; 8]);
        let b1 = graph.add_block(vec![0x11; 8]);
        graph.block_mut(b0).unwrap().relocs.push(Reloc {
            offset: 0,
            target: b1,
            target_offset: 0,
        });
        graph.externs.push(ExternSymbol {
            name: "ext".to_string(),
            sites: vec![BlockSite { block: b1, offset: 4 }],
        });
        graph.roots.push(RootEntry {
            name: "tail".to_string(),
            block: b1,
            offset: 0,
        });

        // Grow b0 from 8 bytes to 24 bytes; b1 must shift from 0x08 to 0x18.
        graph.block_mut(b0).unwrap().bytes.resize(24, 0);
        let bytes = graph.to_bytes().expect("serialize");
        let parsed = DatFile::parse(&bytes).expect("parse");

        assert_eq!(parsed.resolve_pointer(0), Ok(Some(0x18)));
        assert_eq!(parsed.roots[0].data_offset, 0x18);
        assert_eq!(parsed.externs[0].data_offset, 0x1C);
        assert_eq!(parsed.read_u32(0x1C), Some(u32::MAX));
    }

    #[test]
    fn pin_to_prev_suppresses_alignment_padding() {
        let mut graph = BlockGraph::new();
        let _b0 = graph.add_block(vec![1, 2, 3]);
        let b1 = graph.add_aligned_block(vec![4, 5, 6, 7], 32);
        graph.block_mut(b1).unwrap().pin_to_prev = true;
        graph.roots.push(RootEntry {
            name: "pinned".to_string(),
            block: b1,
            offset: 0,
        });

        let bytes = graph.to_bytes().expect("serialize");
        let parsed = DatFile::parse(&bytes).expect("parse");
        assert_eq!(parsed.roots[0].data_offset, 3);
        assert_eq!(parsed.data, vec![1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn gc_unreachable_compacts_orphans_and_preserves_pinned_chains() {
        let mut graph = BlockGraph::new();
        let root = graph.add_block(vec![0u8; 8]);
        let _orphan = graph.add_block(vec![0xDE; 16]);
        let head = graph.add_block(vec![1, 2, 3, 4]);
        let pinned = graph.add_block(vec![5, 6, 7, 8]);
        graph.block_mut(pinned).unwrap().pin_to_prev = true;
        graph.block_mut(root).unwrap().set_reloc(0, head, 0);
        graph.set_root("root", root, 0);

        let removed = graph.gc_unreachable();
        assert_eq!(removed, 1);
        assert_eq!(graph.blocks.len(), 3);
        let bytes = graph.to_bytes().unwrap();
        let dat = DatFile::parse(&bytes).unwrap();
        assert_eq!(dat.data.len(), 16);
    }

    #[test]
    fn deduplicate_buffers_merges_identical_leaf_blocks_only() {
        let mut graph = BlockGraph::new();
        let root = graph.add_block(vec![0u8; 8]);
        let buf_a = graph.add_aligned_block(vec![0x55; 32], 32);
        let buf_b = graph.add_aligned_block(vec![0x55; 32], 32);
        let buf_c = graph.add_aligned_block(vec![0x66; 32], 32);
        graph.block_mut(root).unwrap().set_reloc(0, buf_a, 0);
        graph.block_mut(root).unwrap().set_reloc(4, buf_b, 0);
        graph.set_root("root", root, 0);

        assert_eq!(graph.blocks_referencing(buf_b), vec![(root, 4)]);
        let merged = graph.deduplicate_buffers();
        assert_eq!(merged, 1);
        assert_eq!(graph.blocks.len(), 3); // root, buf_a, buf_c

        let bytes = graph.to_bytes().unwrap();
        let dat = DatFile::parse(&bytes).unwrap();
        // Both relocs in root now point to the exact same 32-byte-aligned offset.
        let p0 = dat.resolve_pointer(0).unwrap().unwrap();
        let p1 = dat.resolve_pointer(4).unwrap().unwrap();
        assert_eq!(p0, p1);
        assert_eq!(p0 % 32, 0);
        assert_eq!(buf_c.0, 3);
    }

    #[test]
    fn deduplicate_buffers_never_breaks_original_contiguous_blocks() {
        // Construct a DAT whose contiguous array has two identical 16-byte slices that
        // from_dat splits at a relocation target. deduplicate_buffers() must leave
        // original blocks completely untouched so contiguous arrays stay intact.
        let mut data = vec![0u8; 0x30];
        // Offset 0x00: pointer to 0x10; offset 0x04: pointer to 0x20.
        data[0x00..0x04].copy_from_slice(&0x10u32.to_be_bytes());
        data[0x04..0x08].copy_from_slice(&0x20u32.to_be_bytes());
        data[0x10..0x20].fill(0xAA);
        data[0x20..0x30].fill(0xAA);
        let orig = DatFile::from_parts(
            data.clone(),
            vec![crate::RootNode {
                name: "arr".into(),
                data_offset: 0,
            }],
            vec![0, 4],
        );
        let mut graph = BlockGraph::from_dat(&orig).unwrap();
        assert_eq!(graph.deduplicate_buffers(), 0);
        let rebuilt = DatFile::parse(&graph.to_bytes().unwrap()).unwrap();
        assert_eq!(rebuilt.data, data);
    }
}
