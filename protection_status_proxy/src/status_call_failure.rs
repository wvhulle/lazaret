use std::fmt;

use zbus::fdo;

use crate::{BUS_NAME, INTERFACE_NAME};

#[derive(Clone, Debug, PartialEq)]
pub enum StatusCallFailure {
    StatusServiceUnavailable,
    StatusServiceIncompatible(zbus::Error),
    BusCallFailed(zbus::Error),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BusFailureKind {
    UnownedService,
    MissingInterface,
    Unclassified,
}

impl From<&fdo::Error> for BusFailureKind {
    fn from(fdo_error: &fdo::Error) -> Self {
        match fdo_error {
            fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_) => Self::UnownedService,
            fdo::Error::UnknownObject(_)
            | fdo::Error::UnknownInterface(_)
            | fdo::Error::UnknownMethod(_)
            | fdo::Error::UnknownProperty(_) => Self::MissingInterface,
            fdo::Error::ZBus(bus_error) => Self::from(bus_error),
            _ => Self::Unclassified,
        }
    }
}

impl From<&zbus::Error> for BusFailureKind {
    fn from(bus_error: &zbus::Error) -> Self {
        match bus_error {
            zbus::Error::FDO(fdo_error) => Self::from(fdo_error.as_ref()),
            _ => Self::Unclassified,
        }
    }
}

impl From<zbus::Error> for StatusCallFailure {
    fn from(bus_error: zbus::Error) -> Self {
        match BusFailureKind::from(&bus_error) {
            BusFailureKind::UnownedService => Self::StatusServiceUnavailable,
            BusFailureKind::MissingInterface => Self::StatusServiceIncompatible(bus_error),
            BusFailureKind::Unclassified => Self::BusCallFailed(bus_error),
        }
    }
}

impl fmt::Display for StatusCallFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StatusServiceUnavailable => {
                write!(formatter, "no service owns {BUS_NAME} on the session bus")
            }
            Self::StatusServiceIncompatible(bus_error) => write!(
                formatter,
                "Lazaret does not serve {INTERFACE_NAME}; it is older or newer than this client \
                 ({bus_error})"
            ),
            Self::BusCallFailed(bus_error) => write!(formatter, "D-Bus: {bus_error}"),
        }
    }
}

impl std::error::Error for StatusCallFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::StatusServiceIncompatible(bus_error) | Self::BusCallFailed(bus_error) => {
                Some(bus_error)
            }
            Self::StatusServiceUnavailable => None,
        }
    }
}

#[cfg(test)]
mod status_call_failure_tests {
    use super::*;

    fn fdo_failure(fdo_error: fdo::Error) -> StatusCallFailure {
        StatusCallFailure::from(zbus::Error::FDO(Box::new(fdo_error)))
    }

    #[test]
    fn an_unowned_bus_name_means_the_status_service_is_unavailable() {
        assert_eq!(
            fdo_failure(fdo::Error::ServiceUnknown(BUS_NAME.to_owned())),
            StatusCallFailure::StatusServiceUnavailable
        );
        assert_eq!(
            fdo_failure(fdo::Error::NameHasNoOwner(BUS_NAME.to_owned())),
            StatusCallFailure::StatusServiceUnavailable
        );
    }

    #[test]
    fn a_missing_interface_or_property_means_an_incompatible_service() {
        assert!(matches!(
            fdo_failure(fdo::Error::UnknownInterface(INTERFACE_NAME.to_owned())),
            StatusCallFailure::StatusServiceIncompatible(_)
        ));
        assert!(matches!(
            fdo_failure(fdo::Error::UnknownProperty(INTERFACE_NAME.to_owned())),
            StatusCallFailure::StatusServiceIncompatible(_)
        ));
    }

    #[test]
    fn other_bus_failures_stay_bus_failures() {
        assert_eq!(
            StatusCallFailure::from(zbus::Error::InvalidReply),
            StatusCallFailure::BusCallFailed(zbus::Error::InvalidReply)
        );
    }
}
