//! Canonical entity payloads: content is stored once, with fragment selectors.
use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::super::record::{decode_borrowed, encode, invalid_record};
use crate::{
    EngineError, EngineResult,
    domain::{
        ByteRange, Content, Entity, EntityContentRef, EntityFragment, EntityId, EntityMetadata,
        FileFormat, FileId, FragmentId, ImageContent, Range, TextRange,
    },
};

/// One canonical entity record contains its content once and all fragment selectors.
pub(super) fn encode_entity(entity: &Entity) -> EngineResult<String> {
    encode(EntityRecord::from(entity), "entity")
}

pub(super) fn decode_entity(json: &str, metadata: Option<&EntityMetadata>) -> EngineResult<Entity> {
    let record: EntityRecord<'_> = decode_borrowed(json, "entity")?;
    record
        .into_entity(metadata)
        .map_err(|error| invalid_record("entity", &error))
}

/// Candidate-ranking projection of one canonical entity record. It validates
/// the same content/fragment invariants as [`decode_entity`] but keeps no
/// content bytes for text/code records.
#[derive(Debug)]
pub(super) struct RankEntityRecord {
    pub(super) id: EntityId,
    pub(super) file_id: FileId,
    pub(super) source_range: Range,
    pub(super) fragment_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "'de: 'a"))]
