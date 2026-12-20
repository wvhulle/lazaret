use std::path::PathBuf;

use crate::tagged_variant_encoding::{
    DecodedFields, EncodedFields, TaggedVariantEncoding, VariantDecodingError,
    tagged_variant_wire_format,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LatestDetection {
    NoDetection,
    Detected {
        signature_name: String,
        file_path: PathBuf,
        last_seen_unix_seconds: i64,
    },
    Unrecognised,
}

impl TaggedVariantEncoding for LatestDetection {
    const ENUM_NAME: &'static str = "LatestDetection";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::NoDetection => "NoDetection",
            Self::Detected { .. } => "Detected",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::NoDetection | Self::Unrecognised => EncodedFields::default(),
            Self::Detected {
                signature_name,
                file_path,
                last_seen_unix_seconds,
            } => EncodedFields::default()
                .with("signature_name", signature_name.clone())
                .with_path("file_path", file_path)
                .with("last_seen_unix_seconds", *last_seen_unix_seconds),
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "NoDetection" => Ok(Self::NoDetection),
            "Detected" => Ok(Self::Detected {
                signature_name: decoded_fields.take("signature_name")?,
                file_path: decoded_fields.take_path("file_path")?,
                last_seen_unix_seconds: decoded_fields.take("last_seen_unix_seconds")?,
            }),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

tagged_variant_wire_format!(LatestDetection);
