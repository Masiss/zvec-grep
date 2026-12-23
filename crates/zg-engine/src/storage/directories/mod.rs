//! Directory identities and their parent relationships.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use zvec_rust::{Collection, CollectionSchema, DataType, Doc};

use super::{
    path::{decode_path, encode_path},
    zvec::{
        corrupt, doc_key, native, open_collection_with_staging, open_collection_with_wal, scalar,
        segment_cap_docs, string_field_ref, u32_field, write_docs,
    },
};
use crate::{
    EngineError, EngineResult,
    domain::{DirectoryId, DirectoryRecord, SourcePath},
};

mod ids;
use ids::DirectoryIds;

pub(super) struct Directories {
    collection: Mutex<Option<Arc<Collection>>>,
    root: PathBuf,
    segment_max_docs: u64,
    enable_wal: bool,
    staging_root: Option<PathBuf>,
    ids: Mutex<Option<DirectoryIds>>,
    read_only: bool,
}

impl Directories {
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
        let directories = Self {
            collection: Mutex::new(None),
            root: root.to_path_buf(),
            segment_max_docs,
            enable_wal,
            staging_root: staging_root.map(Path::to_path_buf),
            ids: Mutex::new(None),
            read_only,
        };
        directories.ensure_collection()?;
        Ok(directories)
    }

    /// Read-only query sessions do not need directory identities unless a
    /// path filter is actually applied. Delay opening the native collection
    /// until the first lookup instead of opening it on every query.
    pub(super) fn open_lazy_read_only(
        root: &Path,
        segment_max_docs: u64,
        enable_wal: bool,
    ) -> Self {
        Self {
            collection: Mutex::new(None),
            root: root.to_path_buf(),
            segment_max_docs,
            enable_wal,
            staging_root: None,
            ids: Mutex::new(None),
            read_only: true,
        }
    }

    fn ensure_collection(&self) -> EngineResult<Arc<Collection>> {
        let mut guard = self
            .collection
            .lock()
            .map_err(|_| corrupt("directory collection lock poisoned"))?;
        if let Some(collection) = guard.as_ref() {
            return Ok(Arc::clone(collection));
        }
        let collection = Arc::new(if let Some(staging_root) = self.staging_root.as_deref() {
            open_collection_with_staging(
                &self.root.join("directories"),
                directories_schema()?,
                self.segment_max_docs,
                staging_root,
            )?
        } else {
            open_collection_with_wal(
                &self.root.join("directories"),
                directories_schema()?,
                self.read_only,
                self.segment_max_docs,
                self.enable_wal,
            )?
        });
        *guard = Some(Arc::clone(&collection));
        Ok(collection)
    }

    #[cfg(test)]
    pub(super) fn collection(&self) -> Arc<Collection> {
        self.ensure_collection()
            .expect("open directories collection")
    }

    /// Clone a stable native handle for handle-lifetime regression tests.
    #[cfg(test)]
    pub(super) fn handle(&self) -> Arc<Collection> {
        self.ensure_collection()
            .expect("open directories collection")
    }

    pub(super) fn load(&self) -> EngineResult<()> {
        drop(self.loaded_ids()?);
        Ok(())
    }

    pub(super) fn get(&self, path: &SourcePath) -> EngineResult<Option<DirectoryId>> {
        Ok(self
            .loaded_ids()?
            .as_ref()
            .expect("loaded directories")
            .get(path))
    }

    fn loaded_ids(&self) -> EngineResult<MutexGuard<'_, Option<DirectoryIds>>> {
        let mut ids = self
            .ids
            .lock()
            .map_err(|_| corrupt("directory identity lock poisoned"))?;
        if ids.is_none() {
            let collection = self.ensure_collection()?;
            let mut loaded = DirectoryIds::default();
            let iterator = native(
                collection.iter_with_options(None, false),
                "iterate directories",
            )?;
            let mut parents = Vec::new();
            for doc in iterator {
                let doc = native(doc, "read directory")?;
                let id = DirectoryId::new(u32_field(&doc, "directory_id")?);
                if doc_key(&doc)? != format!("d{}", id.get()) {
                    return Err(corrupt("directory identity differs from primary key"));
                }
                let relative_path = decode_path(string_field_ref(&doc, "path")?)?;
                parents.push((
                    relative_path.clone(),
                    native(doc.get_u32("parent_directory_id"), "read parent directory")?,
                ));
                loaded.claim(DirectoryRecord { id, relative_path })?;
            }
            for (path, parent) in parents {
                let expected = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(SourcePath::new)
                    .transpose()?
                    .map(|parent| loaded.get(&parent).map(DirectoryId::get));
                if expected.is_some_and(|id| id.is_none()) || expected.flatten() != parent {
                    return Err(corrupt(
                        "directory references a missing or inconsistent parent",
                    ));
                }
            }
            *ids = Some(loaded);
        }
        Ok(ids)
    }
    pub(super) fn ensure(&self, path: &SourcePath) -> EngineResult<Vec<DirectoryId>> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        let mut guard = self.loaded_ids()?;
        let ids = guard.as_mut().expect("loaded directories");
        let result = (|| {
            let missing = path
                .ancestors()
                .skip(1)
                .filter(|path| !path.as_os_str().is_empty())
                .map(SourcePath::new)
                .collect::<EngineResult<Vec<_>>>()?
                .into_iter()
                .filter(|path| ids.get(path).is_none())
                .collect::<Vec<_>>();
            let directory_ids = ids.resolve(path)?;
            // Each child is written after its parent. Empty directories are harmless,
            // so they can be retained if the subsequent file replacement fails.
            for path in missing.iter().rev() {
                write_docs(
                    &collection,
                    vec![encode_directory_doc(path, ids)?],
                    "write directory",
                )?;
            }
            Ok(directory_ids)
        })();
        if result.is_err() {
            // A retry must reload the subset that actually reached the collection.
            *guard = None;
        }
        result
    }

    pub(super) fn flush(&self) -> EngineResult<()> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        native(collection.flush(), "flush directories")
    }

    pub(super) fn maintenance_plan(&self) -> EngineResult<(zg_zvec_fp16::MaintenancePlan, u64)> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        let plan = native(
            zg_zvec_fp16::maintenance_plan(&collection),
            "read directories maintenance plan",
        )?;
        Ok((plan, segment_cap_docs(&collection)?))
    }

    pub(super) fn build_indexes(&self) -> EngineResult<()> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        native(
            zg_zvec_fp16::build_indexes(&collection),
            "build directories segment indexes",
        )
    }

    pub(super) fn seal(&self) -> EngineResult<()> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        native(zg_zvec_fp16::seal(&collection), "seal directories")
    }

    pub(super) fn finish_staging(&self) -> EngineResult<()> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        native(collection.finish_staging(), "finish directories staging")
    }

    pub(super) fn optimize_segments(&self, ids: &[u64], target: u64) -> EngineResult<()> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        native(
            zg_zvec_fp16::optimize_segments(&collection, ids, target),
            "compact directories",
        )
    }

    /// Whole-collection optimize used only by the legacy maintenance tests.
    #[cfg(test)]
    pub(super) fn optimize(&self) -> EngineResult<()> {
        self.assert_writable()?;
        let collection = self.ensure_collection()?;
        native(collection.optimize(), "optimize directories")
    }

    fn assert_writable(&self) -> EngineResult<()> {
        if self.read_only {
            Err(EngineError::invalid_argument(
                "cannot modify read-only index storage",
            ))
        } else {
            Ok(())
        }
    }
}

