use std::{
    ffi::OsStr,
    fmt::Debug,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::{Serialize, de::DeserializeOwned};
use zbus::{
    Type,
    wire::{LE, serialized::Context, to_bytes},
};

use crate::{
    DaemonState, DatabaseAge, DatabaseBuild, DetectedFile, ExpiringReduction, FileCount,
    ManualScan, ManualScanPhase, OnAccessState, OpenDetection, ProtectionReductions, ScheduledScan,
    SettingKey, SignatureName, ThreatCount, UpdaterState,
};

fn assert_round_trips<WireValue>(wire_value: &WireValue)
where
    WireValue: Serialize + DeserializeOwned + Type + Debug + PartialEq,
{
    let encoded_bytes = to_bytes(Context::new(LE, 0), wire_value).expect("encoded");
    let decoded_from_bytes: WireValue = encoded_bytes.deserialize().expect("decoded").0;
    assert_eq!(&decoded_from_bytes, wire_value);
}

fn unix_moment(unix_seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(unix_seconds)
}

fn eicar_detection(file_path: &Path) -> OpenDetection {
    OpenDetection {
        signature: SignatureName::from("Eicar-Signature".to_owned()),
        file: DetectedFile::from(file_path),
        last_seen: unix_moment(1_794_223_800),
    }
}

#[test]
fn the_wire_signatures_are_the_published_ones() {
    assert_eq!(Vec::<OpenDetection>::SIGNATURE, "a(say(tu))");
    assert_eq!(DaemonState::SIGNATURE, "s");
    assert_eq!(OnAccessState::SIGNATURE, "s");
    assert_eq!(UpdaterState::SIGNATURE, "s");
    assert_eq!(ProtectionReductions::SIGNATURE, "(asa(s(tu)))");
    assert_eq!(DatabaseBuild::SIGNATURE, "((tu)s)");
    assert_eq!(ManualScan::SIGNATURE, "(sttt)");
    assert_eq!(ScheduledScan::SIGNATURE, "s");
}

#[test]
fn open_detections_survive_the_round_trip() {
    assert_round_trips(&Vec::<OpenDetection>::new());
    assert_round_trips(&vec![
        eicar_detection(Path::new("/home/alex/Downloads/eicar.com")),
        eicar_detection(Path::new("/tmp/second.exe")),
    ]);
}

#[test]
fn a_file_path_that_is_not_utf8_survives_the_round_trip() {
    let foreign_path = PathBuf::from(OsStr::from_bytes(b"/tmp/caf\xe9.exe"));
    let detection = eicar_detection(&foreign_path);
    assert_round_trips(&detection);
    assert_eq!(PathBuf::from(detection.file), foreign_path);
}

#[test]
fn every_daemon_on_access_and_updater_state_survives_the_round_trip() {
    [
        DaemonState::Answering,
        DaemonState::ActiveNotAnswering,
        DaemonState::Stopped,
        DaemonState::UnitStateUnknown,
        DaemonState::NotSetUp,
    ]
    .iter()
    .for_each(assert_round_trips);
    [
        OnAccessState::Monitoring,
        OnAccessState::Stopped,
        OnAccessState::UnitStateUnknown,
        OnAccessState::NotSetUp,
    ]
    .iter()
    .for_each(assert_round_trips);
    [
        UpdaterState::Healthy,
        UpdaterState::Failing,
        UpdaterState::NotSetUp,
    ]
    .iter()
    .for_each(assert_round_trips);
}

#[test]
fn protection_reductions_survive_the_round_trip() {
    assert_round_trips(&ProtectionReductions::default());
    assert_round_trips(&ProtectionReductions {
        permanent: vec![SettingKey::from("MaxThreads".to_owned())],
        expiring: vec![ExpiringReduction {
            setting: SettingKey::from("OnAccessPrevention".to_owned()),
            restored_at: unix_moment(1_794_227_400),
        }],
    });
}

#[test]
fn database_builds_survive_the_round_trip() {
    [DatabaseAge::Fresh, DatabaseAge::Aging, DatabaseAge::Stale]
        .map(|age| DatabaseBuild {
            built_at: unix_moment(1_794_223_800),
            age,
        })
        .iter()
        .for_each(assert_round_trips);
}

#[test]
fn scans_survive_the_round_trip() {
    [
        ManualScanPhase::Idle,
        ManualScanPhase::Preparing,
        ManualScanPhase::FindingFiles,
        ManualScanPhase::Scanning,
    ]
    .map(|phase| ManualScan {
        phase,
        inspected_files: FileCount::from(40),
        planned_files: FileCount::from(120),
        threats: ThreatCount::from(1),
    })
    .iter()
    .for_each(assert_round_trips);
    [ScheduledScan::Running, ScheduledScan::Inactive]
        .iter()
        .for_each(assert_round_trips);
}

#[test]
fn an_unknown_state_name_fails_to_decode() {
    let newer_bytes = to_bytes(Context::new(LE, 0), &"Hibernating").expect("encoded");
    assert!(newer_bytes.deserialize::<DaemonState>().is_err());
}
