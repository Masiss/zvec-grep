use std::ffi::CStr;
use std::fmt;
use std::marker::PhantomData;
use std::ptr;

use crate::doc::Doc;
use crate::error::{Error, ErrorCode, Result, check_error, to_cstring};
use crate::multi_query::MultiQuery;
use crate::query::{GroupBySearchQuery, SearchQuery};
use crate::schema::{CollectionSchema, FieldSchema, IndexParams};

// Declared here rather than in zvec-rust-sys (registry-pinned upstream):
// the symbol is provided by the workspace SDK (native patch 0028).
// On Unix it is resolved lazily via dlsym so that linking/loading against an
// older SDK fails with a clear error instead of an undefined-symbol abort.
type UpsertOwnedFn = unsafe extern "C" fn(
    *mut zvec_rust_sys::zvec_collection_t,
    *mut *mut zvec_rust_sys::zvec_doc_t,
    usize,
    *mut *mut zvec_rust_sys::zvec_write_result_t,
    *mut usize,
) -> zvec_rust_sys::zvec_error_code_t;
type FreshStagingUpsertFn = UpsertOwnedFn;
type FreshStagingFinishFn =
    unsafe extern "C" fn(*mut zvec_rust_sys::zvec_collection_t) -> zvec_rust_sys::zvec_error_code_t;
type SetFreshStagingFn = unsafe extern "C" fn(
    *mut zvec_rust_sys::zvec_collection_options_t,
    *const std::ffi::c_char,
) -> zvec_rust_sys::zvec_error_code_t;

#[cfg(not(unix))]
extern "C" {
    fn zvec_collection_upsert_owned(
        collection: *mut zvec_rust_sys::zvec_collection_t,
        docs: *mut *mut zvec_rust_sys::zvec_doc_t,
        doc_count: usize,
        results: *mut *mut zvec_rust_sys::zvec_write_result_t,
        result_count: *mut usize,
    ) -> zvec_rust_sys::zvec_error_code_t;
}

