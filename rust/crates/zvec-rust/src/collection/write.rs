//! Collection write operations (extracted from collection.rs).

use super::*;

impl Collection {
    /// Inserts documents into the collection.
    pub fn insert(&self, docs: &[&Doc]) -> Result<WriteResult> {
        let ptrs: Vec<*const zvec_rust_sys::zvec_doc_t> =
            docs.iter().map(|d| d.handle as *const _).collect();
        let mut results: *mut zvec_rust_sys::zvec_write_result_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_insert_with_results(
                self.handle,
                ptrs.as_ptr(),
                ptrs.len(),
                &mut results,
                &mut result_count,
            )
        })?;

        Ok(collect_write_results(results, result_count))
    }

    /// Updates documents in the collection.
    pub fn update(&self, docs: &[&Doc]) -> Result<WriteResult> {
        let ptrs: Vec<*const zvec_rust_sys::zvec_doc_t> =
            docs.iter().map(|d| d.handle as *const _).collect();
        let mut results: *mut zvec_rust_sys::zvec_write_result_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_update_with_results(
                self.handle,
                ptrs.as_ptr(),
                ptrs.len(),
                &mut results,
                &mut result_count,
            )
        })?;

        Ok(collect_write_results(results, result_count))
    }

    /// Inserts or updates documents (upsert).
    pub fn upsert(&self, docs: &[&Doc]) -> Result<WriteResult> {
        let ptrs: Vec<*const zvec_rust_sys::zvec_doc_t> =
            docs.iter().map(|d| d.handle as *const _).collect();
        let mut results: *mut zvec_rust_sys::zvec_write_result_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_upsert_with_results(
                self.handle,
                ptrs.as_ptr(),
                ptrs.len(),
                &mut results,
                &mut result_count,
            )
        })?;

        Ok(collect_write_results(results, result_count))
    }

    /// Upserts documents, consuming them.
    ///
    /// Each doc's native object is moved into the write batch and destroyed
    /// by the callee; the docs must not be used afterwards. This skips the
    /// deep copy the borrowed path performs per doc. On argument-validation
    /// failure inside the callee (none reachable from a live collection and
    /// a non-empty batch) ownership stays with the caller per the C API
    /// contract; an empty vec is a no-op error from the borrowed contract
    /// of the underlying call shape, so it short-circuits here.
    pub fn upsert_owned(&self, docs: Vec<Doc>) -> Result<WriteResult> {
        if docs.is_empty() {
            return Ok(WriteResult {
                success_count: 0,
                error_count: 0,
                results: Vec::new(),
            });
        }
        // Validate before the FFI boundary: native conversion rejects null
        // entries *before* consuming anything, but destroys every Doc once
        // conversion starts. Checking ownership/nullness here keeps that
        // error path leak-free (the Vec still owns the Docs) and stops
        // native from destroying borrowed handles it does not own.
        if docs.iter().any(|doc| !doc.owned || doc.handle.is_null()) {
            return Err(Error {
                code: ErrorCode::InvalidArgument,
                message: "upsert_owned requires non-null owning Docs".into(),
            });
        }
        let entry = if self.fresh_staging {
            staging_upsert_entry()?
        } else {
            upsert_owned_entry()?
        };
        let mut ptrs: Vec<*mut zvec_rust_sys::zvec_doc_t> = docs
            .into_iter()
            .map(|doc| {
                let handle = doc.handle;
                std::mem::forget(doc);
                handle
            })
            .collect();
        let mut results: *mut zvec_rust_sys::zvec_write_result_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            entry(
                self.handle,
                ptrs.as_mut_ptr(),
                ptrs.len(),
                &mut results,
                &mut result_count,
            )
        })?;

        Ok(collect_write_results(results, result_count))
    }

    /// Deletes documents by primary keys.
    pub fn delete(&self, pks: &[&str]) -> Result<WriteResult> {
        let c_pks: Vec<_> = pks
            .iter()
            .map(|pk| to_cstring(pk))
            .collect::<Result<Vec<_>>>()?;
        let c_ptrs: Vec<_> = c_pks.iter().map(|pk| pk.as_ptr()).collect();
        let mut results: *mut zvec_rust_sys::zvec_write_result_t = ptr::null_mut();
        let mut result_count: usize = 0;

        check_error(unsafe {
            zvec_rust_sys::zvec_collection_delete_with_results(
                self.handle,
                c_ptrs.as_ptr(),
                c_ptrs.len(),
                &mut results,
                &mut result_count,
            )
        })?;

        Ok(collect_write_results(results, result_count))
    }

    /// Deletes documents matching a filter expression.
    pub fn delete_by_filter(&self, filter: &str) -> Result<()> {
        let c_filter = to_cstring(filter)?;
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_delete_by_filter(self.handle, c_filter.as_ptr())
        })
    }

    // =========================================================================
    // DQL Operations
    // =========================================================================
}
