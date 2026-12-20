//! Queries may lease an active incremental writer until it retires for publication.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;

use crate::{
    EngineResult,
    domain::Workspace,
    models::{ModelRuntimeLease, ModelRuntimeRequest},
    storage::IndexStore,
    workspace::lock::LockGuard,
};

#[derive(Clone, Default)]
pub(crate) struct WriterContexts {
    entries: Arc<Mutex<HashMap<PathBuf, Weak<WriterSession>>>>,
}

pub(crate) struct WriterSession {
    // Borrowers retain all resources, including the home lock, if indexing is aborted.
    storage: Arc<IndexStore>,
    models: Vec<ModelRuntimeLease>,
    workspace: Workspace,
    active: AtomicUsize,
    drained: Notify,
    _home_lock: Arc<LockGuard>,
}

pub(crate) struct WriterRegistration {
    contexts: WriterContexts,
    session: Arc<WriterSession>,
}

pub(crate) struct WriterLease {
    session: Arc<WriterSession>,
}

impl WriterSession {
    pub(crate) fn new(
        storage: IndexStore,
        models: Vec<ModelRuntimeLease>,
        workspace: Workspace,
        home_lock: Arc<LockGuard>,
    ) -> Self {
        Self {
            storage: Arc::new(storage),
            models,
            workspace,
            active: AtomicUsize::new(0),
            drained: Notify::new(),
            _home_lock: home_lock,
        }
    }
}

impl WriterContexts {
    pub(crate) fn register(&self, session: WriterSession, borrowable: bool) -> WriterRegistration {
        let session = Arc::new(session);
        if borrowable {
            crate::utils::lock_mutex(&self.entries).insert(
                session.workspace.layout().storage_dir().to_path_buf(),
                Arc::downgrade(&session),
            );
        }
        WriterRegistration {
            contexts: self.clone(),
            session,
        }
    }

    pub(crate) fn borrow(&self, home: &Path) -> Option<WriterLease> {
        let entries = crate::utils::lock_mutex(&self.entries);
        let session = entries.get(home)?.upgrade()?;
        session.active.fetch_add(1, Ordering::AcqRel);
        Some(WriterLease { session })
    }
}

impl WriterRegistration {
    /// Borrow the indexing storage together with its commit handle without
    /// exposing the session or its model/runtime resources.
    pub(crate) fn storage_context(&self) -> (&IndexStore, Arc<IndexStore>) {
        (&self.session.storage, Arc::clone(&self.session.storage))
    }

    pub(crate) fn close_storage(&self) -> EngineResult<()> {
        self.session.storage.close()
    }

    fn unpublish(&self) {
        let mut entries = crate::utils::lock_mutex(&self.contexts.entries);
        if entries
            .get(self.session.workspace.layout().storage_dir())
            .is_some_and(|entry| Weak::ptr_eq(entry, &Arc::downgrade(&self.session)))
        {
            entries.remove(self.session.workspace.layout().storage_dir());
        }
    }

    pub(crate) async fn retire(&self) {
        self.unpublish();
        while self.session.active.load(Ordering::Acquire) != 0 {
            self.session.drained.notified().await;
        }
    }
}

impl WriterLease {
    pub(crate) fn workspace(&self) -> &Workspace {
        &self.session.workspace
    }

    pub(crate) fn storage(&self) -> &IndexStore {
        &self.session.storage
    }

    pub(crate) fn matches_query_model(&self, request: &ModelRuntimeRequest) -> bool {
        self.session
            .models
            .first()
            .is_some_and(|model| model.matches_query_request(request))
    }
}

impl Drop for WriterRegistration {
    fn drop(&mut self) {
        self.unpublish();
    }
}

impl Drop for WriterLease {
    fn drop(&mut self) {
        if self.session.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.session.drained.notify_one();
        }
    }
}
