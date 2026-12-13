//! Portable versioned JSON documents. Payload meaning, migrations, persistence,
//! selection and import/application policy belong to the host.
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;
use std::{borrow::Cow, io};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const MAXIMUM_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "code",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Error {
    InvalidConfiguration,
    InvalidDocument,
    FormatMismatch {
        expected: String,
        actual: String,
    },
    UnsupportedFormatVersion {
        version: i64,
        minimum_supported_version: i64,
        maximum_supported_version: i64,
    },
    InputTooLarge {
        byte_count: usize,
        maximum_byte_count: usize,
    },
    OutputTooLarge {
        byte_count: usize,
        maximum_byte_count: usize,
    },
    TooManyDocuments {
        /// On decode, the first excess count (limit + 1), not the total length.
        /// On encode, the length of the supplied document slice.
        document_count: usize,
        maximum_document_count: usize,
    },
    NestingTooDeep {
        maximum_depth: usize,
    },
    FileAccess {
        kind: String,
    },
    NativeFailure,
    DestinationAlreadyExists,
    AtomicNewUnsupported,
    /// The approved replacement target no longer matches its captured revision.
    DestinationChanged,
    /// Approved replacement is not supported on this platform or volume.
    ApprovedReplacementUnsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Format {
    pub identifier: String,
    pub minimum_supported_version: i64,
    pub current_version: i64,
}

fn valid_identifier(value: &str) -> bool {
    value.len() <= 1024
        && value.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

impl Format {
    pub fn validate(&self) -> Result<(), Error> {
        if !valid_identifier(&self.identifier)
            || self.minimum_supported_version < 1
            || self.current_version < self.minimum_supported_version
        {
            return Err(Error::InvalidConfiguration);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limits {
    pub maximum_byte_count: usize,
    pub maximum_document_count: usize,
    pub maximum_depth: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            maximum_byte_count: 16 * 1024 * 1024,
            maximum_document_count: 65_536,
            maximum_depth: 128,
        }
    }
}
impl Limits {
    pub fn validate(&self) -> Result<(), Error> {
        if self.maximum_byte_count == 0
            || self.maximum_byte_count > MAXIMUM_BYTES
            || self.maximum_document_count == 0
            || !(1..=128).contains(&self.maximum_depth)
        {
            return Err(Error::InvalidConfiguration);
        }
        Ok(())
    }

    /// Validates the limits and checks a caller-owned collection's full count.
    pub fn validate_document_count(&self, document_count: usize) -> Result<(), Error> {
        self.validate()?;
        self.check_document_count(document_count)
    }

    fn check_document_count(&self, document_count: usize) -> Result<(), Error> {
        if document_count > self.maximum_document_count {
            return Err(Error::TooManyDocuments {
                document_count,
                maximum_document_count: self.maximum_document_count,
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Root {
    Document,
    Collection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatVersion {
    pub identifier: String,
    pub version: i64,
}

fn validate_version(identifier: &str, version: i64, format: Option<&Format>) -> Result<(), Error> {
    let Some(format) = format else {
        return if version < 1 || !valid_identifier(identifier) {
            Err(Error::InvalidDocument)
        } else {
            Ok(())
        };
    };
    // The caller already validated this format. An exact match shares that
    // admission, while a different identifier still needs syntax validation.
    if identifier != format.identifier {
        if !valid_identifier(identifier) {
            return Err(Error::InvalidDocument);
        }
        return Err(Error::FormatMismatch {
            expected: format.identifier.clone(),
            actual: identifier.to_owned(),
        });
    }
    if !(format.minimum_supported_version..=format.current_version).contains(&version) {
        return Err(Error::UnsupportedFormatVersion {
            version,
            minimum_supported_version: format.minimum_supported_version,
            maximum_supported_version: format.current_version,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(
        default,
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub created_at: Option<OffsetDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer_version: Option<String>,
}

/// Split seconds at nanosecond precision without changing the caller's epoch.
/// The fraction is nonnegative and may carry into the whole seconds. Non-finite
/// seconds have no timestamp parts.
pub fn timestamp_parts(seconds: f64) -> Option<(f64, u32)> {
    if !seconds.is_finite() {
        return None;
    }
    let whole = seconds.floor();
    let nanoseconds = ((seconds - whole) * 1_000_000_000.0).round() as u32;
    Some(if nanoseconds == 1_000_000_000 {
        (whole + 1.0, 0)
    } else {
        (whole, nanoseconds)
    })
}

/// Convert seconds from a caller's epoch to a UTC timestamp for RFC3339 metadata.
/// Round before adding the epoch so the conversion retains nanosecond precision.
/// Non-finite seconds and dates outside RFC3339's year range are invalid.
pub fn metadata_timestamp_from_epoch_seconds(
    seconds: f64,
    epoch_unix_seconds: i64,
) -> Result<OffsetDateTime, Error> {
    let (whole, nanoseconds) = timestamp_parts(seconds).ok_or(Error::InvalidDocument)?;
    // A saturated float conversion is still outside i64 after any i64 epoch shift.
    let unix_seconds = (whole as i128)
        .checked_add(i128::from(epoch_unix_seconds))
        .and_then(|seconds| i64::try_from(seconds).ok())
        .ok_or(Error::InvalidDocument)?;
    let date = OffsetDateTime::from_unix_timestamp(unix_seconds)
        .and_then(|date| date.replace_nanosecond(nanoseconds))
        .map_err(|_| Error::InvalidDocument)?;
    if !(0..=9999).contains(&date.year()) {
        return Err(Error::InvalidDocument);
    }
    Ok(date)
}

/// The portable creation time and the data a host needs to project its date type.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataTimestampProjection {
    pub canonical: String,
    pub unix_seconds: i64,
    pub nanoseconds: u32,
    pub offset_seconds: i32,
    pub has_subnanosecond_precision: bool,
}

/// Uses the document codec's RFC3339 rules without changing the caller's text.
/// The instant uses the same nanosecond precision as saved metadata.
pub fn project_metadata_timestamp(text: &str) -> Result<MetadataTimestampProjection, Error> {
    let date = OffsetDateTime::parse(text, &Rfc3339).map_err(|_| Error::InvalidDocument)?;
    let canonical = date.format(&Rfc3339).map_err(|_| Error::NativeFailure)?;
    // Parsing accepts further fractional digits and truncates to nine. Report
    // discarded nonzero digits so exact host types can decline the projection.
    let has_subnanosecond_precision = text
        .as_bytes()
        .get(19..)
        .and_then(|tail| tail.strip_prefix(b"."))
        .is_some_and(|fraction| {
            fraction
                .iter()
                .take_while(|digit| digit.is_ascii_digit())
                .skip(9)
                .any(|&digit| digit != b'0')
        });
    Ok(MetadataTimestampProjection {
        canonical,
        unix_seconds: date.unix_timestamp(),
        nanoseconds: date.nanosecond(),
        offset_seconds: date.offset().whole_seconds(),
        has_subnanosecond_precision,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document<Payload = Box<RawValue>> {
    pub format_version: FormatVersion,
    pub metadata: Metadata,
    pub payload: Payload,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordedDocument<'a> {
    #[serde(borrow, deserialize_with = "deserialize_object")]
    format_version: RecordedFormatVersion<'a>,
    #[serde(default, borrow, serialize_with = "serialize_metadata")]
    metadata: Option<&'a RawValue>,
    #[serde(borrow)]
    payload: &'a RawValue,
}

#[derive(Deserialize, Serialize)]
struct RecordedFormatVersion<'a> {
    #[serde(borrow)]
    identifier: Cow<'a, str>,
    version: i64,
}

impl RecordedDocument<'_> {
    fn validate_version(&self, format: Option<&Format>) -> Result<(), Error> {
        validate_version(
            &self.format_version.identifier,
            self.format_version.version,
            format,
        )
    }

    fn into_document(self) -> Result<Document, Error> {
        Ok(Document {
            format_version: FormatVersion {
                identifier: self.format_version.identifier.into_owned(),
                version: self.format_version.version,
            },
            metadata: decode_metadata(self.metadata).map_err(|_| Error::InvalidDocument)?,
            payload: self.payload.to_owned(),
        })
    }
}

fn decode_metadata(raw: Option<&RawValue>) -> serde_json::Result<Metadata> {
    raw.map(|value| serde_json::from_str::<Object<Metadata>>(value.get()).map(|value| value.0))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn serialize_metadata<S: Serializer>(
    raw: &Option<&RawValue>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    decode_metadata(*raw)
        .map_err(serde::ser::Error::custom)?
        .serialize(serializer)
}

#[derive(Deserialize)]
#[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
struct Object<T>(#[serde(deserialize_with = "deserialize_object")] T);

// Serde's derived struct visitors also accept positional arrays. Require a map
// at each envelope boundary without parsing the opaque payload into a JSON tree.
fn deserialize_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(std::marker::PhantomData))
}

struct BoundedCollection<'a, F> {
    maximum_document_count: usize,
    exceeded: &'a mut bool,
    visit: F,
}

impl<'de, F: FnMut(RecordedDocument<'de>)> Visitor<'de> for BoundedCollection<'_, F> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("an array of preset documents")
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut sequence: A) -> Result<Self::Value, A::Error> {
        for _ in 0..self.maximum_document_count {
            match sequence.next_element::<Object<RecordedDocument>>()? {
                Some(document) => (self.visit)(document.0),
                None => return Ok(()),
            }
        }
        // SeqAccess detects the end of the array and invalid separators. If
        // another element exists, reject it before decoding it.
        sequence.next_element_seed(ExcessDocument {
            exceeded: self.exceeded,
        })?;
        Ok(())
    }
}

struct ExcessDocument<'a> {
    exceeded: &'a mut bool,
}

impl<'de> DeserializeSeed<'de> for ExcessDocument<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, _deserializer: D) -> Result<(), D::Error> {
        *self.exceeded = true;
        Err(serde::de::Error::custom("document count limit exceeded"))
    }
}

fn visit_collection<'a>(
    text: &'a str,
    format: Option<&Format>,
    maximum_document_count: usize,
    mut visit: impl FnMut(RecordedDocument<'a>) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut exceeded = false;
    let mut format_result = Ok(());
    let mut document_result = Ok(());
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let result = deserializer.deserialize_seq(BoundedCollection {
        maximum_document_count,
        exceeded: &mut exceeded,
        visit: |document: RecordedDocument<'a>| {
            // Keep reading the accepted prefix after a deferred body error.
            // Array framing and count win over the first format error, and
            // every format error wins over metadata and output errors.
            if format_result.is_ok() {
                format_result = document.validate_version(format);
                if format_result.is_ok() && document_result.is_ok() {
                    document_result = visit(document);
                }
            }
        },
    });
    if exceeded {
        return Err(Error::TooManyDocuments {
            document_count: maximum_document_count.saturating_add(1),
            maximum_document_count,
        });
    }
    result.map_err(|_| Error::InvalidDocument)?;
    deserializer.end().map_err(|_| Error::InvalidDocument)?;
    format_result?;
    document_result
}

/// Read saved JSON as UTF-8, UTF-16 or UTF-32. The byte budget applies before
/// transcoding; malformed Unicode is rejected rather than repaired.
fn text(bytes: &[u8]) -> Result<Cow<'_, str>, Error> {
    let Some((unit, little, skip)) = wide_encoding(bytes) else {
        return std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map(Cow::Borrowed)
            .map_err(|_| Error::InvalidDocument);
    };
    let bytes = &bytes[skip..];
    if !bytes.len().is_multiple_of(unit) {
        return Err(Error::InvalidDocument);
    }
    let decoded = if unit == 2 {
        let units = bytes.as_chunks::<2>().0.iter().map(|b| {
            if little {
                u16::from_le_bytes(*b)
            } else {
                u16::from_be_bytes(*b)
            }
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| Error::InvalidDocument)
    } else {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| {
                let value = if little {
                    u32::from_le_bytes(*b)
                } else {
                    u32::from_be_bytes(*b)
                };
                char::from_u32(value).ok_or(Error::InvalidDocument)
            })
            .collect::<Result<String, _>>()
    };
    decoded.map(Cow::Owned)
}

fn wide_encoding(bytes: &[u8]) -> Option<(usize, bool, usize)> {
    Some(match bytes {
        [0xff, 0xfe, 0, 0, ..] => (4, true, 4),
        [0, 0, 0xfe, 0xff, ..] => (4, false, 4),
        [0xff, 0xfe, ..] => (2, true, 2),
        [0xfe, 0xff, ..] => (2, false, 2),
        [a, 0, 0, 0, ..] if *a != 0 => (4, true, 0),
        [0, 0, 0, a, ..] if *a != 0 => (4, false, 0),
        [a, 0, ..] if *a != 0 => (2, true, 0),
        [0, a, ..] if *a != 0 => (2, false, 0),
        _ => return None,
    })
}

fn check_input_size(byte_count: usize, maximum_byte_count: usize) -> Result<(), Error> {
    if byte_count > maximum_byte_count {
        return Err(Error::InputTooLarge {
            byte_count,
            maximum_byte_count,
        });
    }
    Ok(())
}

fn check_strings_and_depth(text: &str, maximum_depth: usize) -> Result<(), Error> {
    inspect_strings_and_depth(text, maximum_depth, |_, _, _| Ok(())).map(|_| ())
}

fn inspect_strings_and_depth(
    text: &str,
    maximum_depth: usize,
    mut escaped_string: impl FnMut(usize, &str, &str) -> Result<(), Error>,
) -> Result<(bool, usize), Error> {
    #[derive(Deserialize)]
    struct StringToken<'a>(#[serde(borrow)] Cow<'a, str>);

    let mut depth = 0;
    let mut deepest = 0;
    let mut cursor = 0;
    let mut last_quote = None;
    while let Some(byte) = text.as_bytes().get(cursor) {
        match byte {
            b'"' => {
                let remaining = &text[cursor..];
                // Leave an unterminated string to the envelope parser and
                // its count limit without allocating an escaped prefix.
                let last =
                    *last_quote.get_or_insert_with(|| cursor + last_unescaped_quote(remaining));
                if cursor >= last {
                    return Ok((false, deepest));
                }
                // RawValue does not validate payload string escapes. Read one
                // complete token, borrowing plain text, before resuming the depth walk.
                let mut strings =
                    serde_json::Deserializer::from_str(remaining).into_iter::<StringToken<'_>>();
                let Some(Ok(StringToken(value))) = strings.next() else {
                    return Err(Error::InvalidDocument);
                };
                let end = cursor + strings.byte_offset();
                let literal = &text[cursor..end];
                if matches!(value, Cow::Owned(_)) {
                    escaped_string(cursor, literal, &value)?;
                }
                cursor = end;
                continue;
            }
            b'{' | b'[' => {
                depth += 1;
                if depth > maximum_depth {
                    return Err(Error::NestingTooDeep { maximum_depth });
                }
                deepest = deepest.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        cursor += 1;
    }
    Ok((true, deepest))
}

// The tokenizer has already validated the escapes. Keep the long forms serde
// uses for controls without a short escape, and rewrite other long escapes.
fn needs_compact_escape(mut literal: &str) -> bool {
    while let Some((_, escape)) = literal.split_once('\\') {
        literal = match escape.as_bytes() {
            [b'u', b'0', b'0', b'0', b'0'..=b'7' | b'b' | b'e' | b'f', ..]
            | [b'u', b'0', b'0', b'1', b'0'..=b'9' | b'a'..=b'f', ..] => &escape[5..],
            [b'/' | b'u', ..] => return true,
            _ => &escape[1..],
        };
    }
    false
}

fn last_unescaped_quote(text: &str) -> usize {
    text.rmatch_indices('"')
        .find(|(index, _)| {
            text.as_bytes()[..*index]
                .iter()
                .rev()
                .take_while(|&&byte| byte == b'\\')
                .count()
                .is_multiple_of(2)
        })
        .map_or(0, |(index, _)| index)
}

/// Metadata and envelopes are validated in Rust. Payload JSON is retained
/// verbatim, including large integers; host payload decoding is a separate step.
/// Collections stop before deserializing the first element beyond the count
/// limit. Byte, Unicode and depth checks still apply to the entire input first.
pub fn decode(
    input: &[u8],
    format: Option<&Format>,
    limits: &Limits,
    root: Root,
) -> Result<Vec<Document>, Error> {
    validate_decode_options(format, limits)?;
    let text = input_text(input, limits)?;
    if matches!(root, Root::Document) {
        return Ok(vec![decode_document(&text, format)?.into_document()?]);
    }
    let mut documents = Vec::new();
    visit_collection(&text, format, limits.maximum_document_count, |document| {
        documents.push(document.into_document()?);
        Ok(())
    })?;
    Ok(documents)
}

fn validate_decode_options(format: Option<&Format>, limits: &Limits) -> Result<(), Error> {
    limits.validate()?;
    if let Some(format) = format {
        format.validate()?;
    }
    Ok(())
}

fn input_text<'a>(input: &'a [u8], limits: &Limits) -> Result<Cow<'a, str>, Error> {
    check_input_size(input.len(), limits.maximum_byte_count)?;
    let text = text(input)?;
    check_strings_and_depth(&text, limits.maximum_depth)?;
    Ok(text)
}

fn decode_document<'a>(
    text: &'a str,
    format: Option<&Format>,
) -> Result<RecordedDocument<'a>, Error> {
    let document = serde_json::from_str::<Object<RecordedDocument>>(text)
        .map_err(|_| Error::InvalidDocument)?
        .0;
    document.validate_version(format)?;
    Ok(document)
}

/// Validates documents and normalizes only their envelopes to UTF-8 JSON.
/// Payload JSON retains exact lexemes, including numbers, escapes and internal
/// whitespace. Hosts own payload interpretation and migration; this is not
/// whole-document canonicalization. The root is explicit, with no input guessing.
pub fn normalize_document_envelopes(
    input: &[u8],
    format: &Format,
    limits: &Limits,
    root: Root,
) -> Result<Vec<u8>, Error> {
    encode_document_envelopes(input, Some(format), limits, root)
}

/// Writes validated saved envelopes to UTF-8 JSON, retaining their payloads
/// verbatim. When supplied, `format` also constrains the identifier and version.
pub fn encode_document_envelopes(
    input: &[u8],
    format: Option<&Format>,
    limits: &Limits,
    root: Root,
) -> Result<Vec<u8>, Error> {
    encode_envelopes(input, format, limits, root, false).map(Cow::into_owned)
}

/// Normalizes saved envelopes, borrowing the input when the result matches it byte for byte.
pub fn normalize_document_envelopes_for_decode<'a>(
    input: &'a [u8],
    format: &Format,
    limits: &Limits,
    root: Root,
) -> Result<Cow<'a, [u8]>, Error> {
    encode_envelopes(input, Some(format), limits, root, true)
}

