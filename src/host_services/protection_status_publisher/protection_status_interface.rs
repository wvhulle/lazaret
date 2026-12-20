use protection_status_proxy::{LatestDetection, ProtectionState, ScanProgress, SignatureFreshness};
use zbus::{interface, object_server::InterfaceRef};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatusUpdate {
    UnresolvedDetectionsCounted(u64),
    LatestDetectionFound(LatestDetection),
    ProtectionStateGathered(ProtectionState),
    SignatureFreshnessChecked(SignatureFreshness),
    ScanProgressChanged(ScanProgress),
}

#[derive(Debug)]
pub struct ProtectionStatusInterface {
    unresolved_detections: u64,
    latest_detection: LatestDetection,
    protection_state: ProtectionState,
    signature_freshness: SignatureFreshness,
    scan_progress: ScanProgress,
}

impl Default for ProtectionStatusInterface {
    fn default() -> Self {
        Self {
            unresolved_detections: 0,
            latest_detection: LatestDetection::NoDetection,
            protection_state: ProtectionState::NotGatheredYet,
            signature_freshness: SignatureFreshness::NotGatheredYet,
            scan_progress: ScanProgress::Idle,
        }
    }
}

#[interface(name = "page.codeberg.wvhulle.Lazaret.ProtectionStatus1")]
impl ProtectionStatusInterface {
    #[zbus(property)]
    const fn unresolved_detections(&self) -> u64 {
        self.unresolved_detections
    }

    #[zbus(property)]
    fn latest_detection(&self) -> LatestDetection {
        self.latest_detection.clone()
    }

    #[zbus(property)]
    fn protection_state(&self) -> ProtectionState {
        self.protection_state.clone()
    }

    #[zbus(property)]
    const fn signature_freshness(&self) -> SignatureFreshness {
        self.signature_freshness
    }

    #[zbus(property)]
    const fn scan_progress(&self) -> ScanProgress {
        self.scan_progress
    }
}

pub async fn apply_status_update(
    interface_ref: &InterfaceRef<ProtectionStatusInterface>,
    status_update: StatusUpdate,
) -> zbus::Result<()> {
    let mut status_interface = interface_ref.get_mut().await;
    let signal_emitter = interface_ref.signal_emitter();
    match status_update {
        StatusUpdate::UnresolvedDetectionsCounted(unresolved_detections)
            if unresolved_detections != status_interface.unresolved_detections =>
        {
            status_interface.unresolved_detections = unresolved_detections;
            status_interface
                .unresolved_detections_changed(signal_emitter)
                .await
        }
        StatusUpdate::LatestDetectionFound(latest_detection)
            if latest_detection != status_interface.latest_detection =>
        {
            status_interface.latest_detection = latest_detection;
            status_interface
                .latest_detection_changed(signal_emitter)
                .await
        }
        StatusUpdate::ProtectionStateGathered(protection_state)
            if protection_state != status_interface.protection_state =>
        {
            status_interface.protection_state = protection_state;
            status_interface
                .protection_state_changed(signal_emitter)
                .await
        }
        StatusUpdate::SignatureFreshnessChecked(signature_freshness)
            if signature_freshness != status_interface.signature_freshness =>
        {
            status_interface.signature_freshness = signature_freshness;
            status_interface
                .signature_freshness_changed(signal_emitter)
                .await
        }
        StatusUpdate::ScanProgressChanged(scan_progress)
            if scan_progress != status_interface.scan_progress =>
        {
            status_interface.scan_progress = scan_progress;
            status_interface.scan_progress_changed(signal_emitter).await
        }
        StatusUpdate::UnresolvedDetectionsCounted(_)
        | StatusUpdate::LatestDetectionFound(_)
        | StatusUpdate::ProtectionStateGathered(_)
        | StatusUpdate::SignatureFreshnessChecked(_)
        | StatusUpdate::ScanProgressChanged(_) => Ok(()),
    }
}

#[cfg(test)]
mod protection_status_contract_tests {
    use std::{os::unix::net::UnixStream, path::PathBuf};

    use futures::StreamExt;
    use protection_status_proxy::{
        BUS_NAME, DaemonState, INTERFACE_NAME, OBJECT_PATH, OnAccessState, ProtectionReductions,
        ProtectionStatus1Proxy, ReducedSetting,
    };
    use zbus::{Connection, connection::Builder, object_server::Interface};

    use super::*;
    use crate::host_services::protection_status_publisher::status_publication::serve_status_object;

    struct PeerConnections {
        service_side: Connection,
        client_side: Connection,
    }

