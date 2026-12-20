use crate::tagged_variant_encoding::{
    DecodedFields, EncodedFields, TaggedVariantEncoding, VariantDecodingError,
    tagged_variant_wire_format,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureFreshness {
    NotGatheredYet,
    Checked {
        database_age: DatabaseAge,
        updater_state: UpdaterState,
    },
    Unrecognised,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatabaseAge {
    Fresh { built_at_unix_seconds: i64 },
    Aging { built_at_unix_seconds: i64 },
    Stale { built_at_unix_seconds: i64 },
    Missing,
    Undetermined,
    Unrecognised,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdaterState {
    Healthy,
    Failing,
    NotSetUp,
    Unrecognised,
}

impl TaggedVariantEncoding for SignatureFreshness {
    const ENUM_NAME: &'static str = "SignatureFreshness";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::NotGatheredYet => "NotGatheredYet",
            Self::Checked { .. } => "Checked",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::NotGatheredYet | Self::Unrecognised => EncodedFields::default(),
            Self::Checked {
                database_age,
                updater_state,
            } => EncodedFields::default()
                .with("database_age", database_age)
                .with("updater_state", updater_state),
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "NotGatheredYet" => Ok(Self::NotGatheredYet),
            "Checked" => Ok(Self::Checked {
                database_age: decoded_fields.take_tagged("database_age")?,
                updater_state: decoded_fields.take_tagged("updater_state")?,
            }),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

impl TaggedVariantEncoding for DatabaseAge {
    const ENUM_NAME: &'static str = "DatabaseAge";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::Fresh { .. } => "Fresh",
            Self::Aging { .. } => "Aging",
            Self::Stale { .. } => "Stale",
            Self::Missing => "Missing",
            Self::Undetermined => "Undetermined",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::Fresh {
                built_at_unix_seconds,
            }
            | Self::Aging {
                built_at_unix_seconds,
            }
            | Self::Stale {
                built_at_unix_seconds,
            } => EncodedFields::default().with("built_at_unix_seconds", *built_at_unix_seconds),
            Self::Missing | Self::Undetermined | Self::Unrecognised => EncodedFields::default(),
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "Fresh" => Ok(Self::Fresh {
                built_at_unix_seconds: decoded_fields.take("built_at_unix_seconds")?,
            }),
            "Aging" => Ok(Self::Aging {
                built_at_unix_seconds: decoded_fields.take("built_at_unix_seconds")?,
            }),
            "Stale" => Ok(Self::Stale {
                built_at_unix_seconds: decoded_fields.take("built_at_unix_seconds")?,
            }),
            "Missing" => Ok(Self::Missing),
            "Undetermined" => Ok(Self::Undetermined),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

impl TaggedVariantEncoding for UpdaterState {
    const ENUM_NAME: &'static str = "UpdaterState";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::Failing => "Failing",
            Self::NotSetUp => "NotSetUp",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        EncodedFields::default()
    }

    fn decoded_from(
        variant_name: &str,
        _decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        Ok(match variant_name {
            "Healthy" => Self::Healthy,
            "Failing" => Self::Failing,
            "NotSetUp" => Self::NotSetUp,
            _unrecognised_name => Self::Unrecognised,
        })
    }
}

tagged_variant_wire_format!(SignatureFreshness);
tagged_variant_wire_format!(DatabaseAge);
tagged_variant_wire_format!(UpdaterState);
