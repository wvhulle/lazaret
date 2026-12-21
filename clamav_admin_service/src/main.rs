mod admin_audit_journal;
mod admin_bus_interface;
mod caller_identity;
mod clamav_services;
mod clamd_locations;
mod detection_trust_files;
mod journal_subscriber;
mod polkit_authorization;
mod reduction_expiry;
mod request_activity;
mod request_refusals;
mod settings_application;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use jiff::Timestamp;

use crate::{
    admin_bus_interface::serve_on_system_bus,
    journal_subscriber::install_journal_subscriber,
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
}

#[derive(Parser)]
#[command(
    name = "lazaret-clamav-admin",
    version,
    about = "Applies Lazaret's ClamAV setting changes as root; started by systemd"
)]
struct AdminArguments {
    #[command(subcommand)]
    admin_command: AdminCommand,
}

#[derive(Subcommand)]
enum AdminCommand {
    #[command(about = "Answer setting and trust requests on the system bus until idle")]
    Serve,
    #[command(about = "Write the clamd configuration merged with the live overrides")]
    MergeConfig,
    #[command(about = "Remove expired protection reductions and restart ClamAV")]
    ExpireReductions,
}

async fn run_admin_command(admin_command: AdminCommand) -> Result<(), AdminModeFailure> {
    let settings_paths = SettingsPaths::on_this_host();
    match admin_command {
        AdminCommand::Serve => Ok(serve_on_system_bus(settings_paths).await?),
        AdminCommand::MergeConfig => Ok(write_merged_config(&settings_paths, Timestamp::now())?),
        AdminCommand::ExpireReductions => Ok(expire_and_restart(&settings_paths).await?),
    }
}

fn main() -> ExitCode {
    let admin_arguments = AdminArguments::parse();
    if let Err(journal_failure) = install_journal_subscriber() {
        eprintln!(
            "the systemd journal is not reachable, so no diagnostics are logged: {journal_failure}"
        );
    }
    let mode_outcome = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(AdminModeFailure::from)
        .and_then(|admin_runtime| {
            admin_runtime.block_on(run_admin_command(admin_arguments.admin_command))
        });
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
