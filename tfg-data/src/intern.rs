//! Compact, deduplicated UTF-8 string pool for low-RAM registries.
//!
//! During extraction/building, a temporary hash map deduplicates strings.
//! Calling [`StringPoolBuilder::finish`] drops the hash map and leaves only a
//! contiguous UTF-8 byte buffer plus a `u32` offset table.

use std::collections::HashMap;

/// Compact 4-byte handle into a [`StringPool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct InternedId(pub u32);

impl InternedId {
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Read-only flat string arena with O(1) lookup and zero per-string heap
/// allocs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StringPool {
    /// Byte offsets into `bytes`, length = `count + 1`.
    offsets: Vec<u32>,
    bytes: Vec<u8>,
}

impl StringPool {
    pub fn from_parts(offsets: Vec<u32>, bytes: Vec<u8>) -> Result<Self, &'static str> {
        if offsets.is_empty() {
            if !bytes.is_empty() {
                return Err("string pool has bytes without offsets");
            }
            return Ok(Self {
                offsets: vec![0],
                bytes,
            });
        }
        let Some(&last) = offsets.last() else {
            return Err("string pool offsets missing");
        };
        if last as usize != bytes.len() {
            return Err("string pool final offset does not match byte length");
        }
        for pair in offsets.windows(2) {
            if pair[0] > pair[1] {
                return Err("string pool offsets are not monotonic");
            }
        }
        std::str::from_utf8(&bytes).map_err(|_| "string pool bytes are not valid UTF-8")?;
        Ok(Self { offsets, bytes })
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(&self, id: InternedId) -> Option<&str> {
        let idx = id.0 as usize;
        let start = *self.offsets.get(idx)? as usize;
        let end = *self.offsets.get(idx + 1)? as usize;
        // SAFETY: validated UTF-8 in constructor/builder.
        std::str::from_utf8(&self.bytes[start..end]).ok()
    }

    #[inline]
    pub fn offsets(&self) -> &[u32] {
        &self.offsets
    }

    #[inline]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Heap bytes occupied by this string pool (excluding the small struct
    /// header).
    #[inline]
    pub fn heap_bytes(&self) -> usize {
        self.offsets.len() * size_of::<u32>() + self.bytes.len()
    }
}

/// Builder that interns strings and discards the lookup map upon
/// [`finish`](Self::finish).
#[derive(Debug, Default)]
pub struct StringPoolBuilder {
    offsets: Vec<u32>,
    bytes: Vec<u8>,
    map: HashMap<String, InternedId>,
}

impl StringPoolBuilder {
    pub fn new() -> Self {
        Self {
            offsets: vec![0],
            bytes: Vec::new(),
            map: HashMap::new(),
        }
    }

    pub fn intern(&mut self, value: &str) -> InternedId {
        if let Some(&id) = self.map.get(value) {
            return id;
        }
        let next_id = self.offsets.len() - 1;
        let id_u32 = u32::try_from(next_id).expect("string pool exceeded u32::MAX entries");
        let new_end = self
            .bytes
            .len()
            .checked_add(value.len())
            .and_then(|n| u32::try_from(n).ok())
            .expect("string pool exceeded u32::MAX bytes");
        self.bytes.extend_from_slice(value.as_bytes());
        self.offsets.push(new_end);
        let id = InternedId(id_u32);
        self.map.insert(value.to_owned(), id);
        id
    }

    pub fn finish(self) -> StringPool {
        StringPool {
            offsets: self.offsets,
            bytes: self.bytes,
        }
    }
}
