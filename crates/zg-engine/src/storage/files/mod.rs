//! Source file identities, snapshots, and indexing status.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zvec_rust::{Collection, CollectionSchema, DataType, Doc, SearchQuery};

use super::{
    path::{
        decode_path, encode_path, file_membership_doc, file_membership_schema, path_key, query_path,
    },
    types::StoredFileAttributes,
    zvec::{
        corrupt, doc_key, fetch_map, native, open_collection_with_staging,
        open_collection_with_wal, scalar, segment_cap_docs, string_field_ref, u32_field,
        wildcard_string, write_docs,
    },
};
use crate::{
    EngineError, EngineResult,
    domain::{DirectoryId, FileId, FileIndexStatus, FileRecord},
};

mod codec;
mod ids;
use ids::FileIds;

pub(super) struct Files {
    collection: Arc<Collection>,
    ids: Option<FileIds>,
    /// Native `create_iterator` fails fast when another iterator construction
    /// overlaps its maintenance guard, so concurrent file scans serialize here.
    iterator: Mutex<()>,
}

impl Files {
    #[cfg(test)]
    pub(super) fn collection(&self) -> &Collection {
        &self.collection
    }

    /// Clone a stable native handle for handle-lifetime regression tests.
    #[cfg(test)]
    pub(super) fn handle(&self) -> Arc<Collection> {
        Arc::clone(&self.collection)
    }

    #[cfg(test)]
    pub(super) fn open(root: &Path, read_only: bool) -> EngineResult<Self> {
        Self::open_with_segment_cap(
            root,
            read_only,
            crate::domain::MaintenanceConfig::default_for_new_index().segment_max_docs(),
            true,
            None,
        )
    }

    pub(super) fn open_with_segment_cap(
        root: &Path,
        read_only: bool,
        segment_max_docs: u64,
        enable_wal: bool,
        staging_root: Option<&Path>,
    ) -> EngineResult<Self> {
        let ids = if read_only {
            None
        } else {
            Some(FileIds::open(root)?)
        };
        let mut files = Self {
            collection: Arc::new(if let Some(staging_root) = staging_root {
                open_collection_with_staging(
                    &root.join("files"),
                    files_schema()?,
                    segment_max_docs,
                    staging_root,
                )?
            } else {
                open_collection_with_wal(
                    &root.join("files"),
                    files_schema()?,
                    read_only,
                    segment_max_docs,
                    enable_wal,
                )?
            }),
            ids,
            iterator: Mutex::new(()),
        };
        if !read_only {
            let paths = files.list_paths()?;
            files
                .ids
                .as_mut()
                .expect("writable file identities")
                .restore(paths)?;
        }
        Ok(files)
    }

    pub(super) fn list(&self) -> EngineResult<Vec<FileRecord>> {
        let _iterator = crate::utils::lock_mutex(&self.iterator);
        let iterator = native(
            self.collection.iter_with_options(None, false),
            "iterate source files",
        )?;
        let mut files = iterator
            .map(|doc| decode_file_doc(&native(doc, "read source file")?))
            .collect::<EngineResult<Vec<_>>>()?;
        files.sort_by(|left, right| {
            left.relative_path()
                .cmp(right.relative_path())
                .then_with(|| left.id().cmp(&right.id()))
        });
        Ok(files)
    }

    /// Enumerate complete native paths without loading file snapshots or status.
    pub(super) fn list_paths(&self) -> EngineResult<Vec<(FileId, PathBuf)>> {
        let _iterator = crate::utils::lock_mutex(&self.iterator);
        let iterator = native(
            self.collection
                .iter_with_options(Some(&["file_id", "path"]), false),
            "iterate source paths",
        )?;
        iterator
            .map(|doc| decode_file_path_doc(&native(doc, "read source path")?))
            .collect()
    }

    pub(super) fn list_attributes(&self) -> EngineResult<Vec<StoredFileAttributes>> {
        let _iterator = crate::utils::lock_mutex(&self.iterator);
        let iterator = native(
            self.collection
                .iter_with_options(Some(&["file_id", "path", "modified_epoch_ms"]), false),
            "iterate source attributes",
        )?;
        iterator
            .map(|doc| decode_file_attributes_doc(&native(doc, "read source attributes")?))
            .collect()
    }

    /// Relative paths of files whose stored status is NotIndexed or
    /// Deleting, read from the payload projection only (no full record
    /// construction or sorting), for scoped-pass planning.
    pub(super) fn unfinished_paths(&self) -> EngineResult<Vec<PathBuf>> {
        let _iterator = crate::utils::lock_mutex(&self.iterator);
        let iterator = native(
            self.collection
                .iter_with_options(Some(&["path", "payload"]), false),
            "iterate unfinished source files",
        )?;
        let mut paths = Vec::new();
        for doc in iterator {
            let doc = native(doc, "read unfinished source file")?;
            let payload: serde_json::Value =
                serde_json::from_str(string_field_ref(&doc, "payload")?)
                    .map_err(|_| corrupt("source file payload"))?;
            let kind = payload["index_status"]["kind"].as_str().unwrap_or_default();
            if matches!(kind, "not_indexed" | "deleting") {
                paths.push(decode_path(string_field_ref(&doc, "path")?)?.into_path_buf());
            }
        }
        Ok(paths)
    }

