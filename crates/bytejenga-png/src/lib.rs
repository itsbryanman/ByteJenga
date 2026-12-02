//! PNG adapter for ByteJenga.

pub mod chunks;
pub mod fixtures;
pub mod oracle;
pub mod regions;

use bytejenga_core::transform::{PureTransformer, Transformer};
use bytejenga_core::{Mode, Region};
pub use oracle::{BaselineError, Contract, PngOracle, Raster};
use serde::Serialize;
use std::rc::Rc;

/// Decoder identity. Pinned in Cargo.toml (`png = "=0.18.1"`); a test checks
/// the lockfile agrees.
pub const DECODER_ID: &str = "png@0.18.1 (EXPAND, adler32+crc checked)";
pub const ADAPTER_ID: &str = "bytejenga-png@0.1.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Limits {
    pub max_input_bytes: u64,
    pub max_pixels: u64,
    pub max_canonical_bytes: u64,
    pub max_decoder_bytes: u64,
    pub max_chunks: usize,
}

impl Default for Limits {
    /// Native defaults (proposed, adjusted by measurement; not guarantees).
    fn default() -> Self {
        Limits {
            max_input_bytes: 16 * 1024 * 1024,
            max_pixels: 32_000_000,
            max_canonical_bytes: 128 * 1024 * 1024,
            max_decoder_bytes: 64 * 1024 * 1024,
            max_chunks: 20_000,
        }
    }
}

impl Limits {
    /// Lower defaults for the browser worker.
    pub fn browser() -> Self {
        Limits {
            max_input_bytes: 8 * 1024 * 1024,
            max_pixels: 16_000_000,
            max_canonical_bytes: 64 * 1024 * 1024,
            max_decoder_bytes: 32 * 1024 * 1024,
            max_chunks: 10_000,
        }
    }
}

pub struct Prepared {
    pub oracle: Rc<PngOracle>,
    pub transformer: Rc<dyn Transformer>,
    pub regions: Vec<Region>,
}

/// Validate the original under `contract` and build oracle + transformer.
pub fn prepare(
    original: &[u8],
    contract: Contract,
    mode: Mode,
    limits: Limits,
) -> Result<Prepared, BaselineError> {
    let oracle = Rc::new(PngOracle::prepare(original, contract, limits)?);
    let regions = regions::regions(original, contract, limits.max_chunks);
    let transformer: Rc<dyn Transformer> = match mode {
        Mode::Pure => Rc::new(PureTransformer::new(regions.clone(), ADAPTER_ID)),
        Mode::Structural => Rc::new(regions::StructuralTransformer::new(
            regions.clone(),
            limits.max_chunks,
        )),
    };
    Ok(Prepared {
        oracle,
        transformer,
        regions,
    })
}

/// Known limitations attached to every report.
pub fn limitations(contract: Contract) -> Vec<String> {
    let mut v = vec![
        "Results are local optima of the named search strategy; not a globally smallest file.".to_string(),
        "A rejected removal does not prove the bytes are globally essential: removals can interact.".to_string(),
        "Verified with a single decoder (png@0.18.1); other decoders may treat the candidate differently.".to_string(),
        "Static PNG only; APNG is rejected. Strict policy rejects trailing data after IEND.".to_string(),
    ];
    if contract != Contract::RgbaExactColor {
        v.push("Color/gamma/ICC/orientation metadata is not compared; color-managed appearance may differ.".into());
    }
    if contract == Contract::Decodable {
        v.push("Decodable contract does not require identical pixels.".into());
    }
    v
}

#[derive(Serialize)]
pub struct ChunkInfo {
    pub index: usize,
    pub offset: u64,
    pub length: u32,
    #[serde(rename = "type")]
    pub ctype: String,
    pub crc_ok: bool,
    pub critical: bool,
    pub label: String,
}

#[derive(Serialize)]
pub struct Inspection {
    pub size: u64,
    pub sha256: String,
    pub signature_ok: bool,
    pub scan_error: Option<String>,
    pub trailing_bytes: u64,
    pub strict_valid: Result<String, String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bit_depth: Option<u8>,
    pub color_type: Option<String>,
    pub interlaced: Option<bool>,
    pub chunks: Vec<ChunkInfo>,
    pub baseline: Result<String, String>,
}

/// Read-only structural inspection (never decodes beyond the exact contract).
pub fn inspect(bytes: &[u8], limits: &Limits) -> Inspection {
    let s = chunks::scan(bytes, limits.max_chunks);
    let regs = regions::regions(bytes, Contract::RgbaExact, limits.max_chunks);
    let strict = chunks::validate_strict(bytes, limits);
    let baseline = PngOracle::prepare(bytes, Contract::RgbaExact, *limits)
        .map(|o| format!("exact raster baseline {}", o.baseline_signature()))
        .map_err(|e| e.to_string());
    let ih = strict.as_ref().ok().map(|s| s.ihdr);
    Inspection {
        size: bytes.len() as u64,
        sha256: bytejenga_core::hash::sha256_tagged(bytes),
        signature_ok: s.signature_ok,
        scan_error: s.error.clone(),
        trailing_bytes: s.trailing,
        strict_valid: strict
            .as_ref()
            .map(|_| "valid".to_string())
            .map_err(|e| e.clone()),
        width: ih.map(|i| i.width),
        height: ih.map(|i| i.height),
        bit_depth: ih.map(|i| i.bit_depth),
        color_type: ih.map(|i| i.color_name().to_string()),
        interlaced: ih.map(|i| i.interlace == 1),
        chunks: s
            .chunks
            .iter()
            .map(|c| ChunkInfo {
                index: c.index,
                offset: c.offset,
                length: c.data_len,
                ctype: c.name(),
                crc_ok: c.crc_ok,
                critical: c.is_critical(),
                label: regs
                    .iter()
                    .find(|r| r.kind == "chunk" && r.offset == c.offset)
                    .map(|r| r.label.clone())
                    .unwrap_or_default(),
            })
            .collect(),
        baseline,
    }
}
