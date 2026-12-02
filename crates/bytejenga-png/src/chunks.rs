//! Bounded PNG chunk scanning and strict structural validation.
//!
//! All arithmetic is checked, nothing is allocated proportionally to declared
//! lengths, and the number of chunks is bounded.

use crate::Limits;

pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const MAX_CHUNK_DATA: u32 = 0x7fff_ffff;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub index: usize,
    /// Offset of the chunk's length field.
    pub offset: u64,
    pub data_len: u32,
    pub ctype: [u8; 4],
    pub crc_ok: bool,
}

impl Chunk {
    pub fn total_len(&self) -> u64 {
        12 + self.data_len as u64
    }
    pub fn end(&self) -> u64 {
        self.offset + self.total_len()
    }
    pub fn data_offset(&self) -> u64 {
        self.offset + 8
    }
    pub fn data<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        &bytes[self.data_offset() as usize..(self.data_offset() + self.data_len as u64) as usize]
    }
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.ctype).into_owned()
    }
    pub fn is(&self, t: &[u8; 4]) -> bool {
        &self.ctype == t
    }
    pub fn is_critical(&self) -> bool {
        self.ctype[0] & 0x20 == 0
    }
    pub fn is_public(&self) -> bool {
        self.ctype[1] & 0x20 == 0
    }
    pub fn reserved_ok(&self) -> bool {
        self.ctype[2] & 0x20 == 0
    }
    pub fn is_safe_to_copy(&self) -> bool {
        self.ctype[3] & 0x20 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ihdr {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: u8,
    pub interlace: u8,
}

impl Ihdr {
    pub fn channels(&self) -> u32 {
        match self.color_type {
            0 => 1,
            2 => 3,
            3 => 1,
            4 => 2,
            6 => 4,
            _ => 0,
        }
    }
    pub fn color_name(&self) -> &'static str {
        match self.color_type {
            0 => "grayscale",
            2 => "truecolor",
            3 => "indexed",
            4 => "grayscale+alpha",
            6 => "truecolor+alpha",
            _ => "invalid",
        }
    }
}

/// Result of a bounded, tolerant scan (used for inspection and transforms).
#[derive(Clone, Debug)]
pub struct Scan {
    pub chunks: Vec<Chunk>,
    /// First structural problem that stopped the scan, if any.
    pub error: Option<String>,
    /// Bytes after IEND.
    pub trailing: u64,
    pub signature_ok: bool,
}

pub fn scan(bytes: &[u8], max_chunks: usize) -> Scan {
    let mut out = Scan {
        chunks: Vec::new(),
        error: None,
        trailing: 0,
        signature_ok: bytes.len() >= 8 && bytes[..8] == SIGNATURE,
    };
    if !out.signature_ok {
        out.error = Some("missing PNG signature".into());
        return out;
    }
    let len = bytes.len() as u64;
    let mut pos: u64 = 8;
    while pos < len {
        if out.chunks.len() >= max_chunks {
            out.error = Some(format!("more than {} chunks", max_chunks));
            return out;
        }
        let Some(hdr_end) = pos.checked_add(8) else {
            out.error = Some("offset overflow".into());
            return out;
        };
        if hdr_end > len {
            out.error = Some(format!("truncated chunk header at offset {}", pos));
            return out;
        }
        let p = pos as usize;
        let data_len = u32::from_be_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]);
        let ctype = [bytes[p + 4], bytes[p + 5], bytes[p + 6], bytes[p + 7]];
        if data_len > MAX_CHUNK_DATA {
            out.error = Some(format!(
                "chunk length {} exceeds 2^31-1 at offset {}",
                data_len, pos
            ));
            return out;
        }
        if !ctype.iter().all(|c| c.is_ascii_alphabetic()) {
            out.error = Some(format!("invalid chunk type bytes at offset {}", pos));
            return out;
        }
        let end = match hdr_end
            .checked_add(data_len as u64)
            .and_then(|v| v.checked_add(4))
        {
            Some(e) if e <= len => e,
            _ => {
                out.error = Some(format!(
                    "chunk {} at offset {} declares {} data bytes beyond end of file",
                    String::from_utf8_lossy(&ctype),
                    pos,
                    data_len
                ));
                return out;
            }
        };
        let crc_stored = u32::from_be_bytes([
            bytes[end as usize - 4],
            bytes[end as usize - 3],
            bytes[end as usize - 2],
            bytes[end as usize - 1],
        ]);
        let crc = crc32fast::hash(&bytes[p + 4..end as usize - 4]);
        let c = Chunk {
            index: out.chunks.len(),
            offset: pos,
            data_len,
            ctype,
            crc_ok: crc == crc_stored,
        };
        let is_iend = c.is(b"IEND");
        out.chunks.push(c);
        pos = end;
        if is_iend {
            out.trailing = len - pos;
            return out;
        }
    }
    if out.chunks.last().map(|c| !c.is(b"IEND")).unwrap_or(true) {
        out.error = Some("missing IEND chunk".into());
    }
    out
}

