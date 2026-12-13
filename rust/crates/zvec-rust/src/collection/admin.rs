//! Collection admin operations (extracted from collection.rs).

use super::*;

impl Collection {
    /// Creates an index on a field.
    pub fn create_index(&self, field_name: &str, params: &IndexParams) -> Result<()> {
        let c_name = to_cstring(field_name)?;
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_create_index(self.handle, c_name.as_ptr(), params.handle)
        })
    }

    /// Drops an index from a field.
    pub fn drop_index(&self, field_name: &str) -> Result<()> {
        let c_name = to_cstring(field_name)?;
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_drop_index(self.handle, c_name.as_ptr())
        })
    }

    /// Optimizes the collection (rebuild indexes, merge segments, etc.).
    pub fn optimize(&self) -> Result<()> {
        check_error(unsafe { zvec_rust_sys::zvec_collection_optimize(self.handle) })
    }

    // =========================================================================
    // DDL Operations
    // =========================================================================

    /// Adds a column to the collection.
    pub fn add_column(&self, field_schema: &FieldSchema, default_expr: Option<&str>) -> Result<()> {
        let c_expr_owned = default_expr.map(to_cstring).transpose()?;
        let c_expr_ptr = c_expr_owned
            .as_ref()
            .map(|s| s.as_ptr())
            .unwrap_or(ptr::null());
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_add_column(self.handle, field_schema.handle, c_expr_ptr)
        })
    }

    /// Drops a column from the collection.
    pub fn drop_column(&self, name: &str) -> Result<()> {
        let c_name = to_cstring(name)?;
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_drop_column(self.handle, c_name.as_ptr())
        })
    }

    /// Alters a column: renames it, or replaces its schema.
    ///
    /// `new_name` and `new_schema` are mutually exclusive and at least one must be
    /// given; any other combination is rejected with
    /// [`ErrorCode::InvalidArgument`]. Renaming keeps the current schema, while a
    /// new schema replaces the field definition outright — its own name becomes the
    /// resulting column name, so pass `name` again to keep it unchanged. A nullable
    /// field cannot be made non-nullable.
    ///
    /// The schema is deep-copied by the native layer, so `new_schema` stays owned
    /// by the caller and is dropped as usual.
    pub fn alter_column(
        &self,
        name: &str,
        new_name: Option<&str>,
        new_schema: Option<&FieldSchema>,
    ) -> Result<()> {
        let c_name = to_cstring(name)?;
        let c_new_name = new_name.map(to_cstring).transpose()?;
        let c_new_name_ptr = c_new_name
            .as_ref()
            .map(|s| s.as_ptr())
            .unwrap_or(ptr::null());
        let new_schema_ptr = new_schema
            .map(|schema| schema.handle as *const zvec_rust_sys::zvec_field_schema_t)
            .unwrap_or(ptr::null());
        check_error(unsafe {
            zvec_rust_sys::zvec_collection_alter_column(
                self.handle,
                c_name.as_ptr(),
                c_new_name_ptr,
                new_schema_ptr,
            )
        })
    }

    /// Closes the collection explicitly.
    ///
    /// The native handle is released by [`Drop`], which reports a failed
    /// `zvec_collection_close` only as a warning on stderr, so this always
    /// returns `Ok(())`. Use [`Collection::try_close`] to observe a failed
    /// close.
    pub fn close(self) -> Result<()> {
        // Drop will handle the close
        drop(self);
        Ok(())
    }

    /// Closes the collection explicitly and reports a failed close.
    ///
    /// Consumes the collection exactly like [`Collection::close`], but releases
    /// the native handle here instead of leaving it to [`Drop`].
    ///
    /// `zvec_collection_close` releases its handle whether it succeeds or
    /// fails — a failure only reports an exception raised while the handle was
    /// being released — so the handle is gone on both paths and a second close
    /// cannot be requested. Callers therefore get no handle back to retry with,
    /// and the collection's data directory is left as the C library left it.
    ///
    /// Open iterators borrow the collection, so none can be alive at this
    /// point; the C library then waits for the remaining handles before it
    /// closes the collection itself.
    ///
    /// A null handle, reachable only through [`Collection::from_raw`], is
    /// reported as [`ErrorCode::InvalidArgument`] rather than being ignored.
    ///
    /// # Errors
    ///
    /// Returns whatever `zvec_collection_close` reported, together with the
    /// message the C library stored for that failure.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use zvec_rust::*;
    ///
    /// # fn f(collection: Collection) -> Result<()> {
    /// collection.try_close()?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Consuming the collection is what keeps a second close out of reach:
    ///
    /// ```compile_fail
    /// use zvec_rust::*;
    ///
    /// # fn f(collection: Collection) -> Result<()> {
    /// collection.try_close()?;
    /// collection.try_close()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn try_close(mut self) -> Result<()> {
        // Release the handle exactly once: `Drop` skips a null handle, so
        // clearing the field first turns the implicit close into a no-op.
        let handle = std::mem::replace(&mut self.handle, ptr::null_mut());
        check_error(unsafe { zvec_rust_sys::zvec_collection_close(handle) })
    }
}

