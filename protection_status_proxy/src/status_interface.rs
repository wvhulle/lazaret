use crate::{LatestDetection, ProtectionState, ScanProgress, SignatureFreshness};

#[zbus::proxy(
    interface = "page.codeberg.wvhulle.Lazaret.ProtectionStatus1",
    default_service = "page.codeberg.wvhulle.Lazaret.ProtectionStatus",
    default_path = "/page/codeberg/wvhulle/Lazaret/ProtectionStatus1"
)]
pub trait ProtectionStatus1 {
    #[zbus(property)]
    fn unresolved_detections(&self) -> zbus::Result<u64>;

    #[zbus(property)]
    fn latest_detection(&self) -> zbus::Result<LatestDetection>;

    #[zbus(property)]
    fn protection_state(&self) -> zbus::Result<ProtectionState>;

    #[zbus(property)]
    fn signature_freshness(&self) -> zbus::Result<SignatureFreshness>;

    #[zbus(property)]
    fn scan_progress(&self) -> zbus::Result<ScanProgress>;
}
