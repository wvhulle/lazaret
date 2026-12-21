use std::mem;

use protection_status_proxy::{
    DaemonState, DatabaseBuild, DatabaseReading, DatabaseUnavailable, ManualScan, OnAccessState,
    OpenDetection, ProtectionReductions, ReductionsReading, ReductionsUnavailable, ScheduledScan,
    UpdaterState,
};
use zbus::{
    interface,
    object_server::{InterfaceRef, SignalEmitter},
};

use crate::shared_widgets::scan_runs::scan_run_progress::ManualScanProgress;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishedEvidence {
    pub daemon_state: DaemonState,
    pub on_access_state: OnAccessState,
    pub reductions: ReductionsReading,
    pub database: DatabaseReading,
    pub updater_state: UpdaterState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanStatus {
    pub manual_scan: ManualScan,
    pub scheduled_scan: ScheduledScan,
}

impl Default for ScanStatus {
    fn default() -> Self {
        Self {
            manual_scan: ManualScan::from(ManualScanProgress::ManualScanIdle),
            scheduled_scan: ScheduledScan::Inactive,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatusUpdate {
    OpenDetectionsListed(Vec<OpenDetection>),
    EvidenceGathered(PublishedEvidence),
    ManualScanChanged(ManualScan),
    ScheduledScanChanged(ScheduledScan),
}

#[derive(Debug)]
pub struct ProtectionStatusInterface {
    pub open_detections: Vec<OpenDetection>,
    pub evidence: PublishedEvidence,
    pub scan_status: ScanStatus,
}

#[interface(name = "page.codeberg.wvhulle.Lazaret.ProtectionStatus2")]
impl ProtectionStatusInterface {
    #[zbus(property)]
    fn open_detections(&self) -> Vec<OpenDetection> {
        self.open_detections.clone()
    }

    #[zbus(property)]
    const fn daemon_state(&self) -> DaemonState {
        self.evidence.daemon_state
    }

    #[zbus(property)]
    const fn on_access_state(&self) -> OnAccessState {
        self.evidence.on_access_state
    }

    #[zbus(property)]
    const fn updater_state(&self) -> UpdaterState {
        self.evidence.updater_state
    }

    #[zbus(property)]
    const fn manual_scan(&self) -> ManualScan {
        self.scan_status.manual_scan
    }

    #[zbus(property)]
    const fn scheduled_scan(&self) -> ScheduledScan {
        self.scan_status.scheduled_scan
    }

    fn signature_database(&self) -> Result<DatabaseBuild, DatabaseUnavailable> {
        Result::from(self.evidence.database)
    }

    fn protection_reductions(&self) -> Result<ProtectionReductions, ReductionsUnavailable> {
        Result::from(self.evidence.reductions.clone())
    }

    #[zbus(signal)]
    async fn signature_database_changed(signal_emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn protection_reductions_changed(signal_emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

async fn announce_evidence_changes(
    status_interface: &ProtectionStatusInterface,
    previous_evidence: &PublishedEvidence,
    signal_emitter: &SignalEmitter<'_>,
) -> zbus::Result<()> {
    let current_evidence = &status_interface.evidence;
    if previous_evidence.daemon_state != current_evidence.daemon_state {
        status_interface
            .daemon_state_changed(signal_emitter)
            .await?;
    }
    if previous_evidence.on_access_state != current_evidence.on_access_state {
        status_interface
            .on_access_state_changed(signal_emitter)
            .await?;
    }
    if previous_evidence.updater_state != current_evidence.updater_state {
        status_interface
            .updater_state_changed(signal_emitter)
            .await?;
    }
    if previous_evidence.database != current_evidence.database {
        ProtectionStatusInterface::signature_database_changed(signal_emitter).await?;
    }
    if previous_evidence.reductions != current_evidence.reductions {
        ProtectionStatusInterface::protection_reductions_changed(signal_emitter).await?;
    }
    Ok(())
}

pub async fn apply_status_update(
    interface_ref: &InterfaceRef<ProtectionStatusInterface>,
    status_update: StatusUpdate,
) -> zbus::Result<()> {
    let mut status_interface = interface_ref.get_mut().await;
    let signal_emitter = interface_ref.signal_emitter();
    match status_update {
        StatusUpdate::OpenDetectionsListed(open_detections)
            if open_detections != status_interface.open_detections =>
        {
            status_interface.open_detections = open_detections;
            status_interface
                .open_detections_changed(signal_emitter)
                .await
        }
        StatusUpdate::EvidenceGathered(evidence) if evidence != status_interface.evidence => {
            let previous_evidence = mem::replace(&mut status_interface.evidence, evidence);
            announce_evidence_changes(&status_interface, &previous_evidence, signal_emitter).await
        }
        StatusUpdate::ManualScanChanged(manual_scan)
            if manual_scan != status_interface.scan_status.manual_scan =>
        {
            status_interface.scan_status.manual_scan = manual_scan;
            status_interface.manual_scan_changed(signal_emitter).await
        }
        StatusUpdate::ScheduledScanChanged(scheduled_scan)
            if scheduled_scan != status_interface.scan_status.scheduled_scan =>
        {
            status_interface.scan_status.scheduled_scan = scheduled_scan;
            status_interface
                .scheduled_scan_changed(signal_emitter)
                .await
        }
        StatusUpdate::OpenDetectionsListed(_)
        | StatusUpdate::EvidenceGathered(_)
        | StatusUpdate::ManualScanChanged(_)
        | StatusUpdate::ScheduledScanChanged(_) => Ok(()),
    }
}

#[cfg(test)]
mod protection_status_contract_tests {
    use std::{
        os::unix::net::UnixStream,
        path::Path,
        time::{Duration, SystemTime},
    };

    use futures::StreamExt;
    use protection_status_proxy::{
        BUS_NAME, DatabaseAge, DetectedFile, INTERFACE_NAME, OBJECT_PATH, ProtectionStatus2Proxy,
        SignatureName, signature_database_changes,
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

    fn missing_database_evidence() -> PublishedEvidence {
        PublishedEvidence {
            daemon_state: DaemonState::Answering,
            on_access_state: OnAccessState::Monitoring,
            reductions: ReductionsReading::OverridesUnreadable,
            database: DatabaseReading::Missing,
            updater_state: UpdaterState::Healthy,
        }
    }

    fn first_status() -> ProtectionStatusInterface {
        ProtectionStatusInterface {
            open_detections: Vec::new(),
            evidence: missing_database_evidence(),
            scan_status: ScanStatus::default(),
        }
    }

    #[test]
    fn the_served_interface_name_is_the_shared_one() {
        assert_eq!(ProtectionStatusInterface::name().as_str(), INTERFACE_NAME);
    }

    #[tokio::test]
    async fn a_client_reads_every_property_and_method() {
        let peer_connections = connected_peers().await;
        let _interface_ref = serve_status_object(&peer_connections.service_side, first_status())
            .await
            .expect("the status object is served");
        let status_proxy = ProtectionStatus2Proxy::new(&peer_connections.client_side)
            .await
            .expect("the proxy is built");
        assert_eq!(status_proxy.open_detections().await, Ok(Vec::new()));
        assert_eq!(
            status_proxy.daemon_state().await,
            Ok(DaemonState::Answering)
        );
        assert_eq!(
            status_proxy.on_access_state().await,
            Ok(OnAccessState::Monitoring)
        );
        assert_eq!(
            status_proxy.updater_state().await,
            Ok(UpdaterState::Healthy)
        );
        assert_eq!(
            status_proxy.scheduled_scan().await,
            Ok(ScheduledScan::Inactive)
        );
        assert!(matches!(
            status_proxy.signature_database().await,
            Err(DatabaseUnavailable::DatabaseMissing)
        ));
        assert!(matches!(
            status_proxy.protection_reductions().await,
            Err(ReductionsUnavailable::OverridesUnreadable)
        ));
    }

    #[tokio::test]
    async fn changes_reach_property_and_method_streams() {
        let peer_connections = connected_peers().await;
        let interface_ref = serve_status_object(&peer_connections.service_side, first_status())
            .await
            .expect("the status object is served");
        let status_proxy = ProtectionStatus2Proxy::new(&peer_connections.client_side)
            .await
            .expect("the proxy is built");

        let mut database_readings = Box::pin(signature_database_changes(
            peer_connections.client_side.clone(),
        ));
        assert_eq!(
            database_readings.next().await.expect("the current reading"),
            Ok(DatabaseReading::Missing)
        );
        let built_database = DatabaseReading::Built(DatabaseBuild {
            built_at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_794_223_800),
            age: DatabaseAge::Fresh,
        });
        apply_status_update(
            &interface_ref,
            StatusUpdate::EvidenceGathered(PublishedEvidence {
                database: built_database,
                ..missing_database_evidence()
            }),
        )
        .await
        .expect("the change is published");
        assert_eq!(
            database_readings
                .next()
                .await
                .expect("the published reading"),
            Ok(built_database)
        );

        let mut detection_changes = status_proxy.receive_open_detections_changed().await;
        let initial_detections = detection_changes.next().await.expect("the current value");
        assert_eq!(initial_detections.get().await, Ok(Vec::new()));
        let found_detections = vec![OpenDetection {
            signature: SignatureName::from("Eicar-Signature".to_owned()),
            file: DetectedFile::from(Path::new("/home/user/eicar.com")),
            last_seen: SystemTime::UNIX_EPOCH + Duration::from_secs(1_794_200_000),
        }];
        apply_status_update(
            &interface_ref,
            StatusUpdate::OpenDetectionsListed(found_detections.clone()),
        )
        .await
        .expect("the change is published");
        let published_detections = detection_changes
            .next()
            .await
            .expect("the published change");
        assert_eq!(published_detections.get().await, Ok(found_detections));
    }

    #[tokio::test]
    async fn introspection_reports_the_versioned_interface() {
        let peer_connections = connected_peers().await;
        let _interface_ref = serve_status_object(&peer_connections.service_side, first_status())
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
            introspection.contains("<property name=\"ManualScan\" type=\"(sttt)\" access=\"read\"")
        );
        assert!(introspection.contains("<signal name=\"SignatureDatabaseChanged\""));
    }
}
