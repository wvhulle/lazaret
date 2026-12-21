use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

use futures::{Stream, StreamExt, future::ready, stream};
use inotify::{Event, Inotify, WatchDescriptor, WatchMask};

const INOTIFY_BUFFER_SIZE: usize = 4096;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WatchedPath {
    FileEntry(PathBuf),
    DirectoryContents(PathBuf),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WatchedPathEvent {
    PathsChanged,
    WatchFailed(io::ErrorKind),
}

#[derive(Debug, Default)]
enum WatchedEntryNames {
    #[default]
    NoEntriesYet,
    NamedEntries(HashSet<OsString>),
    AnyEntry,
}

impl WatchedEntryNames {
    fn including_entry(self, entry_name: OsString) -> Self {
        match self {
            Self::NoEntriesYet => Self::NamedEntries(HashSet::from([entry_name])),
            Self::NamedEntries(mut entry_names) => {
                entry_names.insert(entry_name);
                Self::NamedEntries(entry_names)
            }
            Self::AnyEntry => Self::AnyEntry,
        }
    }

    fn matches(&self, changed_entry: Option<&OsString>) -> bool {
        match (self, changed_entry) {
            (Self::AnyEntry, _) => true,
            (Self::NamedEntries(entry_names), Some(entry_name)) => entry_names.contains(entry_name),
            (Self::NamedEntries(_) | Self::NoEntriesYet, _) => false,
        }
    }
}

struct DirectoryWatch {
    watched_directory: PathBuf,
    entry_names: WatchedEntryNames,
}

fn directory_watches(watched_paths: &[WatchedPath]) -> Vec<DirectoryWatch> {
    watched_paths
        .iter()
        .filter_map(|watched_path| match watched_path {
            WatchedPath::FileEntry(file_path) => Some(DirectoryWatch {
                watched_directory: file_path.parent()?.to_path_buf(),
                entry_names: WatchedEntryNames::NoEntriesYet
                    .including_entry(file_path.file_name()?.to_os_string()),
            }),
            WatchedPath::DirectoryContents(directory_path) => Some(DirectoryWatch {
                watched_directory: directory_path.clone(),
                entry_names: WatchedEntryNames::AnyEntry,
            }),
        })
        .fold(
            HashMap::<PathBuf, WatchedEntryNames>::new(),
            |mut merged_watches, directory_watch| {
                let merged_names = merged_watches
                    .remove(&directory_watch.watched_directory)
                    .unwrap_or_default();
                let combined_names = match directory_watch.entry_names {
                    WatchedEntryNames::AnyEntry => WatchedEntryNames::AnyEntry,
                    WatchedEntryNames::NamedEntries(entry_names) => entry_names
                        .into_iter()
                        .fold(merged_names, WatchedEntryNames::including_entry),
                    WatchedEntryNames::NoEntriesYet => merged_names,
                };
                merged_watches.insert(directory_watch.watched_directory, combined_names);
                merged_watches
            },
        )
        .into_iter()
        .map(|(watched_directory, entry_names)| DirectoryWatch {
            watched_directory,
            entry_names,
        })
        .collect()
}

fn add_directory_watch(
    inotify: &Inotify,
    watched_directory: &Path,
) -> io::Result<Option<WatchDescriptor>> {
    let watch_mask = WatchMask::MODIFY
        | WatchMask::CLOSE_WRITE
        | WatchMask::CREATE
        | WatchMask::MOVED_TO
        | WatchMask::MOVED_FROM
        | WatchMask::DELETE;
    match inotify.watches().add(watched_directory, watch_mask) {
        Err(watch_failure) if watch_failure.kind() == io::ErrorKind::NotFound => Ok(None),
        added_watch => added_watch.map(Some),
    }
}

fn changed_path_event(
    entry_names_by_watch: &HashMap<WatchDescriptor, WatchedEntryNames>,
    inotify_event: io::Result<Event<OsString>>,
) -> Option<WatchedPathEvent> {
    match inotify_event {
        Ok(directory_event) => entry_names_by_watch
            .get(&directory_event.wd)
            .filter(|entry_names| entry_names.matches(directory_event.name.as_ref()))
            .map(|_matching_names| WatchedPathEvent::PathsChanged),
        Err(read_failure) => Some(WatchedPathEvent::WatchFailed(read_failure.kind())),
    }
}

fn watched_path_events(
    watched_paths: &[WatchedPath],
) -> io::Result<impl Stream<Item = WatchedPathEvent> + Send + 'static + use<>> {
    let inotify = Inotify::init()?;
    let entry_names_by_watch = directory_watches(watched_paths)
        .into_iter()
        .map(
            |directory_watch| -> io::Result<Option<(WatchDescriptor, WatchedEntryNames)>> {
                let added_watch =
                    add_directory_watch(&inotify, &directory_watch.watched_directory)?;
                Ok(added_watch
                    .map(|watch_descriptor| (watch_descriptor, directory_watch.entry_names)))
            },
        )
        .filter_map(Result::transpose)
        .collect::<io::Result<HashMap<_, _>>>()?;
    let inotify_events = inotify.into_event_stream(vec![0_u8; INOTIFY_BUFFER_SIZE])?;
    Ok(inotify_events.filter_map(move |inotify_event| {
        ready(changed_path_event(&entry_names_by_watch, inotify_event))
    }))
}

