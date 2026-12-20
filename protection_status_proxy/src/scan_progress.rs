use crate::tagged_variant_encoding::{
    DecodedFields, EncodedFields, TaggedVariantEncoding, VariantDecodingError,
    tagged_variant_wire_format,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanProgress {
    Idle,
    ManualPreparing,
    ManualFindingFiles {
        found_file_count: u64,
    },
    ManualScanning {
        inspected_file_count: u64,
        planned_file_count: u64,
        threat_count: u64,
    },
    ScheduledRunning,
    Unrecognised,
}

impl TaggedVariantEncoding for ScanProgress {
    const ENUM_NAME: &'static str = "ScanProgress";

    fn variant_name(&self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::ManualPreparing => "ManualPreparing",
            Self::ManualFindingFiles { .. } => "ManualFindingFiles",
            Self::ManualScanning { .. } => "ManualScanning",
            Self::ScheduledRunning => "ScheduledRunning",
            Self::Unrecognised => "Unrecognised",
        }
    }

    fn encoded_fields(&self) -> EncodedFields {
        match self {
            Self::Idle | Self::ManualPreparing | Self::ScheduledRunning | Self::Unrecognised => {
                EncodedFields::default()
            }
            Self::ManualFindingFiles { found_file_count } => {
                EncodedFields::default().with("found_file_count", *found_file_count)
            }
            Self::ManualScanning {
                inspected_file_count,
                planned_file_count,
                threat_count,
            } => EncodedFields::default()
                .with("inspected_file_count", *inspected_file_count)
                .with("planned_file_count", *planned_file_count)
                .with("threat_count", *threat_count),
        }
    }

    fn decoded_from(
        variant_name: &str,
        mut decoded_fields: DecodedFields,
    ) -> Result<Self, VariantDecodingError> {
        match variant_name {
            "Idle" => Ok(Self::Idle),
            "ManualPreparing" => Ok(Self::ManualPreparing),
            "ManualFindingFiles" => Ok(Self::ManualFindingFiles {
                found_file_count: decoded_fields.take("found_file_count")?,
            }),
            "ManualScanning" => Ok(Self::ManualScanning {
                inspected_file_count: decoded_fields.take("inspected_file_count")?,
                planned_file_count: decoded_fields.take("planned_file_count")?,
                threat_count: decoded_fields.take("threat_count")?,
            }),
            "ScheduledRunning" => Ok(Self::ScheduledRunning),
            _unrecognised_name => Ok(Self::Unrecognised),
        }
    }
}

tagged_variant_wire_format!(ScanProgress);
