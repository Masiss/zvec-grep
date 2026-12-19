use super::types::{
    EmbeddingCatalogEntry, LlamaCppConfig, Model2VecConfig, QwenConfig, TransformersConfig,
};
use crate::domain::model::EmbeddingMetric;
use crate::models::artifacts::{ArtifactConfig, ArtifactDownloadConfig, ArtifactSourceConfig};

const CATALOG: [EmbeddingCatalogEntry; 14] = [
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/embeddinggemma-300m",
        provider: "local",
        model: "embeddinggemma-300m",
        uri: "hf:ggml-org/embeddinggemma-300M-GGUF/embeddinggemma-300M-Q8_0.gguf#0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
        cache_file: "hf_ggml-org_embeddinggemma-300M-Q8_0.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "ggml-org/embeddinggemma-300M-GGUF",
                revision: "0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
            },
            model_scope: ArtifactSourceConfig {
                repo: "ggml-org/embeddinggemma-300M-GGUF",
                revision: "e2fab2963ac0943b1dc320cf0e267bd0e06e2e97",
            },
            artifacts: EMBEDDINGGEMMA_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "embeddinggemma",
        context_size: 2_048,
        max_batch_size: 16,
    }),
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/qwen3-embedding-0.6b",
        provider: "local",
        model: "qwen3-embedding-0.6b",
        uri: "hf:Qwen/Qwen3-Embedding-0.6B-GGUF/Qwen3-Embedding-0.6B-Q8_0.gguf#370f27d7550e0def9b39c1f16d3fbaa13aa67728",
        cache_file: "hf_Qwen_Qwen3-Embedding-0.6B-Q8_0.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "Qwen/Qwen3-Embedding-0.6B-GGUF",
                revision: "370f27d7550e0def9b39c1f16d3fbaa13aa67728",
            },
            model_scope: ArtifactSourceConfig {
                repo: "Qwen/Qwen3-Embedding-0.6B-GGUF",
                revision: "61ae123505fc6fa7f36d372fae1a30bc384241ea",
            },
            artifacts: QWEN3_GGUF_ARTIFACTS,
        },
        dimension: 1_024,
        metric: EmbeddingMetric::Cosine,
        format: "qwen3",
        context_size: 8_192,
        max_batch_size: 8,
    }),
    EmbeddingCatalogEntry::Qwen(QwenConfig {
        kind: "text",
        reference: "qwen/text-embedding-v4",
        provider: "qwen",
        model: "text-embedding-v4",
        dimension: 1_024,
        metric: EmbeddingMetric::Cosine,
        default_endpoint: DEFAULT_QWEN_TEXT_EMBEDDING_ENDPOINT,
        max_batch_size: 10,
        max_input_tokens: 8_192,
        max_image_bytes: None,
    }),
    EmbeddingCatalogEntry::Qwen(QwenConfig {
        kind: "text",
        reference: "qwen/qwen3.7-text-embedding",
        provider: "qwen",
        model: "qwen3.7-text-embedding",
        dimension: 1_024,
        metric: EmbeddingMetric::Cosine,
        default_endpoint: DEFAULT_QWEN_TEXT_EMBEDDING_ENDPOINT,
        max_batch_size: 20,
        max_input_tokens: 128_000,
        max_image_bytes: None,
    }),
    EmbeddingCatalogEntry::Qwen(QwenConfig {
        kind: "multimodal",
        reference: "qwen/qwen3-vl-embedding",
        provider: "qwen",
        model: "qwen3-vl-embedding",
        dimension: 2_560,
        metric: EmbeddingMetric::Cosine,
        default_endpoint: DEFAULT_QWEN3_VL_EMBEDDING_ENDPOINT,
        max_batch_size: 20,
        max_input_tokens: 32_000,
        max_image_bytes: Some(10 * 1_024 * 1_024),
    }),
    EmbeddingCatalogEntry::Transformers(TransformersConfig {
        reference: "local/bge-small-en-v1.5",
        provider: "local",
        model: "bge-small-en-v1.5",
        repo: "onnx-community/bge-small-en-v1.5-ONNX",
        revision: "4a9a46c7b88fa408e650a571a1800243f26309bd",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "onnx-community/bge-small-en-v1.5-ONNX",
                revision: "4a9a46c7b88fa408e650a571a1800243f26309bd",
            },
            model_scope: ArtifactSourceConfig {
                repo: "onnx-community/bge-small-en-v1.5-ONNX",
                revision: "f246b360b061b613fe0b449f2e14de12f875dad7",
            },
            artifacts: BGE_SMALL_ARTIFACTS,
        },
        dtype: "q4",
        dimension: 384,
        metric: EmbeddingMetric::Cosine,
        pooling: "cls",
        normalize: true,
        query_prefix: Some("Represent this sentence for searching relevant passages: "),
        document_prefix: None,
        max_input_tokens: 512,
        max_batch_size: 4,
    }),
    EmbeddingCatalogEntry::Transformers(TransformersConfig {
        reference: "local/all-minilm-l6-v2",
        provider: "local",
        model: "all-minilm-l6-v2",
        repo: "onnx-community/all-MiniLM-L6-v2-ONNX",
        revision: "aff7a1dc4e8a1ea593e6ea21e95c22ef0a25966f",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "onnx-community/all-MiniLM-L6-v2-ONNX",
                revision: "aff7a1dc4e8a1ea593e6ea21e95c22ef0a25966f",
            },
            model_scope: ArtifactSourceConfig {
                repo: "onnx-community/all-MiniLM-L6-v2-ONNX",
                revision: "e1da369847063d70f2fd772226551865bcab1c2d",
            },
            artifacts: MINILM_ARTIFACTS,
        },
        dtype: "q4",
        dimension: 384,
        metric: EmbeddingMetric::Cosine,
        pooling: "mean",
        normalize: true,
        query_prefix: None,
        document_prefix: None,
        max_input_tokens: 256,
        max_batch_size: 4,
    }),
    EmbeddingCatalogEntry::Model2Vec(Model2VecConfig {
        reference: "local/potion-retrieval-32m",
        provider: "local",
        model: "potion-retrieval-32m",
        repo: "minishlab/potion-retrieval-32M",
        revision: "6fc8051fab2a1e0ee76689cf08c853792ac285e7",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "minishlab/potion-retrieval-32M",
                revision: "6fc8051fab2a1e0ee76689cf08c853792ac285e7",
            },
            model_scope: ArtifactSourceConfig {
                repo: "minishlab/potion-retrieval-32M",
                revision: "33da23fc75cb732b5370bf25adde3db74b0d65b3",
            },
            artifacts: POTION_RETRIEVAL_ARTIFACTS,
        },
        model_file: "model.safetensors",
        embedding_tensor: "embeddings",
        tokenizer_file: "tokenizer.json",
        dimension: 512,
        metric: EmbeddingMetric::Cosine,
        normalize: true,
        max_input_tokens: 1_024,
        max_batch_size: 256,
        default_concurrency: 2,
        query_prefix: None,
        document_prefix: None,
    }),
    EmbeddingCatalogEntry::Model2Vec(Model2VecConfig {
        reference: "local/potion-multilingual-128m",
        provider: "local",
        model: "potion-multilingual-128m",
        repo: "minishlab/potion-multilingual-128M",
        revision: "73908c3438cf03b6a01bcb9611d62b23d0726f08",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "minishlab/potion-multilingual-128M",
                revision: "73908c3438cf03b6a01bcb9611d62b23d0726f08",
            },
            model_scope: ArtifactSourceConfig {
                repo: "minishlab/potion-multilingual-128M",
                revision: "e8524678123f281add99f9745ac33d6604434dd7",
            },
            artifacts: POTION_MULTILINGUAL_ARTIFACTS,
        },
        model_file: "model.safetensors",
        embedding_tensor: "embeddings",
        tokenizer_file: "tokenizer.json",
        dimension: 256,
        metric: EmbeddingMetric::Cosine,
        normalize: true,
        max_input_tokens: 1_024,
        max_batch_size: 256,
        default_concurrency: 2,
        query_prefix: None,
        document_prefix: None,
    }),
    EmbeddingCatalogEntry::Model2Vec(Model2VecConfig {
        reference: "local/potion-code-16m-v2",
        provider: "local",
        model: "potion-code-16m-v2",
        repo: "minishlab/potion-code-16M-v2",
        revision: "e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "minishlab/potion-code-16M-v2",
                revision: "e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b",
            },
            model_scope: ArtifactSourceConfig {
                repo: "minishlab/potion-code-16M-v2",
                revision: "3e922fde18f43b8db69f3381b6d468738d3dd2d7",
            },
            artifacts: POTION_CODE_ARTIFACTS,
        },
        model_file: "model.safetensors",
        embedding_tensor: "embeddings",
        tokenizer_file: "tokenizer.json",
        dimension: 256,
        metric: EmbeddingMetric::Cosine,
        normalize: true,
        max_input_tokens: 1_024,
        max_batch_size: 256,
        default_concurrency: 2,
        query_prefix: None,
        document_prefix: None,
    }),
    EmbeddingCatalogEntry::Transformers(TransformersConfig {
        reference: "local/multilingual-e5-small",
        provider: "local",
        model: "multilingual-e5-small",
        repo: "Xenova/multilingual-e5-small",
        revision: "761b726dd34fb83930e26aab4e9ac3899aa1fa78",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "Xenova/multilingual-e5-small",
                revision: "761b726dd34fb83930e26aab4e9ac3899aa1fa78",
            },
            model_scope: ArtifactSourceConfig {
                repo: "Xenova/multilingual-e5-small",
                revision: "252d0dcb679dda2c7b6fd5bbfed15df3c7feaebf",
            },
            artifacts: MULTILINGUAL_E5_ARTIFACTS,
        },
        dtype: "q8",
        dimension: 384,
        metric: EmbeddingMetric::Cosine,
        pooling: "mean",
        normalize: true,
        query_prefix: Some("query: "),
        document_prefix: Some("passage: "),
        max_input_tokens: 512,
        max_batch_size: 4,
    }),
    EmbeddingCatalogEntry::Transformers(TransformersConfig {
        reference: "local/jina-embeddings-v2-base-code",
        provider: "local",
        model: "jina-embeddings-v2-base-code",
        repo: "jinaai/jina-embeddings-v2-base-code",
        revision: "516f4baf13dec4ddddda8631e019b5737c8bc250",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "jinaai/jina-embeddings-v2-base-code",
                revision: "516f4baf13dec4ddddda8631e019b5737c8bc250",
            },
            model_scope: ArtifactSourceConfig {
                repo: "jinaai/jina-embeddings-v2-base-code",
                revision: "91aa0a6aa801c408149324e32e8cd43f8502da8f",
            },
            artifacts: JINA_CODE_ARTIFACTS,
        },
        dtype: "q8",
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        pooling: "mean",
        normalize: true,
        query_prefix: None,
        document_prefix: None,
        max_input_tokens: 8_192,
        max_batch_size: 2,
    }),
    EmbeddingCatalogEntry::Transformers(TransformersConfig {
        reference: "local/gte-modernbert-base",
        provider: "local",
        model: "gte-modernbert-base",
        repo: "Alibaba-NLP/gte-modernbert-base",
        revision: "e7f32e3c00f91d699e8c43b53106206bcc72bb22",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "Alibaba-NLP/gte-modernbert-base",
                revision: "e7f32e3c00f91d699e8c43b53106206bcc72bb22",
            },
            model_scope: ArtifactSourceConfig {
                repo: "iic/gte-modernbert-base",
                revision: "678f4ed93760af288132f4f9dc5b6daebdc48777",
            },
            artifacts: GTE_ARTIFACTS,
        },
        dtype: "q4",
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        pooling: "cls",
        normalize: true,
        query_prefix: None,
        document_prefix: None,
        max_input_tokens: 8_192,
        max_batch_size: 2,
    }),
    EmbeddingCatalogEntry::Transformers(TransformersConfig {
        reference: "local/nomic-embed-text-v1.5",
        provider: "local",
        model: "nomic-embed-text-v1.5",
        repo: "nomic-ai/nomic-embed-text-v1.5",
        revision: "e9b6763023c676ca8431644204f50c2b100d9aab",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "nomic-ai/nomic-embed-text-v1.5",
                revision: "e9b6763023c676ca8431644204f50c2b100d9aab",
            },
            model_scope: ArtifactSourceConfig {
                repo: "nomic-ai/nomic-embed-text-v1.5",
                revision: "c6fb77fdf73531ee8319b34e46f7e749b59e74e8",
            },
            artifacts: NOMIC_ARTIFACTS,
        },
        dtype: "q4",
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        pooling: "mean",
        normalize: true,
        query_prefix: Some("search_query: "),
        document_prefix: Some("search_document: "),
        max_input_tokens: 8_192,
        max_batch_size: 2,
    }),
];

