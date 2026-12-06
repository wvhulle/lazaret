use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf};

use diesel::{dsl::max, prelude::*, sqlite::Sqlite};
use jiff::{SignedDuration, Timestamp};

use crate::host_services::{
    activity_history::activity_history_database::{ActivityHistory, ActivityHistoryFailure},
    detection_journal::detection_journal_records::{DetectionSource, JournalDetectionRecord},
    lazaret_database::database_schema::{
        background_detections, detection_journal_position, detection_resolutions,
    },
};

const REOPEN_GRACE: SignedDuration = SignedDuration::from_secs(10);
const JOURNAL_POSITION_ROW: i64 = 1;

#[derive(Queryable, Selectable)]
#[diesel(table_name = background_detections, check_for_backend(Sqlite))]
struct StoredDetectionColumns {
    detection_id: i64,
    file_path: Vec<u8>,
    signature_name: String,
    detection_sources: String,
    first_seen_unix: i64,
    last_seen_unix: i64,
    sighting_count: i64,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = detection_resolutions, check_for_backend(Sqlite))]
struct StoredResolutionColumns {
    resolution_kind: String,
    resolved_at_unix: i64,
}

#[derive(Insertable)]
#[diesel(table_name = background_detections)]
struct NewBackgroundDetection<'record> {
    file_path: &'record [u8],
    signature_name: &'record str,
    detection_id: i64,
    detection_sources: &'static str,
    first_seen_unix: i64,
    last_seen_unix: i64,
    sighting_count: i64,
}