    /// Greatest `indexed_epoch_ms` across stored files, from the payload
    /// projection only. `None` when no file carries an indexed epoch.
    pub(super) fn max_indexed_epoch_ms(&self) -> EngineResult<Option<u64>> {
        let _iterator = crate::utils::lock_mutex(&self.iterator);
        let iterator = native(
            self.collection.iter_with_options(Some(&["payload"]), false),
            "iterate source file epochs",
        )?;
        let mut latest: Option<u64> = None;
        for doc in iterator {
            let doc = native(doc, "read source file epoch")?;
            let payload: serde_json::Value =
                serde_json::from_str(string_field_ref(&doc, "payload")?)
                    .map_err(|_| corrupt("source file payload"))?;
            if let Some(epoch) = payload["index_status"]["indexed_epoch_ms"].as_u64() {
                latest = Some(latest.map_or(epoch, |current| current.max(epoch)));
            }
        }
        Ok(latest)
    }

    pub(super) fn resolve_ids(&mut self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
        self.ids
            .as_mut()
            .ok_or_else(read_only_error)?
            .resolve(paths)
    }

    pub(super) fn validate(&self, file: &FileRecord) -> EngineResult<()> {
        self.ids
            .as_ref()
            .ok_or_else(read_only_error)?
            .validate(file)
    }

    /// Readers query the native index without loading the entire identity map.
    pub(super) fn has_non_unicode_file_names(&self) -> EngineResult<bool> {
        if let Some(ids) = &self.ids {
            return Ok(ids.has_non_unicode_file_names());
        }
        let mut query = native(SearchQuery::scalar(1), "check native file names")?;
        native(
            query.set_filter("file_name = ''"),
            "filter native file names",
        )?;
        native(
            query.set_output_fields(&["file_id"]),
            "project file identity",
        )?;
        native(query.set_include_vector(false), "omit vectors")?;
        Ok(!native(self.collection.query(&query), "query native file names")?.is_empty())
    }

    pub(super) fn fetch(&self, ids: &[FileId]) -> EngineResult<HashMap<FileId, FileRecord>> {
        let keys = ids.iter().copied().map(file_key).collect::<Vec<_>>();
        fetch_map(&self.collection, &keys)?
            .into_values()
            .map(|doc| {
                let file = decode_file_doc(&doc)?;
                Ok((file.id(), file))
            })
            .collect()
    }

    pub(super) fn put(&self, file: &FileRecord, directories: &[DirectoryId]) -> EngineResult<()> {
        self.validate(file)?;
        write_docs(
            &self.collection,
            vec![encode_file_doc(file, directories)?],
            "write source file",
        )
    }

    pub(super) fn write_batch(&self, files: &[(&FileRecord, &[DirectoryId])]) -> EngineResult<()> {
        let docs = files
            .iter()
            .map(|(file, directories)| {
                self.validate(file)?;
                encode_file_doc(file, directories)
            })
            .collect::<EngineResult<Vec<_>>>()?;
        write_docs(&self.collection, docs, "write source files")
    }

    /// Preserve every query projection while recording a resumable deletion.
    pub(super) fn mark_deleting(&self, id: FileId) -> EngineResult<()> {
        self.assert_writable()?;
        let key = file_key(id);
        if let Some(mut doc) = fetch_map(&self.collection, std::slice::from_ref(&key))?.remove(&key)
        {
            let mut file = decode_file_doc(&doc)?;
            file.set_index_status(FileIndexStatus::Deleting)?;
            native(
                doc.add_string("payload", &codec::encode_file(&file)?),
                "encode deleting source file",
            )?;
            write_docs(&self.collection, vec![doc], "mark source file for deletion")?;
        }
        Ok(())
    }

    pub(super) fn delete(&mut self, id: FileId) -> EngineResult<()> {
        self.assert_writable()?;
        native(
            self.collection
                .delete_by_filter(&format!("file_id = {}", id.get())),
            "delete source file",
        )?;
        self.ids
            .as_mut()
            .expect("writable file identities")
            .remove(id);
        Ok(())
    }

    pub(super) fn flush(&self) -> EngineResult<()> {
        self.assert_writable()?;
        native(self.collection.flush(), "flush source files")
    }

    /// Whole-collection optimize used only by the legacy maintenance tests.
    #[cfg(test)]
    pub(super) fn optimize(&self) -> EngineResult<()> {
        self.assert_writable()?;
        native(self.collection.optimize(), "optimize source files")
    }