fn encode_envelopes<'a>(
    input: &'a [u8],
    format: Option<&Format>,
    limits: &Limits,
    root: Root,
    reuse_input: bool,
) -> Result<Cow<'a, [u8]>, Error> {
    validate_decode_options(format, limits)?;
    let text = input_text(input, limits)?;
    let matching_input = match &text {
        Cow::Borrowed(_) => reuse_input.then_some(input),
        // A matching wide document can keep its transcoded UTF-8 allocation.
        Cow::Owned(text) => Some(text.as_bytes()),
    };
    if let Cow::Owned(bytes) = write_envelopes(&text, format, limits, root, false, matching_input)?
    {
        return Ok(Cow::Owned(bytes));
    }
    Ok(match text {
        Cow::Borrowed(_) => Cow::Borrowed(input),
        Cow::Owned(text) => Cow::Owned(text.into_bytes()),
    })
}

/// Writes a host serializer's completed UTF-8 JSON using shared compact string
/// escapes before measuring its input budget. Other payload lexemes are retained.
/// The transport itself is limited to `MAXIMUM_BYTES`.
pub fn encode_typed_documents(
    input: &[u8],
    format: Option<&Format>,
    limits: &Limits,
    root: Root,
) -> Result<Vec<u8>, Error> {
    validate_decode_options(format, limits)?;
    check_input_size(input.len(), MAXIMUM_BYTES)?;
    let (text, compact) = match inspect_typed_input(input, limits) {
        Ok(Some((text, compact))) => (Cow::Borrowed(text), compact),
        // Malformed strings keep the raw path's byte and depth error ordering.
        Ok(None) | Err(Error::InvalidDocument) => (input_text(input, limits)?, false),
        Err(error) => return Err(error),
    };
    write_envelopes(&text, format, limits, root, compact, None).map(Cow::into_owned)
}

