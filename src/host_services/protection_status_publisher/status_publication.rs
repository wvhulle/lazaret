use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
};
use protection_status_proxy::{BUS_NAME, OBJECT_PATH};
use zbus::{
    Connection,
    fdo::{RequestNameFlags, RequestNameReply},
    object_server::InterfaceRef,
};

use crate::host_services::{
    desktop::failure_journal_log::log_failure_to_journal,
    protection_status_publisher::protection_status_interface::{
        ProtectionStatusInterface, StatusUpdate, apply_status_update,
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

pub async fn serve_status_object(
    bus_connection: &Connection,
) -> zbus::Result<InterfaceRef<ProtectionStatusInterface>> {
    let object_server = bus_connection.object_server();
    let _newly_served = object_server
        .at(OBJECT_PATH, ProtectionStatusInterface::default())
        .await?;
    object_server.interface(OBJECT_PATH).await
}

async fn published_status_object(
    user_bus: &UserBusAccess,
) -> Result<InterfaceRef<ProtectionStatusInterface>, StatusPublicationFailure> {
    let bus_connection = match user_bus {
        UserBusAccess::UserBusConnected(bus_connection) => bus_connection,
        UserBusAccess::UserBusUnreachable(connect_failure) => {
            return Err(StatusPublicationFailure::SessionBusUnreachable(
                connect_failure.clone(),
            ));
        }
    };
    let interface_ref = serve_status_object(bus_connection).await?;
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
        let publication = match published_status_object(&user_bus).await {
            Ok(interface_ref) => StatusPublication::Published(interface_ref),
            Err(publication_failure) => {
                log_failure_to_journal(
                    "the protection status is not published on the session bus",
                    &publication_failure,
                );
                StatusPublication::NotPublished
            }
        };
        self.update_receiver
            .for_each(|status_update| publish_or_skip(&publication, status_update))
            .await;
    }
}
