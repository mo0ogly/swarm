//! Atomic receipt framing: extent/hash integrity, never authenticated authority.
#![cfg(unix)]
use sha2::{Digest, Sha256};
use sha3::Sha3_512;
use std::{
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
};
const MAGIC: &[u8] = b"SR1\n";
const MAGIC_V2: &[u8] = b"SR2\n";
const DOMAIN_V2: &[u8] = b"SWARM-NATIVE-RECEIPT-SR2\0";
// u64 has at most20 decimal digits; SHA256 is64 lowercase hexadecimal bytes.
// These are file-format widths, not editable execution/retention policies.
const LENGTH_WIDTH: usize = 20;
const HASH_WIDTH: usize = 64;
const HEADER: usize = MAGIC.len() + LENGTH_WIDTH + 1 + HASH_WIDTH + 1;
// SHA3-512 has 64 bytes, represented by 128 lower-case hexadecimal digits.
const HASH_WIDTH_V2: usize = 128;
const HEADER_V2: usize = MAGIC_V2.len() + LENGTH_WIDTH + 1 + HASH_WIDTH_V2 + 1;

/// Static safe diagnostics retain original IO/allocation/parse causes where
/// applicable. Neither file bytes nor private paths are rendered by this layer.
fn invalid(code: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, code)
}

