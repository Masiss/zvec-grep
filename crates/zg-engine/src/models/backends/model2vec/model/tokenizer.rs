//! Model2Vec tokenizer runtime (extracted from model.rs).

use super::*;

pub(super) struct HuggingFaceTokenizer {
    pub(super) tokenizer: Tokenizer,
    pub(super) unknown_token_id: Option<u32>,
    pub(super) ascii: Option<FastWordPiece>,
}

impl TokenizerRuntime for HuggingFaceTokenizer {
    fn encode(&self, text: &str) -> Result<Vec<u32>, ModelError> {
        if let Some(ids) = self
            .ascii
            .as_ref()
            .and_then(|ascii| ascii.encode(&self.tokenizer, text))
        {
            return Ok(ids);
        }
        self.tokenizer
            .encode(text, false)
            .map(|encoding| encoding.get_ids().to_vec())
            .map_err(|error| {
                ModelError::internal("Model2Vec tokenization failed").with_cause(error)
            })
    }

    #[cfg(test)]
    fn encode_batch(&self, texts: &[String]) -> Result<Vec<Vec<u32>>, ModelError> {
        if self.ascii.is_some() {
            // Only a tokenizer with no padding or post-processor uses this arm.
            // Honor the same Rayon and TOKENIZERS_PARALLELISM policy as encode_batch.
            return texts
                .into_maybe_par_iter()
                .map(|text| self.encode(text))
                .collect();
        }
        let inputs = texts.iter().map(String::as_str).collect::<Vec<_>>();
        self.tokenizer
            .encode_batch(inputs, false)
            .map(|encodings| {
                encodings
                    .into_iter()
                    .map(|encoding| {
                        encoding
                            .get_ids()
                            .iter()
                            .zip(encoding.get_attention_mask())
                            .filter_map(|(token_id, attention)| {
                                (*attention != 0).then_some(*token_id)
                            })
                            .collect()
                    })
                    .collect()
            })
            .map_err(|error| {
                ModelError::internal("Model2Vec batch tokenization failed").with_cause(error)
            })
    }

    fn unknown_token_id(&self) -> Option<u32> {
        self.unknown_token_id
    }
}

pub(super) fn embed_model2vec_texts(
    texts: &[String],
    tokenizer: &dyn TokenizerRuntime,
    table: &StaticEmbeddingTable,
    max_input_tokens: usize,
    normalize: bool,
    signal: Option<&CancellationToken>,
) -> Result<EmbeddingResult, ModelError> {
    check_cancelled(signal)?;
    let unknown_token_id = tokenizer.unknown_token_id();
    // One parallel pass per text: encode, pool and normalize fused. The
    // previous two-phase shape materialized every text's token ids for the
    // whole batch before pooling started, idling the pool at the phase
    // barrier and paying a second allocation per text for the filtered id
    // list. Fusing keeps the arithmetic identical — same ids, same order,
    // same f64 accumulation — so results are unchanged bit for bit.
    let per_text = texts
        .par_iter()
        .enumerate()
        .map(|(index, text)| {
            check_cancelled(signal)?;
            let encoded = tokenizer.encode(text)?;
            let was_truncated = encoded.len() > max_input_tokens;
            let vector = pool_token_ids(
                encoded.iter().take(max_input_tokens),
                unknown_token_id,
                table,
                normalize,
            )?;
            Ok((index, vector, was_truncated))
        })
        .collect::<Vec<Result<_, ModelError>>>();

    let mut vectors = Vec::with_capacity(per_text.len());
    let mut truncated = Vec::new();
    for result in per_text {
        let (index, vector, was_truncated) = result?;
        if was_truncated {
            truncated.push(index);
        }
        vectors.push(vector);
    }
    check_cancelled(signal)?;
    Ok(EmbeddingResult { vectors, truncated })
}

/// Mean-pools the embedding rows of `token_ids` into one normalized vector.
///
/// Accumulation stays f64: the narrowing to f32 happens once at the end, which
/// is the parity contract with the reference implementation (see
/// `js_number_to_float32`). Unknown tokens are skipped by the caller-visible
/// `take`/`filter` order of the previous implementation: truncation applies
/// first, then unknown ids drop out and do not count toward the mean.
pub(super) fn pool_token_ids<'a>(
    token_ids: impl Iterator<Item = &'a u32>,
    unknown_token_id: Option<u32>,
    table: &StaticEmbeddingTable,
    normalize: bool,
) -> Result<Vec<f32>, ModelError> {
    let mut vector = vec![0.0_f64; table.dimension];
    let mut count = 0_usize;
    for &token_id in token_ids {
        if Some(token_id) == unknown_token_id {
            continue;
        }
        let row = usize::try_from(token_id)
            .map_err(|_| out_of_range_token_error(token_id, table.rows))?;
        if row >= table.rows {
            return Err(out_of_range_token_error(token_id, table.rows));
        }
        let start = row
            .checked_mul(table.dimension)
            .ok_or_else(|| ModelError::internal("Static embedding table offset overflow"))?;
        for (dst, src) in vector
            .iter_mut()
            .zip(&table.values[start..start + table.dimension])
        {
            *dst += f64::from(*src);
        }
        count += 1;
    }
    if count == 0 {
        return Ok(vec![0.0; table.dimension]);
    }
    let divisor = f64::from(
        u32::try_from(count)
            .map_err(|_| ModelError::internal("Model2Vec token count exceeds u32"))?,
    );
    let mut squared_norm = 0.0_f64;
    for value in &mut vector {
        *value /= divisor;
        squared_norm += *value * *value;
    }
    let scale = if normalize && squared_norm > 0.0 {
        squared_norm.sqrt().recip()
    } else {
        1.0
    };
    // Multiplying by 1.0 is exact, so the fused pass is bit-identical to
    // scaling in place and then narrowing.
    Ok(vector
        .into_iter()
        .map(|value| js_number_to_float32(value * scale))
        .collect())
}

// The TypeScript worker serializes its double-precision calculation through a
// Float32Array before returning it. This narrowing is required for parity.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn js_number_to_float32(value: f64) -> f32 {
    value as f32
}

pub(super) fn out_of_range_token_error(token_id: u32, rows: usize) -> ModelError {
    ModelError::internal(format!(
        "Tokenizer returned out-of-range token id: id={token_id} rows={rows}"
    ))
}

pub(super) fn check_cancelled(signal: Option<&CancellationToken>) -> Result<(), ModelError> {
    if signal.is_some_and(CancellationToken::is_cancelled) {
        return Err(ModelError::cancelled("Model2Vec embedding was cancelled"));
    }
    Ok(())
}

pub(super) fn resolve_unknown_token_id(tokenizer: &Tokenizer, config: &Value) -> Option<u32> {
    let model = config.get("model")?;
    if let Some(id) = model
        .get("unk_id")
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
    {
        return Some(id);
    }
    model
        .get("unk_token")
        .and_then(Value::as_str)
        .and_then(|token| tokenizer.token_to_id(token))
}

pub(super) async fn is_usable_model_file(path: &Path) -> bool {
    fs::metadata(path)
        .await
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
}

pub(super) fn file_name(path: &str) -> Result<&str, ModelError> {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            ModelError::storage_failure(format!("Model artifact has no file name: {path}"))
        })
}
