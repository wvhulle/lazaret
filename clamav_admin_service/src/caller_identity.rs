use zbus::{Connection, fdo, message::Header, names::BusName};

use crate::admin_audit_journal::RequestingUser;

pub async fn requesting_user(
    bus_connection: &Connection,
    message_header: &Header<'_>,
) -> RequestingUser {
    let Some(caller_name) = message_header.sender() else {
        return RequestingUser::UnknownUser;
    };
    let Ok(bus_proxy) = fdo::DBusProxy::new(bus_connection).await else {
        return RequestingUser::UnknownUser;
    };
    bus_proxy
        .get_connection_unix_user(BusName::Unique(caller_name.clone()))
        .await
        .map_or(RequestingUser::UnknownUser, |user_id| {
            RequestingUser::KnownUser { user_id }
        })
}