fn directories_schema() -> EngineResult<CollectionSchema> {
    let mut schema = native(
        CollectionSchema::new("directories"),
        "create directories schema",
    )?;
    scalar(&mut schema, "directory_id", DataType::Uint32, false, true)?;
    scalar(
        &mut schema,
        "parent_directory_id",
        DataType::Uint32,
        true,
        true,
    )?;
    scalar(&mut schema, "path", DataType::String, false, false)?;
    Ok(schema)
}

fn encode_directory_doc(path: &SourcePath, ids: &DirectoryIds) -> EngineResult<Doc> {
    let id = ids
        .get(path)
        .ok_or_else(|| corrupt("unallocated directory"))?;
    let mut doc = native(Doc::new(), "create directory record")?;
    doc.set_pk(&format!("d{}", id.get()));
    native(doc.add_u32("directory_id", id.get()), "encode directory ID")?;
    native(
        doc.add_string("path", &encode_path(path)?),
        "encode directory path",
    )?;
    if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
        let id = ids
            .get(&SourcePath::new(parent)?)
            .ok_or_else(|| corrupt("unallocated parent directory"))?;
        native(
            doc.add_u32("parent_directory_id", id.get()),
            "encode parent directory",
        )?;
    }
    Ok(doc)
}

#[cfg(test)]
mod tests;