#[cfg(feature = "e4-experiment")]
const E4_EXPERIMENT: [EmbeddingCatalogEntry; 6] = [
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/jina-embeddings-v2-base-code-q5-k-m",
        provider: "local",
        model: "jina-embeddings-v2-base-code-q5-k-m",
        uri: "hf:second-state/jina-embeddings-v2-base-code-GGUF/jina-embeddings-v2-base-code-Q5_K_M.gguf#5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
        cache_file: "hf_second-state_jina-embeddings-v2-base-code-Q5_K_M.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "second-state/jina-embeddings-v2-base-code-GGUF",
                revision: "5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
            },
            model_scope: ArtifactSourceConfig {
                repo: "second-state/jina-embeddings-v2-base-code-GGUF",
                revision: "5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
            },
            artifacts: JINA_CODE_Q5_K_M_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "none",
        context_size: 8_192,
        max_batch_size: 8,
    }),
    // Controlled-chunking arm: identical artifact and preprocessing as the
    // 8192-token Jina entry, but a 2048-token context so the indexer builds the
    // same fragment layout as the reference arm.
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/jina-embeddings-v2-base-code-q5-k-m-ctx2048",
        provider: "local",
        model: "jina-embeddings-v2-base-code-q5-k-m-ctx2048",
        uri: "hf:second-state/jina-embeddings-v2-base-code-GGUF/jina-embeddings-v2-base-code-Q5_K_M.gguf#5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
        cache_file: "hf_second-state_jina-embeddings-v2-base-code-Q5_K_M.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "second-state/jina-embeddings-v2-base-code-GGUF",
                revision: "5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
            },
            model_scope: ArtifactSourceConfig {
                repo: "second-state/jina-embeddings-v2-base-code-GGUF",
                revision: "5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
            },
            artifacts: JINA_CODE_Q5_K_M_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "none",
        context_size: 2_048,
        max_batch_size: 8,
    }),
    // E5 controlled test: same artifact and text extraction as the Gemma
    // entry, but "format: none" changes the embedding vectors only.
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/embeddinggemma-300m-noprefix",
        provider: "local",
        model: "embeddinggemma-300m-noprefix",
        uri: "hf:ggml-org/embeddinggemma-300M-GGUF/embeddinggemma-300M-Q8_0.gguf#0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
        cache_file: "hf_ggml-org_embeddinggemma-300M-Q8_0.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "ggml-org/embeddinggemma-300M-GGUF",
                revision: "0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
            },
            model_scope: ArtifactSourceConfig {
                repo: "ggml-org/embeddinggemma-300M-GGUF",
                revision: "e2fab2963ac0943b1dc320cf0e267bd0e06e2e97",
            },
            artifacts: EMBEDDINGGEMMA_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "none",
        context_size: 2_048,
        max_batch_size: 8,
    }),
    // E5 controlled test: same artifact, preprocessing, dimension and 2048
    // context as the reference Gemma entry; only max_batch_size (8 vs 16) and
    // the model name differ.
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/embeddinggemma-300m-b8",
        provider: "local",
        model: "embeddinggemma-300m-b8",
        uri: "hf:ggml-org/embeddinggemma-300M-GGUF/embeddinggemma-300M-Q8_0.gguf#0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
        cache_file: "hf_ggml-org_embeddinggemma-300M-Q8_0.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "ggml-org/embeddinggemma-300M-GGUF",
                revision: "0f741b5a6585bd53aeb15cd1372c56f2a0f65e12",
            },
            model_scope: ArtifactSourceConfig {
                repo: "ggml-org/embeddinggemma-300M-GGUF",
                revision: "e2fab2963ac0943b1dc320cf0e267bd0e06e2e97",
            },
            artifacts: EMBEDDINGGEMMA_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "embeddinggemma",
        context_size: 2_048,
        max_batch_size: 8,
    }),
    // E5 controlled test: same artifact, preprocessing, dimension and 2048
    // context as the ctx2048 entry; only the model name (and therefore the
    // native fragment collection name) differs.
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/jina-embeddings-v2-base-code-q5-k-m-alias",
        provider: "local",
        model: "jina-embeddings-v2-base-code-q5-k-m-alias",
        uri: "hf:second-state/jina-embeddings-v2-base-code-GGUF/jina-embeddings-v2-base-code-Q5_K_M.gguf#5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
        cache_file: "hf_second-state_jina-embeddings-v2-base-code-Q5_K_M.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "second-state/jina-embeddings-v2-base-code-GGUF",
                revision: "5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
            },
            model_scope: ArtifactSourceConfig {
                repo: "second-state/jina-embeddings-v2-base-code-GGUF",
                revision: "5a9d2a5183c6a23a30d98741ffe3a594feeb10aa",
            },
            artifacts: JINA_CODE_Q5_K_M_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "none",
        context_size: 2_048,
        max_batch_size: 8,
    }),
    EmbeddingCatalogEntry::LlamaCpp(LlamaCppConfig {
        reference: "local/coderankembed-q8",
        provider: "local",
        model: "coderankembed-q8",
        uri: "hf:brandtcormorant/CodeRankEmbed-Q8_0-GGUF/coderankembed-q8_0.gguf#33bd774d16ed49b07e79e89c192751d11f47fec0",
        cache_file: "hf_brandtcormorant_CodeRankEmbed-Q8_0.gguf",
        download: &ArtifactDownloadConfig {
            hugging_face: ArtifactSourceConfig {
                repo: "brandtcormorant/CodeRankEmbed-Q8_0-GGUF",
                revision: "33bd774d16ed49b07e79e89c192751d11f47fec0",
            },
            model_scope: ArtifactSourceConfig {
                repo: "brandtcormorant/CodeRankEmbed-Q8_0-GGUF",
                revision: "33bd774d16ed49b07e79e89c192751d11f47fec0",
            },
            artifacts: CODERANKEMBED_Q8_ARTIFACTS,
        },
        dimension: 768,
        metric: EmbeddingMetric::Cosine,
        format: "coderank",
        // The published GGUF was converted with the 2048-token nomic-bert
        // context, although the upstream model card advertises 8192.
        context_size: 2_048,
        max_batch_size: 8,
    }),
];

