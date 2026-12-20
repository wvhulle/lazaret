use std::{collections::HashMap, ffi::OsStr, fmt::Debug, os::unix::ffi::OsStrExt, path::PathBuf};

use serde::{Serialize, de::DeserializeOwned};
use zbus::{
    OwnedVariant, Type, Variant,
    wire::{LE, serialized::Context, to_bytes},
};

use crate::{
    DaemonState, DatabaseAge, LatestDetection, OnAccessState, ProtectionReductions,
    ProtectionState, ReducedSetting, ScanProgress, SignatureFreshness, UpdaterState,
    VariantDecodingError,
};

fn assert_round_trips<WireValue>(wire_value: &WireValue)
where
    WireValue: Serialize + DeserializeOwned + Type + Debug + PartialEq + TryFrom<OwnedVariant>,
    <WireValue as TryFrom<OwnedVariant>>::Error: Debug,
    for<'value> &'value WireValue: Into<Variant<'static>>,
{
    assert_eq!(WireValue::SIGNATURE, "(sa{sv})");
    let encoded_bytes = to_bytes(Context::new(LE, 0), wire_value).expect("encoded");
    let decoded_from_bytes: WireValue = encoded_bytes.deserialize().expect("decoded").0;
    assert_eq!(&decoded_from_bytes, wire_value);
    let tagged_variant = OwnedVariant::try_from(wire_value.into()).expect("owned tagged variant");
    let decoded_from_variant = WireValue::try_from(tagged_variant).expect("decoded variant");
    assert_eq!(&decoded_from_variant, wire_value);
}

fn tagged_bytes_named(variant_name: &str) -> zbus::wire::serialized::Data<'static, 'static> {
    to_bytes(
        Context::new(LE, 0),
        &(variant_name, HashMap::<String, OwnedVariant>::new()),
    )
    .expect("encoded")
}

#[test]
fn latest_detections_survive_the_round_trip() {
    assert_round_trips(&LatestDetection::NoDetection);
    assert_round_trips(&LatestDetection::Detected {
        signature_name: "Eicar-Signature".to_owned(),
        file_path: PathBuf::from("/home/alex/Downloads/eicar.com"),
        last_seen_unix_seconds: 1_794_223_800,
    });
}

#[test]
fn a_file_path_that_is_not_utf8_survives_the_round_trip() {
    assert_round_trips(&LatestDetection::Detected {
        signature_name: "Eicar-Signature".to_owned(),
        file_path: PathBuf::from(OsStr::from_bytes(b"/tmp/caf\xe9.exe")),
        last_seen_unix_seconds: 0,
    });
}

#[test]
fn protection_states_survive_the_round_trip() {
    assert_round_trips(&ProtectionState::NotGatheredYet);
    assert_round_trips(&ProtectionState::Gathered {
        daemon_state: DaemonState::Answering,
        on_access_state: OnAccessState::Monitoring,
        protection_reductions: ProtectionReductions::NothingReduced,
    });
    assert_round_trips(&ProtectionState::Gathered {
        daemon_state: DaemonState::ActiveNotAnswering,
        on_access_state: OnAccessState::NotSetUp,
        protection_reductions: ProtectionReductions::SettingsReduced {
            reduced_settings: vec![
                ReducedSetting::Permanent {
                    setting_name: "MaxThreads".to_owned(),
                },
                ReducedSetting::Expiring {
                    setting_name: "OnAccessPrevention".to_owned(),
                    expires_at_unix_seconds: 1_794_227_400,
                },
            ],
        },
    });
    assert_round_trips(&ProtectionState::Gathered {
        daemon_state: DaemonState::NotSetUp,
        on_access_state: OnAccessState::StateUnknown,
        protection_reductions: ProtectionReductions::ReductionsUnreadable,
    });
}

#[test]
fn every_daemon_and_on_access_state_survives_the_round_trip() {
    [
        DaemonState::Answering,
        DaemonState::ActiveNotAnswering,
        DaemonState::Stopped,
        DaemonState::StateUnknown,
        DaemonState::NotSetUp,
    ]
    .iter()
    .for_each(assert_round_trips);
    [
        OnAccessState::Monitoring,
        OnAccessState::Stopped,
        OnAccessState::StateUnknown,
        OnAccessState::NotSetUp,
    ]
    .iter()
    .for_each(assert_round_trips);
}

#[test]
fn signature_freshness_survives_the_round_trip() {
    assert_round_trips(&SignatureFreshness::NotGatheredYet);
    [
        DatabaseAge::Fresh {
            built_at_unix_seconds: 1_794_223_800,
        },
        DatabaseAge::Aging {
            built_at_unix_seconds: 1_794_223_800,
        },
        DatabaseAge::Stale {
            built_at_unix_seconds: 1_794_223_800,
        },
        DatabaseAge::Missing,
        DatabaseAge::Undetermined,
    ]
    .into_iter()
    .flat_map(|database_age| {
        [
            UpdaterState::Healthy,
            UpdaterState::Failing,
            UpdaterState::NotSetUp,
        ]
        .map(|updater_state| SignatureFreshness::Checked {
            database_age,
            updater_state,
        })
    })
    .for_each(|signature_freshness| assert_round_trips(&signature_freshness));
}

#[test]
fn scan_progress_survives_the_round_trip() {
    [
        ScanProgress::Idle,
        ScanProgress::ManualPreparing,
        ScanProgress::ManualFindingFiles {
            found_file_count: 120,
        },
        ScanProgress::ManualScanning {
            inspected_file_count: 40,
            planned_file_count: 120,
            threat_count: 1,
        },
        ScanProgress::ScheduledRunning,
    ]
    .iter()
    .for_each(assert_round_trips);
}

#[test]
fn a_variant_from_a_newer_service_decodes_as_unrecognised() {
    let newer_bytes = tagged_bytes_named("ScheduledPaused");
    let decoded_progress: ScanProgress = newer_bytes.deserialize().expect("decoded").0;
    assert_eq!(decoded_progress, ScanProgress::Unrecognised);
    let decoded_state: ProtectionState = newer_bytes.deserialize().expect("decoded").0;
    assert_eq!(decoded_state, ProtectionState::Unrecognised);
}

#[test]
fn a_known_variant_without_its_fields_is_a_typed_decoding_error() {
    let tagged_variant = OwnedVariant::try_from(Variant::from(zbus::Structure::from((
        "ManualFindingFiles".to_owned(),
        HashMap::<String, Variant<'static>>::new(),
    ))))
    .expect("owned tagged variant");
    assert_eq!(
        ScanProgress::try_from(tagged_variant),
        Err(VariantDecodingError::MissingField {
            enum_name: "ScanProgress",
            field_name: "found_file_count",
        })
    );
    assert!(
        tagged_bytes_named("ManualFindingFiles")
            .deserialize::<ScanProgress>()
            .is_err()
    );
}

#[test]
fn a_field_of_the_wrong_type_is_a_typed_decoding_error() {
    let tagged_variant = OwnedVariant::try_from(Variant::from(zbus::Structure::from((
        "Fresh".to_owned(),
        HashMap::from([(
            "built_at_unix_seconds".to_owned(),
            Variant::from("yesterday"),
        )]),
    ))))
    .expect("owned tagged variant");
    assert_eq!(
        DatabaseAge::try_from(tagged_variant),
        Err(VariantDecodingError::WrongFieldType {
            enum_name: "DatabaseAge",
            field_name: "built_at_unix_seconds",
        })
    );
}