    pub(super) fn maintenance_plan(&self) -> EngineResult<(zg_zvec_fp16::MaintenancePlan, u64)> {
        self.assert_writable()?;
        let plan = native(
            zg_zvec_fp16::maintenance_plan(&self.collection),
            "read source files maintenance plan",
        )?;
        Ok((plan, segment_cap_docs(&self.collection)?))
    }

    pub(super) fn build_indexes(&self) -> EngineResult<()> {
        self.assert_writable()?;
        native(
            zg_zvec_fp16::build_indexes(&self.collection),
            "build source files segment indexes",
        )
    }

    pub(super) fn seal(&self) -> EngineResult<()> {
        self.assert_writable()?;
        native(zg_zvec_fp16::seal(&self.collection), "seal source files")
    }

    pub(super) fn finish_staging(&self) -> EngineResult<()> {
        self.assert_writable()?;
        native(
            self.collection.finish_staging(),
            "finish source files staging",
        )
    }

    pub(super) fn optimize_segments(&self, ids: &[u64], target: u64) -> EngineResult<()> {
        self.assert_writable()?;
        native(
            zg_zvec_fp16::optimize_segments(&self.collection, ids, target),
            "compact source files",
        )
    }

    fn assert_writable(&self) -> EngineResult<()> {
        self.ids.as_ref().map(|_| ()).ok_or_else(read_only_error)
    }
}

fn read_only_error() -> EngineError {
    EngineError::invalid_argument("cannot modify read-only index storage")
}

fn file_key(id: FileId) -> String {
    format!("f{}", id.get())
}

fn files_schema() -> EngineResult<CollectionSchema> {
    let mut schema = native(CollectionSchema::new("files"), "create files schema")?;
    scalar(&mut schema, "file_id", DataType::Uint32, false, true)?;
    scalar(&mut schema, "path_key", DataType::String, false, true)?;
    // Native paths are stored separately from their optional Unicode projection.
    scalar(&mut schema, "path", DataType::String, false, false)?;
    wildcard_string(&mut schema, "relative_path", true)?;
    file_membership_schema(&mut schema)?;
    scalar(
        &mut schema,
        "modified_epoch_ms",
        DataType::Uint64,
        true,
        false,
    )?;
    scalar(&mut schema, "payload", DataType::String, false, false)?;
    Ok(schema)
}

fn encode_file_doc(file: &FileRecord, directories: &[DirectoryId]) -> EngineResult<Doc> {
    let mut doc = native(Doc::new(), "create file record")?;
    let key = file_key(file.id());
    doc.set_pk(&key);
    native(
        doc.add_u32("file_id", file.id().get()),
        "encode file identity",
    )?;
    native(
        doc.add_string("path_key", &path_key(file.relative_path())?),
        "encode exact path key",
    )?;
    native(
        doc.add_string("path", &encode_path(file.relative_path())?),
        "encode native file path",
    )?;
    if let Some(path) = query_path(file.relative_path()) {
        native(
            doc.add_string("relative_path", &path),
            "encode queryable file path",
        )?;
    }
    file_membership_doc(&mut doc, file, directories)?;
    if let Some(modified) = file.snapshot().modified_epoch_ms {
        native(
            doc.add_u64("modified_epoch_ms", modified),
            "encode file modification time",
        )?;
    }
    native(
        doc.add_string("payload", &codec::encode_file(file)?),
        "encode file payload",
    )?;
    Ok(doc)
}

fn decode_file_doc(doc: &Doc) -> EngineResult<FileRecord> {
    let file = codec::decode_file(string_field_ref(doc, "payload")?)?;
    let attributes = decode_file_attributes_doc(doc)?;
    if attributes.id != file.id()
        || attributes.relative_path != file.relative_path().as_path()
        || attributes.modified_epoch_ms != file.snapshot().modified_epoch_ms
        || string_field_ref(doc, "path_key")? != path_key(file.relative_path())?
    {
        return Err(corrupt("file attributes differ from their stored payload"));
    }
    Ok(file)
}

fn decode_file_attributes_doc(doc: &Doc) -> EngineResult<StoredFileAttributes> {
    let (id, relative_path) = decode_file_path_doc(doc)?;
    Ok(StoredFileAttributes {
        id,
        relative_path,
        modified_epoch_ms: native(
            doc.get_u64("modified_epoch_ms"),
            "read file modification time",
        )?,
    })
}

fn decode_file_path_doc(doc: &Doc) -> EngineResult<(FileId, PathBuf)> {
    let id = FileId::new(u32_field(doc, "file_id")?);
    if doc_key(doc)? != file_key(id) {
        return Err(corrupt("file identity differs from its primary key"));
    }
    Ok((
        id,
        decode_path(string_field_ref(doc, "path")?)?.into_path_buf(),
    ))
}

#[cfg(test)]
mod tests;
