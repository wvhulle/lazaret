use std::collections::HashMap;

use clamav_admin_proxy::AdminRequestError;
use tracing::warn;
use zbus::{
    Connection,
    message::{Flags, Header},
};
use zbus_polkit::policykit1::{
    AuthorityProxy, AuthorizationResult, CheckAuthorizationFlags, Subject,
};

pub const APPLY_ACTION_ID: &str = "page.codeberg.wvhulle.Lazaret.apply-settings";
pub const TRUST_ACTION_ID: &str = "page.codeberg.wvhulle.Lazaret.trust-detection";
pub const CHANGE_DETAIL_KEY: &str = "lazaret.change";
pub const TRUST_DETAIL_KEY: &str = "lazaret.trust";
const DISMISSED_DETAIL_KEY: &str = "polkit.dismissed";
const DISMISSED_DETAIL_VALUE: &str = "true";

pub struct AuthorizationRequest<'request> {
    pub action_id: &'request str,
    pub detail_key: &'request str,
    pub detail_text: &'request str,
}

pub trait CallerAuthorizer: Send + Sync + 'static {
    fn authorize_caller(
        &self,
        bus_connection: &Connection,
        message_header: &Header<'_>,
        authorization_request: &AuthorizationRequest<'_>,
    ) -> impl Future<Output = Result<(), AdminRequestError>> + Send;
}

pub struct PolkitAuthorizer;

fn interaction_flags(message_header: &Header<'_>) -> CheckAuthorizationFlags {
    if message_header
        .primary()
        .flags()
        .contains(Flags::ALLOW_INTERACTIVE_AUTH)
    {
        CheckAuthorizationFlags::ALLOW_USER_INTERACTION
    } else {
        CheckAuthorizationFlags::empty()
    }
}

fn subject_refusal(subject_failure: zbus_polkit::Error) -> AdminRequestError {
    match subject_failure {
        zbus_polkit::Error::MissingSender => AdminRequestError::CallerUnidentified,
        other_failure => {
            warn!(error = %other_failure, "the polkit subject could not be built");
            AdminRequestError::PolkitUnavailable
        }
    }
}

fn polkit_unavailable(polkit_failure: zbus::Error) -> AdminRequestError {
    warn!(error = %polkit_failure, "polkit could not be asked");
    AdminRequestError::PolkitUnavailable
}

fn authorization_verdict(authorization: &AuthorizationResult<'_>) -> Result<(), AdminRequestError> {
    let dismissed_by_user = authorization
        .details
        .iter()
        .any(|(detail_key, detail_value)| {
            detail_key.as_str() == DISMISSED_DETAIL_KEY
                && detail_value.as_str() == DISMISSED_DETAIL_VALUE
        });
    match (authorization.is_authorized, dismissed_by_user) {
        (true, _any_dismissal) => Ok(()),
        (false, true) => Err(AdminRequestError::AuthorizationDismissed),
        (false, false) => Err(AdminRequestError::AuthorizationRefused),
    }
}

impl CallerAuthorizer for PolkitAuthorizer {
    async fn authorize_caller(
        &self,
        bus_connection: &Connection,
        message_header: &Header<'_>,
        authorization_request: &AuthorizationRequest<'_>,
    ) -> Result<(), AdminRequestError> {
        let caller_subject =
            Subject::new_for_message_header(message_header).map_err(subject_refusal)?;
        let polkit_authority = AuthorityProxy::new(bus_connection)
            .await
            .map_err(polkit_unavailable)?;
        let request_details = HashMap::from([(
            authorization_request.detail_key,
            authorization_request.detail_text,
        )]);
        let authorization = polkit_authority
            .check_authorization(
                &caller_subject,
                authorization_request.action_id,
                &request_details,
                interaction_flags(message_header),
                "",
            )
            .await
            .map_err(polkit_unavailable)?;
        authorization_verdict(&authorization)
    }
}

#[cfg(test)]
mod polkit_authorization_tests {
    use zbus::Str;

    use super::*;

    fn authorization_with(
        is_authorized: bool,
        result_details: &[(&'static str, &'static str)],
    ) -> AuthorizationResult<'static> {
        AuthorizationResult {
            is_authorized,
            is_challenge: false,
            details: result_details
                .iter()
                .map(|(detail_key, detail_value)| {
                    (Str::from(*detail_key), Str::from(*detail_value))
                })
                .collect(),
        }
    }

    #[test]
    fn a_dismissed_prompt_is_told_apart_from_a_refusal() {
        assert_eq!(
            authorization_verdict(&authorization_with(false, &[("polkit.dismissed", "true")])),
            Err(AdminRequestError::AuthorizationDismissed)
        );
        assert_eq!(
            authorization_verdict(&authorization_with(false, &[])),
            Err(AdminRequestError::AuthorizationRefused)
        );
        assert_eq!(
            authorization_verdict(&authorization_with(true, &[])),
            Ok(())
        );
    }

    #[test]
    fn interaction_is_allowed_only_when_the_caller_asked_for_it() {
        let quiet_call = zbus::message::Message::method_call("/", "SetSettings")
            .build(&())
            .expect("call");
        assert_eq!(
            interaction_flags(&quiet_call.header()),
            CheckAuthorizationFlags::empty()
        );
        let interactive_call = zbus::message::Message::method_call("/", "SetSettings")
            .with_flags(Flags::ALLOW_INTERACTIVE_AUTH)
            .build(&())
            .expect("call");
        assert_eq!(
            interaction_flags(&interactive_call.header()),
            CheckAuthorizationFlags::ALLOW_USER_INTERACTION
        );
    }
}