    async fn connected_peers() -> PeerConnections {
        let (service_stream, client_stream) = UnixStream::pair().expect("a socket pair opens");
        let service_side = Builder::unix_stream(service_stream)
            .server(zbus::Guid::generate())
            .p2p()
            .build();
        let client_side = Builder::unix_stream(client_stream).p2p().build();
        let (service_side, client_side) = tokio::join!(service_side, client_side);
        PeerConnections {
            service_side: service_side.expect("the service side connects"),
            client_side: client_side.expect("the client side connects"),
        }
    }

    #[test]
    fn the_served_interface_name_is_the_shared_one() {
        assert_eq!(ProtectionStatusInterface::name().as_str(), INTERFACE_NAME);
    }

    #[tokio::test]
    async fn a_client_reads_every_property_and_sees_changes() {
        let peer_connections = connected_peers().await;
        let interface_ref = serve_status_object(&peer_connections.service_side)
            .await
            .expect("the status object is served");
        let status_proxy = ProtectionStatus1Proxy::new(&peer_connections.client_side)
            .await
            .expect("the proxy is built");
        assert_eq!(status_proxy.unresolved_detections().await, Ok(0));
        assert_eq!(
            status_proxy.latest_detection().await,
            Ok(LatestDetection::NoDetection)
        );
        assert_eq!(
            status_proxy.protection_state().await,
            Ok(ProtectionState::NotGatheredYet)
        );
        assert_eq!(
            status_proxy.signature_freshness().await,
            Ok(SignatureFreshness::NotGatheredYet)
        );
        assert_eq!(status_proxy.scan_progress().await, Ok(ScanProgress::Idle));

        let mut protection_changes = status_proxy.receive_protection_state_changed().await;
        let initial_change = protection_changes.next().await.expect("the current value");
        assert_eq!(
            initial_change.get().await,
            Ok(ProtectionState::NotGatheredYet)
        );
        let reduced_protection = ProtectionState::Gathered {
            daemon_state: DaemonState::Answering,
            on_access_state: OnAccessState::Stopped,
            protection_reductions: ProtectionReductions::SettingsReduced {
                reduced_settings: vec![ReducedSetting::Expiring {
                    setting_name: "OnAccessPrevention".to_owned(),
                    expires_at_unix_seconds: 1_794_227_400,
                }],
            },
        };
        apply_status_update(
            &interface_ref,
            StatusUpdate::ProtectionStateGathered(reduced_protection.clone()),
        )
        .await
        .expect("the change is published");
        let published_change = protection_changes
            .next()
            .await
            .expect("the published change");
        assert_eq!(published_change.get().await, Ok(reduced_protection));

        let mut detection_changes = status_proxy.receive_latest_detection_changed().await;
        let mut count_changes = status_proxy.receive_unresolved_detections_changed().await;
        let initial_detection = detection_changes.next().await.expect("the current value");
        assert_eq!(
            initial_detection.get().await,
            Ok(LatestDetection::NoDetection)
        );
        let initial_count = count_changes.next().await.expect("the current value");
        assert_eq!(initial_count.get().await, Ok(0));
        let found_detection = LatestDetection::Detected {
            signature_name: "Eicar-Signature".to_owned(),
            file_path: PathBuf::from("/home/user/eicar.com"),
            last_seen_unix_seconds: 1_794_200_000,
        };
        apply_status_update(
            &interface_ref,
            StatusUpdate::LatestDetectionFound(found_detection.clone()),
        )
        .await
        .expect("the change is published");
        apply_status_update(&interface_ref, StatusUpdate::UnresolvedDetectionsCounted(1))
            .await
            .expect("the change is published");
        let published_detection = detection_changes
            .next()
            .await
            .expect("the published change");
        assert_eq!(published_detection.get().await, Ok(found_detection));
        let published_count = count_changes.next().await.expect("the published change");
        assert_eq!(published_count.get().await, Ok(1));
    }

    #[tokio::test]
    async fn introspection_reports_the_versioned_interface() {
        let peer_connections = connected_peers().await;
        let _interface_ref = serve_status_object(&peer_connections.service_side)
            .await
            .expect("the status object is served");
        let introspection = zbus::fdo::IntrospectableProxy::builder(&peer_connections.client_side)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .expect("introspection proxy")
            .introspect()
            .await
            .expect("introspected");
        assert!(introspection.contains(&format!("<interface name=\"{INTERFACE_NAME}\">")));
        assert!(
            introspection
                .contains("<property name=\"ScanProgress\" type=\"(sa{sv})\" access=\"read\"")
        );
    }
}
