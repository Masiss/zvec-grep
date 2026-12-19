//! Shared utilities.

pub(crate) mod base64_bytes;
mod encoding;
mod filesystem;
mod hash;
mod text;

// Encoding.
pub(crate) use encoding::decode_text;
pub(crate) use encoding::{DecodeFailure, decode_index_text};

// Filesystem.
pub(crate) use filesystem::atomic_write;
pub(crate) use filesystem::directory_exists;
pub(crate) use filesystem::ensure_directory;
pub(crate) use filesystem::file_exists;
pub(crate) use filesystem::open_regular_file;
pub(crate) use filesystem::reject_symlink;
pub(crate) use filesystem::resolve_directory;
pub(crate) use filesystem::sync_directory;

// Hashes.
pub(crate) use hash::bytes_to_hex;
pub(crate) use hash::hex_to_sha256;
pub(crate) use hash::sha256;
pub(crate) use hash::sha256_hex;
pub(crate) use hash::sha256_hex_parts;
pub(crate) use hash::sha256_parts;

// Text.
pub(crate) use text::byte_offset_at_utf16_ceil;
pub(crate) use text::byte_offset_at_utf16_floor;
pub(crate) use text::collapse_whitespace;
pub(crate) use text::line_byte_offsets;
pub(crate) use text::map_text_range;
pub(crate) use text::slice_text;
pub(crate) use text::take_utf16;
pub(crate) use text::text_range_from_offsets;
pub(crate) use text::utf16_len;

/// Locks `mutex`, recovering the guard if a previous holder panicked.
///
/// Replaces the repeated `.lock().unwrap_or_else(PoisonError::into_inner)`
/// boilerplate: a poisoned mutex only means a writer died mid-update, and
/// every caller in this crate already opted into ignoring that.
pub(crate) fn lock_mutex<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn current_username() -> Option<String> {
    let names = if cfg!(windows) {
        ["USERNAME", "USER"]
    } else {
        ["USER", "USERNAME"]
    };
    names.into_iter().find_map(|name| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })
}
