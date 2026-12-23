//! Store and query zvec embedding fields as IEEE binary16.
//!
//! Embeddings stay `f32` in the engine. They are narrowed to FP16 when written
//! and when a vector query is built. Reads widen the stored bits back to `f32`.
//! zvec-rust 0.8.1 can declare a `VectorFp16` field, but its safe document and
//! query APIs only accept FP32 bytes. Those bytes fail zvec's dimension check
//! on an FP16 field, so this crate passes binary16 bytes through the C API.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};

use half::f16;
use zvec_rust::sys::{self, zvec_error_code_t};
use zvec_rust::{Collection, Doc, Error, ErrorCode, Result, SearchQuery};

#[repr(C)]
struct RawMaintenanceSegment {
    id: i32,
    physical_docs: u64,
    live_docs: u64,
    vector_index_ready: i32,
}

#[repr(C)]
struct RawMaintenancePlan {
    writing_docs: u64,
    segment_count: usize,
    segments: *mut RawMaintenanceSegment,
}

unsafe extern "C" {
    fn zvec_collection_maintenance_plan(
        collection: *mut sys::zvec_collection_t,
        plan: *mut RawMaintenancePlan,
    ) -> zvec_error_code_t;
    fn zvec_maint_plan_free(plan: *mut RawMaintenancePlan);
    fn zvec_collection_seal(collection: *mut sys::zvec_collection_t) -> zvec_error_code_t;
    fn zvec_collection_build_indexes(collection: *mut sys::zvec_collection_t) -> zvec_error_code_t;
    fn zvec_collection_optimize_segments(
        collection: *mut sys::zvec_collection_t,
        segment_ids: *const u64,
        segment_id_count: usize,
        output_target: u64,
    ) -> zvec_error_code_t;
}

/// Read-only segment statistics for the engine-side maintenance planner.
#[derive(Debug, Clone)]
pub struct MaintenanceSegment {
    pub id: i32,
    pub physical_docs: u64,
    pub live_docs: u64,
    pub vector_index_ready: bool,
}

#[derive(Debug, Clone)]
pub struct MaintenancePlan {
    pub writing_docs: u64,
    pub segments: Vec<MaintenanceSegment>,
}

/// Reads the native maintenance plan. Never seals, merges, or mutates.
///
/// # Errors
///
/// Returns an error when zvec rejects the plan request.
pub fn maintenance_plan(collection: &Collection) -> Result<MaintenancePlan> {
    let mut raw = RawMaintenancePlan {
        writing_docs: 0,
        segment_count: 0,
        segments: std::ptr::null_mut(),
    };
    let code = unsafe {
        // SAFETY: the collection outlives the call; `raw` is zero-initialized
        // and the native side only writes into it.
        zvec_collection_maintenance_plan(collection.as_raw(), &raw mut raw)
    };
    check_error(code)?;
    let segments = if raw.segment_count == 0 {
        Vec::new()
    } else {
        // SAFETY: the native plan owns `segment_count` initialized entries
        // until zvec_maint_plan_free is called below.
        unsafe { std::slice::from_raw_parts(raw.segments, raw.segment_count) }
            .iter()
            .map(|segment| MaintenanceSegment {
                id: segment.id,
                physical_docs: segment.physical_docs,
                live_docs: segment.live_docs,
                vector_index_ready: segment.vector_index_ready != 0,
            })
            .collect()
    };
    let plan = MaintenancePlan {
        writing_docs: raw.writing_docs,
        segments,
    };
    unsafe {
        // SAFETY: `raw` came from the native plan call and is no longer read.
        zvec_maint_plan_free(&raw mut raw);
    }
    Ok(plan)
}

/// Seals the writing segment and builds missing indexes; never merges.
///
/// # Errors
///
/// Returns an error when zvec rejects the seal.
pub fn seal(collection: &Collection) -> Result<()> {
    check_error(unsafe {
        // SAFETY: the collection outlives the call.
        zvec_collection_seal(collection.as_raw())
    })
}

/// Builds missing segment indexes without sealing or merging.
///
/// # Errors
///
/// Returns an error when zvec rejects the request.
pub fn build_indexes(collection: &Collection) -> Result<()> {
    check_error(unsafe {
        // SAFETY: the collection outlives the call.
        zvec_collection_build_indexes(collection.as_raw())
    })
}

