use crate::{
    DaemonState, DatabaseBuild, DatabaseUnavailable, ManualScan, OnAccessState, OpenDetection,
    ProtectionReductions, ReductionsUnavailable, ScheduledScan, UpdaterState,
};

#[zbus::proxy(
    interface = "page.codeberg.wvhulle.Lazaret.ProtectionStatus2",
    default_service = "page.codeberg.wvhulle.Lazaret.ProtectionStatus",
    default_path = "/page/codeberg/wvhulle/Lazaret/ProtectionStatus2"
)]
pub trait ProtectionStatus2 {
    #[zbus(property)]
    fn open_detections(&self) -> zbus::Result<Vec<OpenDetection>>;

    #[zbus(property)]
    fn daemon_state(&self) -> zbus::Result<DaemonState>;

    #[zbus(property)]
    fn on_access_state(&self) -> zbus::Result<OnAccessState>;

    #[zbus(property)]
    fn updater_state(&self) -> zbus::Result<UpdaterState>;

    #[zbus(property)]
    fn manual_scan(&self) -> zbus::Result<ManualScan>;

    #[zbus(property)]
    fn scheduled_scan(&self) -> zbus::Result<ScheduledScan>;

    fn signature_database(&self) -> Result<DatabaseBuild, DatabaseUnavailable>;

    fn protection_reductions(&self) -> Result<ProtectionReductions, ReductionsUnavailable>;

    #[zbus(signal)]
    fn signature_database_changed(&self) -> zbus::Result<()>;

    #[zbus(signal)]
    fn protection_reductions_changed(&self) -> zbus::Result<()>;
}