fn write_envelopes<'a>(
    text: &str,
    format: Option<&Format>,
    limits: &Limits,
    root: Root,
    compact_payload: bool,
    matching_input: Option<&'a [u8]>,
) -> Result<Cow<'a, [u8]>, Error> {
    let mut output = BoundedOutput {
        matching_input,
        ..BoundedOutput::new(limits.maximum_byte_count)
    };
    let mut serializer =
        serde_json::Serializer::with_formatter(&mut output, EnvelopeFormatter { compact_payload });
    match root {
        Root::Document => {
            decode_document(text, format)?
                .serialize(&mut serializer)
                .map_err(|_| Error::InvalidDocument)?;
        }
        Root::Collection => {
            let mut sequence = serializer
                .serialize_seq(None)
                .map_err(|_| Error::InvalidDocument)?;
            visit_collection(text, format, limits.maximum_document_count, |document| {
                sequence
                    .serialize_element(&document)
                    .map_err(|_| Error::InvalidDocument)
            })?;
            sequence.end().map_err(|_| Error::InvalidDocument)?;
        }
    }
    output.finish()
}

struct EnvelopeFormatter {
    compact_payload: bool,
}

impl serde_json::ser::Formatter for EnvelopeFormatter {
    fn write_raw_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        if self.compact_payload && has_compaction_candidate(fragment.as_bytes()) {
            if let Ok(Some(_)) = write_compact_strings(fragment, writer) {
                return Ok(());
            }
            return Err(io::Error::other("could not compact validated payload"));
        }
        writer.write_all(fragment.as_bytes())
    }
}