/// Compacts exactly these persisted segments into bounded outputs.
///
/// # Errors
///
/// Returns an error when zvec rejects the request.
pub fn optimize_segments(
    collection: &Collection,
    segment_ids: &[u64],
    output_target: u64,
) -> Result<()> {
    if segment_ids.is_empty() {
        return Ok(());
    }
    check_error(unsafe {
        // SAFETY: `segment_ids` is a valid slice for the duration of the call;
        // the collection outlives the call.
        zvec_collection_optimize_segments(
            collection.as_raw(),
            segment_ids.as_ptr(),
            segment_ids.len(),
            output_target,
        )
    })
}

/// Writes an embedding as IEEE binary16 values.
///
/// # Errors
///
/// Returns an error when `name` contains a null byte or zvec rejects the field.
/// Adds a string field from raw bytes without a `CString` copy of the value.
///
/// The C API is length-delimited, so the value needs no NUL termination and
/// no allocation: `zvec-rust`'s `add_string` copies the value into a
/// `CString` only to pass its pointer and length. This does the same store
/// with the caller's buffer directly (zvec copies the bytes). Interior NUL
/// bytes are stored verbatim — callers sanitize text first when required
/// (see `index_text` in the engine). The field name still goes through
/// `CString` (tiny, and it must be NUL-terminated).
///
/// # Errors
///
/// Returns an error when `name` contains a null byte or zvec rejects the field.
pub fn add_string_bytes(doc: &mut Doc, name: &str, value: &[u8]) -> Result<()> {
    let c_name = to_cstring(name)?;
    check_error(unsafe {
        // SAFETY: `doc` owns a live zvec document, `c_name` is a valid C string,
        // and `value` stays alive for this call. zvec copies the bytes.
        sys::zvec_doc_add_field_by_value(
            doc.as_raw(),
            c_name.as_ptr(),
            sys::ZVEC_DATA_TYPE_STRING,
            value.as_ptr().cast::<c_void>(),
            value.len(),
        )
    })
}

/// Reusable FP16 encode buffer. Bulk write loops encode one vector per
/// row; reusing the allocation avoids a fresh `Vec<f16>` per embedding.
pub struct EmbeddingScratch(Vec<f16>);

impl EmbeddingScratch {
    #[must_use]
    pub fn new() -> Self {
        Self(Vec::new())
    }
}

impl Default for EmbeddingScratch {
    fn default() -> Self {
        Self::new()
    }
}

/// # Errors
///
/// Returns an error if the field name contains an interior NUL byte or the
/// native document update rejects the embedding field.
pub fn add_embedding(doc: &mut Doc, name: &str, vector: &[f32]) -> Result<()> {
    let c_name = to_cstring(name)?;
    let mut scratch = EmbeddingScratch::new();
    add_embedding_with_scratch(doc, &c_name, vector, &mut scratch)
}

/// `add_embedding` with a caller-owned encode buffer and field name.
///
/// # Errors
///
/// Returns an error if the native document update rejects the embedding field.
pub fn add_embedding_with_scratch(
    doc: &mut Doc,
    name: &CStr,
    vector: &[f32],
    scratch: &mut EmbeddingScratch,
) -> Result<()> {
    scratch.0.clear();
    scratch.0.extend(vector.iter().copied().map(f16::from_f32));
    check_error(unsafe {
        // SAFETY: `doc` owns a live zvec document, `name` is a valid C string,
        // and the scratch buffer stays alive for this call. zvec copies the bytes.
        sys::zvec_doc_add_field_by_value(
            doc.as_raw(),
            name.as_ptr(),
            sys::ZVEC_DATA_TYPE_VECTOR_FP16,
            scratch.0.as_ptr().cast::<c_void>(),
            std::mem::size_of_val(scratch.0.as_slice()),
        )
    })
}

