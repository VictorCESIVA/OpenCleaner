//! SHA-256 helpers. Port of `OpenCleaner.Core.HashHelper`.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

const BUFFER: usize = 64 * 1024;
const PARTIAL_WINDOW: usize = 4 * 1024;

/// Streams a file and returns an uppercase hexadecimal SHA-256 digest.
pub fn compute_hash(path: &str) -> Result<String, std::io::Error> {
    let mut file = std::fs::File::open(Path::new(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUFFER];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode_upper(hasher.finalize()))
}

/// Fast fingerprint: hashes the first and last 4 KiB of a file (the whole file
/// when it is at most 8 KiB). Used to pre-filter same-size files before full
/// hashing in the duplicate finder.
pub fn compute_partial_hash(path: &str) -> Result<String, std::io::Error> {
    let mut file = std::fs::File::open(Path::new(path))?;
    let len = file.metadata()?.len();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; PARTIAL_WINDOW];
    if len <= (PARTIAL_WINDOW * 2) as u64 {
        let n = file.read(&mut buf)?;
        hasher.update(&buf[..n]);
    } else {
        let n = file.read(&mut buf)?;
        hasher.update(&buf[..n]);
        file.seek(SeekFrom::End(-(PARTIAL_WINDOW as i64)))?;
        let mut tail = vec![0u8; PARTIAL_WINDOW];
        let n = file.read(&mut tail)?;
        hasher.update(&tail[..n]);
    }
    Ok(hex::encode_upper(hasher.finalize()))
}

pub fn hash_bytes(data: &[u8]) -> String {
    hex::encode_upper(Sha256::digest(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_known_content() {
        // SHA-256 of "abc"
        assert_eq!(
            hash_bytes(b"abc"),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
    }

    #[test]
    fn full_and_partial_match_for_small_file() {
        let p = std::env::temp_dir().join(format!("oc-hash-{}.txt", std::process::id()));
        std::fs::write(&p, b"hello world").unwrap();
        let path = p.to_string_lossy();
        assert_eq!(
            compute_hash(&path).unwrap(),
            compute_partial_hash(&path).unwrap()
        );
        std::fs::remove_file(p).unwrap();
    }
}
