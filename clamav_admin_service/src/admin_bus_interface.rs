use std::{collections::BTreeSet, sync::Arc, time::Duration};

use clamav_admin_proxy::{
    AdminRequestError, BUS_NAME, OBJECT_PATH, SettingValues, SettingsAnswer, TrustAnswer,
};
use clamd_configuration::{
    clamd_conf_format::serializer::to_setting_lines,
    live_overrides::{ReductionExpiry, SettingChanges},
    protection_rules::ProtectionReduction,
    tunable_record::{TunableSettingName, TunableSettings},
};
use jiff::Timestamp;
use tokio::sync::Mutex;
use tracing::warn;
use zbus::{Connection, connection::Builder, interface, message::Header};

use crate::{
    admin_audit_journal::{AdminAuditRecord, AuditOutcome, AuditedAction, record_admin_action},
    caller_identity::requesting_user,
    clamav_services::{SystemClamavServices, clamd_reloads_signatures},
    clamd_locations::{database_directory_in_config, local_socket_in_config},
    detection_trust_files::{
        TrustRequest, apply_trust_request, request_protection_reduction, request_summary,
        validated_request,
    },
    polkit_authorization::{
        APPLY_ACTION_ID, AuthorizationRequest, CHANGE_DETAIL_KEY, CallerAuthorizer,
        PolkitAuthorizer, TRUST_ACTION_ID, TRUST_DETAIL_KEY,
    },
    request_activity::{AdminServiceActivity, IdleCheck},
    request_refusals::{refusal_of_application, refusal_of_trust},
    settings_application::{
        ApplicationOutcome, SettingsPaths, apply_setting_changes, planned_overrides_change,
        read_tunable_allowlist,
    },
};

const IDLE_EXIT_PAUSE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug)]
struct PlannedAudit {
    protection_reduction: ProtectionReduction,
    reduction_expiry: ReductionExpiry,
}

const UNPLANNED_AUDIT: PlannedAudit = PlannedAudit {
    protection_reduction: ProtectionReduction::NoReduction,
    reduction_expiry: ReductionExpiry::NoExpiry,
};