/// Builds a vector query whose payload matches an FP16 field.
///
/// The caller passes the original `f32` query. It is converted to binary16
/// before zvec sees it, which is the width zvec requires for `VectorFp16`.
///
/// # Errors
///
/// Returns an error when `field` contains a null byte, the query vector is
/// empty, or zvec rejects the query.
pub fn embedding_query(field: &str, vector: &[f32], topk: i32) -> Result<SearchQuery> {
    if vector.is_empty() {
        return Err(invalid_argument("embedding query vector is empty"));
    }
    let encoded = encode(vector);
    let handle = unsafe { sys::zvec_vector_query_create() };
    if handle.is_null() {
        return Err(Error {
            code: ErrorCode::InternalError,
            message: "failed to create vector query".into(),
        });
    }
    // SAFETY: the handle was just created and is non-null. `SearchQuery` owns it.
    let query = unsafe { SearchQuery::from_raw(handle) };
    let c_field = to_cstring(field)?;
    check_error(unsafe {
        // SAFETY: `query` owns the handle and `c_field` outlives the call.
        sys::zvec_vector_query_set_field_name(query.as_raw(), c_field.as_ptr())
    })?;
    check_error(unsafe {
        // SAFETY: `encoded` stays alive for this call. zvec copies the bytes.
        sys::zvec_vector_query_set_query_vector(
            query.as_raw(),
            encoded.as_ptr().cast::<c_void>(),
            std::mem::size_of_val(encoded.as_slice()),
        )
    })?;
    check_error(unsafe {
        // SAFETY: `query` still owns the handle.
        sys::zvec_vector_query_set_topk(query.as_raw(), topk)
    })?;
    Ok(query)
}

/// Borrows a string field as raw bytes without copying it.
///
/// Returns `Ok(None)` when the field is absent, null, or empty, matching
/// [`zvec_rust::Doc::get_string`]'s treatment of an empty pointer result.
/// The returned slice is valid only while `doc` is alive and unmodified.
///
/// # Errors
///
/// Returns an error when `name` contains a null byte or zvec rejects the read.
pub fn string_field_bytes<'a>(doc: &'a Doc, name: &str) -> Result<Option<&'a [u8]>> {
    let c_name = to_cstring(name)?;
    let mut value_ptr: *const c_void = std::ptr::null();
    let mut value_size = 0usize;
    check_error(unsafe {
        // SAFETY: `doc` owns a live document, `c_name` outlives the call, and
        // the returned pointer is borrowed from the document.
        sys::zvec_doc_get_field_value_pointer(
            doc.as_raw(),
            c_name.as_ptr(),
            sys::ZVEC_DATA_TYPE_STRING,
            &raw mut value_ptr,
            &raw mut value_size,
        )
    })?;
    if value_ptr.is_null() || value_size == 0 {
        return Ok(None);
    }
    // SAFETY: zvec reported `value_size` live bytes at `value_ptr`; the bound
    // lifetime keeps them valid for the borrow of `doc`.
    Ok(Some(unsafe {
        std::slice::from_raw_parts(value_ptr.cast::<u8>(), value_size)
    }))
}

/// Reads an FP16 embedding and widens each element to `f32`.
///
/// Returns `Ok(None)` when the field is absent or null.
///
/// # Errors
///
/// Returns an error when `name` contains a null byte, the stored byte length
/// is not a multiple of two, or zvec cannot read the field.
pub fn decode_embedding(doc: &Doc, name: &str) -> Result<Option<Vec<f32>>> {
    if !doc.has_field(name) || doc.is_field_null(name) {
        return Ok(None);
    }
    let c_name = to_cstring(name)?;
    let mut value_ptr: *const c_void = std::ptr::null();
    let mut value_size = 0usize;
    check_error(unsafe {
        // SAFETY: `doc` owns a live document and `c_name` outlives the call.
        // The returned pointer is borrowed from the document.
        sys::zvec_doc_get_field_value_pointer(
            doc.as_raw(),
            c_name.as_ptr(),
            sys::ZVEC_DATA_TYPE_VECTOR_FP16,
            &raw mut value_ptr,
            &raw mut value_size,
        )
    })?;
    if value_ptr.is_null() || value_size == 0 {
        return Ok(None);
    }
    if !value_size.is_multiple_of(2) {
        return Err(Error {
            code: ErrorCode::InternalError,
            message: format!("fp16 embedding byte length {value_size} is not even"),
        });
    }
    let mut bytes = vec![0u8; value_size];
    unsafe {
        // SAFETY: zvec reported `value_size` bytes at `value_ptr` for this field.
        std::ptr::copy_nonoverlapping(value_ptr.cast::<u8>(), bytes.as_mut_ptr(), value_size);
    }
    let (chunks, _) = bytes.as_chunks::<2>();
    Ok(Some(
        chunks
            .iter()
            .map(|chunk| f16::from_bits(u16::from_ne_bytes(*chunk)).to_f32())
            .collect(),
    ))
}

