use zbus::{Connection, fdo, proxy};

use crate::host_services::systemd_bus::host_systemd_units::SystemBusAccess;

#[proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait UPowerDaemon {
    #[zbus(property)]
    fn on_battery(&self) -> zbus::Result<bool>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum PowerSource {
    OnMainsPower,
    OnBattery,
    UPowerMissing,
    PowerSourceUnreadable(zbus::Error),
}

async fn power_source_on_connection(bus_connection: &Connection) -> zbus::Result<PowerSource> {
    let upower_proxy = UPowerDaemonProxy::new(bus_connection).await?;
    let on_battery = match upower_proxy.on_battery().await {
        Err(zbus::Error::FDO(fdo_failure))
            if matches!(
                *fdo_failure,
                fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
            ) =>
        {
            return Ok(PowerSource::UPowerMissing);
        }
        property_reading => property_reading?,
    };
    Ok(match on_battery {
        true => PowerSource::OnBattery,
        false => PowerSource::OnMainsPower,
    })
}

pub async fn host_power_source(system_bus: &SystemBusAccess) -> PowerSource {
    let reading = match system_bus.connection() {
        Ok(bus_connection) => power_source_on_connection(bus_connection).await,
        Err(bus_failure) => Err(bus_failure),
    };
    reading.unwrap_or_else(PowerSource::PowerSourceUnreadable)
}

#[cfg(test)]
mod upower_power_source_tests {
    use std::os::unix::net::UnixStream;

    use zbus::{connection::Builder, interface};

    use super::*;

    struct FakeUPower {
        on_battery: bool,
    }

    #[interface(name = "org.freedesktop.UPower")]
    impl FakeUPower {
        #[zbus(property)]
        fn on_battery(&self) -> bool {
            self.on_battery
        }
    }

    struct PeerConnections {
        _service_side: Connection,
        client_side: Connection,
    }

    async fn serve_fake_upower(on_battery: bool) -> PeerConnections {
        let (service_stream, client_stream) = UnixStream::pair().expect("a socket pair opens");
        let service_side = Builder::unix_stream(service_stream)
            .server(zbus::Guid::generate())
            .p2p()
            .serve_at("/org/freedesktop/UPower", FakeUPower { on_battery })
            .build();
        let client_side = Builder::unix_stream(client_stream).p2p().build();
        let (service_side, client_side) = tokio::join!(service_side, client_side);
        PeerConnections {
            _service_side: service_side.expect("the service side connects"),
            client_side: client_side.expect("the client side connects"),
        }
    }

    #[tokio::test]
    async fn upower_on_battery_is_battery_power() {
        let peer_connections = serve_fake_upower(true).await;
        assert_eq!(
            power_source_on_connection(&peer_connections.client_side).await,
            Ok(PowerSource::OnBattery)
        );
    }

    #[tokio::test]
    async fn upower_off_battery_is_mains_power() {
        let peer_connections = serve_fake_upower(false).await;
        assert_eq!(
            power_source_on_connection(&peer_connections.client_side).await,
            Ok(PowerSource::OnMainsPower)
        );
    }

    #[tokio::test]
    async fn an_unreachable_system_bus_is_an_unreadable_power_source() {
        let unreachable_bus = SystemBusAccess::SystemBusUnreachable(zbus::Error::Unsupported);
        assert_eq!(
            host_power_source(&unreachable_bus).await,
            PowerSource::PowerSourceUnreadable(zbus::Error::Unsupported)
        );
    }
}
