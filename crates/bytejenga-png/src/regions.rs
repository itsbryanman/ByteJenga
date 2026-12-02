//! Region extraction and the Mode B (structural) transformer for PNG.

use crate::chunks::{scan, text_keyword, Chunk};
use crate::oracle::{Contract, DISPLAY_METADATA};
use crate::ADAPTER_ID;
use bytejenga_core::candidate::{Candidate, Piece};
use bytejenga_core::transform::{Applied, Repair, Transformer, Unit, UnitSpec};
use bytejenga_core::{Mode, Region, RegionPolicy};

pub fn chunk_region_id(c: &Chunk) -> String {
    format!("png-chunk-{}-{}", c.index, sanitize_type(&c.ctype))
}

fn sanitize_type(t: &[u8; 4]) -> String {
    t.iter()
        .map(|b| {
            if b.is_ascii_alphabetic() {
                *b as char
            } else {
                '_'
            }
        })
        .collect()
}

fn chunk_hints(c: &Chunk) -> Vec<String> {
    let mut h = vec![
        if c.is_critical() {
            "critical"
        } else {
            "ancillary"
        }
        .to_string(),
        if c.is_public() { "public" } else { "private" }.to_string(),
        if c.is_safe_to_copy() {
            "safe-to-copy"
        } else {
            "unsafe-to-copy"
        }
        .to_string(),
    ];
    if DISPLAY_METADATA.iter().any(|t| c.is(t)) {
        h.push("display-metadata".into());
    }
    if c.is(b"tEXt") || c.is(b"zTXt") || c.is(b"iTXt") {
        h.push("text".into());
    }
    h
}

/// Regions of an original PNG. The chunk list is taken from a bounded scan.
pub fn regions(original: &[u8], contract: Contract, max_chunks: usize) -> Vec<Region> {
    let s = scan(original, max_chunks);
    let mut out = Vec::new();
    if original.len() >= 8 {
        out.push(Region {
            id: "png-signature".into(),
            offset: 0,
            len: 8,
            kind: "signature".into(),
            label: "PNG signature".into(),
            parent: None,
            policy: RegionPolicy::Protected,
            policy_reason: "required by the PNG format".into(),
            hints: vec!["magic".into()],
        });
    }
    let mut counts: Vec<([u8; 4], usize)> = Vec::new();
    for c in &s.chunks {
        let n = match counts.iter_mut().find(|(t, _)| *t == c.ctype) {
            Some((_, k)) => {
                *k += 1;
                *k
            }
            None => {
                counts.push((c.ctype, 1));
                1
            }
        };
        let name = c.name();
        let mut label = format!("{} #{}", name, n);
        if let Some(kw) = text_keyword(c, original) {
            label = format!("{} \"{}\"", label, kw);
        }
        let (policy, reason) = if c.is(b"IHDR") || c.is(b"IEND") {
            (
                RegionPolicy::Protected,
                "required by strict PNG structure".to_string(),
            )
        } else if contract == Contract::RgbaExactColor && DISPLAY_METADATA.iter().any(|t| c.is(t)) {
            (
                RegionPolicy::Protected,
                "protected by the selected contract (color/display metadata)".to_string(),
            )
        } else if c.is_critical() {
            (
                RegionPolicy::Tryable,
                "critical chunk: tried, expected to be required".to_string(),
            )
        } else {
            (
                RegionPolicy::Tryable,
                "ancillary chunk: tried by the search".to_string(),
            )
        };
        let id = chunk_region_id(c);
        out.push(Region {
            id: id.clone(),
            offset: c.offset,
            len: c.total_len(),
            kind: "chunk".into(),
            label,
            parent: None,
            policy,
            policy_reason: reason,
            hints: chunk_hints(c),
        });
        for (suffix, off, len, kind) in [
            ("length", c.offset, 4u64, "chunk-length"),
            ("type", c.offset + 4, 4, "chunk-type"),
            ("data", c.offset + 8, c.data_len as u64, "chunk-data"),
            ("crc", c.end() - 4, 4, "chunk-crc"),
        ] {
            if len == 0 {
                continue;
            }
            out.push(Region {
                id: format!("{}/{}", id, suffix),
                offset: off,
                len,
                kind: kind.into(),
                label: format!("{} {}", name, suffix),
                parent: Some(id.clone()),
                policy: RegionPolicy::Field,
                policy_reason: "field of a chunk; removable alone only in pure mode".into(),
                hints: vec![],
            });
        }
    }
    let covered = s
        .chunks
        .last()
        .map(|c| c.end())
        .unwrap_or(8.min(original.len() as u64));
    if (covered as usize) < original.len() {
        out.push(Region {
            id: "png-unparsed".into(),
            offset: covered,
            len: original.len() as u64 - covered,
            kind: if s.error.is_none() {
                "trailing"
            } else {
                "unparsed"
            }
            .into(),
            label: if s.error.is_none() {
                "Trailing bytes"
            } else {
                "Unparsed bytes"
            }
            .into(),
            parent: None,
            policy: RegionPolicy::Tryable,
            policy_reason: "outside the chunk stream".into(),
            hints: vec![],
        });
    }
    out
}