/// A strictly validated static PNG.
#[derive(Clone, Debug)]
pub struct Structure {
    pub chunks: Vec<Chunk>,
    pub ihdr: Ihdr,
    pub palette_entries: Option<u32>,
}

/// Chunks that must appear before PLTE (if any) and before IDAT.
const BEFORE_PLTE: [&[u8; 4]; 6] = [b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB", b"cICP"];
/// Chunks that must appear after PLTE (if any) and before IDAT.
const AFTER_PLTE: [&[u8; 4]; 3] = [b"tRNS", b"bKGD", b"hIST"];
/// Chunks that must appear before IDAT (no PLTE constraint).
const BEFORE_IDAT: [&[u8; 4]; 5] = [b"pHYs", b"sPLT", b"eXIf", b"mDCV", b"cLLI"];
/// Chunks that may appear at most once.
const SINGLETONS: [&[u8; 4]; 15] = [
    b"IHDR", b"PLTE", b"IEND", b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB", b"cICP", b"bKGD",
    b"hIST", b"tRNS", b"pHYs", b"tIME", b"eXIf",
];
/// Animation chunks (APNG): unsupported in exact mode.
const APNG: [&[u8; 4]; 3] = [b"acTL", b"fcTL", b"fdAT"];

pub fn is_apng(scan: &Scan) -> bool {
    scan.chunks.iter().any(|c| APNG.iter().any(|t| c.is(t)))
}

/// Strict validation of a static PNG under the documented subset.
pub fn validate_strict(bytes: &[u8], limits: &Limits) -> Result<Structure, String> {
    if bytes.len() as u64 > limits.max_input_bytes {
        return Err(format!(
            "input larger than {} bytes",
            limits.max_input_bytes
        ));
    }
    let s = scan(bytes, limits.max_chunks);
    if let Some(e) = s.error {
        return Err(e);
    }
    if s.trailing > 0 {
        return Err(format!(
            "{} trailing bytes after IEND (strict policy rejects trailing data)",
            s.trailing
        ));
    }
    if let Some(c) = s.chunks.iter().find(|c| !c.crc_ok) {
        return Err(format!(
            "CRC mismatch in {} at offset {}",
            c.name(),
            c.offset
        ));
    }
    if is_apng(&s) {
        return Err(
            "animated PNG (APNG) chunks present; animation comparison is not implemented".into(),
        );
    }
    let first = s.chunks.first().ok_or("no chunks")?;
    if !first.is(b"IHDR") {
        return Err("first chunk is not IHDR".into());
    }
    if first.data_len != 13 {
        return Err("IHDR length is not 13".into());
    }
    let d = first.data(bytes);
    let ihdr = Ihdr {
        width: u32::from_be_bytes([d[0], d[1], d[2], d[3]]),
        height: u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
        bit_depth: d[8],
        color_type: d[9],
        interlace: d[12],
    };
    if ihdr.width == 0
        || ihdr.height == 0
        || ihdr.width > MAX_CHUNK_DATA
        || ihdr.height > MAX_CHUNK_DATA
    {
        return Err("invalid image dimensions".into());
    }
    let ok_depth = match ihdr.color_type {
        0 => matches!(ihdr.bit_depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(ihdr.bit_depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(ihdr.bit_depth, 8 | 16),
        _ => return Err(format!("invalid color type {}", ihdr.color_type)),
    };
    if !ok_depth {
        return Err(format!(
            "invalid bit depth {} for color type {}",
            ihdr.bit_depth, ihdr.color_type
        ));
    }
    if d[10] != 0 || d[11] != 0 {
        return Err("unsupported compression or filter method".into());
    }
    if ihdr.interlace > 1 {
        return Err("invalid interlace method".into());
    }
    let pixels = (ihdr.width as u64)
        .checked_mul(ihdr.height as u64)
        .ok_or("pixel count overflow")?;
    if pixels > limits.max_pixels {
        return Err(format!(
            "{} pixels exceeds limit of {}",
            pixels, limits.max_pixels
        ));
    }
    let bytes_per_sample = if ihdr.bit_depth == 16 { 2 } else { 1 };
    let canonical = pixels
        .checked_mul(4 * bytes_per_sample)
        .ok_or("decoded size overflow")?;
    if canonical > limits.max_canonical_bytes {
        return Err(format!(
            "decoded canonical raster of {} bytes exceeds limit of {}",
            canonical, limits.max_canonical_bytes
        ));
    }

    let mut seen_plte = false;
    let mut palette_entries = None;
    let mut idat_state = 0u8; // 0 none yet, 1 in run, 2 after run
    let mut seen: Vec<[u8; 4]> = Vec::new();
    let n = s.chunks.len();
    for (i, c) in s.chunks.iter().enumerate() {
        if SINGLETONS.iter().any(|t| c.is(t)) {
            if seen.contains(&c.ctype) {
                return Err(format!("duplicate {} chunk", c.name()));
            }
            seen.push(c.ctype);
        }
        if !c.reserved_ok() {
            return Err(format!("chunk {} has reserved bit set", c.name()));
        }
        let is_idat = c.is(b"IDAT");
        if is_idat {
            match idat_state {
                0 | 1 => idat_state = 1,
                _ => return Err("IDAT chunks are not consecutive".into()),
            }
        } else if idat_state == 1 {
            idat_state = 2;
        }
        if c.is(b"IHDR") {
            if i != 0 {
                return Err("IHDR not first".into());
            }
            continue;
        }
        if c.is(b"IEND") {
            if i != n - 1 {
                return Err("IEND not last".into());
            }
            if c.data_len != 0 {
                return Err("IEND has data".into());
            }
            continue;
        }
        if c.is(b"PLTE") {
            if idat_state != 0 {
                return Err("PLTE after IDAT".into());
            }
            if matches!(ihdr.color_type, 0 | 4) {
                return Err("PLTE not allowed for grayscale".into());
            }
            if c.data_len == 0 || c.data_len % 3 != 0 || c.data_len / 3 > 256 {
                return Err("invalid PLTE length".into());
            }
            let entries = c.data_len / 3;
            if ihdr.color_type == 3 && entries > (1u32 << ihdr.bit_depth) {
                return Err("PLTE has more entries than bit depth allows".into());
            }
            seen_plte = true;
            palette_entries = Some(entries);
            continue;
        }
        if is_idat {
            continue;
        }
        if c.is_critical() {
            return Err(format!("unknown critical chunk {}", c.name()));
        }
        if BEFORE_PLTE.iter().any(|t| c.is(t)) && (seen_plte || idat_state != 0) {
            return Err(format!("{} must precede PLTE and IDAT", c.name()));
        }
        if (AFTER_PLTE.iter().any(|t| c.is(t)) || BEFORE_IDAT.iter().any(|t| c.is(t)))
            && idat_state != 0
        {
            return Err(format!("{} must precede IDAT", c.name()));
        }
        if c.is(b"hIST") {
            let Some(e) = palette_entries else {
                return Err("hIST without PLTE".into());
            };
            if c.data_len != 2 * e {
                return Err("hIST length does not match palette".into());
            }
        }
        if c.is(b"tRNS") {
            let ok = match ihdr.color_type {
                0 => c.data_len == 2,
                2 => c.data_len == 6,
                3 => match palette_entries {
                    Some(e) => c.data_len >= 1 && c.data_len <= e,
                    None => return Err("tRNS before PLTE for indexed image".into()),
                },
                _ => return Err("tRNS not allowed with an alpha channel".into()),
            };
            if !ok {
                return Err("invalid tRNS length".into());
            }
        }
        if c.is(b"bKGD") {
            let ok = match ihdr.color_type {
                0 | 4 => c.data_len == 2,
                2 | 6 => c.data_len == 6,
                3 => c.data_len == 1 && palette_entries.is_some(),
                _ => false,
            };
            if !ok {
                return Err("invalid bKGD".into());
            }
        }
        if c.is(b"sRGB") && seen.contains(b"iCCP") || c.is(b"iCCP") && seen.contains(b"sRGB") {
            return Err("both sRGB and iCCP present".into());
        }
    }
    if ihdr.color_type == 3 && !seen_plte {
        return Err("indexed image without PLTE".into());
    }
    if idat_state == 0 {
        return Err("no IDAT chunk".into());
    }
    Ok(Structure {
        chunks: s.chunks,
        ihdr,
        palette_entries,
    })
}

/// Write one chunk (length, type, data, CRC).
pub fn write_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(data);
    let mut h = crc32fast::Hasher::new();
    h.update(ctype);
    h.update(data);
    out.extend_from_slice(&h.finalize().to_be_bytes());
}

/// Printable keyword of a tEXt/zTXt/iTXt chunk, sanitized for display.
pub fn text_keyword(c: &Chunk, bytes: &[u8]) -> Option<String> {
    if !(c.is(b"tEXt") || c.is(b"zTXt") || c.is(b"iTXt")) {
        return None;
    }
    let d = c.data(bytes);
    let end = d.iter().take(80).position(|b| *b == 0)?;
    let kw: String = d[..end]
        .iter()
        .map(|b| {
            if (0x20..0x7f).contains(b) {
                *b as char
            } else {
                '?'
            }
        })
        .take(40)
        .collect();
    Some(kw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> Vec<u8> {
        let mut v = SIGNATURE.to_vec();
        write_chunk(&mut v, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
        // zlib stream for one row: filter 0, pixel 0
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 0], 6);
        write_chunk(&mut v, b"IDAT", &z);
        write_chunk(&mut v, b"IEND", &[]);
        v
    }

    #[test]
    fn minimal_is_valid() {
        let s = validate_strict(&minimal(), &Limits::default()).unwrap();
        assert_eq!(s.chunks.len(), 3);
        assert_eq!(s.ihdr.width, 1);
    }

    #[test]
    fn crc_mismatch_rejected() {
        let mut v = minimal();
        let n = v.len();
        v[n - 13] ^= 1; // IDAT CRC byte
        assert!(validate_strict(&v, &Limits::default())
            .unwrap_err()
            .contains("CRC"));
    }

    #[test]
    fn truncated_and_oversized_lengths_rejected() {
        let v = minimal();
        for cut in [0, 5, 8, 12, 20, v.len() - 1] {
            assert!(
                validate_strict(&v[..cut], &Limits::default()).is_err(),
                "cut {}",
                cut
            );
        }
        let mut w = minimal();
        w[8..12].copy_from_slice(&0xffff_ffffu32.to_be_bytes());
        assert!(validate_strict(&w, &Limits::default()).is_err());
        let mut w = minimal();
        w[8..12].copy_from_slice(&0x7fff_fff0u32.to_be_bytes());
        assert!(validate_strict(&w, &Limits::default())
            .unwrap_err()
            .contains("beyond end"));
    }

    #[test]
    fn ordering_rules() {
        let mut v = SIGNATURE.to_vec();
        write_chunk(&mut v, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 0], 6);
        write_chunk(&mut v, b"IDAT", &z);
        write_chunk(&mut v, b"gAMA", &[0, 0, 0xb1, 0x8f]);
        write_chunk(&mut v, b"IEND", &[]);
        assert!(validate_strict(&v, &Limits::default())
            .unwrap_err()
            .contains("gAMA"));
    }

    #[test]
    fn trailing_rejected_and_unknown_critical_rejected() {
        let mut v = minimal();
        v.push(0);
        assert!(validate_strict(&v, &Limits::default())
            .unwrap_err()
            .contains("trailing"));
        let mut v = SIGNATURE.to_vec();
        write_chunk(&mut v, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
        write_chunk(&mut v, b"XXXX", &[1]);
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 0], 6);
        write_chunk(&mut v, b"IDAT", &z);
        write_chunk(&mut v, b"IEND", &[]);
        assert!(validate_strict(&v, &Limits::default())
            .unwrap_err()
            .contains("critical"));
    }

    #[test]
    fn dimension_limits_checked_before_decode() {
        let mut v = SIGNATURE.to_vec();
        write_chunk(
            &mut v,
            b"IHDR",
            &[
                0x7f, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 8, 6, 0, 0, 0,
            ],
        );
        write_chunk(&mut v, b"IDAT", &[0]);
        write_chunk(&mut v, b"IEND", &[]);
        assert!(validate_strict(&v, &Limits::default())
            .unwrap_err()
            .contains("exceeds limit"));
    }

    use proptest::prelude::*;
    proptest! {
        #[test]
        fn scan_never_panics(data in proptest::collection::vec(any::<u8>(), 0..512)) {
            let mut v = SIGNATURE.to_vec();
            v.extend(data);
            let _ = validate_strict(&v, &Limits::default());
        }

        #[test]
        fn mutated_valid_png_never_panics(pos in 0usize..64, val in any::<u8>(), cut in 0usize..64) {
            let mut v = minimal();
            let p = pos % v.len();
            v[p] = val;
            let c = cut % (v.len() + 1);
            let _ = validate_strict(&v[..c], &Limits::default());
        }
    }
}
