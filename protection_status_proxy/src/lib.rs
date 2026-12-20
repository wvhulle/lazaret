mod latest_detection;
#[cfg(feature = "streams")]
mod property_change_streams;
mod protection_state;
mod scan_progress;
mod signature_freshness;
mod status_call_failure;
mod status_interface;
mod tagged_variant_encoding;

#[cfg(test)]
mod wire_round_trip_tests;

pub use latest_detection::LatestDetection;
#[cfg(feature = "streams")]
pub use property_change_streams::{
    latest_detection_changes, protection_state_changes, scan_progress_changes,
    signature_freshness_changes, unresolved_detection_changes,
};
pub use protection_state::{
    DaemonState, OnAccessState, ProtectionReductions, ProtectionState, ReducedSetting,
};
pub use scan_progress::ScanProgress;
pub use signature_freshness::{DatabaseAge, SignatureFreshness, UpdaterState};
pub use status_call_failure::StatusCallFailure;
pub use status_interface::ProtectionStatus1Proxy;
pub use tagged_variant_encoding::VariantDecodingError;

pub const BUS_NAME: &str = "page.codeberg.wvhulle.Lazaret.ProtectionStatus";
pub const OBJECT_PATH: &str = "/page/codeberg/wvhulle/Lazaret/ProtectionStatus1";
pub const INTERFACE_NAME: &str = "page.codeberg.wvhulle.Lazaret.ProtectionStatus1";