pub fn watched_path_changes(
    watched_paths: &[WatchedPath],
) -> impl Stream<Item = WatchedPathEvent> + Send + 'static + use<> {
    let watch_setup = watched_path_events(watched_paths);
    let setup_failure = watch_setup
        .as_ref()
        .err()
        .map(|setup_failure| WatchedPathEvent::WatchFailed(setup_failure.kind()));
    stream::iter(setup_failure).chain(stream::iter(watch_setup).flatten())
}

#[cfg(test)]
mod watched_path_changes_tests {
    use std::{fs, pin::pin, time::Duration};

    use super::*;

    const EVENT_WAIT: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn changing_a_watched_file_is_reported_and_other_files_are_not() {
        let watched_directory = tempfile::tempdir().expect("watched directory");
        let watched_file = watched_directory.path().join("clamd.conf");
        let mut path_changes = pin!(watched_path_changes(&[WatchedPath::FileEntry(
            watched_file.clone(),
        )]));
        fs::write(watched_directory.path().join("freshclam.conf"), b"other\n").expect("other");
        assert!(
            tokio::time::timeout(Duration::from_millis(200), path_changes.next())
                .await
                .is_err()
        );
        fs::write(&watched_file, b"LogFile /var/log/clamd.log\n").expect("watched file");
        assert_eq!(
            tokio::time::timeout(EVENT_WAIT, path_changes.next()).await,
            Ok(Some(WatchedPathEvent::PathsChanged))
        );
    }

    #[tokio::test]
    async fn any_entry_of_a_watched_directory_is_reported() {
        let watched_directory = tempfile::tempdir().expect("watched directory");
        let mut path_changes = pin!(watched_path_changes(&[WatchedPath::DirectoryContents(
            watched_directory.path().to_path_buf(),
        )]));
        fs::write(watched_directory.path().join("main.cvd"), b"signatures").expect("database");
        assert_eq!(
            tokio::time::timeout(EVENT_WAIT, path_changes.next()).await,
            Ok(Some(WatchedPathEvent::PathsChanged))
        );
    }

    #[tokio::test]
    async fn a_missing_directory_is_skipped() {
        let watched_directory = tempfile::tempdir().expect("watched directory");
        let existing_file = watched_directory.path().join("clamd.conf");
        let mut path_changes = pin!(watched_path_changes(&[
            WatchedPath::FileEntry(PathBuf::from("/nonexistent/lazaret/clamd.conf")),
            WatchedPath::FileEntry(existing_file.clone()),
        ]));
        fs::write(&existing_file, b"\n").expect("watched file");
        assert_eq!(
            tokio::time::timeout(EVENT_WAIT, path_changes.next()).await,
            Ok(Some(WatchedPathEvent::PathsChanged))
        );
    }
}