fn encode(vector: &[f32]) -> Vec<f16> {
    vector.iter().copied().map(f16::from_f32).collect()
}

fn invalid_argument(message: &str) -> Error {
    Error {
        code: ErrorCode::InvalidArgument,
        message: message.to_owned(),
    }
}

fn to_cstring(value: &str) -> Result<CString> {
    CString::new(value).map_err(|_| invalid_argument("string contains null byte"))
}

fn check_error(code: zvec_error_code_t) -> Result<()> {
    if code == sys::ZVEC_OK {
        return Ok(());
    }
    let message = unsafe {
        let mut c_msg: *mut c_char = std::ptr::null_mut();
        // SAFETY: zvec writes an allocated message or leaves the pointer null.
        sys::zvec_get_last_error(&raw mut c_msg);
        if c_msg.is_null() {
            "unknown error".to_owned()
        } else {
            // SAFETY: `c_msg` is a zvec-allocated C string that must be freed.
            let text = CStr::from_ptr(c_msg).to_string_lossy().into_owned();
            sys::zvec_free(c_msg.cast::<c_void>());
            text
        }
    };
    Err(Error {
        code: ErrorCode::from(code),
        message,
    })
}

#[cfg(test)]
mod tests {
    use zvec_rust::{Collection, CollectionSchema, DataType, Doc, IndexParams, MetricType};

    use super::{add_embedding, decode_embedding, embedding_query, f16};

    fn initialize() {
        zvec_rust::initialize(None).expect("initialize zvec");
    }

    #[test]
    fn f16_values_round_trip_to_the_same_binary16_bits() {
        let samples = [0.0, -0.0, 1.0, -1.5, 0.1, 1.25, -0.2, 65504.0];
        for value in samples {
            let encoded = f16::from_f32(value);
            assert_eq!(
                encoded.to_bits(),
                f16::from_bits(encoded.to_bits()).to_bits()
            );
            assert_eq!(f16::from_f32(encoded.to_f32()).to_bits(), encoded.to_bits());
        }
        assert_ne!(f16::from_f32(0.1).to_f32().to_bits(), 0.1_f32.to_bits());
    }

    #[test]
    fn stored_fp16_embeddings_round_trip_and_search() {
        initialize();
        let directory = tempfile::tempdir().expect("collection directory");
        let path = directory.path().join("embeddings");
        let schema = CollectionSchema::builder("embeddings")
            .add_vector_field(
                "embedding",
                DataType::VectorFp16,
                4,
                IndexParams::flat(MetricType::Cosine).expect("flat index"),
            )
            .build()
            .expect("schema");
        let collection =
            Collection::create_and_open(path.to_str().expect("utf-8 path"), &schema, None)
                .expect("create collection");

        let original = [0.1_f32, -0.2, 1.25, 0.0];
        let neighbor = [0.1_f32, -0.2, 1.0, 0.0];
        let distant = [0.0_f32, 1.0, 0.0, 0.0];
        for (key, vector) in [("near", original), ("mid", neighbor), ("far", distant)] {
            let mut doc = Doc::new().expect("document");
            doc.set_pk(key);
            add_embedding(&mut doc, "embedding", vector.as_slice()).expect("encode embedding");
            collection.insert(&[&doc]).expect("insert");
        }

        let stored = collection.fetch(&["near"]).expect("fetch");
        assert_eq!(stored.len(), 1);
        let decoded = decode_embedding(&stored[0], "embedding")
            .expect("decode")
            .expect("stored vector");
        assert_eq!(decoded.len(), original.len());
        for (decoded, original) in decoded.iter().zip(original) {
            let rounded = f16::from_f32(original).to_f32();
            assert_eq!(decoded.to_bits(), rounded.to_bits());
        }
        assert_ne!(
            decoded[0].to_bits(),
            original[0].to_bits(),
            "0.1 is not exact in binary16"
        );

        let query = embedding_query("embedding", &original, 3).expect("query");
        let hits = collection.query(&query).expect("search");
        let keys = hits
            .iter()
            .map(|doc| doc.get_pk().expect("primary key").to_owned())
            .collect::<Vec<_>>();
        assert_eq!(keys.first().map(String::as_str), Some("near"));
        assert!(keys.contains(&"mid".to_owned()));
    }
}

