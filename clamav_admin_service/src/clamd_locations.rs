use std::path::PathBuf;

use crate::settings_application::{SettingsPaths, read_lines_in_effect};

const DEFAULT_LOCAL_SOCKET: &str = "/run/clamav/clamd.ctl";
const DEFAULT_DATABASE_DIRECTORY: &str = "/var/lib/clamav";

fn configured_path(
    settings_paths: &SettingsPaths,
    setting_name: &str,
    default_path: &str,
) -> PathBuf {
    read_lines_in_effect(settings_paths)
        .ok()
        .and_then(|lines_in_effect| {
            lines_in_effect
                .values_of(setting_name)
                .first()
                .filter(|configured_value| configured_value.starts_with('/'))
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| PathBuf::from(default_path))
}

pub fn local_socket_in_config(settings_paths: &SettingsPaths) -> PathBuf {
    configured_path(settings_paths, "LocalSocket", DEFAULT_LOCAL_SOCKET)
}

pub fn database_directory_in_config(settings_paths: &SettingsPaths) -> PathBuf {
    configured_path(
        settings_paths,
        "DatabaseDirectory",
        DEFAULT_DATABASE_DIRECTORY,
    )
}
