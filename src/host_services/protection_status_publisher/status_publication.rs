use std::{future::ready, mem};

use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use protection_status_proxy::{BUS_NAME, OBJECT_PATH, OpenDetection};
use zbus::{
    Connection,
    fdo::{RequestNameFlags, RequestNameReply},
    object_server::InterfaceRef,
};

use crate::host_services::{
    desktop::failure_journal_log::log_failure_to_journal,
    protection_status_publisher::protection_status_interface::{
        ProtectionStatusInterface, PublishedEvidence, ScanStatus, StatusUpdate, apply_status_update,
    },
    systemd_bus::host_systemd_units::UserBusAccess,
};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum StatusPublicationFailure {
    #[error("the session bus is unreachable: {0}")]
    SessionBusUnreachable(zbus::Error),
    #[error("another process already owns the protection status bus name")]
    BusNameTaken,
    #[error("serving the protection status failed: {0}")]
    ServingFailed(#[from] zbus::Error),
}

#[derive(Clone, Debug)]
pub struct StatusPublisher {
    update_sender: UnboundedSender<StatusUpdate>,
}

impl StatusPublisher {
    pub fn publish(&self, status_update: StatusUpdate) {
        if let Err(send_failure) = self.update_sender.unbounded_send(status_update) {
            log_failure_to_journal("the protection status publication stopped", &send_failure);
        }
    }
}

pub struct PendingStatusUpdates {
    update_receiver: UnboundedReceiver<StatusUpdate>,
}

pub struct StatusUpdateChannel {
    pub status_publisher: StatusPublisher,
    pub pending_updates: PendingStatusUpdates,
}

impl Default for StatusUpdateChannel {
    fn default() -> Self {
        let (update_sender, update_receiver) = unbounded();
        Self {
            status_publisher: StatusPublisher { update_sender },
            pending_updates: PendingStatusUpdates { update_receiver },
        }
    }
}

enum StatusPublication {
    Published(InterfaceRef<ProtectionStatusInterface>),
    NotPublished,
}

enum StatusStart {
    AwaitingBoth {
        scan_status: ScanStatus,
    },
    AwaitingEvidence {
        open_detections: Vec<OpenDetection>,
        scan_status: ScanStatus,
    },
    AwaitingDetections {
        evidence: PublishedEvidence,
        scan_status: ScanStatus,
    },
}

enum StartProgress {
    Waiting(StatusStart),
    Ready(ProtectionStatusInterface),
}

impl Default for StatusStart {
    fn default() -> Self {
        Self::AwaitingBoth {
            scan_status: ScanStatus::default(),
        }
    }
}

impl StatusStart {
    fn with_scan_status(self, changed_scan: impl FnOnce(ScanStatus) -> ScanStatus) -> Self {
        match self {
            Self::AwaitingBoth { scan_status } => Self::AwaitingBoth {
                scan_status: changed_scan(scan_status),
            },
            Self::AwaitingEvidence {
                open_detections,
                scan_status,
            } => Self::AwaitingEvidence {
                open_detections,
                scan_status: changed_scan(scan_status),
            },
            Self::AwaitingDetections {
                evidence,
                scan_status,
            } => Self::AwaitingDetections {
                evidence,
                scan_status: changed_scan(scan_status),
            },
        }
    }

    fn advanced(self, status_update: StatusUpdate) -> StartProgress {
        match (self, status_update) {
            (
                Self::AwaitingBoth { scan_status } | Self::AwaitingEvidence { scan_status, .. },
                StatusUpdate::OpenDetectionsListed(open_detections),
            ) => StartProgress::Waiting(Self::AwaitingEvidence {
                open_detections,
                scan_status,
            }),
            (
                Self::AwaitingBoth { scan_status } | Self::AwaitingDetections { scan_status, .. },
                StatusUpdate::EvidenceGathered(evidence),
            ) => StartProgress::Waiting(Self::AwaitingDetections {
                evidence,
                scan_status,
            }),
            (
                Self::AwaitingEvidence {
                    open_detections,
                    scan_status,
                },
                StatusUpdate::EvidenceGathered(evidence),
            )
            | (
                Self::AwaitingDetections {
                    evidence,
                    scan_status,
                },
                StatusUpdate::OpenDetectionsListed(open_detections),
            ) => StartProgress::Ready(ProtectionStatusInterface {
                open_detections,
                evidence,
                scan_status,
            }),
            (waiting, StatusUpdate::ManualScanChanged(manual_scan)) => {
                StartProgress::Waiting(waiting.with_scan_status(|scan_status| ScanStatus {
                    manual_scan,
                    ..scan_status
                }))
            }
            (waiting, StatusUpdate::ScheduledScanChanged(scheduled_scan)) => {
                StartProgress::Waiting(waiting.with_scan_status(|scan_status| ScanStatus {
                    scheduled_scan,
                    ..scan_status
                }))
            }
        }
    }
}

pub async fn serve_status_object(
    bus_connection: &Connection,
    first_status: ProtectionStatusInterface,
) -> zbus::Result<InterfaceRef<ProtectionStatusInterface>> {
    let object_server = bus_connection.object_server();
    let _newly_served = object_server.at(OBJECT_PATH, first_status).await?;
    object_server.interface(OBJECT_PATH).await
}

async fn published_status_object(
    user_bus: &UserBusAccess,
    first_status: ProtectionStatusInterface,
) -> Result<InterfaceRef<ProtectionStatusInterface>, StatusPublicationFailure> {
    let bus_connection = match user_bus {
        UserBusAccess::UserBusConnected(bus_connection) => bus_connection,
        UserBusAccess::UserBusUnreachable(connect_failure) => {
            return Err(StatusPublicationFailure::SessionBusUnreachable(
                connect_failure.clone(),
            ));
        }
    };
    let interface_ref = serve_status_object(bus_connection, first_status).await?;
    match bus_connection
        .request_name_with_flags(BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await?
    {
        RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => Ok(interface_ref),
        RequestNameReply::Exists | RequestNameReply::InQueue => {
            let _was_served = bus_connection
                .object_server()
                .remove::<ProtectionStatusInterface, _>(OBJECT_PATH)
                .await?;
            Err(StatusPublicationFailure::BusNameTaken)
        }
    }
}

async fn publish_or_skip(publication: &StatusPublication, status_update: StatusUpdate) {
    match publication {
        StatusPublication::Published(interface_ref) => {
            if let Err(update_failure) = apply_status_update(interface_ref, status_update).await {
                log_failure_to_journal(
                    "publishing a protection status change failed",
                    &update_failure,
                );
            }
        }
        StatusPublication::NotPublished => {}
    }
}

impl PendingStatusUpdates {
    pub async fn publish_on(self, user_bus: UserBusAccess) {
        let mut update_receiver = self.update_receiver;
        let Some(first_status) = (&mut update_receiver)
            .scan(StatusStart::default(), |status_start, status_update| {
                ready(Some(
                    match mem::take(status_start).advanced(status_update) {
                        StartProgress::Waiting(still_waiting) => {
                            *status_start = still_waiting;
                            None
                        }
                        StartProgress::Ready(first_status) => Some(first_status),
                    },
                ))
            })
            .filter_map(ready)
            .next()
            .await
        else {
            return;
        };
        let publication = match published_status_object(&user_bus, first_status).await {
            Ok(interface_ref) => StatusPublication::Published(interface_ref),
            Err(publication_failure) => {
                log_failure_to_journal(
                    "the protection status is not published on the session bus",
                    &publication_failure,
                );
                StatusPublication::NotPublished
            }
        };
        update_receiver
            .for_each(|status_update| publish_or_skip(&publication, status_update))
            .await;
    }
}