/// Mode B: delete whole chunks, and merge consecutive IDAT chunks into one
/// (regenerating the merged chunk's length and CRC).
pub struct StructuralTransformer {
    regions: Vec<Region>,
    max_chunks: usize,
}

pub const MERGE_IDAT: &str = "merge_idat";

impl StructuralTransformer {
    pub fn new(regions: Vec<Region>, max_chunks: usize) -> Self {
        StructuralTransformer {
            regions,
            max_chunks,
        }
    }

    fn chunk_region(&self, offset: u64) -> Option<&Region> {
        self.regions
            .iter()
            .find(|r| r.kind == "chunk" && r.offset == offset)
    }

    /// Current candidate chunks that are intact original chunks: (candidate chunk, original offset).
    fn original_chunks(
        &self,
        original: &[u8],
        cand: &Candidate,
    ) -> (Vec<u8>, Vec<(Chunk, Option<u64>)>) {
        let bytes = cand.materialize(original);
        let s = scan(&bytes, self.max_chunks);
        let mut out = Vec::new();
        let pieces = cand.pieces();
        for c in s.chunks {
            // Intact iff the chunk's candidate range lies in one original piece.
            let mut pos = 0u64;
            let mut orig = None;
            for p in pieces {
                let l = p.len();
                if let Piece::Original { start, .. } = p {
                    if pos <= c.offset && c.end() <= pos + l {
                        orig = Some(start + (c.offset - pos));
                    }
                }
                pos += l;
            }
            out.push((c, orig));
        }
        (bytes, out)
    }
}

impl Transformer for StructuralTransformer {
    fn mode(&self) -> Mode {
        Mode::Structural
    }

    fn transformer_id(&self) -> String {
        format!("png-structural-v1/{}", ADAPTER_ID)
    }

    fn regions(&self) -> &[Region] {
        &self.regions
    }

    fn units(&self, cand: &Candidate) -> Vec<Unit> {
        // Units are derived from original regions that are still intact
        // (enumerated without materializing: regions are original chunks).
        let mut units = Vec::new();
        for r in self
            .regions
            .iter()
            .filter(|r| r.kind == "chunk" && r.policy == RegionPolicy::Tryable)
        {
            if cand.find_original_range(r.offset, r.end()).is_some() {
                units.push(Unit {
                    spec: UnitSpec::DeleteStructure {
                        structure: format!("chunk:{}", r.label.split(' ').next().unwrap_or("?")),
                        original_offset: r.offset,
                        original_len: r.len,
                    },
                    region_ids: vec![r.id.clone()],
                    label: format!("delete {}", r.label),
                });
            }
        }
        let idats: Vec<&Region> = self
            .regions
            .iter()
            .filter(|r| r.kind == "chunk" && r.label.starts_with("IDAT "))
            .filter(|r| cand.find_original_range(r.offset, r.end()).is_some())
            .collect();
        if idats.len() >= 2 {
            units.push(Unit {
                spec: UnitSpec::Rewrite {
                    rewrite: MERGE_IDAT.into(),
                },
                region_ids: idats.iter().map(|r| r.id.clone()).collect(),
                label: format!("merge {} IDAT chunks (repair length + CRC)", idats.len()),
            });
        }
        units
    }

