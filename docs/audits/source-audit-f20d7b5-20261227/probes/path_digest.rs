use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

fn canonical(path: &PathBuf, size: u64, modified_ms: Option<u64>) -> String {
    format!("{}\0{}\0{}\n", path.display(), size, modified_ms.unwrap_or_default())
}

fn main() {
    let raw_invalid = PathBuf::from(OsString::from_vec(b"src/\xff.rs".to_vec()));
    let utf8_replacement = PathBuf::from("src/�.rs");
    let left = canonical(&raw_invalid, 20, Some(123));
    let right = canonical(&utf8_replacement, 20, Some(123));
    println!("display_left={:?}", raw_invalid.display().to_string());
    println!("display_right={:?}", utf8_replacement.display().to_string());
    println!("canonical_equal={}", left == right);
}