/// Frame complete serialized SR1 receipt bytes for the caller's atomic create-only
/// publication. The header records the ACTUAL body extent and SHA, without an
/// inherited global cap or guessed JSON overhead. Checked allocation/conversion
/// failures return before publication; this computes no identity/permission proof.
pub(crate) fn encode(body: &[u8]) -> io::Result<Vec<u8>> {
    let length =
        u64::try_from(body.len()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let header = format!("SR1\n{length:020}\n{:x}\n", Sha256::digest(body));
    if header.len() != HEADER {
        return Err(invalid("native-receipt-header-representation"));
    }
    let size = HEADER
        .checked_add(body.len())
        .ok_or_else(|| invalid("native-receipt-size-representation"))?;
    let mut raw = Vec::new();
    raw.try_reserve_exact(size).map_err(io::Error::other)?;
    raw.extend_from_slice(header.as_bytes());
    raw.extend_from_slice(body);
    Ok(raw)
}

/// Read one anchored regular receipt handle from offset0. Validate the fixed
/// header and matching current file extent BEFORE allocating the body, then
/// require exact bytes, EOF, hash and stable inode/size/mtime. Unexpected growth,
/// truncation, invalid header/overflow/hash or IO returns refusal, never empty
/// success. Buffer extent comes from the observed serialized receipt rather than
/// a product policy ceiling. Caller owns descriptor closure and domain decoding.
/// This protects against accidental independent corruption and observed races,
/// not a malicious same-UID writer forging both header and body, root substitution
/// before opening, backup rollback, or a deliberately unlimited original payload.
/// SR1 retains its existing digest; SR2 accepts only the versioned domain,
/// exact length digits and LF followed by the body under SHA3-512. The magic
/// selects a single parser and never falls back to another format on refusal.
/// Success returns the original body for the existing typed domain reader.
/// New writers still emit SR1 until a separate activation is qualified.
pub(crate) fn read(file: &mut File) -> io::Result<Vec<u8>> {
    let before = file.metadata()?;
    if !before.is_file() {
        return Err(invalid("native-receipt-not-regular"));
    }
    let mut header = [0u8; HEADER_V2];
    file.read_exact(&mut header[..MAGIC.len()])?;
    let (header_width, is_v2) = match &header[..MAGIC.len()] {
        b"SR1\n" => (HEADER, false),
        b"SR2\n" => (HEADER_V2, true),
        _ => return Err(invalid("native-receipt-header-invalid")),
    };
    file.read_exact(&mut header[MAGIC.len()..header_width])?;
    let header = &header[..header_width];
    if header[MAGIC.len() + LENGTH_WIDTH] != b'\n'
        || header[header_width - 1] != b'\n'
    {
        return Err(invalid("native-receipt-header-invalid"));
    }
    let digits = &header[MAGIC.len()..MAGIC.len() + LENGTH_WIDTH];
    if !digits.iter().all(u8::is_ascii_digit) {
        return Err(invalid("native-receipt-length-invalid"));
    }
    let length = std::str::from_utf8(digits)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        .parse::<u64>()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if length.checked_add(header_width as u64) != Some(before.len()) {
        return Err(invalid("native-receipt-extent-mismatch"));
    }
    let hash = &header[MAGIC.len() + LENGTH_WIDTH + 1..header_width - 1];
    if !hash
        .iter()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
    {
        return Err(invalid("native-receipt-hash-invalid"));
    }
    let size =
        usize::try_from(length).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut body = Vec::new();
    body.try_reserve_exact(size).map_err(io::Error::other)?;
    body.resize(size, 0);
    file.read_exact(&mut body)?;
    let mut extra = [0u8; 1];
    if file.read(&mut extra)? != 0 {
        return Err(invalid("native-receipt-trailing-bytes"));
    }
    let after = file.metadata()?;
    let identity = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if identity(&before) != identity(&after) {
        return Err(invalid("native-receipt-changed-during-read"));
    }
    let matches = if is_v2 {
        matches_v2(digits, &body, hash)
    } else {
        format!("{:x}", Sha256::digest(&body)).as_bytes() == hash
    };
    if !matches {
        return Err(invalid("native-receipt-body-hash-mismatch"));
    }
    Ok(body)
}

/// Check the exact SR2 preimage: fixed domain, validated 20-digit length,
/// LF, and body. Caller has validated the header and lowercase hex spelling.
/// Comparison uses the fixed digest size; no allocation depends on the hash
/// text. Returns a content-integrity comparison only, with no IO or authority.
fn matches_v2(digits: &[u8], body: &[u8], hash: &[u8]) -> bool {
    let mut digest = <Sha3_512 as sha3::Digest>::new();
    sha3::Digest::update(&mut digest, DOMAIN_V2);
    sha3::Digest::update(&mut digest, digits);
    sha3::Digest::update(&mut digest, b"\n");
    sha3::Digest::update(&mut digest, body);
    let output = sha3::Digest::finalize(digest);
    let bytes: &[u8] = output.as_ref();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    hash.len() == bytes.len() * 2
        && hash.chunks_exact(2).zip(bytes).all(|(pair, &byte)| {
            pair[0] == HEX[usize::from(byte >> 4)] && pair[1] == HEX[usize::from(byte & 15)]
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    /// Owned isolated regular file, never a mission/private runtime database.
    fn fixture(raw: &[u8]) -> (std::path::PathBuf, File) {
        let dir = crate::fixture_root("receipt126-");
        let path = dir.join("receipt.json");
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        f.write_all(raw).unwrap();
        f.sync_all().unwrap();
        drop(f);
        let input = File::open(&path).unwrap();
        (path, input)
    }
    /// Positive binary bytes and corruption guards use actual regular handles.
    /// Each injection follows a fresh valid control and retains the original data.
    #[test]
    fn native_receipt_frame_extent_and_hash_refuse_corruption() {
        let original = encode(b"{\"private\":\"owned\"}\0").unwrap();
        for fault in ["hash", "body", "growth", "truncate", "length", "magic"] {
            let (path, mut input) = fixture(&original);
            assert_eq!(read(&mut input).unwrap(), b"{\"private\":\"owned\"}\0");
            drop(input);
            std::fs::remove_file(path).unwrap();
            let mut raw = original.clone();
            match fault {
                "hash" => raw[MAGIC.len() + LENGTH_WIDTH + 1] = b'z',
                "body" => raw[HEADER] ^= 1,
                "growth" => raw.push(b'x'),
                "truncate" => {
                    raw.pop();
                }
                "length" => raw[MAGIC.len()] = b'9',
                "magic" => raw[0] = b'x',
                _ => unreachable!(),
            }
            let (path, mut input) = fixture(&raw);
            let error = read(&mut input).unwrap_err();
            assert!(!error.to_string().contains("private"));
            drop(input);
            std::fs::remove_file(path).unwrap();
        }
    }
    /// Empty body is a framing observation only; the caller's required typed
    /// receipt schema must still refuse it rather than treating it as completion.
    #[test]
    fn native_receipt_empty_extent_is_not_domain_completion() {
        let (path, mut input) = fixture(&encode(b"").unwrap());
        assert!(read(&mut input).unwrap().is_empty());
        drop(input);
        std::fs::remove_file(path).unwrap();
    }

    // Vectors from the coordinator's independent Python hashlib calculation.
    const EMPTY_V2: &str = "67d8c777a45ac36f565af5c9b2b573d649c251012d070987662fb5a9ee5991f97bff967fc34d886a13f5874730bff4c4d39001a84558e95459a6f72ff831ab95";
    const BINARY_V2: &str = "8e318c3efec250610ae9910edf7a1e9111d658a95c7c4bdd4e2a14471a7dde806f33c1b0468b01184af18b169d5336d835666d97ebf4964b30119a3972230a73";
    const BODY: &[u8] = b"{\"fixture\":true}\0";

    /// Assemble independent, synthetic frames with literal digests. This is
    /// fixture-only, not an SR2 writer or an assertion of business authority.
    fn vector(body: &[u8], hash: &str) -> Vec<u8> {
        let mut frame = format!("SR2\n{:020}\n{hash}\n", body.len()).into_bytes();
        frame.extend_from_slice(body);
        frame
    }

    /// Read one owned fixture and close before removing its source file.
    fn read_fixture(frame: &[u8]) -> io::Result<Vec<u8>> {
        let (path, mut input) = fixture(frame);
        let result = read(&mut input);
        drop(input);
        std::fs::remove_file(path).unwrap();
        result
    }

    #[test]
    fn native_receipt_sr2_independent_vectors_and_sr1_writer_unchanged() {
        assert_eq!(read_fixture(&vector(b"", EMPTY_V2)).unwrap(), b"");
        let binary = vector(BODY, BINARY_V2);
        assert_eq!(read_fixture(&binary).unwrap(), BODY);
        let sr1 = encode(BODY).unwrap();
        assert!(sr1.starts_with(b"SR1\n"));
        assert_eq!(read_fixture(&sr1).unwrap(), BODY);
    }

    #[test]
    fn native_receipt_sr2_invalid_frames_refuse_and_recover() {
        let original = vector(BODY, BINARY_V2);
        for fault in ["unknown", "old-magic", "digit", "extent", "overflow", "hash-case", "hash", "body", "trailing", "truncated", "short-header", "separator"] {
            assert_eq!(read_fixture(&original).unwrap(), BODY);
            let mut raw = original.clone();
            match fault {
                "unknown" => raw[2] = b'9',
                "old-magic" => raw[2] = b'1',
                "digit" => raw[4] = b'x',
                "extent" => raw[23] = b'8',
                "overflow" => raw[4..24].fill(b'9'),
                "hash-case" => raw[25] = b'A',
                "hash" => raw[25] = b'0',
                "body" => raw[HEADER_V2] ^= 1,
                "trailing" => raw.push(b'x'),
                "truncated" => { raw.pop(); }
                "short-header" => raw.truncate(20),
                "separator" => raw[24] = b'x',
                _ => unreachable!(),
            }
            let error = read_fixture(&raw).expect_err("invalid SR2 fixture refused");
            if fault == "short-header" {
                assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
            } else {
                assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            }
            assert!(!error.to_string().contains("fixture"));
            assert_eq!(read_fixture(&original).unwrap(), BODY);
            assert_eq!(read_fixture(&encode(BODY).unwrap()).unwrap(), BODY);
        }
    }
}
