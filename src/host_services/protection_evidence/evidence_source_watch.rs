use futures::{Stream, StreamExt, future::ready, stream};

use crate::host_services::{
    clamav_admin_service::live_settings_client::{BASE_CLAMD_CONFIG_PATH, LIVE_OVERRIDES_PATH},
    clamav_config::clamav_host_config::{CLAMD_CONFIG_PATHS, FRESHCLAM_CONFIG_PATHS},
    clamav_programs::database_directory_status::configured_database_directory,
    desktop::flatpak_sandbox::{SandboxKind, readable_host_path},
    file_watch::watched_path_changes::{WatchedPath, WatchedPathEvent, watched_path_changes},
};

fn evidence_source_paths(sandbox_kind: SandboxKind) -> Vec<WatchedPath> {
    let config_files = CLAMD_CONFIG_PATHS
        .into_iter()
        .chain(FRESHCLAM_CONFIG_PATHS)
        .chain([BASE_CLAMD_CONFIG_PATH, LIVE_OVERRIDES_PATH])
        .map(|host_path| WatchedPath::FileEntry(readable_host_path(sandbox_kind, host_path)));
    let database_contents = WatchedPath::DirectoryContents(readable_host_path(
        sandbox_kind,
        configured_database_directory(sandbox_kind),
    ));
    config_files.chain([database_contents]).collect()
}

pub fn evidence_source_changes(
    sandbox_kind: SandboxKind,
) -> impl Stream<Item = ()> + Send + 'static {
    stream::once(ready(sandbox_kind))
        .flat_map(|sandbox_kind| watched_path_changes(&evidence_source_paths(sandbox_kind)))
        .filter_map(|path_event| {
            ready(match path_event {
                WatchedPathEvent::PathsChanged => Some(()),
                WatchedPathEvent::WatchFailed(_check_again_still_refreshes) => None,
            })
        })
}

#[cfg(test)]
mod evidence_source_watch_tests {
    use super::*;

    #[test]
    fn configs_overrides_and_the_database_folder_are_watched() {
        let watched_paths = evidence_source_paths(SandboxKind::HostSystem);
        assert!(
            watched_paths.contains(&WatchedPath::FileEntry("/etc/clamav/freshclam.conf".into()))
        );
        assert!(watched_paths.contains(&WatchedPath::FileEntry(LIVE_OVERRIDES_PATH.into())));
        assert!(
            watched_paths
                .iter()
                .any(|watched_path| matches!(watched_path, WatchedPath::DirectoryContents(_)))
        );
    }
}
