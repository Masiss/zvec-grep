use super::*;

impl Fragments {
    /// Fetch stored vectors for fragment keys in one model collection. Callers
    /// must only reuse a vector when the fragment identity and model match; the
    /// vector is then the same deterministic projection of the same input.
    pub(in crate::storage) fn load_vectors(
        &self,
        model: &str,
        keys: &[String],
        expected_file_id: Option<u32>,
    ) -> EngineResult<HashMap<String, crate::storage::types::ReusableVector>> {
        let index = self.index(model)?;
        let mut vectors = HashMap::with_capacity(keys.len());
        for batch in keys.chunks(super::super::zvec::WRITE_BATCH) {
            let refs = batch.iter().map(String::as_str).collect::<Vec<_>>();
            for doc in native(index.fetch(&refs), "fetch reusable embeddings")? {
                let key = doc_key(&doc)?.to_owned();
                if let Some(expected) = expected_file_id {
                    let actual = crate::storage::zvec::u32_field(&doc, "file_id")?;
                    if actual != expected {
                        // Row metadata is scoped to one file; a mismatched
                        // owner must never authorize this file's reuse.
                        continue;
                    }
                }
                let Some(input_fingerprint) = native(
                    doc.get_binary("input_vector_fingerprint"),
                    "read input vector fingerprint",
                )?
                else {
                    continue;
                };
                let Some(canonical_fingerprint) = native(
                    doc.get_binary("canonical_vector_fingerprint"),
                    "read canonical vector fingerprint",
                )?
                else {
                    continue;
                };
                let Some(fingerprint_version) = native(
                    doc.get_u32("fingerprint_version"),
                    "read vector fingerprint version",
                )?
                else {
                    continue;
                };
                if input_fingerprint.len() != 32
                    || canonical_fingerprint.len() != 32
                    || fingerprint_version != 1
                {
                    continue;
                }
                let Some(vector) = zg_zvec_fp16::decode_embedding(&doc, "embedding")
                    .map_err(|error| corrupt(format!("decode reusable embedding: {error}")))?
                else {
                    continue;
                };
                vectors.insert(
                    key,
                    crate::storage::types::ReusableVector {
                        vector,
                        input_fingerprint,
                        canonical_fingerprint,
                        fingerprint_version,
                    },
                );
            }
        }
        Ok(vectors)
    }

    /// Fetch all reusable rows owned by one file. The store first checks the
    /// file's Indexed completion marker before calling this method.
    pub(in crate::storage) fn load_vectors_for_file(
        &self,
        model: &str,
        file_id: u32,
    ) -> EngineResult<HashMap<String, crate::storage::types::ReusableVector>> {
        let index = self.index(model)?;
        let keys = crate::storage::zvec::collect_string_ids(
            index,
            &format!("file_id = {file_id}"),
            "document_id",
            |doc| {
                if crate::storage::zvec::u32_field(doc, "file_id")? != file_id {
                    return Err(corrupt(
                        "file row query returned a row with the wrong owner",
                    ));
                }
                Ok(())
            },
        )?;
        self.load_vectors(model, &keys, Some(file_id))
    }
}
