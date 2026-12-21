use serde::{Deserialize, Serialize};
use zbus::Type;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct FileCount(u64);

impl From<u64> for FileCount {
    fn from(file_count: u64) -> Self {
        Self(file_count)
    }
}

impl From<FileCount> for u64 {
    fn from(file_count: FileCount) -> Self {
        file_count.0
    }
}

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize, Type,
)]
pub struct ThreatCount(u64);

impl From<u64> for ThreatCount {
    fn from(threat_count: u64) -> Self {
        Self(threat_count)
    }
}

impl From<ThreatCount> for u64 {
    fn from(threat_count: ThreatCount) -> Self {
        threat_count.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
pub enum ManualScanPhase {
    Idle,
    Preparing,
    FindingFiles,
    Scanning,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct ManualScan {
    pub phase: ManualScanPhase,
    pub inspected_files: FileCount,
    pub planned_files: FileCount,
    pub threats: ThreatCount,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
pub enum ScheduledScan {
    Running,
    Inactive,
}
