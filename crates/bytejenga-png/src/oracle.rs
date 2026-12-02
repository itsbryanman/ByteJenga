//! PNG preservation contracts and the oracle that enforces them.

use crate::chunks::{scan, validate_strict, Structure};
use crate::{Limits, ADAPTER_ID, DECODER_ID};
use bytejenga_core::hash::{hex, sha256};
use bytejenga_core::{Oracle, Verdict};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Contract {
    /// Same width, height, sample depth and canonical RGBA samples.
    RgbaExact,
    /// RgbaExact plus byte-identical designated color/display metadata.
    RgbaExactColor,
    /// Strict structure and successful decode; pixels may differ.
    Decodable,
}

/// Chunks whose bytes the color/display-metadata contract preserves.
pub const DISPLAY_METADATA: [&[u8; 4]; 10] = [
    b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP", b"mDCV", b"cLLI", b"sBIT", b"pHYs", b"eXIf",
];

impl Contract {
    pub fn id(&self) -> &'static str {
        match self {
            Contract::RgbaExact => "png-rgba-exact-v1",
            Contract::RgbaExactColor => "png-rgba-exact-color-v1",
            Contract::Decodable => "png-decodable-v1",
        }
    }

    pub fn parse(s: &str) -> Option<Contract> {
        match s {
            "png-rgba-exact" | "png-rgba-exact-v1" => Some(Contract::RgbaExact),
            "png-rgba-exact-color" | "png-rgba-exact-color-v1" => Some(Contract::RgbaExactColor),
            "png-decodable" | "png-decodable-v1" => Some(Contract::Decodable),
            _ => None,
        }
    }

    pub fn all() -> [Contract; 3] {
        [
            Contract::RgbaExact,
            Contract::RgbaExactColor,
            Contract::Decodable,
        ]
    }

    pub fn title(&self) -> &'static str {
        match self {
            Contract::RgbaExact => "Same exact pixels",
            Contract::RgbaExactColor => "Same exact pixels + color metadata",
            Contract::Decodable => "Still decodes (pixels may change)",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Contract::RgbaExact => "Strict PNG structure (signature, CRCs, ordering, no trailing data) and a successful decode by png@0.18.1 with EXPAND; the canonical raster (width, height, sample depth 8 or 16, RGBA samples including RGB under fully transparent pixels) must be byte-identical to the original's. Color/gamma/ICC/orientation metadata is NOT compared, so appearance in color-managed viewers may differ.",
            Contract::RgbaExactColor => "Everything in png-rgba-exact-v1, plus the exact bytes and order of every gAMA, cHRM, sRGB, iCCP, cICP, mDCV, cLLI, sBIT, pHYs and eXIf chunk must be preserved.",
            Contract::Decodable => "Strict PNG structure and a successful decode only. Pixels may differ from the original. This is NOT an equivalence contract.",
        }
    }
}

/// Canonical decoded raster: RGBA with 8- or 16-bit (big-endian) samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub depth: u8,
    pub rgba: Vec<u8>,
}

impl Raster {
    pub fn signature(&self) -> String {
        let mut h = Vec::with_capacity(16 + 32);
        h.extend_from_slice(b"bjrgba1\0");
        h.extend_from_slice(&self.width.to_be_bytes());
        h.extend_from_slice(&self.height.to_be_bytes());
        h.push(self.depth);
        h.extend_from_slice(&sha256(&self.rgba));
        format!("sha256:{}", hex(&sha256(&h)))
    }

    /// 8-bit RGBA for display (16-bit samples use their high byte).
    pub fn to_rgba8(&self) -> Vec<u8> {
        if self.depth == 8 {
            self.rgba.clone()
        } else {
            self.rgba.chunks(2).map(|s| s[0]).collect()
        }
    }
}

#[derive(Debug)]
pub enum DecodeError {
    /// The candidate is not a decodable PNG.
    Invalid(String),
    /// A resource limit prevented a decision.
    Limit(String),
}