fn has_compaction_candidate(input: &[u8]) -> bool {
    input.contains(&b'\\')
        && input
            .windows(2)
            .any(|pair| matches!(pair, [b'\\', b'/' | b'u']))
}

fn inspect_typed_input<'a>(
    input: &'a [u8],
    limits: &Limits,
) -> Result<Option<(&'a str, bool)>, Error> {
    if !has_compaction_candidate(input) || wide_encoding(input).is_some() {
        return Ok(None);
    }
    let text = std::str::from_utf8(input).map_err(|_| Error::InvalidDocument)?;
    // Compaction cannot grow a validated string. Only inputs exceeding the
    // byte budget need exact measurement, and that retains no transport bytes.
    let (depth, compact) = if input.len() > limits.maximum_byte_count {
        let mut measured = BoundedOutput::new(0);
        let Some(inspection) = write_compact_strings(text, &mut measured)? else {
            return Ok(None);
        };
        check_input_size(measured.byte_count, limits.maximum_byte_count)?;
        inspection
    } else {
        let mut compact = false;
        let (complete, depth) = inspect_strings_and_depth(text, usize::MAX, |_, literal, _| {
            compact = compact || needs_compact_escape(literal);
            Ok(())
        })?;
        if !complete {
            return Ok(None);
        }
        (depth, compact)
    };
    if depth > limits.maximum_depth {
        return Err(Error::NestingTooDeep {
            maximum_depth: limits.maximum_depth,
        });
    }
    Ok(Some((
        text.strip_prefix('\u{feff}').unwrap_or(text),
        compact,
    )))
}

