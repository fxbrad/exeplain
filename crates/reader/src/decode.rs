use std::io::Read;

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Base64,
    Hex,
    Xor,
    Gzip,
    Zlib,
    Deflate,
    Reverse,
}

pub fn decode(input: &[u8], method: Method, key: &str, limit: usize) -> Result<Vec<u8>, String> {
    match method {
        Method::Base64 => {
            let config = GeneralPurposeConfig::new()
                .with_decode_padding_mode(DecodePaddingMode::Indifferent)
                .with_decode_allow_trailing_bits(true);
            let mut clean: Vec<u8> = input
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            for byte in &mut clean {
                *byte = match *byte {
                    b'-' => b'+',
                    b'_' => b'/',
                    other => other,
                };
            }
            GeneralPurpose::new(&alphabet::STANDARD, config)
                .decode(clean)
                .map_err(|e| format!("not valid base64: {e}"))
        }
        Method::Hex => {
            let digits: Vec<u8> = input
                .iter()
                .filter(|b| !b.is_ascii_whitespace() && !matches!(b, b',' | b':'))
                .map(|b| (*b as char).to_digit(16).map(|d| d as u8))
                .collect::<Option<_>>()
                .ok_or("not valid hex")?;
            if !digits.len().is_multiple_of(2) {
                return Err("hex has an odd number of digits".into());
            }
            Ok(digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect())
        }
        Method::Xor => {
            let key = match key.strip_prefix("0x") {
                Some(hex) => decode(hex.as_bytes(), Method::Hex, "", limit)?,
                None => key.as_bytes().to_vec(),
            };
            if key.is_empty() {
                return Err("xor needs a key".into());
            }
            Ok(input
                .iter()
                .zip(key.iter().cycle())
                .map(|(a, b)| a ^ b)
                .collect())
        }
        Method::Gzip => inflate(flate2::read::GzDecoder::new(input), limit),
        Method::Zlib => inflate(flate2::read::ZlibDecoder::new(input), limit),
        Method::Deflate => inflate(flate2::read::DeflateDecoder::new(input), limit),
        Method::Reverse => Ok(input.iter().rev().copied().collect()),
    }
}

fn inflate(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    bounded(reader, limit).map_err(|e| format!("could not decompress: {e}"))
}

pub fn bounded(reader: impl Read, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut out)?;
    if out.len() > limit {
        return Err(std::io::Error::other("too large"));
    }
    Ok(out)
}
