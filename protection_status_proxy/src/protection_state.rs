use crate::tagged_variant_encoding::{
    DecodedFields, EncodedFields, TaggedVariantEncoding, VariantDecodingError,
    tagged_variant_wire_format,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProtectionState {
    NotGatheredYet,
    Gathered {
        daemon_state: DaemonState,
        on_access_state: OnAccessState,
        protection_reductions: ProtectionReductions,
    },
    Unrecognised,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DaemonState {
    Answering,
    ActiveNotAnswering,
    Stopped,
    StateUnknown,
    NotSetUp,
    Unrecognised,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnAccessState {
    Monitoring,
    Stopped,
    StateUnknown,
    NotSetUp,
    Unrecognised,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProtectionReductions {
    NothingReduced,
    SettingsReduced {
        reduced_settings: Vec<ReducedSetting>,
    },
    ReductionsUnreadable,
    Unrecognised,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReducedSetting {
    Permanent {
        setting_name: String,
    },
    Expiring {
        setting_name: String,
        expires_at_unix_seconds: i64,
    },
    Unrecognised,
}

impl TaggedVariantEncoding for ProtectionState {
    const ENUM_NAME: &'static str = "ProtectionState";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::NotGatheredYet => "NotGatheredYet",
            Self::Gathered { .. } => "Gathered",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::NotGatheredYet | Self::Unrecognised => EncodedFields::default(),
            Self::Gathered {
                daemon_state,
                on_access_state,
                protection_reductions,
            } => EncodedFields::default()
                .with("daemon_state", daemon_state)
                .with("on_access_state", on_access_state)
                .with("protection_reductions", protection_reductions),
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "NotGatheredYet" => Ok(Self::NotGatheredYet),
            "Gathered" => Ok(Self::Gathered {
                daemon_state: decoded_fields.take_tagged("daemon_state")?,
                on_access_state: decoded_fields.take_tagged("on_access_state")?,
                protection_reductions: decoded_fields.take_tagged("protection_reductions")?,
            }),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

impl TaggedVariantEncoding for DaemonState {
    const ENUM_NAME: &'static str = "DaemonState";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::Answering => "Answering",
            Self::ActiveNotAnswering => "ActiveNotAnswering",
            Self::Stopped => "Stopped",
            Self::StateUnknown => "StateUnknown",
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
            "Answering" => Self::Answering,
            "ActiveNotAnswering" => Self::ActiveNotAnswering,
            "Stopped" => Self::Stopped,
            "StateUnknown" => Self::StateUnknown,
            "NotSetUp" => Self::NotSetUp,
            _unrecognised_name => Self::Unrecognised,
        })
    }
}

impl TaggedVariantEncoding for OnAccessState {
    const ENUM_NAME: &'static str = "OnAccessState";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::Monitoring => "Monitoring",
            Self::Stopped => "Stopped",
            Self::StateUnknown => "StateUnknown",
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
            "Monitoring" => Self::Monitoring,
            "Stopped" => Self::Stopped,
            "StateUnknown" => Self::StateUnknown,
            "NotSetUp" => Self::NotSetUp,
            _unrecognised_name => Self::Unrecognised,
        })
    }
}

impl TaggedVariantEncoding for ProtectionReductions {
    const ENUM_NAME: &'static str = "ProtectionReductions";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::NothingReduced => "NothingReduced",
            Self::SettingsReduced { .. } => "SettingsReduced",
            Self::ReductionsUnreadable => "ReductionsUnreadable",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::NothingReduced | Self::ReductionsUnreadable | Self::Unrecognised => {
                EncodedFields::default()
            }
            Self::SettingsReduced { reduced_settings } => {
                EncodedFields::default().with("reduced_settings", reduced_settings.clone())
            }
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "NothingReduced" => Ok(Self::NothingReduced),
            "SettingsReduced" => Ok(Self::SettingsReduced {
                reduced_settings: decoded_fields.take_tagged_list("reduced_settings")?,
            }),
            "ReductionsUnreadable" => Ok(Self::ReductionsUnreadable),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

impl TaggedVariantEncoding for ReducedSetting {
    const ENUM_NAME: &'static str = "ReducedSetting";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::Permanent { .. } => "Permanent",
            Self::Expiring { .. } => "Expiring",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::Permanent { setting_name } => {
                EncodedFields::default().with("setting_name", setting_name.clone())
            }
            Self::Expiring {
                setting_name,
                expires_at_unix_seconds,
            } => EncodedFields::default()
                .with("setting_name", setting_name.clone())
                .with("expires_at_unix_seconds", *expires_at_unix_seconds),
            Self::Unrecognised => EncodedFields::default(),
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "Permanent" => Ok(Self::Permanent {
                setting_name: decoded_fields.take("setting_name")?,
            }),
            "Expiring" => Ok(Self::Expiring {
                setting_name: decoded_fields.take("setting_name")?,
                expires_at_unix_seconds: decoded_fields.take("expires_at_unix_seconds")?,
            }),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

tagged_variant_wire_format!(ProtectionState);
tagged_variant_wire_format!(DaemonState);
tagged_variant_wire_format!(OnAccessState);
tagged_variant_wire_format!(ProtectionReductions);
tagged_variant_wire_format!(ReducedSetting);