fn write_compact_strings(
    text: &str,
    writer: &mut (impl io::Write + ?Sized),
) -> Result<Option<(usize, bool)>, Error> {
    let mut cursor = 0;
    let (complete, depth) =
        inspect_strings_and_depth(text, usize::MAX, |start, literal, value| {
            if !needs_compact_escape(literal) {
                return Ok(());
            }
            writer
                .write_all(&text.as_bytes()[cursor..start])
                .map_err(|_| Error::NativeFailure)?;
            serde_json::to_writer(&mut *writer, value).map_err(|_| Error::NativeFailure)?;
            cursor = start + literal.len();
            Ok(())
        })?;
    if !complete {
        return Ok(None);
    }
    writer
        .write_all(&text.as_bytes()[cursor..])
        .map_err(|_| Error::NativeFailure)?;
    Ok(Some((depth, cursor != 0)))
}

struct BoundedOutput<'a> {
    bytes: Vec<u8>,
    matching_input: Option<&'a [u8]>,
    byte_count: usize,
    maximum: usize,
}

impl<'a> BoundedOutput<'a> {
    fn new(maximum: usize) -> Self {
        Self {
            bytes: Vec::new(),
            matching_input: None,
            byte_count: 0,
            maximum,
        }
    }

    fn finish(self) -> Result<Cow<'a, [u8]>, Error> {
        if self.byte_count > self.maximum {
            return Err(Error::OutputTooLarge {
                byte_count: self.byte_count,
                maximum_byte_count: self.maximum,
            });
        }
        match self.matching_input {
            Some(input) if self.byte_count == input.len() => Ok(Cow::Borrowed(input)),
            Some(input) => Ok(Cow::Owned(input[..self.byte_count].to_vec())),
            None => Ok(Cow::Owned(self.bytes)),
        }
    }
}

