use clamd_configuration::protection_rules::ProtectionReduction;
use jiff::Timestamp;

use crate::{
    admin_audit_journal::{
        AdminAuditRecord, AuditOutcome, AuditedAction, RequestingUser, record_admin_action,
    },
    clamav_services::{ClamavServices, ServicesReadiness, SystemClamavServices},
    clamd_locations::local_socket_in_config,
    settings_application::{ApplicationFailure, SettingsPaths, expire_reductions},
};

const ROOT_USER_ID: u32 = 0;

pub async fn expire_and_restart(settings_paths: &SettingsPaths) -> Result<(), ApplicationFailure> {
    let expired_names = expire_reductions(settings_paths, Timestamp::now())?;
    if expired_names.is_empty() {
        return Ok(());
    }
    let local_socket = local_socket_in_config(settings_paths);
    let services_readiness = SystemClamavServices {
        local_socket: &local_socket,
    }
    .restart_until_ready()
    .await;
    record_admin_action(&AdminAuditRecord {
        audited_action: AuditedAction::ExpireReductions,
        action_subject: &format!("expired: {}", expired_names.join(", ")),
        requesting_user: RequestingUser::KnownUser {
            user_id: ROOT_USER_ID,
        },
        audit_outcome: match services_readiness {
            Ok(ServicesReadiness::ServicesReady) => AuditOutcome::ActionApplied,
            Ok(ServicesReadiness::ServiceNotReady { .. }) | Err(_) => AuditOutcome::ActionFailed,
        },
        protection_reduction: ProtectionReduction::NoReduction,
    });
    services_readiness
        .map(|_services_readiness| ())
        .map_err(ApplicationFailure::from)
}