fn changes_for_prompt(setting_changes: &SettingChanges) -> Result<String, AdminRequestError> {
    match setting_changes {
        SettingChanges::SetValues { setting_values } => to_setting_lines(setting_values.as_ref())
            .map(|setting_lines| {
                setting_lines
                    .into_iter()
                    .map(|setting_line| setting_line.line_text)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .map_err(|rendering_failure| {
                warn!(error = %rendering_failure, "the requested settings could not be shown");
                AdminRequestError::SettingValueInvalid
            }),
        SettingChanges::BackToSystem { setting_names } => Ok(format!(
            "back to the system configuration: {}",
            setting_names
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

const fn audited_as_refusal(authorization_refusal: &AdminRequestError) -> bool {
    matches!(
        authorization_refusal,
        AdminRequestError::AuthorizationRefused | AdminRequestError::AuthorizationDismissed
    )
}

pub struct ClamavAdminService<Authorizer> {
    settings_paths: SettingsPaths,
    admin_service_activity: Arc<AdminServiceActivity>,
    request_turn: Mutex<()>,
    caller_authorizer: Authorizer,
}

impl<Authorizer: CallerAuthorizer> ClamavAdminService<Authorizer> {
    pub fn new(
        settings_paths: SettingsPaths,
        admin_service_activity: Arc<AdminServiceActivity>,
        caller_authorizer: Authorizer,
    ) -> Self {
        Self {
            settings_paths,
            admin_service_activity,
            request_turn: Mutex::new(()),
            caller_authorizer,
        }
    }

    async fn change_settings(
        &self,
        bus_connection: &Connection,
        message_header: &Header<'_>,
        setting_changes: SettingChanges,
    ) -> Result<SettingsAnswer, AdminRequestError> {
        let _request_turn = self.request_turn.lock().await;
        let change_summary = changes_for_prompt(&setting_changes)?;
        let requesting_user = requesting_user(bus_connection, message_header).await;
        let now = Timestamp::now();
        let audit = |audit_outcome, planned_audit: PlannedAudit| {
            record_admin_action(&AdminAuditRecord {
                audited_action: AuditedAction::ChangeSettings {
                    reduction_expiry: planned_audit.reduction_expiry,
                },
                action_subject: &change_summary,
                requesting_user,
                audit_outcome,
                protection_reduction: planned_audit.protection_reduction,
            });
        };
        let planned_audit =
            match planned_overrides_change(&self.settings_paths, &setting_changes, now) {
                Ok(overrides_change) => PlannedAudit {
                    protection_reduction: overrides_change.protection_reduction,
                    reduction_expiry: overrides_change.reduction_expiry,
                },
                Err(planning_failure) => {
                    audit(AuditOutcome::ActionFailed, UNPLANNED_AUDIT);
                    return Err(refusal_of_application(&planning_failure));
                }
            };
        let authorization_request = AuthorizationRequest {
            action_id: APPLY_ACTION_ID,
            detail_key: CHANGE_DETAIL_KEY,
            detail_text: &change_summary,
        };
        if let Err(authorization_refusal) = self
            .caller_authorizer
            .authorize_caller(bus_connection, message_header, &authorization_request)
            .await
        {
            if audited_as_refusal(&authorization_refusal) {
                audit(AuditOutcome::AuthorizationRefused, planned_audit);
            }
            return Err(authorization_refusal);
        }
        let local_socket = local_socket_in_config(&self.settings_paths);
        let mut clamav_services = SystemClamavServices {
            local_socket: &local_socket,
        };
        match apply_setting_changes(
            &self.settings_paths,
            &setting_changes,
            &mut clamav_services,
            now,
        )
        .await
        {
            Ok(ApplicationOutcome::ChangesApplied) => {
                audit(AuditOutcome::ActionApplied, planned_audit);
                Ok(SettingsAnswer::Applied)
            }
            Ok(ApplicationOutcome::RolledBackAfterFailedRestart) => {
                audit(AuditOutcome::ActionRolledBack, planned_audit);
                Ok(SettingsAnswer::RolledBack)
            }
            Err(application_failure) => {
                audit(AuditOutcome::ActionFailed, planned_audit);
                Err(refusal_of_application(&application_failure))
            }
        }
    }

    async fn change_trust(
        &self,
        bus_connection: &Connection,
        message_header: &Header<'_>,
        trust_request: TrustRequest,
    ) -> Result<TrustAnswer, AdminRequestError> {
        let _request_turn = self.request_turn.lock().await;
        let trust_request = validated_request(trust_request)
            .map_err(|trust_refusal| refusal_of_trust(&trust_refusal))?;
        let trust_summary = request_summary(&trust_request);
        let requesting_user = requesting_user(bus_connection, message_header).await;
        let audit = |audit_outcome| {
            record_admin_action(&AdminAuditRecord {
                audited_action: AuditedAction::TrustChange(&trust_request),
                action_subject: &trust_summary,
                requesting_user,
                audit_outcome,
                protection_reduction: request_protection_reduction(&trust_request),
            });
        };
        let authorization_request = AuthorizationRequest {
            action_id: TRUST_ACTION_ID,
            detail_key: TRUST_DETAIL_KEY,
            detail_text: &trust_summary,
        };
        if let Err(authorization_refusal) = self
            .caller_authorizer
            .authorize_caller(bus_connection, message_header, &authorization_request)
            .await
        {
            if audited_as_refusal(&authorization_refusal) {
                audit(AuditOutcome::AuthorizationRefused);
            }
            return Err(authorization_refusal);
        }
        match apply_trust_request(
            &database_directory_in_config(&self.settings_paths),
            &trust_request,
        ) {
            Ok(()) => {
                audit(AuditOutcome::ActionApplied);
                if clamd_reloads_signatures(&local_socket_in_config(&self.settings_paths)).await {
                    Ok(TrustAnswer::Applied)
                } else {
                    Ok(TrustAnswer::AppliedReloadPending)
                }
            }
            Err(trust_refusal) => {
                audit(AuditOutcome::ActionFailed);
                Err(refusal_of_trust(&trust_refusal))
            }
        }
    }
}

#[interface(name = "page.codeberg.wvhulle.Lazaret.ClamavAdmin1")]
impl<Authorizer: CallerAuthorizer> ClamavAdminService<Authorizer> {
    async fn list_tunable_settings(&self) -> Result<Vec<String>, AdminRequestError> {
        let _running_request = self.admin_service_activity.start_request();
        read_tunable_allowlist(&self.settings_paths)
            .map(|tunable_allowlist| {
                tunable_allowlist
                    .allowed_names
                    .iter()
                    .map(ToString::to_string)
                    .collect()
            })
            .map_err(|read_failure| {
                warn!(error = %read_failure, "the tunable settings could not be read");
                AdminRequestError::ConfigurationUnreadable
            })
    }

    async fn set_settings(
        &self,
        #[zbus(connection)] bus_connection: &Connection,
        #[zbus(header)] message_header: Header<'_>,
        setting_values: SettingValues,
    ) -> Result<SettingsAnswer, AdminRequestError> {
        let _running_request = self.admin_service_activity.start_request();
        let setting_values = TunableSettings::try_from(setting_values)?;
        self.change_settings(
            bus_connection,
            &message_header,
            SettingChanges::SetValues {
                setting_values: Box::new(setting_values),
            },
        )
        .await
    }

    async fn reset_settings(
        &self,
        #[zbus(connection)] bus_connection: &Connection,
        #[zbus(header)] message_header: Header<'_>,
        setting_names: Vec<String>,
    ) -> Result<SettingsAnswer, AdminRequestError> {
        let _running_request = self.admin_service_activity.start_request();
        let setting_names = setting_names
            .iter()
            .map(|setting_name| {
                setting_name
                    .parse::<TunableSettingName>()
                    .map_err(|_unknown_name| AdminRequestError::SettingNotTunable)
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        self.change_settings(
            bus_connection,
            &message_header,
            SettingChanges::BackToSystem { setting_names },
        )
        .await
    }

    async fn trust_file(
        &self,
        #[zbus(connection)] bus_connection: &Connection,
        #[zbus(header)] message_header: Header<'_>,
        sha256_hex: String,
        file_size: u64,
    ) -> Result<TrustAnswer, AdminRequestError> {
        let _running_request = self.admin_service_activity.start_request();
        self.change_trust(
            bus_connection,
            &message_header,
            TrustRequest::TrustFile {
                sha256_hex,
                file_size,
            },
        )
        .await
    }

    async fn forget_trusted_file(
        &self,
        #[zbus(connection)] bus_connection: &Connection,
        #[zbus(header)] message_header: Header<'_>,
        sha256_hex: String,
    ) -> Result<TrustAnswer, AdminRequestError> {
        let _running_request = self.admin_service_activity.start_request();
        self.change_trust(
            bus_connection,
            &message_header,
            TrustRequest::ForgetTrustedFile { sha256_hex },
        )
        .await
    }

    async fn stop_ignoring_signature(
        &self,
        #[zbus(connection)] bus_connection: &Connection,
        #[zbus(header)] message_header: Header<'_>,
        signature_name: String,
    ) -> Result<TrustAnswer, AdminRequestError> {
        let _running_request = self.admin_service_activity.start_request();
        self.change_trust(
            bus_connection,
            &message_header,
            TrustRequest::StopIgnoringSignature { signature_name },
        )
        .await
    }
}

pub async fn serve_on_system_bus(settings_paths: SettingsPaths) -> zbus::Result<()> {
    let admin_service_activity = Arc::new(AdminServiceActivity::default());
    let _service_connection = Builder::system()
        .name(BUS_NAME)
        .serve_at(
            OBJECT_PATH,
            ClamavAdminService::new(
                settings_paths,
                Arc::clone(&admin_service_activity),
                PolkitAuthorizer,
            ),
        )
        .build()
        .await?;
    loop {
        tokio::time::sleep(IDLE_EXIT_PAUSE).await;
        if admin_service_activity.idle_check() == IdleCheck::ExitWhileIdle {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod admin_bus_interface_tests {
    use std::{fs, os::unix::net::UnixStream};

    use clamav_admin_proxy::{ClamavAdmin1Proxy, INTERFACE_NAME};
    use zbus::object_server::Interface;

    use super::*;

    struct RefusingAuthorizer;

    impl CallerAuthorizer for RefusingAuthorizer {
        async fn authorize_caller(
            &self,
            _bus_connection: &Connection,
            _message_header: &Header<'_>,
            _authorization_request: &AuthorizationRequest<'_>,
        ) -> Result<(), AdminRequestError> {
            Err(AdminRequestError::AuthorizationRefused)
        }
    }

    struct PeerConnections {
        _service_side: Connection,
        client_side: Connection,
        _temporary_root: tempfile::TempDir,
    }

    fn prepared_paths(temporary_root: &tempfile::TempDir) -> SettingsPaths {
        let settings_paths = SettingsPaths {
            base_config: temporary_root.path().join("base.conf"),
            live_overrides_file: temporary_root.path().join("live-overrides.toml"),
            previous_overrides_file: temporary_root.path().join("clamd-overrides.conf"),
            allowlist_file: temporary_root.path().join("allowlist"),
            reduction_lifetime_file: temporary_root.path().join("reduction-lifetime"),
            merged_config: temporary_root.path().join("merged.conf"),
        };
        fs::write(
            &settings_paths.base_config,
            "User clamav\nMaxThreads 4\nDetectPUA yes\n",
        )
        .expect("base");
        fs::write(&settings_paths.allowlist_file, "MaxThreads\nDetectPUA\n").expect("allowlist");
        settings_paths
    }

    async fn serve_to_a_peer() -> PeerConnections {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let admin_service = ClamavAdminService::new(
            prepared_paths(&temporary_root),
            Arc::new(AdminServiceActivity::default()),
            RefusingAuthorizer,
        );
        let (service_stream, client_stream) = UnixStream::pair().expect("a socket pair opens");
        let service_side = Builder::unix_stream(service_stream)
            .server(zbus::Guid::generate())
            .p2p()
            .serve_at(OBJECT_PATH, admin_service)
            .build();
        let client_side = Builder::unix_stream(client_stream).p2p().build();
        let (service_side, client_side) = tokio::join!(service_side, client_side);
        PeerConnections {
            _service_side: service_side.expect("the service side connects"),
            client_side: client_side.expect("the client side connects"),
            _temporary_root: temporary_root,
        }
    }

    async fn admin_proxy(peer_connections: &PeerConnections) -> ClamavAdmin1Proxy<'static> {
        ClamavAdmin1Proxy::new(&peer_connections.client_side)
            .await
            .expect("the proxy is built")
    }

    #[test]
    fn the_prompt_shows_the_exact_change() {
        let setting_changes = SettingChanges::from_toml_text(
            "change = \"set-values\"\n\n[setting_values]\nOnAccessPrevention = \
             false\nOnAccessMaxFileSize = \"200M\"\n",
        )
        .expect("parsed");
        assert_eq!(
            changes_for_prompt(&setting_changes),
            Ok("OnAccessPrevention no, OnAccessMaxFileSize 200M".to_owned())
        );
    }

    #[test]
    fn the_served_interface_name_is_the_shared_one() {
        assert_eq!(
            <ClamavAdminService<PolkitAuthorizer> as Interface>::name().as_str(),
            INTERFACE_NAME
        );
    }

    #[tokio::test]
    async fn the_tunable_settings_are_listed() {
        let peer_connections = serve_to_a_peer().await;
        assert_eq!(
            admin_proxy(&peer_connections)
                .await
                .list_tunable_settings()
                .await
                .expect("listed"),
            ["DetectPUA", "MaxThreads"]
        );
    }

    #[tokio::test]
    async fn a_refused_authorization_arrives_as_its_variant() {
        let peer_connections = serve_to_a_peer().await;
        let Ok(config_lines) = "MaxThreads 8\n".parse();
        let requested_settings =
            clamd_configuration::merged_clamd_config::requested_settings_in(&config_lines)
                .expect("typed request");
        let setting_values = SettingValues::try_from(&requested_settings).expect("values");
        assert_eq!(
            admin_proxy(&peer_connections)
                .await
                .set_settings(&setting_values)
                .await,
            Err(AdminRequestError::AuthorizationRefused)
        );
        assert_eq!(
            admin_proxy(&peer_connections)
                .await
                .reset_settings(&["MaxThreads".to_owned()])
                .await,
            Err(AdminRequestError::NoChangesGiven)
        );
    }

    #[tokio::test]
    async fn invalid_requests_arrive_as_their_variants() {
        let peer_connections = serve_to_a_peer().await;
        let admin_proxy = admin_proxy(&peer_connections).await;
        assert_eq!(
            admin_proxy.trust_file("abc", 3).await,
            Err(AdminRequestError::FileHashInvalid)
        );
        assert_eq!(
            admin_proxy
                .stop_ignoring_signature("Heuristics.Encrypted.Zip")
                .await,
            Err(AdminRequestError::SignatureIsHeuristic)
        );
        assert_eq!(
            admin_proxy.reset_settings(&["VirusEvent".to_owned()]).await,
            Err(AdminRequestError::SettingNotTunable)
        );
        let Ok(config_lines) = "ScanPDF no\n".parse();
        let unlisted_settings =
            clamd_configuration::merged_clamd_config::requested_settings_in(&config_lines)
                .expect("typed request");
        assert_eq!(
            admin_proxy
                .set_settings(&SettingValues::try_from(&unlisted_settings).expect("values"))
                .await,
            Err(AdminRequestError::SettingNotAllowlisted)
        );
    }

    #[tokio::test]
    async fn introspection_reports_the_versioned_interface() {
        let peer_connections = serve_to_a_peer().await;
        let introspection = zbus::fdo::IntrospectableProxy::builder(&peer_connections.client_side)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .expect("introspection proxy")
            .introspect()
            .await
            .expect("introspected");
        assert!(introspection.contains(&format!("<interface name=\"{INTERFACE_NAME}\">")));
        assert!(introspection.contains("<method name=\"SetSettings\">"));
    }
}