#[must_use]
pub fn list_embedding_models() -> Vec<EmbeddingCatalogEntry> {
    #[cfg(feature = "e4-experiment")]
    {
        let mut models = CATALOG.to_vec();
        models.extend_from_slice(&E4_EXPERIMENT);
        models
    }
    #[cfg(not(feature = "e4-experiment"))]
    {
        CATALOG.to_vec()
    }
}

#[must_use]
pub fn get_embedding_model_catalog_entry(reference: &str) -> Option<EmbeddingCatalogEntry> {
    #[cfg(feature = "e4-experiment")]
    if let Some(entry) = E4_EXPERIMENT
        .iter()
        .copied()
        .find(|entry| entry.reference() == reference)
    {
        return Some(entry);
    }
    CATALOG
        .iter()
        .copied()
        .find(|entry| entry.reference() == reference)
}

mod artifacts;
use artifacts::*;

#[cfg(test)]
mod tests {
    use super::{EmbeddingCatalogEntry, get_embedding_model_catalog_entry, list_embedding_models};

    #[test]
    fn catalog_matches_typescript_order_and_model2vec_pins() {
        let references = list_embedding_models()
            .into_iter()
            .map(EmbeddingCatalogEntry::reference)
            .collect::<Vec<_>>();
        #[cfg(not(feature = "e4-experiment"))]
        assert_eq!(
            references,
            [
                "local/embeddinggemma-300m",
                "local/qwen3-embedding-0.6b",
                "qwen/text-embedding-v4",
                "qwen/qwen3.7-text-embedding",
                "qwen/qwen3-vl-embedding",
                "local/bge-small-en-v1.5",
                "local/all-minilm-l6-v2",
                "local/potion-retrieval-32m",
                "local/potion-multilingual-128m",
                "local/potion-code-16m-v2",
                "local/multilingual-e5-small",
                "local/jina-embeddings-v2-base-code",
                "local/gte-modernbert-base",
                "local/nomic-embed-text-v1.5",
            ]
        );
        #[cfg(feature = "e4-experiment")]
        assert_eq!(
            &references[..14],
            &[
                "local/embeddinggemma-300m",
                "local/qwen3-embedding-0.6b",
                "qwen/text-embedding-v4",
                "qwen/qwen3.7-text-embedding",
                "qwen/qwen3-vl-embedding",
                "local/bge-small-en-v1.5",
                "local/all-minilm-l6-v2",
                "local/potion-retrieval-32m",
                "local/potion-multilingual-128m",
                "local/potion-code-16m-v2",
                "local/multilingual-e5-small",
                "local/jina-embeddings-v2-base-code",
                "local/gte-modernbert-base",
                "local/nomic-embed-text-v1.5",
            ]
        );
        #[cfg(feature = "e4-experiment")]
        assert_eq!(
            &references[14..],
            &[
                "local/jina-embeddings-v2-base-code-q5-k-m",
                "local/jina-embeddings-v2-base-code-q5-k-m-ctx2048",
                "local/embeddinggemma-300m-noprefix",
                "local/embeddinggemma-300m-b8",
                "local/jina-embeddings-v2-base-code-q5-k-m-alias",
                "local/coderankembed-q8",
            ]
        );
        let code = get_embedding_model_catalog_entry("local/potion-code-16m-v2")
            .expect("TypeScript default Model2Vec entry must exist");
        assert_eq!(code.backend(), "model2vec");
        assert_eq!(code.dimension(), 256);
        let config = code
            .model2vec_config()
            .expect("default entry must be Model2Vec");
        assert_eq!(config.revision, "e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b");
        assert_eq!(config.max_input_tokens, 1_024);
        assert_eq!(config.default_concurrency, 2);

        let minilm = get_embedding_model_catalog_entry("local/all-minilm-l6-v2")
            .expect("Transformers entry must exist");
        assert_eq!(minilm.backend(), "transformers");
        assert!(minilm.transformers_config().is_some());
    }

    #[test]
    fn e4_experiment_entries_are_gated_by_the_feature() {
        let candidates = [
            "local/jina-embeddings-v2-base-code-q5-k-m",
            "local/jina-embeddings-v2-base-code-q5-k-m-ctx2048",
            "local/jina-embeddings-v2-base-code-q5-k-m-alias",
            "local/embeddinggemma-300m-b8",
            "local/embeddinggemma-300m-noprefix",
            "local/coderankembed-q8",
        ];
        for reference in candidates {
            #[cfg(feature = "e4-experiment")]
            assert!(
                get_embedding_model_catalog_entry(reference).is_some(),
                "{reference} must be present with e4-experiment"
            );
            #[cfg(not(feature = "e4-experiment"))]
            assert!(
                get_embedding_model_catalog_entry(reference).is_none(),
                "{reference} must not leak into the default catalog"
            );
        }
    }
}
