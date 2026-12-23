//! Deterministic little-endian binary codec for `tfg-index.bin` (`TFGP` v1).
//!
//! Designed for fast Android startup and minimal heap overhead: reads directly
//! into flat vectors and a single UTF-8 string arena without JSON parsing.

use crate::assets::{BlockEntry, ItemEntry, ModelEntry, TextureEntry};
use crate::intern::{InternedId, StringPool};
use crate::worldgen::{WorldgenEntry, WorldgenKind};
use crate::{TfgDataError, TfgIndex};

const MAGIC: &[u8; 4] = b"TFGP";
const FORMAT_VERSION: u32 = 1;

fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn bytes(&mut self, b: &[u8]) {
        self.u32(u32::try_from(b.len()).expect("section exceeds u32::MAX bytes"));
        self.buf.extend_from_slice(b);
    }

    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], TfgDataError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(TfgDataError::CorruptBinary("offset overflow"))?;
        if end > self.data.len() {
            return Err(TfgDataError::CorruptBinary("unexpected end of buffer"));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, TfgDataError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, TfgDataError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, TfgDataError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, TfgDataError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn bytes(&mut self) -> Result<&'a [u8], TfgDataError> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    fn string(&mut self) -> Result<String, TfgDataError> {
        let b = self.bytes()?;
        std::str::from_utf8(b)
            .map(str::to_owned)
            .map_err(|_| TfgDataError::CorruptBinary("invalid UTF-8 string"))
    }
}

pub fn encode(index: &TfgIndex) -> Vec<u8> {
    let mut w = Writer::new();
    w.buf.extend_from_slice(MAGIC);
    w.u32(FORMAT_VERSION);
    let checksum_offset = w.buf.len();
    w.u64(0); // placeholder for FNV-1a checksum over payload

    w.str(&index.modpack_version);
    w.str(&index.minecraft_version);

    let offsets = index.strings.offsets();
    w.u32(u32::try_from(offsets.len()).expect("too many string offsets"));
    for &off in offsets {
        w.u32(off);
    }
    w.bytes(index.strings.bytes());

    w.u32(u32::try_from(index.textures.len()).expect("too many textures"));
    for t in &index.textures {
        w.u32(t.id.raw());
        w.u32(t.source_mod.raw());
        w.u16(t.width);
        w.u16(t.height);
        w.u32(t.byte_size);
        w.u64(t.sha256_prefix);
        w.u8(t.flags);
    }

    w.u32(u32::try_from(index.blocks.len()).expect("too many blocks"));
    for b in &index.blocks {
        w.u32(b.id.raw());
        w.u32(b.source_mod.raw());
        w.u16(b.variant_count);
        w.u16(b.multipart_rules);
        w.u32(b.model_refs_start);
        w.u16(b.model_refs_len);
        w.u8(b.flags);
    }

    w.u32(u32::try_from(index.block_model_refs.len()).expect("too many block model refs"));
    for id in &index.block_model_refs {
        w.u32(id.raw());
    }

    w.u32(u32::try_from(index.items.len()).expect("too many items"));
    for it in &index.items {
        w.u32(it.id.raw());
        w.u32(it.source_mod.raw());
        w.u32(it.model_id.raw());
        w.u8(it.flags);
    }

    w.u32(u32::try_from(index.models.len()).expect("too many models"));
    for m in &index.models {
        w.u32(m.id.raw());
        w.u32(m.source_mod.raw());
        w.u32(m.parent.raw());
        w.u32(m.tex_pairs_start);
        w.u16(m.tex_pairs_len);
        w.u16(m.element_count);
        w.u8(m.flags);
    }

    w.u32(u32::try_from(index.model_texture_refs.len()).expect("too many model texture refs"));
    for &(k, v) in &index.model_texture_refs {
        w.u32(k.raw());
        w.u32(v.raw());
    }

    w.u32(u32::try_from(index.worldgen.len()).expect("too many worldgen entries"));
    for wg in &index.worldgen {
        w.u32(wg.id.raw());
        w.u32(wg.source_mod.raw());
        w.u8(wg.kind as u8);
        w.u32(wg.byte_size);
        w.u8(wg.flags);
    }

    let payload_start = checksum_offset + 8;
    let hash = fnv1a_64(&w.buf[payload_start..]);
    w.buf[checksum_offset..payload_start].copy_from_slice(&hash.to_le_bytes());
    w.buf
}

