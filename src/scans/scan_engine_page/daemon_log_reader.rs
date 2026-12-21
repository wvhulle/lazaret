use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use bytesize::ByteSize;
use futures::{Stream, StreamExt, future::ready, stream};
use tokio::task::spawn_blocking;

use crate::host_services::{
    blocking_iterator_stream::blocking_iterator_stream,
    clamav_scanner::clamd_log_lines::{ClamdLogLine, parse_clamd_log_text},
    desktop::flatpak_sandbox::{SandboxKind, readable_host_path},
    file_watch::watched_path_changes::{WatchedPath, WatchedPathEvent, watched_path_changes},
    systemd_journal::{
        service_log_contents::{SHOWN_LOG_LINE_COUNT, ServiceLogContents, read_unit_journal_log},
        unit_journal_reader::appended_unit_entries,
    },
};

const DAEMON_LOG_WATCH_THREAD: &str = "daemon-log-watch";
const CHANGE_BURST_SIZE: usize = 64;
const LOG_TAIL_SIZE: ByteSize = ByteSize::kib(256);
const DEFAULT_LOG_PATHS: [&str; 2] = ["/var/log/clamav/clamd.log", "/var/log/clamd.log"];
const CLAMD_CONFIG_PATHS: [&str; 3] = [
    "/etc/clamav/clamd.conf",
    "/etc/clamd.conf",
    "/etc/clamd.d/scan.conf",
];
const DAEMON_SERVICE_UNITS: [&str; 3] = [
    "clamav-daemon.service",
    "clamd.service",
    "clamd@scan.service",
];

pub fn log_path_in_config(config_text: &str) -> Option<PathBuf> {
    config_text
        .lines()
        .map(str::trim)
        .filter_map(|config_line| config_line.strip_prefix("LogFile"))
        .filter(|config_value| config_value.starts_with(char::is_whitespace))
        .filter_map(|config_value| config_value.split_whitespace().next())
        .next_back()
        .map(PathBuf::from)
}

pub fn last_log_lines(log_text: &str, line_count: usize) -> String {
    let retained_lines = log_text.lines().rev().take(line_count).collect::<Vec<_>>();
    retained_lines
        .into_iter()
        .rev()
        .map(|log_line| format!("{log_line}\n"))
        .collect()
}

fn read_log_tail(log_path: &Path) -> Option<Vec<ClamdLogLine>> {
    let mut log_file = fs::File::open(log_path).ok()?;
    let log_length = log_file.metadata().ok()?.len();
    log_file
        .seek(SeekFrom::Start(
            log_length.saturating_sub(LOG_TAIL_SIZE.as_u64()),
        ))
        .ok()?;
    let mut tail_bytes = Vec::new();
    log_file.read_to_end(&mut tail_bytes).ok()?;
    Some(parse_clamd_log_text(&last_log_lines(
        &String::from_utf8_lossy(&tail_bytes),
        SHOWN_LOG_LINE_COUNT,
    )))
}

fn readable_log_file(sandbox_kind: SandboxKind) -> Option<PathBuf> {
    let configured_paths = CLAMD_CONFIG_PATHS
        .iter()
        .filter_map(|config_path| {
            fs::read_to_string(readable_host_path(sandbox_kind, config_path)).ok()
        })
        .filter_map(|config_text| log_path_in_config(&config_text));
    let default_paths = DEFAULT_LOG_PATHS.iter().map(PathBuf::from);
    configured_paths
        .chain(default_paths)
        .find(|log_path| fs::File::open(log_path).is_ok())
}

fn read_configured_log_file(sandbox_kind: SandboxKind) -> Option<ServiceLogContents> {
    let log_path = readable_log_file(sandbox_kind)?;
    read_log_tail(&log_path).map(|log_lines| ServiceLogContents::FromLogFile {
        log_path,
        log_lines,
    })
}

fn daemon_log_change_stream(sandbox_kind: SandboxKind) -> impl Stream<Item = ()> + Send + 'static {
    let log_file = readable_log_file(sandbox_kind);
    let journal_fallback = log_file.is_none().then_some(DAEMON_SERVICE_UNITS);
    let log_file_changes = stream::iter(log_file)
        .flat_map(|log_path| watched_path_changes(&[WatchedPath::FileEntry(log_path)]))
        .filter_map(|path_event| {
            ready(match path_event {
                WatchedPathEvent::PathsChanged => Some(()),
                WatchedPathEvent::WatchFailed(_log_stops_updating) => None,
            })
        });
    let journal_changes = stream::iter(journal_fallback).flat_map(|service_units| {
        blocking_iterator_stream(
            DAEMON_LOG_WATCH_THREAD,
            move || appended_unit_entries(&service_units),
            |_spawn_failure| (),
        )
    });
    log_file_changes.chain(journal_changes)
}

pub fn daemon_log_updates(
    sandbox_kind: SandboxKind,
) -> impl Stream<Item = ServiceLogContents> + Send + 'static {
    stream::once(read_daemon_log(sandbox_kind)).chain(
        daemon_log_change_stream(sandbox_kind)
            .ready_chunks(CHANGE_BURST_SIZE)
            .then(move |_change_burst| read_daemon_log(sandbox_kind)),
    )
}

pub async fn read_daemon_log(sandbox_kind: SandboxKind) -> ServiceLogContents {
    let file_contents = spawn_blocking(move || read_configured_log_file(sandbox_kind))
        .await
        .ok()
        .flatten();
    match file_contents {
        Some(file_contents) => file_contents,
        None => read_unit_journal_log(&DAEMON_SERVICE_UNITS).await,
    }
}

#[cfg(test)]
mod daemon_log_reader_tests {
    use super::*;
    use crate::host_services::systemd_journal::journal_log_entries::LogSeverityLevel;

    #[test]
    fn log_file_setting_is_found_and_commented_settings_are_ignored() {
        assert_eq!(
            log_path_in_config("#LogFile /old.log\nLogFile /var/log/custom.log\nLogTime yes\n"),
            Some(PathBuf::from("/var/log/custom.log"))
        );
        assert_eq!(log_path_in_config("LogFileMaxSize 2M\n"), None);
    }

    #[test]
    fn only_the_last_lines_are_kept_in_order() {
        assert_eq!(last_log_lines("one\ntwo\nthree\n", 2), "two\nthree\n");
    }

    #[test]
    fn a_log_tail_starts_at_the_end_of_large_files() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let log_path = temporary_root.path().join("clamd.log");
        let many_lines = (0..1000)
            .map(|line_number| format!("line {line_number}\n"))
            .collect::<String>();
        fs::write(&log_path, many_lines).expect("log file");
        let log_tail = read_log_tail(&log_path).expect("log tail");
        assert_eq!(log_tail.len(), SHOWN_LOG_LINE_COUNT);
        assert_eq!(
            log_tail.last(),
            Some(&ClamdLogLine::Unstamped {
                severity_level: LogSeverityLevel::Informational,
                message_text: "line 999".to_owned(),
            })
        );
    }
}