#[diesel::dsl::auto_type]
fn detections_joined_with_resolutions() -> _ {
    background_detections::table.left_join(
        detection_resolutions::table.on(detection_resolutions::file_path
            .eq(background_detections::file_path)
            .and(detection_resolutions::signature_name.eq(background_detections::signature_name))),
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolutionKind {
    MovedToQuarantine,
    DeletedByUser,
    DismissedByUser,
}

const ALL_RESOLUTION_KINDS: [ResolutionKind; 3] = [
    ResolutionKind::MovedToQuarantine,
    ResolutionKind::DeletedByUser,
    ResolutionKind::DismissedByUser,
];

impl ResolutionKind {
    const fn stored_text(self) -> &'static str {
        match self {
            Self::MovedToQuarantine => "quarantined",
            Self::DeletedByUser => "deleted",
            Self::DismissedByUser => "dismissed",
        }
    }

    fn from_stored_text(stored_text: &str) -> Result<Self, ActivityHistoryFailure> {
        ALL_RESOLUTION_KINDS
            .into_iter()
            .find(|resolution_kind| resolution_kind.stored_text() == stored_text)
            .ok_or(ActivityHistoryFailure::StoredDetectionUnreadable)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DetectionState {
    Open,
    Resolved {
        resolution_kind: ResolutionKind,
        resolved_at: Timestamp,
    },
}

impl DetectionState {
    fn from_stored_resolution(
        stored_resolution: Option<StoredResolutionColumns>,
    ) -> Result<Self, ActivityHistoryFailure> {
        match stored_resolution {
            None => Ok(Self::Open),
            Some(resolution_columns) => Ok(Self::Resolved {
                resolution_kind: ResolutionKind::from_stored_text(
                    &resolution_columns.resolution_kind,
                )?,
                resolved_at: Timestamp::from_second(resolution_columns.resolved_at_unix)?,
            }),
        }
    }

    pub const fn awaits_user_decision(&self) -> bool {
        match self {
            Self::Open => true,
            Self::Resolved { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectionSources {
    OnAccessOnly,
    ScheduleOnly,
    OnAccessAndSchedule,
}

const ALL_DETECTION_SOURCES: [DetectionSources; 3] = [
    DetectionSources::OnAccessOnly,
    DetectionSources::ScheduleOnly,
    DetectionSources::OnAccessAndSchedule,
];

impl DetectionSources {
    const fn stored_text(self) -> &'static str {
        match self {
            Self::OnAccessOnly => "on_access",
            Self::ScheduleOnly => "scheduled_scan",
            Self::OnAccessAndSchedule => "on_access_and_scheduled_scan",
        }
    }

    fn from_stored_text(stored_text: &str) -> Result<Self, ActivityHistoryFailure> {
        ALL_DETECTION_SOURCES
            .into_iter()
            .find(|detection_sources| detection_sources.stored_text() == stored_text)
            .ok_or(ActivityHistoryFailure::StoredDetectionUnreadable)
    }

    pub const fn from_single_source(detection_source: DetectionSource) -> Self {
        match detection_source {
            DetectionSource::OnAccessScanner => Self::OnAccessOnly,
            DetectionSource::ScheduledScan => Self::ScheduleOnly,
        }
    }

    pub const fn including_source(self, detection_source: DetectionSource) -> Self {
        match (self, detection_source) {
            (
                Self::OnAccessAndSchedule,
                DetectionSource::OnAccessScanner | DetectionSource::ScheduledScan,
            )
            | (Self::OnAccessOnly, DetectionSource::ScheduledScan)
            | (Self::ScheduleOnly, DetectionSource::OnAccessScanner) => Self::OnAccessAndSchedule,
            (Self::OnAccessOnly, DetectionSource::OnAccessScanner) => Self::OnAccessOnly,
            (Self::ScheduleOnly, DetectionSource::ScheduledScan) => Self::ScheduleOnly,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredDetection {
    pub detection_id: i64,
    pub file_path: PathBuf,
    pub signature_name: String,
    pub detection_sources: DetectionSources,
    pub first_seen: Timestamp,
    pub last_seen: Timestamp,
    pub sighting_count: i64,
    pub detection_state: DetectionState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetectionSighting {
    NewlyOpened,
    RepeatOfOpen,
}

pub fn sighting_reopens_detection(
    detection_state: &DetectionState,
    observed_at: Timestamp,
) -> bool {
    match detection_state {
        DetectionState::Open => false,
        DetectionState::Resolved { resolved_at, .. } => observed_at > *resolved_at + REOPEN_GRACE,
    }
}

fn stored_detection_from_columns(
    (detection_columns, stored_resolution): (
        StoredDetectionColumns,
        Option<StoredResolutionColumns>,
    ),
) -> Result<StoredDetection, ActivityHistoryFailure> {
    Ok(StoredDetection {
        detection_id: detection_columns.detection_id,
        file_path: PathBuf::from(OsStr::from_bytes(&detection_columns.file_path)),
        signature_name: detection_columns.signature_name,
        detection_sources: DetectionSources::from_stored_text(
            &detection_columns.detection_sources,
        )?,
        first_seen: Timestamp::from_second(detection_columns.first_seen_unix)?,
        last_seen: Timestamp::from_second(detection_columns.last_seen_unix)?,
        sighting_count: detection_columns.sighting_count,
        detection_state: DetectionState::from_stored_resolution(stored_resolution)?,
    })
}

fn find_matching_detection(
    sqlite_connection: &mut SqliteConnection,
    detection_record: &JournalDetectionRecord,
) -> Result<Option<StoredDetection>, ActivityHistoryFailure> {
    detections_joined_with_resolutions()
        .filter(
            background_detections::file_path
                .eq(detection_record.file_path.as_os_str().as_bytes())
                .and(background_detections::signature_name.eq(&detection_record.signature_name)),
        )
        .select((
            StoredDetectionColumns::as_select(),
            Option::<StoredResolutionColumns>::as_select(),
        ))
        .first(sqlite_connection)
        .optional()?
        .map(stored_detection_from_columns)
        .transpose()
}

fn apply_detection_record(
    sqlite_connection: &mut SqliteConnection,
    detection_record: &JournalDetectionRecord,
) -> Result<DetectionSighting, ActivityHistoryFailure> {
    let file_path_bytes = detection_record.file_path.as_os_str().as_bytes();
    let signature_name = detection_record.signature_name.as_str();
    let observed_at_unix = detection_record.observed_at.as_second();
    let Some(existing_detection) = find_matching_detection(sqlite_connection, detection_record)?
    else {
        let highest_detection_id = background_detections::table
            .select(max(background_detections::detection_id))
            .first::<Option<i64>>(sqlite_connection)?;
        diesel::insert_into(background_detections::table)
            .values(NewBackgroundDetection {
                file_path: file_path_bytes,
                signature_name,
                detection_id: highest_detection_id.unwrap_or(0) + 1,
                detection_sources: DetectionSources::from_single_source(
                    detection_record.detection_source,
                )
                .stored_text(),
                first_seen_unix: observed_at_unix,
                last_seen_unix: observed_at_unix,
                sighting_count: 1,
            })
            .execute(sqlite_connection)?;
        return Ok(DetectionSighting::NewlyOpened);
    };
    diesel::update(background_detections::table.find((file_path_bytes, signature_name)))
        .set((
            background_detections::detection_sources.eq(existing_detection
                .detection_sources
                .including_source(detection_record.detection_source)
                .stored_text()),
            background_detections::last_seen_unix.eq(existing_detection
                .last_seen
                .as_second()
                .max(observed_at_unix)),
            background_detections::sighting_count.eq(background_detections::sighting_count + 1),
        ))
        .execute(sqlite_connection)?;
    if !sighting_reopens_detection(
        &existing_detection.detection_state,
        detection_record.observed_at,
    ) {
        return Ok(DetectionSighting::RepeatOfOpen);
    }
    diesel::delete(detection_resolutions::table.find((file_path_bytes, signature_name)))
        .execute(sqlite_connection)?;
    Ok(DetectionSighting::NewlyOpened)
}

impl ActivityHistory {
    pub async fn record_detection_batch(
        &self,
        detection_records: &[JournalDetectionRecord],
        journal_cursor: &str,
    ) -> Result<Vec<JournalDetectionRecord>, ActivityHistoryFailure> {
        let owned_records = detection_records.to_vec();
        let owned_cursor = journal_cursor.to_owned();
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    let mut newly_opened = Vec::new();
                    for detection_record in owned_records {
                        if apply_detection_record(transaction_connection, &detection_record)?
                            == DetectionSighting::NewlyOpened
                        {
                            newly_opened.push(detection_record);
                        }
                    }
                    diesel::replace_into(detection_journal_position::table)
                        .values((
                            detection_journal_position::position_row.eq(JOURNAL_POSITION_ROW),
                            detection_journal_position::journal_cursor.eq(owned_cursor),
                        ))
                        .execute(transaction_connection)?;
                    Ok(newly_opened)
                })
            })
            .await
    }

    pub async fn saved_journal_cursor(&self) -> Result<Option<String>, ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(|sqlite_connection| {
                Ok(detection_journal_position::table
                    .select(detection_journal_position::journal_cursor)
                    .first::<String>(sqlite_connection)
                    .optional()?)
            })
            .await
    }

    pub async fn list_detections(&self) -> Result<Vec<StoredDetection>, ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(|sqlite_connection| {
                detections_joined_with_resolutions()
                    .order((
                        background_detections::last_seen_unix.desc(),
                        background_detections::detection_id.desc(),
                    ))
                    .select((
                        StoredDetectionColumns::as_select(),
                        Option::<StoredResolutionColumns>::as_select(),
                    ))
                    .load(sqlite_connection)?
                    .into_iter()
                    .map(stored_detection_from_columns)
                    .collect()
            })
            .await
    }

    pub async fn resolve_detection(
        &self,
        detection_id: i64,
        resolution_kind: ResolutionKind,
        resolved_at: Timestamp,
    ) -> Result<(), ActivityHistoryFailure> {
        let resolved_at_unix = resolved_at.as_second();
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                diesel::replace_into(detection_resolutions::table)
                    .values(
                        background_detections::table
                            .filter(background_detections::detection_id.eq(detection_id))
                            .select((
                                background_detections::file_path,
                                background_detections::signature_name,
                                resolution_kind
                                    .stored_text()
                                    .into_sql::<diesel::sql_types::Text>(),
                                resolved_at_unix.into_sql::<diesel::sql_types::BigInt>(),
                            )),
                    )
                    .into_columns((
                        detection_resolutions::file_path,
                        detection_resolutions::signature_name,
                        detection_resolutions::resolution_kind,
                        detection_resolutions::resolved_at_unix,
                    ))
                    .execute(sqlite_connection)?;
                Ok(())
            })
            .await
    }
}

#[cfg(test)]
mod detection_history_store_tests {
    use diesel::connection::SimpleConnection;

    use super::*;

    const FIRST_SEEN: Timestamp = Timestamp::constant(1_793_869_222, 0);

    fn detection_record(observed_at: Timestamp) -> JournalDetectionRecord {
        JournalDetectionRecord {
            observed_at,
            detection_source: DetectionSource::OnAccessScanner,
            file_path: PathBuf::from(OsStr::from_bytes(b"/home/user/Downloads/a\xff.exe")),
            signature_name: "Win.Test-1".to_owned(),
        }
    }

    fn open_test_connection(temporary_root: &tempfile::TempDir) -> SqliteConnection {
        SqliteConnection::establish(
            temporary_root
                .path()
                .join("lazaret.db")
                .to_str()
                .expect("utf-8 path"),
        )
        .expect("database")
    }

    fn temporary_history() -> (tempfile::TempDir, ActivityHistory) {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let activity_history =
            ActivityHistory::at_database_path(temporary_root.path().join("lazaret.db"));
        (temporary_root, activity_history)
    }

    #[tokio::test]
    async fn repeated_lines_for_one_file_become_one_counted_detection() {
        let (_temporary_root, activity_history) = temporary_history();
        let repeated_records = [
            detection_record(FIRST_SEEN),
            detection_record(FIRST_SEEN + SignedDuration::from_secs(1)),
            detection_record(FIRST_SEEN + SignedDuration::from_secs(3)),
        ];
        let newly_opened = activity_history
            .record_detection_batch(&repeated_records, "cursor-a")
            .await
            .expect("recorded");
        assert_eq!(newly_opened.len(), 1);
        let stored_detections = activity_history.list_detections().await.expect("listed");
        assert_eq!(stored_detections.len(), 1);
        assert_eq!(stored_detections[0].sighting_count, 3);
        assert_eq!(stored_detections[0].first_seen, FIRST_SEEN);
        assert_eq!(
            stored_detections[0].last_seen,
            FIRST_SEEN + SignedDuration::from_secs(3)
        );
        assert_eq!(
            stored_detections[0].file_path,
            repeated_records[0].file_path
        );
    }

    #[tokio::test]
    async fn the_journal_cursor_is_saved_with_the_batch() {
        let (_temporary_root, activity_history) = temporary_history();
        assert_eq!(
            activity_history.saved_journal_cursor().await.expect("read"),
            None
        );
        activity_history
            .record_detection_batch(&[detection_record(FIRST_SEEN)], "cursor-a")
            .await
            .expect("recorded");
        activity_history
            .record_detection_batch(
                &[detection_record(FIRST_SEEN + SignedDuration::from_secs(1))],
                "cursor-b",
            )
            .await
            .expect("recorded");
        assert_eq!(
            activity_history.saved_journal_cursor().await.expect("read"),
            Some("cursor-b".to_owned())
        );
    }

    async fn only_detection_state(activity_history: &ActivityHistory) -> DetectionState {
        activity_history.list_detections().await.expect("listed")[0]
            .detection_state
            .clone()
    }

    #[tokio::test]
    async fn every_resolution_kind_is_stored_with_its_resolution_time() {
        for resolution_kind in [
            ResolutionKind::MovedToQuarantine,
            ResolutionKind::DeletedByUser,
            ResolutionKind::DismissedByUser,
        ] {
            let (_temporary_root, activity_history) = temporary_history();
            activity_history
                .record_detection_batch(&[detection_record(FIRST_SEEN)], "cursor-a")
                .await
                .expect("recorded");
            assert_eq!(
                only_detection_state(&activity_history).await,
                DetectionState::Open
            );
            let detection_id =
                activity_history.list_detections().await.expect("listed")[0].detection_id;
            let resolved_at = FIRST_SEEN + SignedDuration::from_secs(5);
            activity_history
                .resolve_detection(detection_id, resolution_kind, resolved_at)
                .await
                .expect("resolved");
            assert_eq!(
                only_detection_state(&activity_history).await,
                DetectionState::Resolved {
                    resolution_kind,
                    resolved_at,
                }
            );
        }
    }

    #[tokio::test]
    async fn only_a_later_sighting_reopens_a_resolved_detection() {
        let (_temporary_root, activity_history) = temporary_history();
        activity_history
            .record_detection_batch(&[detection_record(FIRST_SEEN)], "cursor-a")
            .await
            .expect("recorded");
        let detection_id =
            activity_history.list_detections().await.expect("listed")[0].detection_id;
        let resolved_at = FIRST_SEEN + SignedDuration::from_secs(5);
        activity_history
            .resolve_detection(detection_id, ResolutionKind::MovedToQuarantine, resolved_at)
            .await
            .expect("resolved");
        let trailing_sighting = activity_history
            .record_detection_batch(
                &[detection_record(FIRST_SEEN + SignedDuration::from_secs(6))],
                "cursor-b",
            )
            .await
            .expect("recorded");
        assert!(trailing_sighting.is_empty());
        assert_eq!(
            only_detection_state(&activity_history).await,
            DetectionState::Resolved {
                resolution_kind: ResolutionKind::MovedToQuarantine,
                resolved_at,
            }
        );
        let later_download = activity_history
            .record_detection_batch(
                &[detection_record(
                    FIRST_SEEN + SignedDuration::from_secs(600),
                )],
                "cursor-c",
            )
            .await
            .expect("recorded");
        assert_eq!(later_download.len(), 1);
        assert_eq!(
            only_detection_state(&activity_history).await,
            DetectionState::Open
        );
    }

    #[test]
    fn the_grace_period_decides_whether_a_sighting_reopens() {
        let resolved_state = DetectionState::Resolved {
            resolution_kind: ResolutionKind::DismissedByUser,
            resolved_at: FIRST_SEEN,
        };
        assert!(!sighting_reopens_detection(
            &resolved_state,
            FIRST_SEEN + REOPEN_GRACE
        ));
        assert!(sighting_reopens_detection(
            &resolved_state,
            FIRST_SEEN + REOPEN_GRACE + SignedDuration::from_secs(1)
        ));
        assert!(!sighting_reopens_detection(
            &DetectionState::Open,
            FIRST_SEEN + SignedDuration::from_secs(600)
        ));
    }

    struct SourceMergeCase {
        existing_sources: DetectionSources,
        new_source: DetectionSource,
        merged_sources: DetectionSources,
    }

    #[test]
    fn merging_sources_keeps_every_scanner_that_saw_the_file() {
        let merge_cases = [
            SourceMergeCase {
                existing_sources: DetectionSources::OnAccessOnly,
                new_source: DetectionSource::OnAccessScanner,
                merged_sources: DetectionSources::OnAccessOnly,
            },
            SourceMergeCase {
                existing_sources: DetectionSources::OnAccessOnly,
                new_source: DetectionSource::ScheduledScan,
                merged_sources: DetectionSources::OnAccessAndSchedule,
            },
            SourceMergeCase {
                existing_sources: DetectionSources::ScheduleOnly,
                new_source: DetectionSource::ScheduledScan,
                merged_sources: DetectionSources::ScheduleOnly,
            },
            SourceMergeCase {
                existing_sources: DetectionSources::ScheduleOnly,
                new_source: DetectionSource::OnAccessScanner,
                merged_sources: DetectionSources::OnAccessAndSchedule,
            },
            SourceMergeCase {
                existing_sources: DetectionSources::OnAccessAndSchedule,
                new_source: DetectionSource::ScheduledScan,
                merged_sources: DetectionSources::OnAccessAndSchedule,
            },
        ];
        merge_cases.into_iter().for_each(|merge_case| {
            assert_eq!(
                merge_case
                    .existing_sources
                    .including_source(merge_case.new_source),
                merge_case.merged_sources
            );
        });
    }

    #[tokio::test]
    async fn sightings_from_both_scanners_are_merged_in_storage() {
        let (_temporary_root, activity_history) = temporary_history();
        let scheduled_record = JournalDetectionRecord {
            detection_source: DetectionSource::ScheduledScan,
            ..detection_record(FIRST_SEEN + SignedDuration::from_secs(1))
        };
        activity_history
            .record_detection_batch(
                &[detection_record(FIRST_SEEN), scheduled_record],
                "cursor-a",
            )
            .await
            .expect("recorded");
        assert_eq!(
            activity_history.list_detections().await.expect("listed")[0].detection_sources,
            DetectionSources::OnAccessAndSchedule
        );
    }

    #[tokio::test]
    async fn another_file_or_signature_is_another_detection_with_its_own_id() {
        let (_temporary_root, activity_history) = temporary_history();
        let other_signature = JournalDetectionRecord {
            signature_name: "Win.Test-2".to_owned(),
            ..detection_record(FIRST_SEEN)
        };
        let other_file = JournalDetectionRecord {
            file_path: PathBuf::from("/home/user/Downloads/b.exe"),
            ..detection_record(FIRST_SEEN)
        };
        activity_history
            .record_detection_batch(
                &[
                    detection_record(FIRST_SEEN),
                    other_signature,
                    other_file,
                    detection_record(FIRST_SEEN + SignedDuration::from_secs(1)),
                ],
                "cursor-a",
            )
            .await
            .expect("recorded");
        let mut detection_ids = activity_history
            .list_detections()
            .await
            .expect("listed")
            .into_iter()
            .map(|stored_detection| stored_detection.detection_id)
            .collect::<Vec<_>>();
        detection_ids.sort_unstable();
        assert_eq!(detection_ids, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn the_screenshot_fixture_loads_as_typed_detections() {
        let (temporary_root, activity_history) = temporary_history();
        assert!(
            activity_history
                .list_detections()
                .await
                .expect("created")
                .is_empty()
        );
        let mut fixture_connection = open_test_connection(&temporary_root);
        fixture_connection
            .batch_execute(
                &include_str!("../../../xtask/assets/detections-seed.sql")
                    .replace(
                        "@UNRESOLVED_PATH@",
                        "'/home/alex/Downloads/invoice.pdf.exe'",
                    )
                    .replace(
                        "@SCHEDULED_PATH@",
                        "'/home/alex/Downloads/setup-helper.bin'",
                    ),
            )
            .expect("fixture rows");
        drop(fixture_connection);
        let fixture_detections = activity_history.list_detections().await.expect("listed");
        assert_eq!(
            fixture_detections
                .iter()
                .map(|stored_detection| (
                    stored_detection.detection_sources,
                    stored_detection.detection_state.awaits_user_decision()
                ))
                .collect::<Vec<_>>(),
            vec![
                (DetectionSources::OnAccessOnly, true),
                (DetectionSources::ScheduleOnly, true),
                (DetectionSources::OnAccessOnly, false),
            ]
        );
    }

    #[tokio::test]
    async fn the_detection_schema_refuses_rows_that_cannot_exist() {
        let (temporary_root, activity_history) = temporary_history();
        activity_history.list_detections().await.expect("created");
        let mut checked_connection = open_test_connection(&temporary_root);
        checked_connection
            .batch_execute("PRAGMA foreign_keys = ON")
            .expect("foreign keys");
        diesel::insert_into(background_detections::table)
            .values(NewBackgroundDetection {
                file_path: b"/a",
                signature_name: "Sig-1",
                detection_id: 1,
                detection_sources: "on_access",
                first_seen_unix: 10,
                last_seen_unix: 20,
                sighting_count: 2,
            })
            .execute(&mut checked_connection)
            .expect("valid row");
        [
            "INSERT INTO background_detections VALUES (CAST('/a' AS BLOB), 'Sig-1', 2, \
             'on_access', 10, 20, 2)",
            "INSERT INTO background_detections VALUES (CAST('/b' AS BLOB), 'Sig-1', 1, \
             'on_access', 10, 20, 2)",
            "INSERT INTO background_detections VALUES (CAST('/b' AS BLOB), 'Sig-1', 2, 'none', \
             10, 20, 2)",
            "INSERT INTO background_detections VALUES (CAST('/b' AS BLOB), 'Sig-1', 2, \
             'on_access', 10, 20, 0)",
            "INSERT INTO background_detections VALUES (CAST('/b' AS BLOB), 'Sig-1', 2, \
             'on_access', 30, 20, 1)",
            "INSERT INTO detection_resolutions VALUES (CAST('/a' AS BLOB), 'Sig-1', 'archived', \
             30)",
            "INSERT INTO detection_resolutions VALUES (CAST('/a' AS BLOB), 'Sig-1', \
             'quarantined', NULL)",
            "INSERT INTO detection_resolutions VALUES (CAST('/c' AS BLOB), 'Sig-1', 'deleted', 30)",
            "INSERT INTO detection_journal_position VALUES (2, 'cursor')",
        ]
        .into_iter()
        .for_each(|invalid_insert| {
            assert!(
                checked_connection.batch_execute(invalid_insert).is_err(),
                "accepted: {invalid_insert}"
            );
        });
    }
}
