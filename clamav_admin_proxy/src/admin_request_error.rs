use zbus::DBusError;

#[derive(Clone, Debug, PartialEq, DBusError)]
#[zbus(prefix = "page.codeberg.wvhulle.Lazaret.ClamavAdmin.Error")]
pub enum AdminRequestError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NoChangesGiven,
    SettingNotTunable,
    SettingNotAllowlisted,
    SettingValueInvalid,
    FileHashInvalid,
    FileEmpty,
    SignatureNameInvalid,
    SignatureIsHeuristic,
    CallerUnidentified,
    AuthorizationRefused,
    AuthorizationDismissed,
    PolkitUnavailable,
    ConfigurationUnreadable,
    ConfigurationUnwritable,
    ConfigurationFilesUnavailable,
    RollbackFailed,
    TrustListUnavailable,
}

#[cfg(test)]
mod admin_request_error_tests {
    use zbus::message::Message;

    use super::*;

    fn error_reply_named(error_name: &str) -> zbus::Error {
        let request_message = Message::method_call("/", "SetSettings")
            .build(&())
            .expect("request message");
        let error_reply = Message::error(&request_message.header(), error_name)
            .build(&())
            .expect("error reply");
        zbus::Error::from(error_reply)
    }

    #[test]
    fn a_reply_with_a_domain_name_decodes_to_its_variant() {
        let refused_reply = AdminRequestError::AuthorizationDismissed
            .create_reply(
                &Message::method_call("/", "SetSettings")
                    .build(&())
                    .expect("request message")
                    .header(),
            )
            .expect("error reply");
        assert_eq!(
            AdminRequestError::from(zbus::Error::from(refused_reply)),
            AdminRequestError::AuthorizationDismissed
        );
    }

    #[test]
    fn a_reply_outside_the_domain_stays_a_bus_error() {
        assert!(matches!(
            AdminRequestError::from(error_reply_named(
                "org.freedesktop.DBus.Error.ServiceUnknown"
            )),
            AdminRequestError::ZBus(zbus::Error::FDO(_))
        ));
    }
}
