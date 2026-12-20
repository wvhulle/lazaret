use futures_util::{Stream, StreamExt, stream};
use serde::de::DeserializeOwned;
use zbus::{Connection, Type};

use crate::{
    LatestDetection, ProtectionState, ProtectionStatus1Proxy, ScanProgress, SignatureFreshness,
    StatusCallFailure,
};

pub fn unresolved_detection_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<u64, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "UnresolvedDetections")
}

pub fn latest_detection_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<LatestDetection, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "LatestDetection")
}

pub fn protection_state_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<ProtectionState, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "ProtectionState")
}

pub fn signature_freshness_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<SignatureFreshness, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "SignatureFreshness")
}

pub fn scan_progress_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<ScanProgress, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "ScanProgress")
}

fn status_property_changes<PropertyValue>(
    session_bus: Connection,
    property_name: &'static str,
) -> impl Stream<Item = Result<PropertyValue, StatusCallFailure>> + Send + 'static
where
    PropertyValue: DeserializeOwned + Type + Send + Sync + Unpin + 'static,
{
    stream::once(async move {
        let status_proxy = match ProtectionStatus1Proxy::new(&session_bus).await {
            Ok(status_proxy) => status_proxy,
            Err(build_failure) => {
                return stream::iter([Err(StatusCallFailure::from(build_failure))]).left_stream();
            }
        };
        let initial_failure = match status_proxy
            .inner()
            .get_property::<PropertyValue>(property_name)
            .await
        {
            Ok(_streamed_again_below) => None,
            Err(read_failure) => Some(Err(StatusCallFailure::from(read_failure))),
        };
        let value_changes = status_proxy
            .inner()
            .receive_property_changed::<PropertyValue>(property_name)
            .await
            .then(|property_change| async move {
                property_change.get().await.map_err(StatusCallFailure::from)
            });
        stream::iter(initial_failure)
            .chain(value_changes)
            .right_stream()
    })
    .flatten()
}