struct RankPayloadRecord<'a> {
    id: Cow<'a, str>,
    file_id: u32,
    source_range: RangeRecord,
    content: RankContentRecord<'a>,
    fragments: Vec<FragmentRecord<'a>>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields,
    bound(deserialize = "'de: 'a")
)]
enum RankContentRecord<'a> {
    Text(RankText<'a>),
    Code(RankText<'a>),
    Image(ImageContent),
}

/// Borrows unescaped JSON strings; escaped strings retain only the compact
/// validation summary needed for fragment checks, never the content bytes.
enum RankText<'a> {
    Borrowed(&'a str),
    Summarized(RankTextSummary),
}

#[derive(Debug)]
struct RankTextSummary {
    len: usize,
    has_value: bool,
    /// Bits set at UTF-8 continuation byte offsets (only allocated when the
    /// decoded content is not ASCII).
    continuation: Vec<u64>,
}

impl RankTextSummary {
    fn from_str(value: &str) -> Self {
        let bytes = value.as_bytes();
        let mut continuation = Vec::new();
        if !value.is_ascii() {
            continuation.resize(bytes.len().div_ceil(64), 0);
            for (offset, byte) in bytes.iter().enumerate() {
                if byte & 0xC0 == 0x80 {
                    continuation[offset / 64] |= 1u64 << (offset % 64);
                }
            }
        }
        Self {
            len: bytes.len(),
            has_value: !value.trim().is_empty(),
            continuation,
        }
    }

    fn is_boundary(&self, offset: usize) -> bool {
        offset <= self.len
            && self
                .continuation
                .get(offset / 64)
                .is_none_or(|word| word & (1u64 << (offset % 64)) == 0)
    }

    fn validate_content_and_fragments(&self, fragments: &[EntityFragment]) -> EngineResult<()> {
        if !self.has_value || fragments.is_empty() {
            return Err(EngineError::invalid_argument(
                "entity requires content and at least one fragment",
            ));
        }
        for fragment in fragments {
            match fragment.range {
                Range::Full => {}
                Range::Byte(range) => {
                    let start = usize::try_from(range.start_offset()).map_err(|_| {
                        EngineError::invalid_argument(
                            "fragment start offset exceeds platform limits",
                        )
                    })?;
                    let end = usize::try_from(range.end_offset()).map_err(|_| {
                        EngineError::invalid_argument("fragment end offset exceeds platform limits")
                    })?;
                    if !self.is_boundary(start) || !self.is_boundary(end) || start > end {
                        return Err(EngineError::invalid_argument(format!(
                            "cannot read text range {start}..{end}: offsets must be ordered, within the decoded source ({} bytes), and on UTF-8 character boundaries",
                            self.len
                        )));
                    }
                    if start == end {
                        return Err(EngineError::invalid_argument(
                            "fragment byte range must not be empty",
                        ));
                    }
                }
                Range::Text(_) => {
                    return Err(EngineError::invalid_argument(
                        "fragments use Full or entity-relative byte ranges for text and code; images require Full",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl RankText<'_> {
    fn validate(&self, fragments: &[EntityFragment]) -> EngineResult<()> {
        match self {
            Self::Borrowed(text) => {
                Entity::validate_content_and_fragments(EntityContentRef::Text(text), fragments)
            }
            Self::Summarized(summary) => summary.validate_content_and_fragments(fragments),
        }
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for RankText<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TextVisitor;

        impl<'de> serde::de::Visitor<'de> for TextVisitor {
            type Value = RankText<'de>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a string")
            }

            fn visit_borrowed_str<E: serde::de::Error>(
                self,
                value: &'de str,
            ) -> Result<Self::Value, E> {
                Ok(RankText::Borrowed(value))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(RankText::Summarized(RankTextSummary::from_str(value)))
            }

            fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(RankText::Summarized(RankTextSummary::from_str(&value)))
            }
        }

        deserializer.deserialize_str(TextVisitor)
    }
}

pub(super) fn decode_rank_entity(json: &str) -> EngineResult<RankEntityRecord> {
    let RankPayloadRecord {
        id,
        file_id,
        source_range,
        content,
        fragments,
    } = decode_borrowed(json, "entity")?;
    assemble_rank_record(id.into_owned(), file_id, source_range, &content, fragments)
        .map_err(|error| invalid_record("entity", &error))
}

fn assemble_rank_record(
    id: String,
    file_id: u32,
    source_range: RangeRecord,
    content: &RankContentRecord<'_>,
    fragments: Vec<FragmentRecord<'_>>,
) -> EngineResult<RankEntityRecord> {
    let source_range: Range = source_range.try_into()?;
    let fragments = fragments
        .into_iter()
        .map(|fragment| {
            Ok(EntityFragment {
                id: FragmentId::from_string(fragment.id.into_owned()),
                range: fragment.range.try_into()?,
            })
        })
        .collect::<EngineResult<Vec<_>>>()?;
    match content {
        RankContentRecord::Text(text) | RankContentRecord::Code(text) => {
            text.validate(&fragments)?;
        }
        RankContentRecord::Image(_) => {
            Entity::validate_content_and_fragments(EntityContentRef::Image, &fragments)?;
        }
    }
    Ok(RankEntityRecord {
        id: EntityId::from_string(id),
        file_id: FileId::new(file_id),
        source_range,
        fragment_ids: fragments
            .into_iter()
            .map(|fragment| fragment.id.as_str().to_owned())
            .collect(),
    })
}

/// Decode only the source range from a canonical entity payload.
#[derive(Deserialize)]
struct SourceRangeRecord {
    source_range: RangeRecord,
}

pub(super) fn decode_source_range(json: &str) -> EngineResult<Range> {
    let record: SourceRangeRecord =
        decode_borrowed(json, "entity").map_err(|error| invalid_record("entity", &error))?;
    record.source_range.try_into()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityRecord<'a> {
    id: Cow<'a, str>,
    file_id: u32,
    source_range: RangeRecord,
    content: ContentRecord<'a>,
    fragments: Vec<FragmentRecord<'a>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentRecord<'a> {
    id: Cow<'a, str>,
    range: RangeRecord,
}

impl<'a> From<&'a Entity> for EntityRecord<'a> {
    fn from(entity: &'a Entity) -> Self {
        Self {
            id: entity.id().as_str().into(),
            file_id: entity.file_id().get(),
            source_range: entity.source_range().into(),
            content: encode_content(entity.content()),
            fragments: entity
                .fragments()
                .iter()
                .map(|fragment| FragmentRecord {
                    id: fragment.id.as_str().into(),
                    range: fragment.range.into(),
                })
                .collect(),
        }
    }
}

impl EntityRecord<'_> {
    fn into_entity(self, metadata: Option<&EntityMetadata>) -> EngineResult<Entity> {
        Entity::new(
            EntityId::from_string(self.id.into_owned()),
            FileId::new(self.file_id),
            self.source_range.try_into()?,
            decode_content(self.content)?,
            metadata.cloned(),
            self.fragments
                .into_iter()
                .map(|fragment| {
                    Ok(EntityFragment {
                        id: FragmentId::from_string(fragment.id.into_owned()),
                        range: fragment.range.try_into()?,
                    })
                })
                .collect::<EngineResult<_>>()?,
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
enum ContentRecord<'a> {
    Text(Cow<'a, str>),
    Code(Cow<'a, str>),
    Image {
        format: FileFormat,
        #[serde(with = "image_bytes")]
        data: Cow<'a, [u8]>,
    },
}

mod image_bytes {
    use std::borrow::Cow;

    use serde::Deserializer;

    pub(super) use crate::utils::base64_bytes::serialize;

    pub(super) fn deserialize<'de, 'a, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Cow<'a, [u8]>, D::Error> {
        crate::utils::base64_bytes::deserialize(deserializer).map(Cow::Owned)
    }
}

fn encode_content(content: &Content) -> ContentRecord<'_> {
    match content {
        Content::Text(text) => ContentRecord::Text(text.as_str().into()),
        Content::Code(text) => ContentRecord::Code(text.as_str().into()),
        Content::Image(image) => ContentRecord::Image {
            format: image.format(),
            data: image.data().into(),
        },
    }
}
fn decode_content(content: ContentRecord<'_>) -> EngineResult<Content> {
    Ok(match content {
        ContentRecord::Text(text) => Content::Text(text.into_owned()),
        ContentRecord::Code(text) => Content::Code(text.into_owned()),
        ContentRecord::Image { format, data } => {
            Content::Image(ImageContent::new(data.into_owned(), format)?)
        }
    })
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RangeRecord {
    Full,
    Text {
        start_line: usize,
        end_line: usize,
        start_byte_offset: usize,
        end_byte_offset: usize,
        start_byte_column: usize,
        end_byte_column: usize,
    },
    Byte {
        start_offset: u64,
        end_offset: u64,
    },
}

impl From<Range> for RangeRecord {
    fn from(range: Range) -> Self {
        match range {
            Range::Full => Self::Full,
            Range::Text(range) => Self::Text {
                start_line: range.start_line(),
                end_line: range.end_line(),
                start_byte_offset: range.start_byte_offset(),
                end_byte_offset: range.end_byte_offset(),
                start_byte_column: range.start_byte_column(),
                end_byte_column: range.end_byte_column(),
            },
            Range::Byte(range) => Self::Byte {
                start_offset: range.start_offset(),
                end_offset: range.end_offset(),
            },
        }
    }
}

impl TryFrom<RangeRecord> for Range {
    type Error = EngineError;

    fn try_from(range: RangeRecord) -> EngineResult<Self> {
        Ok(match range {
            RangeRecord::Full => Self::Full,
            RangeRecord::Text {
                start_line,
                end_line,
                start_byte_offset,
                end_byte_offset,
                start_byte_column,
                end_byte_column,
            } => Self::Text(TextRange::from_coordinates(
                start_byte_offset,
                end_byte_offset,
                start_line,
                end_line,
                start_byte_column,
                end_byte_column,
            )?),
            RangeRecord::Byte {
                start_offset,
                end_offset,
            } => Self::Byte(ByteRange::new(start_offset, end_offset)?),
        })
    }
}

#[cfg(test)]
mod tests;
