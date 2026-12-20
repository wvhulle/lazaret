use std::{collections::BTreeSet, fs, io, path::Path};

use clamav_admin_proxy::{
    AdminCallFailure, AdminRequestError, ClamavAdmin1Proxy, SettingValues, SettingValuesRefusal,
    SettingsAnswer,
};
use clamd_configuration::{
    clamd_conf_format::{
        ClamdFormatError,
        config_lines::{ClamdConfigLines, SettingLine},
    },
    live_overrides::SettingChanges,
    merged_clamd_config::{requested_settings_in, tunable_settings_in},
    override_reports::{OverrideLifetime, change_reduction_from},
    protection_rules::ProtectionReduction,
    tunable_record::{BaseSettings, LiveOverrides, TunableSettingName, UnknownSettingName},
};
use jiff::Timestamp;
use zbus::Connection;

use crate::{
    host_services::desktop::flatpak_sandbox::{SandboxKind, readable_host_path},
    translated_messages,
    translated_messages::MessageCatalog,
};

pub const LIVE_OVERRIDES_PATH: &str = "/var/lib/lazaret/live-overrides.toml";
pub use clamd_configuration::host_clamd_layout::BASE_CLAMD_CONFIG_PATH;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverrideSetting {
    pub setting_key: String,
    pub setting_value: String,
    pub override_lifetime: OverrideLifetime,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LiveTuning {
    AdminServiceNotInstalled,
    AdminServiceUnreachable(AdminCallFailure),
    Available {
        tunable_settings: Vec<String>,
        active_overrides: Vec<OverrideSetting>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum LiveChangeOutcome {
    SettingsApplied,
    PreviousRestored,
    NothingChanged(LiveChangeFailure),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LiveChangeFailure {
    #[error(transparent)]
    AdminCallFailed(#[from] AdminCallFailure),
    #[error("the requested value can't be written as a clamd setting: {0}")]
    ValueNotWritable(#[from] ClamdFormatError),
    #[error(transparent)]
    SettingNameUnknown(#[from] UnknownSettingName),
    #[error("the requested value can't be sent: {0}")]
    SettingValuesRefused(#[from] SettingValuesRefusal),
}

fn config_lines_in(config_text: &str) -> ClamdConfigLines {
    match config_text.parse() {
        Ok(config_lines) => config_lines,
        Err(never_fails) => match never_fails {},
    }
}

pub fn read_stored_overrides(
    overrides_path: &Path,
) -> Result<LiveOverrides, StoredOverridesFailure> {
    match fs::read_to_string(overrides_path) {
        Ok(overrides_text) => LiveOverrides::from_toml_text(&overrides_text)
            .map_err(|_invalid_overrides| StoredOverridesFailure::OverridesFileInvalid),
        Err(read_failure) if read_failure.kind() == io::ErrorKind::NotFound => {
            Ok(LiveOverrides::default())
        }
        Err(read_failure) => Err(StoredOverridesFailure::OverridesFileUnreadable {
            failure_kind: read_failure.kind(),
        }),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum StoredOverridesFailure {
    #[error("the runtime changes file could not be read: {failure_kind}")]
    OverridesFileUnreadable { failure_kind: io::ErrorKind },
    #[error("the runtime changes file is not in the expected format")]
    OverridesFileInvalid,
}

pub fn active_override_settings(
    live_overrides: &LiveOverrides,
    base_config_path: &Path,
) -> Vec<OverrideSetting> {
    let base_settings = fs::read_to_string(base_config_path)
        .ok()
        .and_then(|base_text| tunable_settings_in(&config_lines_in(&base_text)).ok());
    let base_view = base_settings
        .as_ref()
        .map_or(BaseSettings::UnreadableBase, BaseSettings::ReadableBase);
    live_overrides
        .override_reports(base_view, Timestamp::now())
        .into_iter()
        .flat_map(|override_report| {
            override_report
                .changed_values
                .into_iter()
                .map(move |setting_value| OverrideSetting {
                    setting_key: override_report.setting_name.to_owned(),
                    setting_value,
                    override_lifetime: override_report.override_lifetime,
                })
        })
        .collect()
}

fn live_tuning_from_answer(
    sandbox_kind: SandboxKind,
    tunable_answer: Result<Vec<String>, AdminRequestError>,
) -> LiveTuning {
    match tunable_answer.map_err(AdminCallFailure::from) {
        Ok(tunable_settings) => LiveTuning::Available {
            tunable_settings,
            active_overrides: read_stored_overrides(&readable_host_path(
                sandbox_kind,
                LIVE_OVERRIDES_PATH,
            ))
            .map(|live_overrides| {
                active_override_settings(
                    &live_overrides,
                    &readable_host_path(sandbox_kind, BASE_CLAMD_CONFIG_PATH),
                )
            })
            .unwrap_or_default(),
        },
        Err(AdminCallFailure::AdminServiceUnavailable) => LiveTuning::AdminServiceNotInstalled,
        Err(call_failure) => LiveTuning::AdminServiceUnreachable(call_failure),
    }
}

async fn live_tuning_on_bus(
    sandbox_kind: SandboxKind,
    bus_connection: zbus::Result<Connection>,
) -> LiveTuning {
    let tunable_answer = async {
        let clamav_admin_service = ClamavAdmin1Proxy::new(&bus_connection?).await?;
        clamav_admin_service.list_tunable_settings().await
    };
    live_tuning_from_answer(sandbox_kind, tunable_answer.await)
}

pub async fn read_live_tuning(sandbox_kind: SandboxKind) -> LiveTuning {
    live_tuning_on_bus(sandbox_kind, Connection::system().await).await
}

fn outcome_of_admin_answer(
    admin_answer: Result<SettingsAnswer, AdminRequestError>,
) -> LiveChangeOutcome {
    match admin_answer {
        Ok(SettingsAnswer::Applied) => LiveChangeOutcome::SettingsApplied,
        Ok(SettingsAnswer::RolledBack) => LiveChangeOutcome::PreviousRestored,
        Err(request_error) => {
            LiveChangeOutcome::NothingChanged(AdminCallFailure::from(request_error).into())
        }
    }
}

enum AdminSettingsCall {
    SetSettings(SettingValues),
    ResetSettings(Vec<String>),
}

impl TryFrom<&SettingChanges> for AdminSettingsCall {
    type Error = SettingValuesRefusal;

    fn try_from(setting_changes: &SettingChanges) -> Result<Self, Self::Error> {
        Ok(match setting_changes {
            SettingChanges::SetValues { setting_values } => {
                Self::SetSettings(SettingValues::try_from(setting_values.as_ref())?)
            }
            SettingChanges::BackToSystem { setting_names } => {
                Self::ResetSettings(setting_names.iter().map(ToString::to_string).collect())
            }
        })
    }
}

async fn admin_answer_to(
    settings_call: AdminSettingsCall,
) -> Result<SettingsAnswer, AdminRequestError> {
    let clamav_admin_service = ClamavAdmin1Proxy::new(&Connection::system().await?).await?;
    match settings_call {
        AdminSettingsCall::SetSettings(setting_values) => {
            clamav_admin_service.set_settings(&setting_values).await
        }
        AdminSettingsCall::ResetSettings(setting_names) => {
            clamav_admin_service.reset_settings(&setting_names).await
        }
    }
}

async fn send_setting_changes(setting_changes: &SettingChanges) -> LiveChangeOutcome {
    match AdminSettingsCall::try_from(setting_changes) {
        Ok(settings_call) => outcome_of_admin_answer(admin_answer_to(settings_call).await),
        Err(values_refusal) => LiveChangeOutcome::NothingChanged(values_refusal.into()),
    }
}

fn request_lines(
    setting_key: &str,
    setting_values: &[String],
) -> Result<ClamdConfigLines, ClamdFormatError> {
    setting_values
        .iter()
        .map(|setting_value| {
            SettingLine::rendered(setting_key, setting_value)
                .map(|setting_line| setting_line.line_text)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|line_texts| config_lines_in(&line_texts.join("\n")))
}

pub async fn reset_live_settings(setting_keys: Vec<String>) -> LiveChangeOutcome {
    let setting_names = setting_keys
        .iter()
        .map(|setting_key| setting_key.parse::<TunableSettingName>())
        .collect::<Result<BTreeSet<_>, _>>();
    match setting_names {
        Ok(setting_names) => {
            send_setting_changes(&SettingChanges::BackToSystem { setting_names }).await
        }
        Err(unknown_name) => LiveChangeOutcome::NothingChanged(unknown_name.into()),
    }
}

pub async fn apply_live_change(
    setting_key: String,
    setting_values: Vec<String>,
) -> LiveChangeOutcome {
    let requested_settings = request_lines(&setting_key, &setting_values)
        .and_then(|requested_lines| requested_settings_in(&requested_lines));
    match requested_settings {
        Ok(requested_settings) => {
            send_setting_changes(&SettingChanges::SetValues {
                setting_values: Box::new(requested_settings),
            })
            .await
        }
        Err(format_error) => LiveChangeOutcome::NothingChanged(format_error.into()),
    }
}

pub fn change_effect(
    setting_key: &str,
    current_values: &[String],
    new_values: &[String],
) -> ProtectionReduction {
    match (
        request_lines(setting_key, current_values),
        request_lines(setting_key, new_values),
    ) {
        (Ok(current_lines), Ok(requested_lines)) => {
            change_reduction_from(&current_lines, &requested_lines, Timestamp::now())
        }
        (Err(_unusable_current), Ok(requested_lines)) => change_reduction_from(
            &ClamdConfigLines::default(),
            &requested_lines,
            Timestamp::now(),
        )
        .or_else(ProtectionReduction::CurrentValuesUnknown),
        (_any_current, Err(_unusable_request)) => ProtectionReduction::CurrentValuesUnknown,
    }
}

fn reduction_headline(
    message_catalog: &MessageCatalog,
    protection_reduction: ProtectionReduction,
) -> Option<String> {
    match protection_reduction {
        ProtectionReduction::BlockingTurnedOff => Some(
            translated_messages::host::blocking_turned_off(message_catalog),
        ),
        ProtectionReduction::CheckTurnedOff => {
            Some(translated_messages::host::check_turned_off(message_catalog))
        }
        ProtectionReduction::WatchedFolderRemoved => Some(
            translated_messages::host::watched_folder_removed(message_catalog),
        ),
        ProtectionReduction::SkippedLocationAdded => Some(
            translated_messages::host::skipped_location_added(message_catalog),
        ),
        ProtectionReduction::ScanLimitLowered => Some(
            translated_messages::host::scan_limit_lowered(message_catalog),
        ),
        ProtectionReduction::CurrentValuesUnknown => Some(
            translated_messages::host::current_values_unknown(message_catalog),
        ),
        ProtectionReduction::DetectionTrusted => Some(
            translated_messages::host::detection_trusted(message_catalog),
        ),
        ProtectionReduction::NoReduction => None,
    }
}

pub fn change_confirmation_text(
    message_catalog: &MessageCatalog,
    setting_key: &str,
    current_values: &[String],
    new_values: &[String],
    protection_reduction: ProtectionReduction,
) -> String {
    let change_lines = translated_messages::host::key_now_current_new(
        message_catalog,
        setting_key,
        current_values.join(", "),
        new_values.join(", "),
    );
    match reduction_headline(message_catalog, protection_reduction) {
        Some(headline) => format!(
            "{headline}\n\n{change_lines}\n\n{}",
            translated_messages::host::system_records_change_reduced(message_catalog)
        ),
        None => change_lines,
    }
}

#[cfg(test)]
mod live_settings_client_tests {
    use super::*;

    fn values(setting_values: &[&str]) -> Vec<String> {
        setting_values
            .iter()
            .map(|setting_value| (*setting_value).to_owned())
            .collect()
    }

    fn effect_of(setting_key: &str, current_values: &[&str], new_values: &[&str]) -> bool {
        change_effect(setting_key, &values(current_values), &values(new_values))
            != ProtectionReduction::NoReduction
    }

    #[test]
    fn turning_prevention_off_weakens_protection() {
        assert!(effect_of("OnAccessPrevention", &["true"], &["false"]));
        assert!(!effect_of("OnAccessPrevention", &["false"], &["true"]));
    }

    #[test]
    fn removing_a_watched_folder_weakens_protection() {
        assert!(effect_of("OnAccessIncludePath", &["/a", "/b"], &["/a"]));
        assert!(!effect_of("OnAccessIncludePath", &["/a"], &["/a", "/b"]));
    }

    #[test]
    fn adding_an_exclusion_weakens_protection() {
        assert!(effect_of("OnAccessExcludePath", &[], &["/a"]));
    }

    #[test]
    fn scanning_fewer_large_files_weakens_protection() {
        assert!(effect_of("OnAccessMaxFileSize", &["100M"], &["10M"]));
        assert!(!effect_of("OnAccessMaxFileSize", &["10M"], &["100M"]));
        assert!(!effect_of("OnAccessMaxFileSize", &["100M"], &["102400k"]));
    }

    #[test]
    fn a_size_that_cannot_be_compared_is_treated_as_weakening() {
        assert!(effect_of("MaxFileSize", &["lots"], &["10M"]));
    }

    #[test]
    fn the_confirmation_shows_both_values_and_warns_when_weakening() {
        let message_catalog = &crate::translated_messages::english_catalog();
        let confirmation_text = change_confirmation_text(
            message_catalog,
            "OnAccessPrevention",
            &values(&["true"]),
            &values(&["false"]),
            ProtectionReduction::BlockingTurnedOff,
        );
        assert!(confirmation_text.starts_with("Detected files will no longer be blocked"));
        assert!(confirmation_text.contains("Now: true"));
        assert!(confirmation_text.contains("New: false"));
    }

    #[test]
    fn admin_service_answers_map_to_outcomes() {
        assert_eq!(
            outcome_of_admin_answer(Ok(SettingsAnswer::Applied)),
            LiveChangeOutcome::SettingsApplied
        );
        assert_eq!(
            outcome_of_admin_answer(Ok(SettingsAnswer::RolledBack)),
            LiveChangeOutcome::PreviousRestored
        );
    }

    #[test]
    fn admin_service_errors_keep_their_typed_variant() {
        assert_eq!(
            outcome_of_admin_answer(Err(AdminRequestError::AuthorizationDismissed)),
            LiveChangeOutcome::NothingChanged(LiveChangeFailure::AdminCallFailed(
                AdminCallFailure::AdminServiceRefused(AdminRequestError::AuthorizationDismissed)
            ))
        );
        assert_eq!(
            outcome_of_admin_answer(Err(AdminRequestError::ZBus(zbus::Error::FDO(Box::new(
                zbus::fdo::Error::ServiceUnknown(clamav_admin_proxy::BUS_NAME.to_owned())
            ))))),
            LiveChangeOutcome::NothingChanged(LiveChangeFailure::AdminCallFailed(
                AdminCallFailure::AdminServiceUnavailable
            ))
        );
    }

    #[test]
    fn an_unreachable_admin_service_is_reported_as_unavailable() {
        let sandbox_kind = SandboxKind::HostSystem;
        let unreachable_bus = Err(zbus::Error::Address("no bus here".to_owned()));
        let live_tuning = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(live_tuning_on_bus(sandbox_kind, unreachable_bus));
        assert!(matches!(
            live_tuning,
            LiveTuning::AdminServiceUnreachable(AdminCallFailure::BusCallFailed(
                zbus::Error::Address(_)
            ))
        ));
    }
}