pub fn decode(data: &[u8]) -> Result<TfgIndex, TfgDataError> {
    let mut r = Reader::new(data);
    if r.take(4)? != MAGIC {
        return Err(TfgDataError::CorruptBinary("invalid magic header"));
    }
    let version = r.u32()?;
    if version != FORMAT_VERSION {
        return Err(TfgDataError::UnsupportedVersion(version));
    }
    let expected_hash = r.u64()?;
    let actual_hash = fnv1a_64(&data[r.pos..]);
    if expected_hash != actual_hash {
        return Err(TfgDataError::CorruptBinary("checksum mismatch"));
    }

    let modpack_version = r.string()?;
    let minecraft_version = r.string()?;

    let off_count = r.u32()? as usize;
    let mut offsets = Vec::with_capacity(off_count);
    for _ in 0..off_count {
        offsets.push(r.u32()?);
    }
    let str_bytes = r.bytes()?.to_vec();
    let strings =
        StringPool::from_parts(offsets, str_bytes).map_err(TfgDataError::CorruptBinary)?;

    let tex_count = r.u32()? as usize;
    let mut textures = Vec::with_capacity(tex_count);
    for _ in 0..tex_count {
        textures.push(TextureEntry {
            id: InternedId(r.u32()?),
            source_mod: InternedId(r.u32()?),
            width: r.u16()?,
            height: r.u16()?,
            byte_size: r.u32()?,
            sha256_prefix: r.u64()?,
            flags: r.u8()?,
        });
    }

    let blk_count = r.u32()? as usize;
    let mut blocks = Vec::with_capacity(blk_count);
    for _ in 0..blk_count {
        blocks.push(BlockEntry {
            id: InternedId(r.u32()?),
            source_mod: InternedId(r.u32()?),
            variant_count: r.u16()?,
            multipart_rules: r.u16()?,
            model_refs_start: r.u32()?,
            model_refs_len: r.u16()?,
            flags: r.u8()?,
        });
    }

    let bmr_count = r.u32()? as usize;
    let mut block_model_refs = Vec::with_capacity(bmr_count);
    for _ in 0..bmr_count {
        block_model_refs.push(InternedId(r.u32()?));
    }

    let item_count = r.u32()? as usize;
    let mut items = Vec::with_capacity(item_count);
    for _ in 0..item_count {
        items.push(ItemEntry {
            id: InternedId(r.u32()?),
            source_mod: InternedId(r.u32()?),
            model_id: InternedId(r.u32()?),
            flags: r.u8()?,
        });
    }

    let model_count = r.u32()? as usize;
    let mut models = Vec::with_capacity(model_count);
    for _ in 0..model_count {
        models.push(ModelEntry {
            id: InternedId(r.u32()?),
            source_mod: InternedId(r.u32()?),
            parent: InternedId(r.u32()?),
            tex_pairs_start: r.u32()?,
            tex_pairs_len: r.u16()?,
            element_count: r.u16()?,
            flags: r.u8()?,
        });
    }

    let mtr_count = r.u32()? as usize;
    let mut model_texture_refs = Vec::with_capacity(mtr_count);
    for _ in 0..mtr_count {
        model_texture_refs.push((InternedId(r.u32()?), InternedId(r.u32()?)));
    }

    let wg_count = r.u32()? as usize;
    let mut worldgen = Vec::with_capacity(wg_count);
    for _ in 0..wg_count {
        let id = InternedId(r.u32()?);
        let source_mod = InternedId(r.u32()?);
        let kind_raw = r.u8()?;
        let kind = WorldgenKind::from_u8(kind_raw)
            .ok_or(TfgDataError::CorruptBinary("unknown worldgen kind"))?;
        let byte_size = r.u32()?;
        let flags = r.u8()?;
        worldgen.push(WorldgenEntry {
            id,
            source_mod,
            kind,
            byte_size,
            flags,
        });
    }

    if r.pos != data.len() {
        return Err(TfgDataError::CorruptBinary("trailing bytes after index"));
    }

    Ok(TfgIndex {
        modpack_version,
        minecraft_version,
        strings,
        textures,
        blocks,
        block_model_refs,
        items,
        models,
        model_texture_refs,
        worldgen,
    })
}
