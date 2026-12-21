mod open_detections;
#[cfg(feature = "streams")]
mod property_change_streams;
mod protection_state;
mod scan_progress;
mod signature_freshness;
mod status_call_failure;
mod status_interface;

#[cfg(test)]
mod wire_round_trip_tests;

pub use open_detections::{DetectedFile, OpenDetection, SignatureName};
#[cfg(feature = "streams")]
pub use property_change_streams::{
    daemon_state_changes, manual_scan_changes, on_access_state_changes, open_detection_changes,
    protection_reduction_changes, scheduled_scan_changes, signature_database_changes,
    updater_state_changes,
};
pub use protection_state::{
    DaemonState, ExpiringReduction, OnAccessState, ProtectionReductions, ReductionsReading,
    ReductionsUnavailable, SettingKey,
};
pub use scan_progress::{FileCount, ManualScan, ManualScanPhase, ScheduledScan, ThreatCount};
pub use signature_freshness::{
    DatabaseAge, DatabaseBuild, DatabaseReading, DatabaseUnavailable, UpdaterState,
};
pub use status_call_failure::StatusCallFailure;
pub use status_interface::ProtectionStatus2Proxy;

pub const BUS_NAME: &str = "page.codeberg.wvhulle.Lazaret.ProtectionStatus";
pub const OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret/ProtectionStatus2";
pub const INTERFACE_NAME: &str = "page.codeberg.wvhulle.Lazaret.ProtectionStatus2";