    fn unit_for_region(&self, cand: &Candidate, region_id: &str) -> Result<Unit, String> {
        let r = self
            .regions
            .iter()
            .find(|r| r.id == region_id)
            .ok_or_else(|| format!("unknown region {}", region_id))?;
        if r.kind != "chunk" {
            return Err(format!(
                "{} is not a whole chunk; structural mode removes whole chunks only (use pure mode for raw bytes)",
                r.label
            ));
        }
        if cand.find_original_range(r.offset, r.end()).is_none() {
            return Err(format!(
                "{} is no longer present as an intact original chunk",
                r.label
            ));
        }
        Ok(Unit {
            spec: UnitSpec::DeleteStructure {
                structure: format!("chunk:{}", r.label.split(' ').next().unwrap_or("?")),
                original_offset: r.offset,
                original_len: r.len,
            },
            region_ids: vec![r.id.clone()],
            label: format!("delete {}", r.label),
        })
    }

    fn apply(
        &self,
        original: &[u8],
        cand: &Candidate,
        units: &[UnitSpec],
    ) -> Result<Applied, String> {
        let mut applied = Vec::new();
        let mut delete: Vec<(u64, u64)> = Vec::new();
        let mut want_merge = false;
        for u in units {
            match u {
                UnitSpec::DeleteStructure {
                    original_offset,
                    original_len,
                    ..
                } => {
                    let Some(region) = self.chunk_region(*original_offset) else {
                        continue;
                    };
                    if region.len != *original_len {
                        continue;
                    }
                    if let Some(cs) =
                        cand.find_original_range(*original_offset, original_offset + original_len)
                    {
                        delete.push((cs, cs + original_len));
                        applied.push(u.clone());
                    }
                }
                UnitSpec::Rewrite { rewrite } if rewrite == MERGE_IDAT => want_merge = true,
                other => {
                    return Err(format!(
                        "{} is not allowed in structural mode",
                        other.short()
                    ))
                }
            }
        }
        delete.sort_unstable();
        let mut next = cand.clone();
        for (s, e) in delete.iter().rev() {
            next = next.delete_range(*s, *e);
        }
        let mut repairs = Vec::new();
        if want_merge {
            let (bytes, chunks) = self.original_chunks(original, &next);
            let run: Vec<&Chunk> = chunks
                .iter()
                .filter(|(c, o)| c.is(b"IDAT") && o.is_some())
                .map(|(c, _)| c)
                .collect();
            let all_idat = chunks.iter().filter(|(c, _)| c.is(b"IDAT")).count();
            let consecutive = run.windows(2).all(|w| w[0].end() == w[1].offset);
            if run.len() >= 2 && run.len() == all_idat && consecutive {
                let total: u64 = run.iter().map(|c| c.data_len as u64).sum();
                if total <= 0x7fff_ffff {
                    let first = run[0];
                    let last = run[run.len() - 1];
                    let mut pieces = next.slice(0, first.offset);
                    let len_bytes = (total as u32).to_be_bytes().to_vec();
                    let len_off = first.offset;
                    pieces.push(Piece::Generated {
                        bytes: len_bytes.clone(),
                        note: "png-idat-merge-length".into(),
                    });
                    pieces.extend(next.slice(first.offset + 4, first.offset + 8));
                    let mut h = crc32fast::Hasher::new();
                    h.update(b"IDAT");
                    for c in &run {
                        pieces.extend(
                            next.slice(c.data_offset(), c.data_offset() + c.data_len as u64),
                        );
                        h.update(c.data(&bytes));
                    }
                    let crc = h.finalize().to_be_bytes().to_vec();
                    let crc_off = first.offset + 8 + total;
                    pieces.push(Piece::Generated {
                        bytes: crc.clone(),
                        note: "png-idat-merge-crc".into(),
                    });
                    pieces.extend(next.slice(last.end(), next.len()));
                    next = Candidate::from_pieces(pieces);
                    repairs.push(Repair {
                        rule: "png-idat-merge-length".into(),
                        candidate_offset: len_off,
                        bytes: len_bytes,
                        note: format!("length of merged IDAT = sum of {} payloads", run.len()),
                    });
                    repairs.push(Repair {
                        rule: "png-idat-merge-crc".into(),
                        candidate_offset: crc_off,
                        bytes: crc,
                        note: "CRC-32 over \"IDAT\" + concatenated payloads".into(),
                    });
                    applied.push(UnitSpec::Rewrite {
                        rewrite: MERGE_IDAT.into(),
                    });
                }
            }
        }
        if applied.is_empty() {
            return Err("no unit applies to the current candidate".into());
        }
        Ok(Applied {
            candidate: next,
            repairs,
            applied,
        })
    }
}
