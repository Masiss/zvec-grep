//! Collection drop, iteration and write-result support (extracted from collection.rs).

use super::*;

impl Drop for Collection {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // Safety: handle was created by zvec_collection_create_and_open or zvec_collection_open
            let rc = unsafe { zvec_rust_sys::zvec_collection_close(self.handle) };
            if rc != zvec_rust_sys::ZVEC_OK {
                eprintln!(
                    "zvec warning: failed to close collection (error code {})",
                    rc
                );
            }
        }
    }
}

// Safety: The zvec C-API documents that collection operations are internally
// thread-safe. All mutable state is protected by internal locks in the C library.
// See: https://github.com/alibaba/zvec — C-API thread-safety guarantees.
unsafe impl Send for Collection {}
unsafe impl Sync for Collection {}

/// Iterator over all documents in a collection.
///
/// Created by [`Collection::iter`] or [`Collection::iter_with_options`].
/// Traverses an isolated snapshot taken at creation time. Each `next` call
/// returns `Some(Ok(doc))` for a document, `Some(Err(e))` on failure, and
/// `None` at the end of the collection.
///
/// The iterator borrows its collection, so the collection cannot be dropped
/// while the iterator is alive. Dropping the iterator closes it via
/// `zvec_doc_iterator_close`.
pub struct DocIterator<'a> {
    pub(super) handle: *mut zvec_rust_sys::zvec_doc_iterator_t,
    pub(super) _collection: PhantomData<&'a Collection>,
}

impl<'a> Iterator for DocIterator<'a> {
    type Item = Result<Doc>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut doc: *mut zvec_rust_sys::zvec_doc_t = ptr::null_mut();
        let rc = unsafe { zvec_rust_sys::zvec_doc_iterator_next(self.handle, &mut doc) };
        if rc != zvec_rust_sys::ZVEC_OK {
            return Some(Err(Error {
                code: ErrorCode::from(rc),
                message: format!("document iterator failed with error code {}", rc),
            }));
        }
        if doc.is_null() {
            return None; // EOF
        }
        // Take ownership: Rust will call zvec_doc_destroy on drop.
        Some(Ok(unsafe { Doc::from_raw(doc) }))
    }
}

impl<'a> Drop for DocIterator<'a> {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { zvec_rust_sys::zvec_doc_iterator_close(self.handle) };
        }
    }
}

// `zvec_collection_group_by_query` / `zvec_group_results_free` are declared
// by `zvec-rust-sys` but are not exported by the pinned zvec native SDK this
// workspace ships (the group-by C API postdates the pin). Resolve lazily via
// dlsym like `upsert_owned` in `collection.rs` so binaries that link this
// crate still load: group-by then fails with a clear `NotSupported` error.
type GroupByQueryFn = unsafe extern "C" fn(
    *const zvec_rust_sys::zvec_collection_t,
    *const zvec_rust_sys::zvec_group_by_vector_query_t,
    *mut *mut zvec_rust_sys::zvec_group_result_t,
    *mut usize,
) -> zvec_rust_sys::zvec_error_code_t;
type GroupResultsFreeFn = unsafe extern "C" fn(*mut zvec_rust_sys::zvec_group_result_t, usize);

#[cfg(not(unix))]
extern "C" {
    fn zvec_collection_group_by_query(
        collection: *const zvec_rust_sys::zvec_collection_t,
        query: *const zvec_rust_sys::zvec_group_by_vector_query_t,
        results: *mut *mut zvec_rust_sys::zvec_group_result_t,
        result_count: *mut usize,
    ) -> zvec_rust_sys::zvec_error_code_t;
    fn zvec_group_results_free(
        results: *mut zvec_rust_sys::zvec_group_result_t,
        result_count: usize,
    );
}

