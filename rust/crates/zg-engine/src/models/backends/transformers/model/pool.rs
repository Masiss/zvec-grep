//! Transformers session pool (extracted from model.rs).

use super::*;

impl SessionPool {
    pub(super) fn load(
        model_path: PathBuf,
        device: Option<Device>,
        reporter: &ModelDownloadProgressReporter,
    ) -> Result<Self, ModelError> {
        super::super::native_runtime::initialize()?;
        let prepacked_weights = PrepackedWeights::new();
        let requested = resolve_execution_provider(device);
        if cfg!(target_os = "macos")
            && matches!(device, Some(Device::Metal))
            && requested == TransformersExecutionProvider::Cpu
        {
            let warning = "Metal was requested for the Transformers ONNX model, but the available CoreML path regresses throughput and memory; using ORT CPU instead.";
            if !reporter.warning(warning) {
                tracing::warn!("{warning}");
            }
        }
        let (session, provider) = if requested == TransformersExecutionProvider::Cpu {
            (
                load_session(&model_path, requested, &prepacked_weights)?,
                TransformersExecutionProvider::Cpu,
            )
        } else {
            match load_session(&model_path, requested, &prepacked_weights) {
                Ok(session) => (session, requested),
                Err(error) => {
                    let warning = format!(
                        "Transformers {} embedding initialization failed ({}), falling back to CPU.",
                        requested.name(),
                        error
                    );
                    if !reporter.warning(warning.clone()) {
                        tracing::warn!("{warning}");
                    }
                    (
                        load_session(
                            &model_path,
                            TransformersExecutionProvider::Cpu,
                            &prepacked_weights,
                        )?,
                        TransformersExecutionProvider::Cpu,
                    )
                }
            }
        };
        tracing::debug!(
            "Transformers ONNX {} embedding execution provider selected",
            provider.name()
        );
        Ok(Self {
            model_path,
            prepacked_weights,
            state: StdMutex::new(SessionPoolState {
                provider,
                generation: 0,
                creating: 0,
                sessions: vec![Arc::new(SessionSlot {
                    busy: AtomicBool::new(false),
                    session: StdMutex::new(session),
                })],
            }),
            changed: Condvar::new(),
            fallback: StdMutex::new(()),
            coreml_batcher: CoreMlBatcher::default(),
        })
    }

    pub(super) fn run<T>(
        &self,
        max_sessions: usize,
        inference: impl Fn(&mut Session) -> Result<T, ModelError>,
    ) -> Result<T, ModelError> {
        let max_sessions = max_sessions.clamp(1, crate::models::runtime::LOCAL_CONCURRENCY_CAP);
        loop {
            let mut state = lock_std_mutex(&self.state);
            if let Some(slot) = state.sessions.iter().find_map(|slot| {
                slot.busy
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                    .then(|| Arc::clone(slot))
            }) {
                drop(state);
                let mut session = lock_session(&slot.session);
                let result = inference(&mut session);
                drop(session);
                slot.busy.store(false, Ordering::Release);
                self.changed.notify_one();
                return result;
            }

            let max_sessions = physical_session_limit(state.provider, max_sessions);
            if state.sessions.len() + state.creating < max_sessions {
                let provider = state.provider;
                let generation = state.generation;
                state.creating += 1;
                drop(state);
                let created = load_session(&self.model_path, provider, &self.prepacked_weights);
                let mut state = lock_std_mutex(&self.state);
                state.creating = state.creating.saturating_sub(1);
                match created {
                    Ok(session) if state.generation == generation && state.provider == provider => {
                        state.sessions.push(Arc::new(SessionSlot {
                            busy: AtomicBool::new(false),
                            session: StdMutex::new(session),
                        }));
                        self.changed.notify_all();
                        continue;
                    }
                    Ok(_) => {
                        self.changed.notify_all();
                        continue;
                    }
                    Err(error) => {
                        self.changed.notify_all();
                        return Err(error);
                    }
                }
            }

            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            drop(state);
        }
    }