impl io::Write for BoundedOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let start = self.byte_count;
        self.byte_count = self.byte_count.saturating_add(bytes.len());
        if self.byte_count > self.maximum {
            // Keep counting for the typed error without retaining rejected output.
            self.bytes = Vec::new();
            self.matching_input = None;
            return Ok(bytes.len());
        }
        if let Some(expected) = self
            .matching_input
            .and_then(|input| input.get(start..self.byte_count))
            && (std::ptr::eq(expected, bytes) || expected == bytes)
        {
            // The serializer can pass the original payload slice through unchanged.
            return Ok(bytes.len());
        }
        if self.byte_count > self.bytes.capacity() {
            let capacity = self
                .byte_count
                .max(self.bytes.capacity() * 2)
                .min(self.maximum);
            self.bytes.reserve_exact(capacity - self.bytes.len());
        }
        if let Some(input) = self.matching_input.take() {
            self.bytes.extend_from_slice(&input[..start]);
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Normalizes the envelope to UTF-8 JSON without interpreting payload schemas.
/// Output is checked independently because normalization may change byte length.
pub fn encode(documents: &[Document], limits: &Limits, root: Root) -> Result<Vec<u8>, Error> {
    encode_documents(documents, None, None, limits, root, false).map(Cow::into_owned)
}

/// Write caller-built envelopes with borrowed JSON payloads and compact string escapes.
/// The encoded collection has the same byte, document count and depth limits as `encode`.
pub fn encode_typed_collection(
    documents: &[Document<&RawValue>],
    format: &Format,
    limits: &Limits,
) -> Result<Vec<u8>, Error> {
    encode_documents(
        documents,
        None,
        Some(format),
        limits,
        Root::Collection,
        true,
    )
    .map(Cow::into_owned)
}

/// Normalize a host-reviewed collection or document, reusing its original
/// bytes when they match the encoded result. Edited payloads and envelopes
/// receive an owned result, subject to the same checks as `encode`.
pub fn encode_reusing_input<'a>(
    documents: &[Document],
    input: &'a [u8],
    limits: &Limits,
    root: Root,
) -> Result<Cow<'a, [u8]>, Error> {
    encode_documents(documents, Some(input), None, limits, root, false)
}