#[cfg(unix)]
fn resolve_upsert_owned() -> Option<UpsertOwnedFn> {
    use std::sync::OnceLock;
    extern "C" {
        fn dlsym(
            handle: *mut std::ffi::c_void,
            symbol: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    static RESOLVED: OnceLock<Option<usize>> = OnceLock::new();
    let addr = *RESOLVED.get_or_init(|| {
        // RTLD_DEFAULT ((void*)0): search the global symbol table, which
        // includes the already-loaded native SDK library.
        let sym = unsafe {
            dlsym(
                std::ptr::null_mut(),
                c"zvec_collection_upsert_owned".as_ptr(),
            )
        };
        (!sym.is_null()).then(|| sym as usize)
    });
    addr.map(|a| unsafe { std::mem::transmute::<usize, UpsertOwnedFn>(a) })
}

fn upsert_owned_entry() -> Result<UpsertOwnedFn> {
    #[cfg(unix)]
    {
        resolve_upsert_owned().ok_or_else(|| Error {
            code: ErrorCode::NotSupported,
            message: "native SDK lacks zvec_collection_upsert_owned (requires patch 0028)".into(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(zvec_collection_upsert_owned as UpsertOwnedFn)
    }
}

#[cfg(unix)]
fn resolve_staging_symbol<T: Copy>(name: &'static std::ffi::CStr) -> Option<T> {
    use std::sync::OnceLock;
    extern "C" {
        fn dlsym(
            handle: *mut std::ffi::c_void,
            symbol: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    static FRESH_UPSERT: OnceLock<Option<usize>> = OnceLock::new();
    static FINISH: OnceLock<Option<usize>> = OnceLock::new();
    static SETTER: OnceLock<Option<usize>> = OnceLock::new();
    let slot = if name.to_bytes() == b"zvec_collection_upsert_staging_owned" {
        &FRESH_UPSERT
    } else if name.to_bytes() == b"zvec_collection_finish_staging" {
        &FINISH
    } else {
        &SETTER
    };
    let address = (*slot.get_or_init(|| {
        let symbol = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        (!symbol.is_null()).then_some(symbol as usize)
    }))?;
    Some(unsafe { std::mem::transmute_copy::<usize, T>(&address) })
}

fn staging_upsert_entry() -> Result<FreshStagingUpsertFn> {
    #[cfg(unix)]
    {
        resolve_staging_symbol(c"zvec_collection_upsert_staging_owned").ok_or_else(|| Error {
            code: ErrorCode::NotSupported,
            message: "native SDK lacks fresh-staging owned upsert (requires patch 0037)".into(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(zvec_collection_upsert_staging_owned as FreshStagingUpsertFn)
    }
}

fn staging_finish_entry() -> Result<FreshStagingFinishFn> {
    #[cfg(unix)]
    {
        resolve_staging_symbol(c"zvec_collection_finish_staging").ok_or_else(|| Error {
            code: ErrorCode::NotSupported,
            message: "native SDK lacks staging finalization (requires patch 0037)".into(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(zvec_collection_finish_staging as FreshStagingFinishFn)
    }
}

fn fresh_staging_setter() -> Result<SetFreshStagingFn> {
    #[cfg(unix)]
    {
        resolve_staging_symbol(c"zvec_collection_options_set_fresh_staging").ok_or_else(|| Error {
            code: ErrorCode::NotSupported,
            message: "native SDK lacks fresh-staging options (requires patch 0037)".into(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(zvec_collection_options_set_fresh_staging as SetFreshStagingFn)
    }
}

#[cfg(not(unix))]
extern "C" {
    fn zvec_collection_upsert_staging_owned(
        collection: *mut zvec_rust_sys::zvec_collection_t,
        docs: *mut *mut zvec_rust_sys::zvec_doc_t,
        doc_count: usize,
        results: *mut *mut zvec_rust_sys::zvec_write_result_t,
        result_count: *mut usize,
    ) -> zvec_rust_sys::zvec_error_code_t;
    fn zvec_collection_finish_staging(
        collection: *mut zvec_rust_sys::zvec_collection_t,
    ) -> zvec_rust_sys::zvec_error_code_t;
    fn zvec_collection_options_set_fresh_staging(
        options: *mut zvec_rust_sys::zvec_collection_options_t,
        staging_root: *const std::ffi::c_char,
    ) -> zvec_rust_sys::zvec_error_code_t;
}

/// Options for creating or opening a collection.
pub struct CollectionOptions {
    pub(crate) handle: *mut zvec_rust_sys::zvec_collection_options_t,
    pub(crate) fresh_staging: bool,
}

impl CollectionOptions {
    /// Creates new collection options with default values.
    pub fn new() -> Result<Self> {
        let handle = unsafe { zvec_rust_sys::zvec_collection_options_create() };
        if handle.is_null() {
            return Err(Error {
                code: ErrorCode::InternalError,
                message: "failed to create collection options".into(),
            });
        }
        Ok(CollectionOptions {
            handle,
            fresh_staging: false,
        })
    }

    /// Restricts writes to the owned fresh-build staging API for this root.
    pub fn set_fresh_staging(&mut self, root: &str) -> Result<()> {
        let root = to_cstring(root)?;
        let setter = fresh_staging_setter()?;
        check_error(unsafe { setter(self.handle, root.as_ptr()) })?;
        self.fresh_staging = true;
        Ok(())
    }

    /// Sets whether to enable memory mapping.
    pub fn set_enable_mmap(&mut self, enable: bool) -> Result<()> {
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_options_set_enable_mmap(self.handle, enable)
        })
    }

    /// Returns whether memory mapping is enabled.
    pub fn enable_mmap(&self) -> bool {
        unsafe { zvec_rust_sys::zvec_collection_options_get_enable_mmap(self.handle) }
    }

    /// Sets the maximum buffer size in bytes.
    pub fn set_max_buffer_size(&mut self, size: u64) -> Result<()> {
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_options_set_max_buffer_size(self.handle, size as usize)
        })
    }

    /// Returns the maximum buffer size in bytes.
    pub fn max_buffer_size(&self) -> u64 {
        unsafe { zvec_rust_sys::zvec_collection_options_get_max_buffer_size(self.handle) as u64 }
    }

    /// Sets whether the collection is read-only.
    pub fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_options_set_read_only(self.handle, read_only)
        })
    }

    /// Returns whether the collection is read-only.
    pub fn read_only(&self) -> bool {
        unsafe { zvec_rust_sys::zvec_collection_options_get_read_only(self.handle) }
    }

    /// Sets whether newly created segments write a per-document recovery WAL.
    /// Disable only for unpublished build generations that are discarded after interruption.
    pub fn set_enable_wal(&mut self, enable: bool) -> Result<()> {
        unsafe extern "C" {
            fn zvec_collection_options_set_enable_wal(
                options: *mut zvec_rust_sys::zvec_collection_options_t,
                enable: bool,
            ) -> zvec_rust_sys::zvec_error_code_t;
        }
        check_error(unsafe { zvec_collection_options_set_enable_wal(self.handle, enable) })
    }
}

impl Drop for CollectionOptions {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { zvec_rust_sys::zvec_collection_options_destroy(self.handle) };
        }
    }
}

/// Statistics about a single index in a collection.
#[derive(Debug, Clone)]
pub struct IndexStat {
    pub name: String,
    pub completeness: f32,
}

/// Statistics about a collection.
#[derive(Debug, Clone)]
pub struct CollectionStats {
    pub doc_count: u64,
    pub indexes: Vec<IndexStat>,
}

/// Per-document result of a write operation.
#[derive(Debug, Clone)]
pub struct DocWriteResult {
    pub success: bool,
    pub code: ErrorCode,
    pub message: String,
}

impl DocWriteResult {
    /// Returns `true` if this individual write succeeded.
    pub fn is_success(&self) -> bool {
        self.success
    }
}

/// Result of a write operation (insert/update/upsert/delete).
#[derive(Debug, Clone)]
pub struct WriteResult {
    pub success_count: u64,
    pub error_count: u64,
    pub results: Vec<DocWriteResult>,
}

/// One group of grouped vector search results.
///
/// Returned by [`Collection::group_by_query`].
pub struct SearchGroup {
    /// String representation of the grouping value, as the engine renders it.
    pub group_by_value: String,
    /// Documents in this group, ordered by vector similarity.
    pub docs: Vec<Doc>,
}

impl fmt::Debug for SearchGroup {
    // Prints the grouping value and how many documents it matched. Hand-written
    // because `Doc` has no `Debug` implementation; the documents themselves are
    // reachable through `SearchGroup::docs`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchGroup")
            .field("group_by_value", &self.group_by_value)
            .field("doc_count", &self.docs.len())
            .finish()
    }
}

/// A zvec collection for storing and querying vector data.
///
/// Collections are the primary data container in zvec. They hold documents
/// with typed fields and support vector similarity search.
///
/// The collection is automatically closed when dropped.
pub struct Collection {
    handle: *mut zvec_rust_sys::zvec_collection_t,
    fresh_staging: bool,
}

impl Collection {
    /// Returns the raw FFI handle.
    ///
    /// # Safety
    /// The caller must not use the handle after the `Collection` is dropped.
    pub unsafe fn as_raw(&self) -> *mut zvec_rust_sys::zvec_collection_t {
        self.handle
    }

    /// Creates a `Collection` from a raw FFI handle.
    ///
    /// # Safety
    /// The caller must ensure the handle is valid and was created by the zvec C API.
    /// The `Collection` takes ownership and will call `zvec_collection_close` on drop.
    pub unsafe fn from_raw(handle: *mut zvec_rust_sys::zvec_collection_t) -> Self {
        Collection {
            handle,
            fresh_staging: false,
        }
    }

    /// Creates a new collection and opens it.
    pub fn create_and_open(
        path: &str,
        schema: &CollectionSchema,
        options: Option<&CollectionOptions>,
    ) -> Result<Self> {
        let c_path = to_cstring(path)?;
        let c_options = options.map(|o| o.handle as *const _).unwrap_or(ptr::null());

        let mut handle: *mut zvec_rust_sys::zvec_collection_t = ptr::null_mut();
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_create_and_open(
                c_path.as_ptr(),
                schema.handle,
                c_options,
                &mut handle,
            )
        })?;

        Ok(Collection {
            handle,
            fresh_staging: options.is_some_and(|value| value.fresh_staging),
        })
    }

    /// Opens an existing collection.
    pub fn open(path: &str, options: Option<&CollectionOptions>) -> Result<Self> {
        let c_path = to_cstring(path)?;
        let c_options = options.map(|o| o.handle as *const _).unwrap_or(ptr::null());

        let mut handle: *mut zvec_rust_sys::zvec_collection_t = ptr::null_mut();
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_open(c_path.as_ptr(), c_options, &mut handle)
        })?;

        Ok(Collection {
            handle,
            fresh_staging: options.is_some_and(|value| value.fresh_staging),
        })
    }

    /// Finalizes native indexes for a private staging generation.
    pub fn finish_staging(&self) -> Result<()> {
        if !self.fresh_staging {
            return Err(Error {
                code: ErrorCode::FailedPrecondition,
                message: "collection was not opened in fresh-staging mode".into(),
            });
        }
        let finish = staging_finish_entry()?;
        check_error(unsafe { finish(self.handle) })
    }

    /// Flushes collection data to disk.
    pub fn flush(&self) -> Result<()> {
        check_error(unsafe { zvec_rust_sys::zvec_collection_flush(self.handle) })
    }

    /// Returns the collection schema.
    pub fn schema(&self) -> Result<CollectionSchema> {
        let mut schema_handle: *mut zvec_rust_sys::zvec_collection_schema_t = ptr::null_mut();
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_get_schema(self.handle, &mut schema_handle)
        })?;
        Ok(CollectionSchema::from_owned(schema_handle))
    }

    /// Returns collection statistics.
    pub fn stats(&self) -> Result<CollectionStats> {
        let mut stats_handle: *mut zvec_rust_sys::zvec_collection_stats_t = ptr::null_mut();
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_get_stats(self.handle, &mut stats_handle)
        })?;

        let doc_count = unsafe { zvec_rust_sys::zvec_collection_stats_get_doc_count(stats_handle) };
        let index_count =
            unsafe { zvec_rust_sys::zvec_collection_stats_get_index_count(stats_handle) };

        let mut indexes = Vec::with_capacity(index_count);

        for i in 0..index_count {
            let name_ptr =
                unsafe { zvec_rust_sys::zvec_collection_stats_get_index_name(stats_handle, i) };
            let name = if name_ptr.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(name_ptr).to_string_lossy().into_owned() }
            };

            let completeness = unsafe {
                zvec_rust_sys::zvec_collection_stats_get_index_completeness(stats_handle, i)
            };
            indexes.push(IndexStat { name, completeness });
        }

        unsafe { zvec_rust_sys::zvec_collection_stats_destroy(stats_handle) };

        Ok(CollectionStats { doc_count, indexes })
    }

    // =========================================================================
    // DML Operations
    // =========================================================================
}

mod admin;
mod query;
mod support;
mod write;

pub use support::DocIterator;
use support::{collect_docs, collect_group_results, collect_write_results};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_docs_handles_null_pointer() {
        let docs = unsafe { collect_docs(ptr::null_mut(), 0) };
        assert!(docs.is_empty());
    }

    #[test]
    fn collect_group_results_handles_null_pointer() {
        let groups = unsafe { collect_group_results(ptr::null_mut(), 0) };
        assert!(groups.is_empty());
    }

    #[test]
    fn collect_group_results_null_array_wins_over_a_nonzero_count() {
        // The engine reports "no groups" as a null array and can leave a stale
        // count next to it; the null must win instead of being dereferenced.
        let groups = unsafe { collect_group_results(ptr::null_mut(), 99) };
        assert!(groups.is_empty());
    }

    #[test]
    fn collect_docs_handles_zero_count() {
        // Even with a non-null pointer, zero count should return empty
        let mut fake: *mut zvec_rust_sys::zvec_doc_t = ptr::null_mut();
        let docs = unsafe { collect_docs(&mut fake as *mut _, 0) };
        assert!(docs.is_empty());
    }
}
