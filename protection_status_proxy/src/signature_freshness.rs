use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use zbus::Type;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
pub enum DatabaseAge {
    Fresh,
    Aging,
    Stale,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct DatabaseBuild {
    pub built_at: SystemTime,
    pub age: DatabaseAge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatabaseReading {
    Built(DatabaseBuild),
    Missing,
    AgeUndetermined,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "page.codeberg.wvhulle.Lazaret.ProtectionStatus2")]
pub enum DatabaseUnavailable {
    #[zbus(error)]
    ZBus(zbus::Error),
    DatabaseMissing,
    DatabaseAgeUndetermined,
}

impl From<DatabaseReading> for Result<DatabaseBuild, DatabaseUnavailable> {
    fn from(database_reading: DatabaseReading) -> Self {
        match database_reading {
            DatabaseReading::Built(database_build) => Ok(database_build),
            DatabaseReading::Missing => Err(DatabaseUnavailable::DatabaseMissing),
            DatabaseReading::AgeUndetermined => Err(DatabaseUnavailable::DatabaseAgeUndetermined),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[zbus(signature = "s")]
pub enum UpdaterState {
    Healthy,
    Failing,
    NotSetUp,
}
