use std::fmt;

use zbus::fdo;

use crate::{AdminRequestError, BUS_NAME, INTERFACE_NAME};

#[derive(Clone, Debug, PartialEq)]
pub enum AdminCallFailure {
    AdminServiceUnavailable,
    AdminServiceIncompatible(zbus::Error),
    AdminServiceRefused(AdminRequestError),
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

impl From<AdminRequestError> for AdminCallFailure {
    fn from(request_error: AdminRequestError) -> Self {
        match request_error {
            AdminRequestError::ZBus(bus_error) => match BusFailureKind::from(&bus_error) {
                BusFailureKind::UnownedService => Self::AdminServiceUnavailable,
                BusFailureKind::MissingInterface => Self::AdminServiceIncompatible(bus_error),
                BusFailureKind::Unclassified => Self::BusCallFailed(bus_error),
            },
            service_refusal => Self::AdminServiceRefused(service_refusal),
        }
    }
}

impl From<zbus::Error> for AdminCallFailure {
    fn from(bus_error: zbus::Error) -> Self {
        Self::from(AdminRequestError::from(bus_error))
    }
}

impl fmt::Display for AdminCallFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AdminServiceUnavailable => {
                write!(formatter, "no service owns {BUS_NAME} on the system bus")
            }
            Self::AdminServiceIncompatible(bus_error) => write!(
                formatter,
                "the ClamAV admin service does not serve {INTERFACE_NAME}; it is older or newer \
                 than this client ({bus_error})"
            ),
            Self::AdminServiceRefused(service_refusal) => {
                write!(
                    formatter,
                    "the ClamAV admin service refused: {service_refusal}"
                )
            }
            Self::BusCallFailed(bus_error) => write!(formatter, "D-Bus: {bus_error}"),
        }
    }
}

impl std::error::Error for AdminCallFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::AdminServiceIncompatible(bus_error) | Self::BusCallFailed(bus_error) => {
                Some(bus_error)
            }
            Self::AdminServiceRefused(service_refusal) => Some(service_refusal),
            Self::AdminServiceUnavailable => None,
        }
    }
}

#[cfg(test)]
mod admin_call_failure_tests {
    use super::*;

    fn fdo_failure(fdo_error: fdo::Error) -> AdminCallFailure {
        AdminCallFailure::from(AdminRequestError::ZBus(zbus::Error::FDO(Box::new(
            fdo_error,
        ))))
    }

    #[test]
    fn an_unowned_bus_name_means_the_service_is_unavailable() {
        assert_eq!(
            fdo_failure(fdo::Error::ServiceUnknown(BUS_NAME.to_owned())),
            AdminCallFailure::AdminServiceUnavailable
        );
        assert_eq!(
            fdo_failure(fdo::Error::NameHasNoOwner(BUS_NAME.to_owned())),
            AdminCallFailure::AdminServiceUnavailable
        );
    }

    #[test]
    fn a_missing_object_means_an_incompatible_service() {
        assert!(matches!(
            fdo_failure(fdo::Error::UnknownObject(INTERFACE_NAME.to_owned())),
            AdminCallFailure::AdminServiceIncompatible(_)
        ));
        assert!(matches!(
            fdo_failure(fdo::Error::UnknownMethod(INTERFACE_NAME.to_owned())),
            AdminCallFailure::AdminServiceIncompatible(_)
        ));
    }

    #[test]
    fn a_service_refusal_keeps_its_variant() {
        assert_eq!(
            AdminCallFailure::from(AdminRequestError::SettingNotAllowlisted),
            AdminCallFailure::AdminServiceRefused(AdminRequestError::SettingNotAllowlisted)
        );
    }
}