    pub(super) fn run_coreml_batched(
        &self,
        prepared: PreparedBatch,
        entry: TransformersConfig,
        execution_concurrency: usize,
        signal: Option<&CancellationToken>,
    ) -> Result<EmbeddingResult, ModelError> {
        check_cancelled(signal)?;
        let request = Arc::new(CoreMlBatchRequest {
            prepared,
            signal: signal.cloned(),
            result: StdMutex::new(None),
            changed: Condvar::new(),
        });
        let is_leader = {
            let mut state = lock_std_mutex(&self.coreml_batcher.state);
            state.pending.push_back(Arc::clone(&request));
            if state.running {
                false
            } else {
                state.running = true;
                true
            }
        };

        if is_leader {
            // Give callers admitted by the same runtime wave a small window to
            // join one CoreML invocation. This keeps one compiled CoreML graph
            // while still turning user concurrency into useful device work.
            if execution_concurrency > 1 && request.prepared.batch_size < entry.max_batch_size {
                thread::sleep(Duration::from_millis(1));
            }
            self.drain_coreml_batches(entry, entry.max_batch_size);
        }

        let mut result = lock_std_mutex(&request.result);
        while result.is_none() {
            result = request
                .changed
                .wait(result)
                .unwrap_or_else(PoisonError::into_inner);
        }
        result
            .take()
            .expect("CoreML batch request result was checked")
            .map_err(ModelError::internal)
    }

    pub(super) fn drain_coreml_batches(&self, entry: TransformersConfig, max_batch_size: usize) {
        loop {
            let requests = {
                let mut state = lock_std_mutex(&self.coreml_batcher.state);
                let mut requests = Vec::new();
                let mut vector_count = 0_usize;
                while let Some(request) = state.pending.front() {
                    let request_size = request.prepared.batch_size;
                    if !requests.is_empty()
                        && vector_count.saturating_add(request_size) > max_batch_size
                    {
                        break;
                    }
                    vector_count = vector_count.saturating_add(request_size);
                    requests.push(
                        state
                            .pending
                            .pop_front()
                            .expect("CoreML pending request disappeared"),
                    );
                }
                if requests.is_empty() {
                    state.running = false;
                    return;
                }
                requests
            };

            let active = requests
                .iter()
                .filter(|request| {
                    !request
                        .signal
                        .as_ref()
                        .is_some_and(CancellationToken::is_cancelled)
                })
                .cloned()
                .collect::<Vec<_>>();
            if active.is_empty() {
                for request in requests {
                    complete_coreml_request(
                        &request,
                        Err("Transformers embedding was cancelled".to_owned()),
                    );
                }
                continue;
            }

            let merged = merge_prepared_batches(
                &active
                    .iter()
                    .map(|request| &request.prepared)
                    .collect::<Vec<_>>(),
            );
            let result = merged.and_then(|prepared| {
                self.run(1, |session| run_session(session, &prepared, entry, None))
            });
            match result {
                Ok(result) => complete_coreml_batch(&requests, &active, &result),
                Err(error) => {
                    let message = error.to_string();
                    for request in requests {
                        let result = if request
                            .signal
                            .as_ref()
                            .is_some_and(CancellationToken::is_cancelled)
                        {
                            Err("Transformers embedding was cancelled".to_owned())
                        } else {
                            Err(message.clone())
                        };
                        complete_coreml_request(&request, result);
                    }
                }
            }
        }
    }

    pub(super) fn provider(&self) -> TransformersExecutionProvider {
        lock_std_mutex(&self.state).provider
    }

    pub(super) fn fallback_to_cpu(&self) -> Result<bool, ModelError> {
        let _fallback = lock_std_mutex(&self.fallback);
        if self.provider() == TransformersExecutionProvider::Cpu {
            return Ok(false);
        }
        let session = load_session(
            &self.model_path,
            TransformersExecutionProvider::Cpu,
            &self.prepacked_weights,
        )?;
        let mut state = lock_std_mutex(&self.state);
        state.provider = TransformersExecutionProvider::Cpu;
        state.generation = state.generation.wrapping_add(1);
        state.sessions = vec![Arc::new(SessionSlot {
            busy: AtomicBool::new(false),
            session: StdMutex::new(session),
        })];
        self.changed.notify_all();
        Ok(true)
    }
}