/// What the process allocator is holding, as reported by glibc.
///
/// `RssAnon` in `/proc` cannot distinguish memory a program still needs from
/// memory it freed and the allocator kept, and that difference is the whole
/// question when an indexing run's anonymous RSS stops falling after the run
/// ends. `mallinfo2` answers it directly.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AllocatorStats {
    /// Bytes handed out by the allocator and not yet freed.
    pub in_use_bytes: usize,
    /// Bytes the allocator holds free, not counting the trim margin.
    pub free_retained_bytes: usize,
    /// Bytes in mmap'd chunks, which leave the heap when freed.
    pub mmap_bytes: usize,
    /// Bytes in the top chunk, releasable with `malloc_trim`.
    pub keep_cost_bytes: usize,
    /// Total heap bytes the allocator manages.
    pub arena_bytes: usize,
}

/// The nine or ten `size_t` fields glibc writes, in library order.
///
/// glibc 2.44 inserted `hblks` (the number of mmap'd regions) before `hblkhd`,
/// so the same symbol returns a different layout depending on the runtime. The
/// fields are read positionally and mapped per version below; assuming one
/// layout silently mislabels every statistic.
#[repr(C)]
#[derive(Default)]
struct MallInfo2 {
    field: [usize; 10],
}

type MallInfo2Fn = unsafe extern "C" fn() -> MallInfo2;
type LibcVersionFn = unsafe extern "C" fn() -> *const c_char;

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type MallocTrimFn = unsafe extern "C" fn(isize) -> i32;

/// The `hblks` field arrived in glibc 2.44, shifting every later field by one.
const HB1KS_MIN_GLIBC: (u64, u64) = (2, 44);

fn resolve<T>(name: &std::ffi::CStr) -> Option<T> {
    // glibc defines RTLD_DEFAULT as the null handle.
    let symbol = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
    if symbol.is_null() {
        None
    } else {
        // `dlsym` returns a symbol address; the cast to the exact signature is
        // the caller's responsibility.
        Some(unsafe { std::mem::transmute_copy(&symbol) })
    }
}

fn libc_version() -> Option<(u64, u64)> {
    let version: LibcVersionFn = resolve(c"gnu_get_libc_version")?;
    let raw = unsafe { version() };
    if raw.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(raw) }.to_str().ok()?;
    let mut parts = text.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Reads glibc's allocator counters.
///
/// `mallinfo2` arrived in glibc 2.33 while this project's release target is
/// 2.31, so the symbol is resolved at runtime: where it is absent this returns
/// `None` and the caller records nothing. `mallinfo` cannot substitute — its
/// fields are 32-bit and wrap past 2 GiB, which is the range being measured.
#[must_use]
pub fn allocator_stats() -> Option<AllocatorStats> {
    let mallinfo2: MallInfo2Fn = resolve(c"mallinfo2")?;
    let version = libc_version()?;
    let info = unsafe { mallinfo2() };
    let f = &info.field;
    let has_hblks = version >= HB1KS_MIN_GLIBC;
    // arena, ordblks, smblks, [hblks], hblkhd, usmblks, fsmblks, uordblks,
    // fordblks, keepcost.
    let shift = usize::from(has_hblks);
    Some(AllocatorStats {
        arena_bytes: f[0],
        mmap_bytes: f[3 + shift],
        in_use_bytes: f[6 + shift],
        free_retained_bytes: f[7 + shift],
        keep_cost_bytes: f[8 + shift],
    })
}

/// Asks glibc to return free heap pages to the kernel.
///
/// A finished indexing pass can leave gigabytes free in the allocator's arenas
/// while no live object accounts for them: glibc trims the main arena's top
/// chunk on `free`, but never walks secondary arenas, which is where a
/// multi-threaded process accumulates them. In a one-shot CLI run the kernel
/// reclaims the mapping at exit anyway; in the daemon the process stays alive,
/// so the retention is real.
///
/// Returns `true` when glibc reported releasing memory. Absent `malloc_trim`
/// this returns `false` and does nothing.
#[must_use]
pub fn trim_heap() -> bool {
    let Some(trim) = resolve::<MallocTrimFn>(c"malloc_trim") else {
        return false;
    };
    // A zero pad releases as much as the allocator can.
    unsafe { trim(0) != 0 }
}