fn encode_documents<'a, Payload: Serialize>(
    documents: &[Document<Payload>],
    matching_input: Option<&'a [u8]>,
    format: Option<&Format>,
    limits: &Limits,
    root: Root,
    compact_payload: bool,
) -> Result<Cow<'a, [u8]>, Error> {
    validate_decode_options(format, limits)?;
    for document in documents {
        validate_version(
            &document.format_version.identifier,
            document.format_version.version,
            format,
        )?;
    }
    limits.check_document_count(documents.len())?;
    let mut output = BoundedOutput {
        matching_input,
        ..BoundedOutput::new(limits.maximum_byte_count)
    };
    let mut serializer =
        serde_json::Serializer::with_formatter(&mut output, EnvelopeFormatter { compact_payload });
    match root {
        Root::Document if documents.len() == 1 => documents[0].serialize(&mut serializer),
        Root::Document => return Err(Error::InvalidDocument),
        Root::Collection => documents.serialize(&mut serializer),
    }
    .map_err(|_| Error::InvalidDocument)?;
    let output = output.finish()?;
    // Caller-built Documents can contain raw JSON that the decoder never checked.
    check_strings_and_depth(
        std::str::from_utf8(&output).map_err(|_| Error::InvalidDocument)?,
        limits.maximum_depth,
    )?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn output_budget_releases_buffer_and_counts_remaining_writes() {
        let mut output = BoundedOutput::new(9);
        output.write_all(b"12345678").unwrap();
        output.write_all(b"9").unwrap();
        assert_eq!(output.bytes, b"123456789");
        assert!(output.bytes.capacity() <= 9);
        output.write_all(&[b'x'; 8192]).unwrap();
        output.write_all(b"tail").unwrap();
        assert_eq!(output.byte_count, 9 + 8192 + 4);
        assert_eq!(output.bytes.capacity(), 0);
    }
}
