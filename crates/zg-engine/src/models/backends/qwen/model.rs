use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::domain::{Content, FileFormat};

use crate::domain::model::{EmbeddingModelInfo, EmbeddingResult, ModelConfig, ModelInfo};
use crate::models::{
    catalog::QwenConfig,
    spi::{
        EmbeddingConcurrencyDefaults, EmbeddingModel, EmbeddingOptions, EmbeddingTraceHeaders,
        ModelError, input_text, validate_inputs, validate_result,
    },
};

const REMOTE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_MULTIMODAL_IMAGES: usize = 10;

pub(crate) struct QwenEmbeddingModel {
    entry: QwenConfig,
    info: EmbeddingModelInfo,
    api_key: String,
    endpoint: String,
    http: Arc<dyn QwenHttpClient>,
}

impl QwenEmbeddingModel {
    pub(crate) fn new(entry: QwenConfig, options: ModelConfig) -> Result<Self, ModelError> {
        Self::with_http(entry, options, Arc::new(ReqwestQwenHttpClient::new()?))
    }

    fn with_http(
        entry: QwenConfig,
        options: ModelConfig,
        http: Arc<dyn QwenHttpClient>,
    ) -> Result<Self, ModelError> {
        let display_name = model_name(entry);
        let api_key = options.api_key.unwrap_or_default().trim().to_owned();
        if api_key.is_empty() {
            return Err(ModelError::new(
                crate::EngineError::PERMISSION_DENIED,
                format!("{display_name} model requires an API key"),
                Some(format!(
                    "model={}\nhint=Pass --api-key, set ZVEC_GREP_API_KEY, or configure the qwen provider API key.",
                    entry.reference
                )),
            )
            .shared());
        }
        let endpoint = options.endpoint.map_or_else(
            || entry.default_endpoint.to_owned(),
            |value| value.trim().to_owned(),
        );
        if endpoint.is_empty() {
            return Err(ModelError::new(
                crate::EngineError::INVALID_ARGUMENT,
                format!("{display_name} model requires an endpoint"),
                Some(format!("model={}", entry.reference)),
            )
            .shared());
        }
        Ok(Self {
            entry,
            info: EmbeddingModelInfo::new(
                ModelInfo::new(
                    entry.provider.to_owned(),
                    entry.model.to_owned(),
                    if entry.kind == "multimodal" {
                        vec![
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                            crate::domain::ContentKind::Image,
                        ]
                    } else {
                        vec![
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                        ]
                    },
                    entry.max_batch_size,
                )
                .expect("valid model metadata"),
                entry.dimension,
                entry.metric,
                Some(entry.max_input_tokens),
                entry.max_image_bytes,
            )
            .expect("valid embedding metadata"),
            api_key,
            endpoint,
            http,
        })
    }

    async fn embed_text(
        &self,
        inputs: &[Vec<Content>],
        signal: Option<CancellationToken>,
        trace_headers: Option<EmbeddingTraceHeaders>,
    ) -> Result<EmbeddingResult, ModelError> {
        let texts = inputs
            .iter()
            .map(|input| input_text(input))
            .collect::<Result<Vec<_>, _>>()?;
        let request = json!({
            "model": self.entry.model,
            "input": texts,
            "dimensions": self.info.dimension(),
            "encoding_format": "float",
        });
        let response = self.send(request, signal, trace_headers).await?;
        let body = parse_response_body(&response, self.entry)?;
        if !response.success() {
            return Err(provider_error(self.entry, &response, &body));
        }
        let data = body.get("data").and_then(Value::as_array).ok_or_else(|| {
            ModelError::new(
                crate::EngineError::INTERNAL,
                format!("{} response did not include data", model_name(self.entry)),
                Some(format!("model={}", self.entry.reference)),
            )
        })?;
        let mut vectors = vec![None; inputs.len()];
        for item in data {
            let object = item
                .as_object()
                .ok_or_else(|| invalid_text_index(self.entry, "unknown"))?;
            let index = object
                .get("index")
                .and_then(json_integer)
                .ok_or_else(|| invalid_text_index(self.entry, "unknown"))?;
            let index = usize::try_from(index)
                .map_err(|_| index_out_of_range(self.entry, index, inputs.len()))?;
            if index >= inputs.len() {
                return Err(index_out_of_range(self.entry, index, inputs.len()));
            }
            let vector = parse_vector(object.get("embedding"), self.entry, index)?;
            vectors[index] = Some(vector);
        }
        Ok(EmbeddingResult {
            vectors: collect_vectors(vectors, self.entry)?,
            truncated: Vec::new(),
        })
    }

