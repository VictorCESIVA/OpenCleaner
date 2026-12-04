//! Recovery code generation/formatting. Port of `RecoveryCode`.

use rand::RngCore;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

pub fn generate() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    format_bytes(&bytes)
}

pub fn format_bytes(data: &[u8]) -> String {
    let encoded = encode(data);
    let mut groups = Vec::with_capacity((encoded.len() + 3) / 4);
    for chunk in encoded.as_bytes().chunks(4) {
        groups.push(String::from_utf8_lossy(chunk).into_owned());
    }
    groups.join("-")
}

fn encode(data: &[u8]) -> String {
    if data.is_empty() {
        return String::new();
    }
    let mut result = String::with_capacity((data.len() * 8 + 4) / 5);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &value in data {
        buffer = (buffer << 8) | value as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            result.push(ALPHABET[((buffer >> bits) & 0x1F) as usize] as char);
        }
    }
    if bits > 0 {
        result.push(ALPHABET[((buffer << (5 - bits)) & 0x1F) as usize] as char);
    }
    result
}

/// Strips separators, uppercases, and applies the Crockford letter mappings.
pub fn normalize(code: &str) -> Result<String, String> {
    let mut out = String::with_capacity(code.len());
    for raw in code.chars() {
        if matches!(raw, '-' | ' ' | '\t' | '\r' | '\n') {
            continue;
        }
        let mut c = raw.to_ascii_uppercase();
        if c == 'O' {
            c = '0';
        }
        if c == 'I' || c == 'L' {
            c = '1';
        }
        if !ALPHABET.contains(&(c as u8)) {
            return Err("Invalid recovery code character".to_owned());
        }
        out.push(c);
    }
    if out.is_empty() {
        return Err("The recovery code is empty".to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_code_has_expected_shape() {
        let code = generate();
        let normalized = normalize(&code).unwrap();
        assert_eq!(normalized.len(), 52); // ceil(256/5)
        assert!(code.contains('-'));
    }

    #[test]
    fn normalization_maps_ambiguous_letters() {
        assert_eq!(normalize("o0-i1lL").unwrap(), "001111");
        assert!(normalize("not-valid!").is_err());
    }
}
