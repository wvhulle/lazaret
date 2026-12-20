mod admin_audit_journal;
mod admin_bus_interface;
mod caller_identity;
mod clamav_services;
mod clamd_locations;
mod detection_trust_files;
mod polkit_authorization;
mod reduction_expiry;
mod request_activity;
mod request_refusals;
mod settings_application;

use std::process::ExitCode;

use jiff::Timestamp;

use crate::{
    admin_bus_interface::serve_on_system_bus,
    reduction_expiry::expire_and_restart,
    settings_application::{ApplicationFailure, SettingsPaths, write_merged_config},
};

#[derive(Debug, thiserror::Error)]
enum AdminModeFailure {
    #[error("the ClamAV admin service could not serve on the system bus: {0}")]
    ServingFailed(#[from] zbus::Error),
    #[error("the merged clamd configuration could not be written: {0}")]
    MergeFailed(#[from] std::io::Error),
    #[error("expired reductions could not be removed: {0}")]
    ExpiryFailed(#[from] ApplicationFailure),
    #[error("usage: lazaret-clamav-admin serve|merge|expire")]
    UnknownMode,
}

async fn run_requested_mode(requested_mode: &str) -> Result<(), AdminModeFailure> {
    let settings_paths = SettingsPaths::on_this_host();
    match requested_mode {
        "serve" => Ok(serve_on_system_bus(settings_paths).await?),
        "merge" => Ok(write_merged_config(&settings_paths, Timestamp::now())?),
        "expire" => Ok(expire_and_restart(&settings_paths).await?),
        _unknown_mode => Err(AdminModeFailure::UnknownMode),
    }
}

fn main() -> ExitCode {
    let requested_mode = std::env::args().nth(1).unwrap_or_default();
    let mode_outcome = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(AdminModeFailure::from)
        .and_then(|admin_runtime| admin_runtime.block_on(run_requested_mode(&requested_mode)));
    match mode_outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(mode_failure) => {
            eprintln!("{mode_failure}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod clamav_admin_service_tests {
    use clamav_admin_proxy::BUS_NAME;

    use crate::polkit_authorization::{
        APPLY_ACTION_ID, CHANGE_DETAIL_KEY, TRUST_ACTION_ID, TRUST_DETAIL_KEY,
    };

    #[test]
    fn both_actions_retain_no_authorization_and_show_the_exact_request() {
        let policy_text = include_str!("../system_files/page.codeberg.wvhulle.Lazaret.policy");
        assert!(policy_text.contains(&format!("id=\"{APPLY_ACTION_ID}\"")));
        assert!(policy_text.contains(&format!("id=\"{TRUST_ACTION_ID}\"")));
        assert_eq!(
            policy_text
                .matches("<allow_active>auth_admin</allow_active>")
                .count(),
            2
        );
        assert!(!policy_text.contains("auth_admin_keep"));
        assert!(policy_text.contains(&format!("$({CHANGE_DETAIL_KEY})")));
        assert!(policy_text.contains(&format!("$({TRUST_DETAIL_KEY})")));
    }

    #[test]
    fn the_bus_configuration_names_this_service() {
        let bus_policy =
            include_str!("../system_files/page.codeberg.wvhulle.Lazaret.ClamavAdmin.conf");
        assert!(bus_policy.contains(&format!("own=\"{BUS_NAME}\"")));
        assert!(bus_policy.contains(&format!("send_destination=\"{BUS_NAME}\"")));
    }

    #[test]
    fn the_activation_file_names_this_service() {
        let activation_file =
            include_str!("../system_files/page.codeberg.wvhulle.Lazaret.ClamavAdmin.service");
        assert!(activation_file.contains(&format!("Name={BUS_NAME}\n")));
    }
}