/// Decode a strictly-validated PNG to the canonical raster.
pub fn decode_canonical(
    bytes: &[u8],
    st: &Structure,
    limits: &Limits,
) -> Result<Raster, DecodeError> {
    let mut opts = png::DecodeOptions::default();
    opts.set_ignore_adler32(false);
    opts.set_ignore_crc(false);
    let mut dec = png::Decoder::new_with_options(Cursor::new(bytes), opts);
    dec.set_limits(png::Limits {
        bytes: limits.max_decoder_bytes as usize,
    });
    dec.set_transformations(png::Transformations::EXPAND);
    let map = |e: png::DecodingError| match e {
        png::DecodingError::LimitsExceeded => {
            DecodeError::Limit("decoder memory limit exceeded".into())
        }
        other => DecodeError::Invalid(other.to_string()),
    };
    let mut reader = dec.read_info().map_err(map)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| DecodeError::Limit("output size overflow".into()))?;
    if size as u64 > limits.max_canonical_bytes {
        return Err(DecodeError::Limit("decoded buffer exceeds limit".into()));
    }
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(map)?;
    reader.finish().map_err(map)?;
    if info.width != st.ihdr.width || info.height != st.ihdr.height {
        return Err(DecodeError::Invalid(
            "decoder dimensions disagree with IHDR".into(),
        ));
    }
    let depth = match info.bit_depth {
        png::BitDepth::Eight => 8u8,
        png::BitDepth::Sixteen => 16u8,
        other => {
            return Err(DecodeError::Invalid(format!(
                "unexpected output depth {:?}",
                other
            )))
        }
    };
    let bps = (depth / 8) as usize;
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => {
            return Err(DecodeError::Invalid("indexed output after EXPAND".into()))
        }
    };
    let w = info.width as usize;
    let h = info.height as usize;
    let line = info.line_size;
    let max = if bps == 2 { [0xff, 0xff] } else { [0xff, 0x00] };
    let mut rgba = Vec::with_capacity(w * h * 4 * bps);
    for y in 0..h {
        let row = &buf[y * line..y * line + w * channels * bps];
        for x in 0..w {
            let px = &row[x * channels * bps..(x + 1) * channels * bps];
            let s = |i: usize| &px[i * bps..(i + 1) * bps];
            match channels {
                1 => {
                    rgba.extend_from_slice(s(0));
                    rgba.extend_from_slice(s(0));
                    rgba.extend_from_slice(s(0));
                    rgba.extend_from_slice(&max[..bps]);
                }
                2 => {
                    rgba.extend_from_slice(s(0));
                    rgba.extend_from_slice(s(0));
                    rgba.extend_from_slice(s(0));
                    rgba.extend_from_slice(s(1));
                }
                3 => {
                    rgba.extend_from_slice(px);
                    rgba.extend_from_slice(&max[..bps]);
                }
                _ => rgba.extend_from_slice(px),
            }
        }
    }
    Ok(Raster {
        width: info.width,
        height: info.height,
        depth,
        rgba,
    })
}

/// Designated display metadata chunks (type + data) in order.
fn display_metadata(bytes: &[u8], st: &Structure) -> Vec<([u8; 4], Vec<u8>)> {
    st.chunks
        .iter()
        .filter(|c| DISPLAY_METADATA.iter().any(|t| c.is(t)))
        .map(|c| (c.ctype, c.data(bytes).to_vec()))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BaselineError {
    /// Original fails the strict validity policy.
    Invalid { reason: String },
    /// Valid-looking but outside the supported subset (APNG, limits...).
    Unsupported { reason: String },
    /// Rejected by resource limits before allocation.
    Limit { reason: String },
}

impl std::fmt::Display for BaselineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BaselineError::Invalid { reason } => {
                write!(f, "original fails strict validation: {}", reason)
            }
            BaselineError::Unsupported { reason } => write!(f, "unsupported input: {}", reason),
            BaselineError::Limit { reason } => {
                write!(f, "input rejected by resource limits: {}", reason)
            }
        }
    }
}

pub struct PngOracle {
    contract: Contract,
    limits: Limits,
    baseline: Raster,
    baseline_signature: String,
    baseline_metadata: Vec<([u8; 4], Vec<u8>)>,
    original_sha: String,
    config_key: String,
}