    async fn embed_multimodal(
        &self,
        inputs: &[Vec<Content>],
        signal: Option<CancellationToken>,
        trace_headers: Option<EmbeddingTraceHeaders>,
    ) -> Result<EmbeddingResult, ModelError> {
        validate_multimodal_inputs(self.entry, inputs)?;
        let request_contents = inputs
            .iter()
            .map(|input| match input.as_slice() {
                [Content::Text(text) | Content::Code(text)] => Ok(json!({ "text": text })),
                [Content::Image(image)] => Ok(json!({ "image": bytes_to_base64(image.data()) })),
                _ => Err(ModelError::unsupported(
                    "Qwen multimodal embedding requires one text or image content per input",
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let request = json!({
            "model": self.entry.model,
            "input": { "contents": request_contents },
            "parameters": { "dimension": self.info.dimension() },
        });
        let response = self.send(request, signal, trace_headers).await?;
        let body = parse_response_body(&response, self.entry)?;
        if !response.success() {
            return Err(provider_error(self.entry, &response, &body));
        }
        let items = body
            .get("output")
            .and_then(|output| output.get("embeddings"))
            .and_then(Value::as_array)
            .ok_or_else(|| {
                ModelError::new(
                    crate::EngineError::INTERNAL,
                    "Qwen3 VL embedding response did not include embeddings",
                    Some(format!("model={}", self.entry.reference)),
                )
            })?;
        let mut vectors = vec![None; inputs.len()];
        for (fallback_index, item) in items.iter().enumerate() {
            let object = item.as_object().ok_or_else(|| {
                ModelError::new(
                    crate::EngineError::INTERNAL,
                    "Qwen3 VL embedding response included an invalid embedding item",
                    Some(format!(
                        "model={} index={fallback_index}",
                        self.entry.reference
                    )),
                )
            })?;
            let raw_index = object
                .get("index")
                .and_then(json_integer)
                .or_else(|| object.get("text_index").and_then(json_integer))
                .unwrap_or_else(|| i64::try_from(fallback_index).unwrap_or(i64::MAX));
            let index = usize::try_from(raw_index)
                .map_err(|_| multimodal_index_out_of_range(self.entry, raw_index, inputs.len()))?;
            if index >= inputs.len() {
                return Err(multimodal_index_out_of_range(
                    self.entry,
                    index,
                    inputs.len(),
                ));
            }
            vectors[index] = Some(parse_vector(object.get("embedding"), self.entry, index)?);
        }
        Ok(EmbeddingResult {
            vectors: collect_vectors(vectors, self.entry)?,
            truncated: Vec::new(),
        })
    }

    async fn send(
        &self,
        body: Value,
        signal: Option<CancellationToken>,
        trace_headers: Option<EmbeddingTraceHeaders>,
    ) -> Result<QwenHttpResponse, ModelError> {
        if signal.as_ref().is_some_and(CancellationToken::is_cancelled) {
            return Err(ModelError::cancelled("embedding request was cancelled"));
        }
        self.http
            .post(QwenHttpRequest {
                endpoint: self.endpoint.clone(),
                bearer_token: self.api_key.clone(),
                body,
                signal,
                trace_headers,
            })
            .await
    }
}

#[async_trait]
impl EmbeddingModel for QwenEmbeddingModel {
    fn info(&self) -> &EmbeddingModelInfo {
        &self.info
    }

    fn identity_is_stable(&self) -> bool {
        false
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
        if self.entry.kind == "multimodal" {
            EmbeddingConcurrencyDefaults {
                initial: 4,
                maximum: 8,
            }
        } else {
            EmbeddingConcurrencyDefaults {
                initial: 8,
                maximum: 12,
            }
        }
    }

    async fn embed(
        &self,
        inputs: &[Vec<Content>],
        options: EmbeddingOptions,
    ) -> Result<EmbeddingResult, ModelError> {
        validate_inputs(&self.info, inputs)?;
        let EmbeddingOptions {
            signal,
            trace_headers,
            ..
        } = options;
        let result = if self.entry.kind == "multimodal" {
            self.embed_multimodal(inputs, signal, trace_headers).await?
        } else {
            self.embed_text(inputs, signal, trace_headers).await?
        };
        validate_result(&self.info, inputs.len(), &result)?;
        Ok(result)
    }
}

mod http;
use http::*;

#[cfg(test)]
mod tests;
