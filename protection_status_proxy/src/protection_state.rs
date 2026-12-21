use std::{fmt, time::SystemTime};

use serde::{Deserialize, Serialize};
use zbus::Type;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
pub enum DaemonState {
    Answering,
    ActiveNotAnswering,
    Stopped,
    UnitStateUnknown,
    NotSetUp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
pub enum OnAccessState {
    Monitoring,
    Stopped,
    UnitStateUnknown,
    NotSetUp,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct SettingKey(String);

impl From<String> for SettingKey {
    fn from(setting_key: String) -> Self {
        Self(setting_key)
    }
}

impl fmt::Display for SettingKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct ExpiringReduction {
    pub setting: SettingKey,
    pub restored_at: SystemTime,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct ProtectionReductions {
    pub permanent: Vec<SettingKey>,
    pub expiring: Vec<ExpiringReduction>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReductionsReading {
    Read(ProtectionReductions),
    OverridesUnreadable,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "page.codeberg.wvhulle.Lazaret.ProtectionStatus2")]
pub enum ReductionsUnavailable {
    #[zbus(error)]
    ZBus(zbus::Error),
    OverridesUnreadable,
}

impl From<ReductionsReading> for Result<ProtectionReductions, ReductionsUnavailable> {
    fn from(reductions_reading: ReductionsReading) -> Self {
        match reductions_reading {
            ReductionsReading::Read(protection_reductions) => Ok(protection_reductions),
            ReductionsReading::OverridesUnreadable => {
                Err(ReductionsUnavailable::OverridesUnreadable)
            }
        }
    }
}