impl PngOracle {
    /// Validate the original and derive the baseline.
    pub fn prepare(
        original: &[u8],
        contract: Contract,
        limits: Limits,
    ) -> Result<PngOracle, BaselineError> {
        if original.len() as u64 > limits.max_input_bytes {
            return Err(BaselineError::Limit {
                reason: format!(
                    "{} bytes exceeds the {} byte input limit",
                    original.len(),
                    limits.max_input_bytes
                ),
            });
        }
        let s = scan(original, limits.max_chunks);
        if crate::chunks::is_apng(&s) {
            return Err(BaselineError::Unsupported {
                reason: "animated PNG (APNG); only static PNG is supported".into(),
            });
        }
        let st = validate_strict(original, &limits).map_err(|reason| {
            if reason.contains("exceeds limit") || reason.contains("larger than") {
                BaselineError::Limit { reason }
            } else {
                BaselineError::Invalid { reason }
            }
        })?;
        let baseline = decode_canonical(original, &st, &limits).map_err(|e| match e {
            DecodeError::Invalid(reason) => BaselineError::Invalid { reason },
            DecodeError::Limit(reason) => BaselineError::Limit { reason },
        })?;
        let baseline_signature = baseline.signature();
        let original_sha = bytejenga_core::hash::sha256_tagged(original);
        let config_key = format!(
            "{}|{}|{}|{}|{:?}",
            contract.id(),
            DECODER_ID,
            ADAPTER_ID,
            original_sha,
            limits
        );
        Ok(PngOracle {
            contract,
            baseline_metadata: display_metadata(original, &st),
            limits,
            baseline,
            baseline_signature,
            original_sha,
            config_key,
        })
    }

    pub fn contract(&self) -> Contract {
        self.contract
    }
    pub fn baseline(&self) -> &Raster {
        &self.baseline
    }
    pub fn baseline_signature(&self) -> &str {
        &self.baseline_signature
    }
    pub fn original_sha(&self) -> &str {
        &self.original_sha
    }
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Decode any candidate for preview (only after strict validation).
    pub fn decode_for_preview(&self, bytes: &[u8]) -> Result<Raster, String> {
        let st = validate_strict(bytes, &self.limits)?;
        decode_canonical(bytes, &st, &self.limits).map_err(|e| format!("{:?}", e))
    }

    fn evaluate_inner(&self, bytes: &[u8]) -> Verdict {
        let st = match validate_strict(bytes, &self.limits) {
            Ok(s) => s,
            Err(e) => return Verdict::fail("structure", e),
        };
        let raster = match decode_canonical(bytes, &st, &self.limits) {
            Ok(r) => r,
            Err(DecodeError::Invalid(e)) => {
                return Verdict::fail("decode", format!("decode failed: {}", e))
            }
            Err(DecodeError::Limit(e)) => return Verdict::indeterminate("decode", e),
        };
        let sig = raster.signature();
        match self.contract {
            Contract::Decodable => {
                let mut v = Verdict::pass(Some(sig));
                v.reason = "strict structure valid and decodes".into();
                v
            }
            Contract::RgbaExact | Contract::RgbaExactColor => {
                if raster.width != self.baseline.width || raster.height != self.baseline.height {
                    return Verdict::fail(
                        "compare",
                        format!(
                            "dimensions {}x{} differ from original {}x{}",
                            raster.width, raster.height, self.baseline.width, self.baseline.height
                        ),
                    );
                }
                if raster.depth != self.baseline.depth {
                    return Verdict::fail("compare", "sample depth differs");
                }
                // Exact byte comparison, not just a hash.
                if raster.rgba != self.baseline.rgba {
                    let diff = raster
                        .rgba
                        .iter()
                        .zip(&self.baseline.rgba)
                        .filter(|(a, b)| a != b)
                        .count();
                    return Verdict::fail(
                        "compare",
                        format!("{} canonical RGBA sample bytes differ", diff),
                    );
                }
                if self.contract == Contract::RgbaExactColor {
                    let md = display_metadata(bytes, &st);
                    if md != self.baseline_metadata {
                        return Verdict::fail(
                            "compare",
                            "designated color/display metadata changed",
                        );
                    }
                }
                let mut v = Verdict::pass(Some(sig));
                v.reason = match self.contract {
                    Contract::RgbaExactColor => {
                        "identical canonical RGBA and color metadata".into()
                    }
                    _ => "identical canonical RGBA".into(),
                };
                v
            }
        }
    }
}

impl Oracle for PngOracle {
    fn contract_id(&self) -> &str {
        self.contract.id()
    }
    fn decoder_id(&self) -> &str {
        DECODER_ID
    }
    fn adapter_id(&self) -> &str {
        ADAPTER_ID
    }
    fn config_key(&self) -> String {
        self.config_key.clone()
    }
    fn evaluate(&self, candidate: &[u8]) -> Verdict {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.evaluate_inner(candidate)
            })) {
                Ok(v) => v,
                Err(_) => {
                    Verdict::indeterminate("decode", "decoder panicked; treated as indeterminate")
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.evaluate_inner(candidate)
        }
    }
}
