use sha2::{Digest, Sha256};

pub(crate) fn sha256_parts<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update(part);
    }
    digest.finalize().into()
}

/// SHA-256 of a single byte slice as raw bytes (the in-memory form; hex is
/// only needed at storage/output boundaries).
pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    sha256_parts([bytes])
}

pub(crate) fn bytes_to_hex(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

/// Parses a stored hex digest back to bytes; `None` for anything that is not
/// exactly one SHA-256 hex string (legacy/corrupt values fail soft to a
/// missing hash, which rehashes the file on the next pass).
pub(crate) fn hex_to_sha256(text: &str) -> Option<[u8; 32]> {
    let decoded = hex::decode(text).ok()?;
    decoded.try_into().ok()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    sha256_hex_parts([bytes])
}

pub(crate) fn sha256_hex_parts<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    hex::encode(sha256_parts(parts))
}

#[cfg(test)]
mod tests {
    use super::sha256_hex;

    #[test]
    fn matches_known_sha256_digests() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