#[cfg(unix)]
fn resolve_group_symbol(name: &'static std::ffi::CStr) -> Option<usize> {
    use std::sync::OnceLock;
    extern "C" {
        fn dlsym(
            handle: *mut std::ffi::c_void,
            symbol: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    static GROUP_QUERY: OnceLock<Option<usize>> = OnceLock::new();
    static GROUP_FREE: OnceLock<Option<usize>> = OnceLock::new();
    let slot = if name == c"zvec_collection_group_by_query" {
        &GROUP_QUERY
    } else {
        &GROUP_FREE
    };
    *slot.get_or_init(|| {
        let sym = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        (!sym.is_null()).then(|| sym as usize)
    })
}

pub(super) fn group_by_query_entry() -> Result<GroupByQueryFn> {
    #[cfg(unix)]
    {
        resolve_group_symbol(c"zvec_collection_group_by_query")
            .map(|a| unsafe { std::mem::transmute::<usize, GroupByQueryFn>(a) })
            .ok_or_else(|| Error {
                code: ErrorCode::NotSupported,
                message: "native SDK lacks zvec_collection_group_by_query                           (group-by C API is not exported by the pinned zvec build)"
                    .into(),
            })
    }
    #[cfg(not(unix))]
    {
        Ok(zvec_collection_group_by_query as GroupByQueryFn)
    }
}

fn group_results_free_entry() -> Option<GroupResultsFreeFn> {
    #[cfg(unix)]
    {
        resolve_group_symbol(c"zvec_group_results_free")
            .map(|a| unsafe { std::mem::transmute::<usize, GroupResultsFreeFn>(a) })
    }
    #[cfg(not(unix))]
    {
        Some(zvec_group_results_free as GroupResultsFreeFn)
    }
}

/// Parses a C array of `zvec_write_result_t` into a `WriteResult`.
pub(super) fn collect_write_results(
    results: *mut zvec_rust_sys::zvec_write_result_t,
    count: usize,
) -> WriteResult {
    let mut doc_results = Vec::with_capacity(count);
    let mut success_count: u64 = 0;
    let mut error_count: u64 = 0;

    if !results.is_null() && count > 0 {
        for i in 0..count {
            let wr = unsafe { &*results.add(i) };
            let is_ok = wr.code == zvec_rust_sys::ZVEC_OK;
            let message = if wr.message.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(wr.message).to_string_lossy().into_owned() }
            };
            if is_ok {
                success_count += 1;
            } else {
                error_count += 1;
            }
            doc_results.push(DocWriteResult {
                success: is_ok,
                code: ErrorCode::from(wr.code),
                message,
            });
        }
        unsafe { zvec_rust_sys::zvec_write_results_free(results, count) };
    }

    WriteResult {
        success_count,
        error_count,
        results: doc_results,
    }
}

/// Collects document pointers from a C array into a Vec<Doc>.
///
/// # Safety
/// `results` must point to a valid array of `count` document pointers
/// allocated by the zvec C library.
pub(super) unsafe fn collect_docs(
    results: *mut *mut zvec_rust_sys::zvec_doc_t,
    count: usize,
) -> Vec<Doc> {
    if results.is_null() || count == 0 {
        return Vec::new();
    }

    let mut docs = Vec::with_capacity(count);
    for i in 0..count {
        let doc_ptr = *results.add(i);
        if !doc_ptr.is_null() {
            // Take ownership: Rust will call zvec_doc_destroy on drop
            docs.push(Doc::from_raw(doc_ptr));
        }
    }

    // Free only the pointer array itself (not the individual docs, which are now
    // owned by the Doc wrappers above and will be freed via their Drop impls).
    zvec_rust_sys::zvec_free(results as *mut std::os::raw::c_void);

    docs
}

/// Collects grouped results from a C array into a `Vec<SearchGroup>`.
///
/// The C API releases a `zvec_group_result_t` array only as a whole, through
/// `zvec_group_results_free`, and that array owns everything inside it: the
/// grouping values, each group's document pointer array, and the documents
/// themselves. Every document is therefore moved into an owning [`Doc`], its
/// pointer array is released here, and the group is handed back as an empty
/// shell — so `zvec_group_results_free` is left with only the grouping strings
/// and the outer array to free, and cannot destroy a document twice.
///
/// # Safety
/// `results` must be null, or a `count`-element array returned by
/// `zvec_collection_group_by_query` that has not been freed yet.
pub(super) unsafe fn collect_group_results(
    results: *mut zvec_rust_sys::zvec_group_result_t,
    count: usize,
) -> Vec<SearchGroup> {
    if results.is_null() {
        return Vec::new();
    }

    let mut groups = Vec::with_capacity(count);
    for i in 0..count {
        let group = &mut *results.add(i);

        let group_by_value = if group.group_by_value.is_null() {
            String::new()
        } else {
            CStr::from_ptr(group.group_by_value)
                .to_string_lossy()
                .into_owned()
        };

        let mut docs = Vec::with_capacity(group.doc_count);
        if !group.docs.is_null() {
            for j in 0..group.doc_count {
                let doc_ptr = *group.docs.add(j);
                if !doc_ptr.is_null() {
                    // Take ownership: Rust will call zvec_doc_destroy on drop.
                    docs.push(Doc::from_raw(doc_ptr));
                }
            }
            // Free the pointer array only; the documents it listed are owned by
            // the Doc wrappers above now.
            zvec_rust_sys::zvec_free(group.docs as *mut std::os::raw::c_void);
            group.docs = ptr::null_mut();
            group.doc_count = 0;
        }

        groups.push(SearchGroup {
            group_by_value,
            docs,
        });
    }

    // Releases every group_by_value string and the result array itself.
    // Only reachable after a successful group-by query, whose entry point
    // resolved above, so the free entry point exists in practice. If an SDK
    // somehow lacks it, leak the array rather than crashing at load time.
    if let Some(free) = group_results_free_entry() {
        unsafe { free(results, count) };
    }

    groups
}
