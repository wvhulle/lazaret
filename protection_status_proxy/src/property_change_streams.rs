use std::future::ready;

use futures_util::{Stream, StreamExt, stream};
use serde::de::DeserializeOwned;
use zbus::{Connection, Type};

use crate::{
    DaemonState, DatabaseBuild, DatabaseReading, DatabaseUnavailable, ManualScan, OnAccessState,
    OpenDetection, ProtectionReductions, ProtectionStatus2Proxy, ReductionsReading,
    ReductionsUnavailable, ScheduledScan, StatusCallFailure, UpdaterState,
};

pub fn open_detection_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<Vec<OpenDetection>, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "OpenDetections")
}

pub fn daemon_state_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<DaemonState, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "DaemonState")
}

pub fn on_access_state_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<OnAccessState, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "OnAccessState")
}

pub fn updater_state_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<UpdaterState, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "UpdaterState")
}

pub fn manual_scan_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<ManualScan, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "ManualScan")
}

pub fn scheduled_scan_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<ScheduledScan, StatusCallFailure>> + Send + 'static {
    status_property_changes(session_bus, "ScheduledScan")
}

fn database_reading(
    database_reply: Result<DatabaseBuild, DatabaseUnavailable>,
) -> Result<DatabaseReading, StatusCallFailure> {
    match database_reply {
        Ok(database_build) => Ok(DatabaseReading::Built(database_build)),
        Err(DatabaseUnavailable::DatabaseMissing) => Ok(DatabaseReading::Missing),
        Err(DatabaseUnavailable::DatabaseAgeUndetermined) => Ok(DatabaseReading::AgeUndetermined),
        Err(DatabaseUnavailable::ZBus(bus_error)) => Err(StatusCallFailure::from(bus_error)),
    }
}

fn reductions_reading(
    reductions_reply: Result<ProtectionReductions, ReductionsUnavailable>,
) -> Result<ReductionsReading, StatusCallFailure> {
    match reductions_reply {
        Ok(protection_reductions) => Ok(ReductionsReading::Read(protection_reductions)),
        Err(ReductionsUnavailable::OverridesUnreadable) => {
            Ok(ReductionsReading::OverridesUnreadable)
        }
        Err(ReductionsUnavailable::ZBus(bus_error)) => Err(StatusCallFailure::from(bus_error)),
    }
}

pub fn signature_database_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<DatabaseReading, StatusCallFailure>> + Send + 'static {
    stream::once(async move {
        let status_proxy = match ProtectionStatus2Proxy::new(&session_bus).await {
            Ok(status_proxy) => status_proxy,
            Err(build_failure) => {
                return stream::iter([Err(StatusCallFailure::from(build_failure))]).left_stream();
            }
        };
        let change_signals = match status_proxy.receive_signature_database_changed().await {
            Ok(change_signals) => change_signals,
            Err(subscribe_failure) => {
                return stream::iter([Err(StatusCallFailure::from(subscribe_failure))])
                    .left_stream();
            }
        };
        stream::once(ready(()))
            .chain(change_signals.map(drop))
            .then(move |()| {
                let status_proxy = status_proxy.clone();
                async move { database_reading(status_proxy.signature_database().await) }
            })
            .right_stream()
    })
    .flatten()
}

pub fn protection_reduction_changes(
    session_bus: Connection,
) -> impl Stream<Item = Result<ReductionsReading, StatusCallFailure>> + Send + 'static {
    stream::once(async move {
        let status_proxy = match ProtectionStatus2Proxy::new(&session_bus).await {
            Ok(status_proxy) => status_proxy,
            Err(build_failure) => {
                return stream::iter([Err(StatusCallFailure::from(build_failure))]).left_stream();
            }
        };
        let change_signals = match status_proxy.receive_protection_reductions_changed().await {
            Ok(change_signals) => change_signals,
            Err(subscribe_failure) => {
                return stream::iter([Err(StatusCallFailure::from(subscribe_failure))])
                    .left_stream();
            }
        };
        stream::once(ready(()))
            .chain(change_signals.map(drop))
            .then(move |()| {
                let status_proxy = status_proxy.clone();
                async move { reductions_reading(status_proxy.protection_reductions().await) }
            })
            .right_stream()
    })
    .flatten()
}

fn status_property_changes<PropertyValue>(
    session_bus: Connection,
    property_name: &'static str,
) -> impl Stream<Item = Result<PropertyValue, StatusCallFailure>> + Send + 'static
where
    PropertyValue: DeserializeOwned + Type + Send + Sync + Unpin + 'static,
{
    stream::once(async move {
        let status_proxy = match ProtectionStatus2Proxy::new(&session_bus).await {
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
