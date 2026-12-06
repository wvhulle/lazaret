use std::{collections::BTreeMap, num::NonZeroU64, path::PathBuf};

use diesel::{dsl::max, prelude::*, sqlite::Sqlite};
use jiff::Timestamp;

use crate::host_services::{
    clamav_scanner::{
        scan_progress_events::ThreatFindings, scanner_output_parser::sanitize_scanner_line,
    },
    lazaret_database::{
        database_migration_runner::DatabaseMigrationFailure,
        database_schema::{
            activity_entries, scan_activities, scan_activity_targets, scan_inspections,
            scan_threat_counts,
        },
        locked_database_connection::{
            DatabasePathNotUtf8, LockedDatabaseConnection, open_locked_connection,
        },
    },
    quarantine_vault::quarantine_file_moves::QuarantineMoveFailure,
};

const MAXIMUM_RETAINED_ENTRIES: i64 = 10_000;
const ENTRIES_KEEPING_OUTPUT: i64 = 200;

#[derive(Debug, thiserror::Error)]
pub enum ActivityHistoryFailure {
    #[error("the history database failed: {0}")]
    DatabaseFailed(#[from] diesel::result::Error),
    #[error("the history database could not be opened: {0}")]
    DatabaseOpeningFailed(#[from] diesel::ConnectionError),
    #[error("the history file is unavailable: {0}")]
    HistoryFileUnavailable(#[from] QuarantineMoveFailure),
    #[error("the history file check stopped unexpectedly: {0}")]
    HistoryFileCheckInterrupted(#[from] tokio::task::JoinError),
    #[error("checking the detected files stopped unexpectedly: {0}")]
    DetectedFileCheckInterrupted(tokio::task::JoinError),
    #[error("the history database path is not valid UTF-8")]
    DatabasePathNotUtf8,
    #[error("a stored history entry has an unknown status")]
    StoredStatusUnknown,
    #[error("a stored history entry has an unknown scan origin")]
    StoredOriginUnknown,
    #[error("a stored scan entry lacks its scan details, or an update entry has them")]
    StoredScanDetailsInconsistent,
    #[error("a stored detection has an unknown source or resolution")]
    StoredDetectionUnreadable,
    #[error("a stored submission has an unknown service, kind or status")]
    StoredSubmissionUnreadable,
    #[error("a stored history entry has an impossible time: {0}")]
    StoredTimeInvalid(#[from] jiff::Error),
    #[error("the history lock is unavailable: {0}")]
    HistoryLockUnavailable(#[from] std::io::Error),
    #[error("the history database could not be prepared: {0}")]
    HistorySchemaUnusable(#[from] DatabaseMigrationFailure),
    #[error(transparent)]
    TrustEntryRefused(#[from] clamd_configuration::trust_entry_names::TrustEntryRefusal),
    #[error("the file is too large to record")]
    ContentSizeUnstorable,
    #[error("a stored trusted file has an impossible size")]
    StoredTrustUnreadable,
}

impl From<DatabasePathNotUtf8> for ActivityHistoryFailure {
    fn from(_unreadable_path: DatabasePathNotUtf8) -> Self {
        Self::DatabasePathNotUtf8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FoundThreatCount {
    CountedThreats { threat_count: NonZeroU64 },
    UncountedThreats,
}

impl FoundThreatCount {
    pub fn from_findings(threat_findings: &ThreatFindings) -> Option<Self> {
        match threat_findings {
            ThreatFindings::NoThreatsFound => None,
            ThreatFindings::AttributedThreats(attributed_threats) => Some(Self::CountedThreats {
                threat_count: attributed_threats.threat_count(),
            }),
            ThreatFindings::UnattributedThreatsOnly => Some(Self::UncountedThreats),
        }
    }

    const fn exported_count(self) -> u64 {
        match self {
            Self::CountedThreats { threat_count } => threat_count.get(),
            Self::UncountedThreats => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanActivityStatus {
    ScanClean,
    ScanInfected { found_threats: FoundThreatCount },
    ScanFailed,
    ScanCancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanOrigin {
    ManualScan,
    ScheduledScan,
    DeviceScan,
}

const ALL_SCAN_ORIGINS: [ScanOrigin; 3] = [
    ScanOrigin::ManualScan,
    ScanOrigin::ScheduledScan,
    ScanOrigin::DeviceScan,
];

impl ScanOrigin {
    pub const fn stored_origin_text(self) -> &'static str {
        match self {
            Self::ManualScan => "manual_scan",
            Self::ScheduledScan => "scheduled_scan",
            Self::DeviceScan => "device_scan",
        }
    }

    pub fn from_stored_origin_text(stored_text: &str) -> Result<Self, ActivityHistoryFailure> {
        ALL_SCAN_ORIGINS
            .into_iter()
            .find(|scan_origin| scan_origin.stored_origin_text() == stored_text)
            .ok_or(ActivityHistoryFailure::StoredOriginUnknown)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateActivityStatus {
    UpdateApplied,
    UpdateAlreadyCurrent,
    UpdateRequested,
    UpdateResultUnknown,
    UpdateFailed,
    UpdateCancelled,
}

const ALL_UPDATE_STATUSES: [UpdateActivityStatus; 6] = [
    UpdateActivityStatus::UpdateApplied,
    UpdateActivityStatus::UpdateAlreadyCurrent,
    UpdateActivityStatus::UpdateRequested,
    UpdateActivityStatus::UpdateResultUnknown,
    UpdateActivityStatus::UpdateFailed,
    UpdateActivityStatus::UpdateCancelled,
];

impl UpdateActivityStatus {
    const fn stored_status_text(self) -> &'static str {
        match self {
            Self::UpdateApplied => "update_applied",
            Self::UpdateAlreadyCurrent => "update_already_current",
            Self::UpdateRequested => "update_requested",
            Self::UpdateResultUnknown => "update_result_unknown",
            Self::UpdateFailed => "update_failed",
            Self::UpdateCancelled => "update_cancelled",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActivityRecord {
    ScanActivity {
        scan_targets: Vec<PathBuf>,
        inspected_file_count: u64,
        scan_status: ScanActivityStatus,
        scan_origin: ScanOrigin,
    },
    SkippedScan {
        scan_targets: Vec<PathBuf>,
    },
    UpdateActivity {
        update_status: UpdateActivityStatus,
    },
}

const SCAN_TARGET_SEPARATOR: char = '\n';

fn exported_scan_targets(scan_targets: &[PathBuf]) -> String {
    scan_targets
        .iter()
        .map(|scan_target| sanitize_scanner_line(&scan_target.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(&SCAN_TARGET_SEPARATOR.to_string())
}

fn stored_target_paths(scan_targets: &[PathBuf]) -> Vec<String> {
    scan_targets
        .iter()
        .map(|scan_target| sanitize_scanner_line(&scan_target.to_string_lossy()))
        .filter(|target_text| !target_text.is_empty())
        .collect()
}

pub struct ExportedActivityColumns {
    pub activity_status: &'static str,
    pub activity_targets: String,
    pub inspected_file_count: u64,
    pub threat_count: u64,
}

struct StoredScanDetails {
    scan_status_text: &'static str,
    scan_origin: ScanOrigin,
    target_paths: Vec<String>,
    scan_inspection: ScanInspection,
}

enum ScanInspection {
    InspectionNotRun,
    InspectedFiles {
        inspected_file_count: u64,
        stored_threat_count: StoredThreatCount,
    },
}

enum StoredThreatCount {
    NoThreatCountRow,
    ThreatCountRow { threat_count: NonZeroU64 },
}

enum StoredActivityDetails {
    UpdateWithoutDetails,
    ScanWithDetails(StoredScanDetails),
}

impl ActivityRecord {
    pub const fn stored_status_text(&self) -> &'static str {
        match self {
            Self::ScanActivity { scan_status, .. } => match scan_status {
                ScanActivityStatus::ScanClean => "scan_clean",
                ScanActivityStatus::ScanInfected { .. } => "scan_infected",
                ScanActivityStatus::ScanFailed => "scan_failed",
                ScanActivityStatus::ScanCancelled => "scan_cancelled",
            },
            Self::SkippedScan { .. } => "scan_skipped",
            Self::UpdateActivity { update_status } => update_status.stored_status_text(),
        }
    }

    pub fn scan_targets(&self) -> &[PathBuf] {
        match self {
            Self::ScanActivity { scan_targets, .. } | Self::SkippedScan { scan_targets } => {
                scan_targets
            }
            Self::UpdateActivity { .. } => &[],
        }
    }

    const fn exported_inspected_file_count(&self) -> u64 {
        match self {
            Self::ScanActivity {
                inspected_file_count,
                ..
            } => *inspected_file_count,
            Self::SkippedScan { .. } | Self::UpdateActivity { .. } => 0,
        }
    }

    const fn exported_threat_count(&self) -> u64 {
        match self {
            Self::ScanActivity {
                scan_status: ScanActivityStatus::ScanInfected { found_threats },
                ..
            } => found_threats.exported_count(),
            Self::ScanActivity { .. } | Self::SkippedScan { .. } | Self::UpdateActivity { .. } => 0,
        }
    }

    pub fn exported_columns(&self) -> ExportedActivityColumns {
        ExportedActivityColumns {
            activity_status: self.stored_status_text(),
            activity_targets: exported_scan_targets(self.scan_targets()),
            inspected_file_count: self.exported_inspected_file_count(),
            threat_count: self.exported_threat_count(),
        }
    }

    fn stored_details(&self) -> StoredActivityDetails {
        match self {
            Self::ScanActivity {
                scan_targets,
                inspected_file_count,
                scan_status,
                scan_origin,
            } => StoredActivityDetails::ScanWithDetails(StoredScanDetails {
                scan_status_text: self.stored_status_text(),
                scan_origin: *scan_origin,
                target_paths: stored_target_paths(scan_targets),
                scan_inspection: ScanInspection::InspectedFiles {
                    inspected_file_count: *inspected_file_count,
                    stored_threat_count: match scan_status {
                        ScanActivityStatus::ScanInfected {
                            found_threats: FoundThreatCount::CountedThreats { threat_count },
                        } => StoredThreatCount::ThreatCountRow {
                            threat_count: *threat_count,
                        },
                        ScanActivityStatus::ScanInfected {
                            found_threats: FoundThreatCount::UncountedThreats,
                        }
                        | ScanActivityStatus::ScanClean
                        | ScanActivityStatus::ScanFailed
                        | ScanActivityStatus::ScanCancelled => StoredThreatCount::NoThreatCountRow,
                    },
                },
            }),
            Self::SkippedScan { scan_targets } => {
                StoredActivityDetails::ScanWithDetails(StoredScanDetails {
                    scan_status_text: self.stored_status_text(),
                    scan_origin: ScanOrigin::ScheduledScan,
                    target_paths: stored_target_paths(scan_targets),
                    scan_inspection: ScanInspection::InspectionNotRun,
                })
            }
            Self::UpdateActivity { .. } => StoredActivityDetails::UpdateWithoutDetails,
        }
    }
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = activity_entries, check_for_backend(Sqlite))]
struct ActivityEntryColumns {
    entry_id: i64,
    started_at_unix: i64,
    activity_status: String,
    duration_millis: i64,
    activity_output: String,
}

#[derive(Insertable)]
#[diesel(table_name = scan_activities)]
struct ScanActivityColumns {
    entry_id: i64,
    activity_status: &'static str,
    scan_origin: &'static str,
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = scan_activity_targets, check_for_backend(Sqlite))]
struct ScanTargetColumns {
    entry_id: i64,
    target_position: i64,
    target_path: String,
}

#[derive(Insertable)]
#[diesel(table_name = scan_inspections)]
struct ScanInspectionColumns {
    entry_id: i64,
    activity_status: &'static str,
    inspected_file_count: i64,
}

#[derive(Insertable)]
#[diesel(table_name = scan_threat_counts)]
struct ScanThreatCountColumns {
    entry_id: i64,
    activity_status: &'static str,
    threat_count: i64,
}

struct JoinedScanColumns {
    scan_origin_text: Option<String>,
    inspected_file_count: Option<i64>,
    threat_count: Option<i64>,
}

pub(crate) fn storable_count(count_value: u64) -> i64 {
    i64::try_from(count_value).unwrap_or(i64::MAX)
}

pub(crate) fn stored_unsigned_value(stored_value: i64) -> Result<u64, ActivityHistoryFailure> {
    u64::try_from(stored_value).map_err(|negative_value| {
        ActivityHistoryFailure::DatabaseFailed(diesel::result::Error::DeserializationError(
            Box::new(negative_value),
        ))
    })
}

fn activity_record_from_columns(
    stored_status: &str,
    joined_scan_columns: JoinedScanColumns,
    scan_targets: Vec<PathBuf>,
) -> Result<ActivityRecord, ActivityHistoryFailure> {
    let scan_origin_text = joined_scan_columns.scan_origin_text;
    let inspected_file_count = joined_scan_columns
        .inspected_file_count
        .map(stored_unsigned_value)
        .transpose()?;
    let threat_count = joined_scan_columns
        .threat_count
        .map(stored_unsigned_value)
        .transpose()?;
    if let Some(update_status) = ALL_UPDATE_STATUSES
        .into_iter()
        .find(|update_status| update_status.stored_status_text() == stored_status)
    {
        return match scan_origin_text {
            None => Ok(ActivityRecord::UpdateActivity { update_status }),
            Some(_) => Err(ActivityHistoryFailure::StoredScanDetailsInconsistent),
        };
    }
    let scan_origin = match scan_origin_text {
        Some(origin_text) => ScanOrigin::from_stored_origin_text(&origin_text)?,
        None => return Err(ActivityHistoryFailure::StoredScanDetailsInconsistent),
    };
    let ran_scan = |inspected_file_count, scan_status| ActivityRecord::ScanActivity {
        scan_targets: scan_targets.clone(),
        inspected_file_count,
        scan_status,
        scan_origin,
    };
    match (stored_status, inspected_file_count, threat_count) {
        ("scan_skipped", None, None) => Ok(ActivityRecord::SkippedScan {
            scan_targets: scan_targets.clone(),
        }),
        ("scan_clean", Some(inspected_file_count), None) => Ok(ran_scan(
            inspected_file_count,
            ScanActivityStatus::ScanClean,
        )),
        ("scan_failed", Some(inspected_file_count), None) => Ok(ran_scan(
            inspected_file_count,
            ScanActivityStatus::ScanFailed,
        )),
        ("scan_cancelled", Some(inspected_file_count), None) => Ok(ran_scan(
            inspected_file_count,
            ScanActivityStatus::ScanCancelled,
        )),
        ("scan_infected", Some(inspected_file_count), None) => Ok(ran_scan(
            inspected_file_count,
            ScanActivityStatus::ScanInfected {
                found_threats: FoundThreatCount::UncountedThreats,
            },
        )),
        ("scan_infected", Some(inspected_file_count), Some(stored_count)) => {
            NonZeroU64::new(stored_count)
                .map(|threat_count| {
                    ran_scan(
                        inspected_file_count,
                        ScanActivityStatus::ScanInfected {
                            found_threats: FoundThreatCount::CountedThreats { threat_count },
                        },
                    )
                })
                .ok_or(ActivityHistoryFailure::StoredScanDetailsInconsistent)
        }
        (
            "scan_skipped" | "scan_clean" | "scan_failed" | "scan_cancelled" | "scan_infected",
            _stored_inspection,
            _stored_threats,
        ) => Err(ActivityHistoryFailure::StoredScanDetailsInconsistent),
        (_unknown_status, _stored_inspection, _stored_threats) => {
            Err(ActivityHistoryFailure::StoredStatusUnknown)
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewActivityEntry {
    pub started_at: Timestamp,
    pub activity_record: ActivityRecord,
    pub duration_millis: u64,
    pub activity_output: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityEntryRecord {
    pub entry_id: i64,
    pub started_at: Timestamp,
    pub activity_record: ActivityRecord,
    pub duration_millis: u64,
    pub activity_output: String,
}

fn activity_entry_from_columns(
    entry_columns: ActivityEntryColumns,
    joined_scan_columns: JoinedScanColumns,
    targets_by_entry: &mut BTreeMap<i64, Vec<PathBuf>>,
) -> Result<ActivityEntryRecord, ActivityHistoryFailure> {
    Ok(ActivityEntryRecord {
        entry_id: entry_columns.entry_id,
        started_at: Timestamp::from_second(entry_columns.started_at_unix)?,
        activity_record: activity_record_from_columns(
            &entry_columns.activity_status,
            joined_scan_columns,
            targets_by_entry
                .remove(&entry_columns.entry_id)
                .unwrap_or_default(),
        )?,
        duration_millis: stored_unsigned_value(entry_columns.duration_millis)?,
        activity_output: entry_columns.activity_output,
    })
}

fn stored_targets_by_entry(
    sqlite_connection: &mut SqliteConnection,
) -> Result<BTreeMap<i64, Vec<PathBuf>>, ActivityHistoryFailure> {
    let mut targets_by_entry = BTreeMap::<i64, Vec<PathBuf>>::new();
    scan_activity_targets::table
        .order((
            scan_activity_targets::entry_id,
            scan_activity_targets::target_position,
        ))
        .select(ScanTargetColumns::as_select())
        .load(sqlite_connection)?
        .into_iter()
        .for_each(|target_columns| {
            targets_by_entry
                .entry(target_columns.entry_id)
                .or_default()
                .push(PathBuf::from(target_columns.target_path));
        });
    Ok(targets_by_entry)
}

fn write_activity_details(
    sqlite_connection: &mut SqliteConnection,
    entry_id: i64,
    activity_record: &ActivityRecord,
) -> Result<(), ActivityHistoryFailure> {
    let StoredActivityDetails::ScanWithDetails(scan_details) = activity_record.stored_details()
    else {
        return Ok(());
    };
    diesel::insert_into(scan_activities::table)
        .values(&ScanActivityColumns {
            entry_id,
            activity_status: scan_details.scan_status_text,
            scan_origin: scan_details.scan_origin.stored_origin_text(),
        })
        .execute(sqlite_connection)?;
    let target_columns = scan_details
        .target_paths
        .into_iter()
        .enumerate()
        .map(|(target_position, target_path)| ScanTargetColumns {
            entry_id,
            target_position: i64::try_from(target_position).unwrap_or(i64::MAX),
            target_path,
        })
        .collect::<Vec<_>>();
    diesel::insert_into(scan_activity_targets::table)
        .values(&target_columns)
        .execute(sqlite_connection)?;
    let ScanInspection::InspectedFiles {
        inspected_file_count,
        stored_threat_count,
    } = scan_details.scan_inspection
    else {
        return Ok(());
    };
    diesel::insert_into(scan_inspections::table)
        .values(&ScanInspectionColumns {
            entry_id,
            activity_status: scan_details.scan_status_text,
            inspected_file_count: storable_count(inspected_file_count),
        })
        .execute(sqlite_connection)?;
    if let StoredThreatCount::ThreatCountRow { threat_count } = stored_threat_count {
        diesel::insert_into(scan_threat_counts::table)
            .values(&ScanThreatCountColumns {
                entry_id,
                activity_status: scan_details.scan_status_text,
                threat_count: storable_count(threat_count.get()),
            })
            .execute(sqlite_connection)?;
    }
    Ok(())
}

fn insert_activity_entry(
    sqlite_connection: &mut SqliteConnection,
    activity_entry: &ActivityEntryRecord,
) -> Result<(), ActivityHistoryFailure> {
    diesel::insert_into(activity_entries::table)
        .values(&ActivityEntryColumns {
            entry_id: activity_entry.entry_id,
            started_at_unix: activity_entry.started_at.as_second(),
            activity_status: activity_entry
                .activity_record
                .stored_status_text()
                .to_owned(),
            duration_millis: storable_count(activity_entry.duration_millis),
            activity_output: activity_entry.activity_output.clone(),
        })
        .execute(sqlite_connection)?;
    write_activity_details(
        sqlite_connection,
        activity_entry.entry_id,
        &activity_entry.activity_record,
    )
}

fn next_entry_id(sqlite_connection: &mut SqliteConnection) -> Result<i64, ActivityHistoryFailure> {
    let highest_entry_id = activity_entries::table
        .select(max(activity_entries::entry_id))
        .first::<Option<i64>>(sqlite_connection)?;
    Ok(highest_entry_id.unwrap_or(0) + 1)
}

fn list_activity_entries(
    sqlite_connection: &mut SqliteConnection,
) -> Result<Vec<ActivityEntryRecord>, ActivityHistoryFailure> {
    let mut targets_by_entry = stored_targets_by_entry(sqlite_connection)?;
    activity_entries::table
        .left_join(
            scan_activities::table.on(scan_activities::entry_id.eq(activity_entries::entry_id)),
        )
        .left_join(
            scan_inspections::table.on(scan_inspections::entry_id.eq(activity_entries::entry_id)),
        )
        .left_join(
            scan_threat_counts::table
                .on(scan_threat_counts::entry_id.eq(activity_entries::entry_id)),
        )
        .order((
            activity_entries::started_at_unix.desc(),
            activity_entries::entry_id.desc(),
        ))
        .select((
            ActivityEntryColumns::as_select(),
            scan_activities::scan_origin.nullable(),
            scan_inspections::inspected_file_count.nullable(),
            scan_threat_counts::threat_count.nullable(),
        ))
        .load::<(
            ActivityEntryColumns,
            Option<String>,
            Option<i64>,
            Option<i64>,
        )>(sqlite_connection)?
        .into_iter()
        .map(
            |(entry_columns, scan_origin_text, inspected_file_count, threat_count)| {
                activity_entry_from_columns(
                    entry_columns,
                    JoinedScanColumns {
                        scan_origin_text,
                        inspected_file_count,
                        threat_count,
                    },
                    &mut targets_by_entry,
                )
            },
        )
        .collect()
}

#[derive(Clone, Debug)]
pub struct ActivityHistory {
    database_path: PathBuf,
}

impl ActivityHistory {
    pub fn at_database_path(database_path: PathBuf) -> Self {
        Self { database_path }
    }

    pub(crate) async fn open_connection(
        &self,
    ) -> Result<LockedDatabaseConnection, ActivityHistoryFailure> {
        open_locked_connection(&self.database_path).await
    }

    pub async fn record_activity(
        &self,
        new_entry: NewActivityEntry,
    ) -> Result<(), ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    let entry_id = next_entry_id(transaction_connection)?;
                    insert_activity_entry(
                        transaction_connection,
                        &ActivityEntryRecord {
                            entry_id,
                            started_at: new_entry.started_at,
                            activity_record: new_entry.activity_record,
                            duration_millis: new_entry.duration_millis,
                            activity_output: new_entry.activity_output,
                        },
                    )?;
                    diesel::update(
                        activity_entries::table.filter(
                            activity_entries::entry_id.le(entry_id - ENTRIES_KEEPING_OUTPUT),
                        ),
                    )
                    .set(activity_entries::activity_output.eq(""))
                    .execute(transaction_connection)?;
                    diesel::delete(activity_entries::table.filter(
                        activity_entries::entry_id.le(entry_id - MAXIMUM_RETAINED_ENTRIES),
                    ))
                    .execute(transaction_connection)?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn list_recent_entries(
        &self,
    ) -> Result<Vec<ActivityEntryRecord>, ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(list_activity_entries)
            .await
    }

    pub async fn clear_all_entries(&self) -> Result<(), ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(|sqlite_connection| {
                diesel::delete(activity_entries::table).execute(sqlite_connection)?;
                Ok(())
            })
            .await
    }
}

#[cfg(test)]
mod activity_history_database_tests {
    use std::os::unix::fs::PermissionsExt;

    use diesel::{connection::SimpleConnection, migration::MigrationSource};
    use diesel_migrations::MigrationHarness;

    use super::*;
    use crate::host_services::lazaret_database::embedded_migration_lists::LAZARET_MIGRATIONS;

    fn scan_entry(started_at: Timestamp, activity_output: &str) -> NewActivityEntry {
        NewActivityEntry {
            started_at,
            activity_record: ActivityRecord::ScanActivity {
                scan_targets: vec![PathBuf::from("/scan/target"), PathBuf::from("/scan/other")],
                inspected_file_count: 12,
                scan_status: ScanActivityStatus::ScanInfected {
                    found_threats: FoundThreatCount::CountedThreats {
                        threat_count: NonZeroU64::new(2).expect("two threats"),
                    },
                },
                scan_origin: ScanOrigin::ManualScan,
            },
            duration_millis: 1500,
            activity_output: activity_output.to_owned(),
        }
    }

    fn inspection_connection(database_path: &std::path::Path) -> SqliteConnection {
        let mut sqlite_connection =
            SqliteConnection::establish(database_path.to_str().expect("utf-8 path"))
                .expect("database");
        sqlite_connection
            .batch_execute("PRAGMA foreign_keys = ON")
            .expect("foreign keys");
        sqlite_connection
    }

    #[tokio::test]
    async fn entries_survive_reopening_and_list_newest_first() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("lazaret.db");
        let writing_history = ActivityHistory::at_database_path(database_path.clone());
        writing_history
            .record_activity(scan_entry(Timestamp::constant(100, 0), "older"))
            .await
            .expect("older entry");
        writing_history
            .record_activity(scan_entry(Timestamp::constant(200, 0), "newer"))
            .await
            .expect("newer entry");
        drop(writing_history);
        let listed_entries = ActivityHistory::at_database_path(database_path.clone())
            .list_recent_entries()
            .await
            .expect("listed entries");
        assert_eq!(listed_entries.len(), 2);
        assert_eq!(listed_entries[0].activity_output, "newer");
        assert_eq!(
            listed_entries[0].activity_record,
            scan_entry(Timestamp::constant(200, 0), "newer").activity_record
        );
        assert_eq!(listed_entries[1].started_at, Timestamp::constant(100, 0));
        assert_eq!(
            std::fs::metadata(&database_path)
                .expect("database metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    #[tokio::test]
    async fn only_recent_entries_keep_their_output() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = ActivityHistory::at_database_path(temporary_root.path().join("lazaret.db"));
        history
            .open_connection()
            .await
            .expect("connection")
            .interact(|sqlite_connection| {
                diesel::insert_into(activity_entries::table)
                    .values(&vec![
                        ActivityEntryColumns {
                            entry_id: 1,
                            started_at_unix: 1,
                            activity_status: "update_applied".to_owned(),
                            duration_millis: 0,
                            activity_output: "stale output".to_owned(),
                        },
                        ActivityEntryColumns {
                            entry_id: 500,
                            started_at_unix: 2,
                            activity_status: "update_applied".to_owned(),
                            duration_millis: 0,
                            activity_output: "fresh".to_owned(),
                        },
                    ])
                    .execute(sqlite_connection)?;
                Ok::<_, ActivityHistoryFailure>(())
            })
            .await
            .expect("earlier entries");
        history
            .record_activity(scan_entry(Timestamp::constant(3, 0), "newest"))
            .await
            .expect("newest");
        let listed_entries = history.list_recent_entries().await.expect("listed");
        assert_eq!(listed_entries[2].activity_output, "");
        assert_eq!(listed_entries[1].activity_output, "fresh");
    }

    async fn recorded_and_listed(activity_record: ActivityRecord) -> ActivityRecord {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = ActivityHistory::at_database_path(temporary_root.path().join("lazaret.db"));
        history
            .record_activity(NewActivityEntry {
                started_at: Timestamp::constant(100, 0),
                activity_record,
                duration_millis: 0,
                activity_output: String::new(),
            })
            .await
            .expect("recorded");
        history
            .list_recent_entries()
            .await
            .expect("listed")
            .remove(0)
            .activity_record
    }

    #[tokio::test]
    async fn a_comma_in_a_target_path_round_trips() {
        let scanned_record = ActivityRecord::ScanActivity {
            scan_targets: vec![
                PathBuf::from("/home/user/report, final.pdf"),
                PathBuf::from("/scan/other"),
            ],
            inspected_file_count: 2,
            scan_status: ScanActivityStatus::ScanClean,
            scan_origin: ScanOrigin::ManualScan,
        };
        assert_eq!(
            recorded_and_listed(scanned_record.clone()).await,
            scanned_record
        );
    }

    #[test]
    fn clean_findings_cannot_make_an_infected_scan() {
        assert_eq!(
            FoundThreatCount::from_findings(&ThreatFindings::NoThreatsFound),
            None
        );
        assert_eq!(
            FoundThreatCount::from_findings(&ThreatFindings::UnattributedThreatsOnly),
            Some(FoundThreatCount::UncountedThreats)
        );
    }

    #[tokio::test]
    async fn line_breaks_inside_a_target_cannot_split_it() {
        let scanned_record = ActivityRecord::ScanActivity {
            scan_targets: vec![PathBuf::from("/scan/odd\nname"), PathBuf::new()],
            inspected_file_count: 1,
            scan_status: ScanActivityStatus::ScanClean,
            scan_origin: ScanOrigin::ManualScan,
        };
        assert_eq!(
            recorded_and_listed(scanned_record).await.scan_targets(),
            [PathBuf::from("/scan/odd name")]
        );
    }

    fn every_activity_record() -> Vec<ActivityRecord> {
        let scan_targets = vec![PathBuf::from("/home/user"), PathBuf::from("/srv/share")];
        let ran_statuses = [
            ScanActivityStatus::ScanClean,
            ScanActivityStatus::ScanInfected {
                found_threats: FoundThreatCount::CountedThreats {
                    threat_count: NonZeroU64::new(3).expect("three threats"),
                },
            },
            ScanActivityStatus::ScanInfected {
                found_threats: FoundThreatCount::UncountedThreats,
            },
            ScanActivityStatus::ScanFailed,
            ScanActivityStatus::ScanCancelled,
        ];
        ran_statuses
            .into_iter()
            .flat_map(|scan_status| {
                ALL_SCAN_ORIGINS
                    .into_iter()
                    .map(move |scan_origin| (scan_status, scan_origin))
            })
            .map(|(scan_status, scan_origin)| ActivityRecord::ScanActivity {
                scan_targets: scan_targets.clone(),
                inspected_file_count: 12,
                scan_status,
                scan_origin,
            })
            .chain([ActivityRecord::SkippedScan {
                scan_targets: scan_targets.clone(),
            }])
            .chain(
                ALL_UPDATE_STATUSES
                    .into_iter()
                    .map(|update_status| ActivityRecord::UpdateActivity { update_status }),
            )
            .collect()
    }

    #[tokio::test]
    async fn every_activity_variant_round_trips_through_the_tables() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = ActivityHistory::at_database_path(temporary_root.path().join("lazaret.db"));
        let recorded_records = every_activity_record();
        for (entry_position, activity_record) in recorded_records.iter().enumerate() {
            history
                .record_activity(NewActivityEntry {
                    started_at: Timestamp::constant(100 + entry_position as i64, 0),
                    activity_record: activity_record.clone(),
                    duration_millis: 7,
                    activity_output: format!("output {entry_position}"),
                })
                .await
                .expect("recorded");
        }
        let listed_records = history
            .list_recent_entries()
            .await
            .expect("listed")
            .into_iter()
            .rev()
            .map(|listed_entry| listed_entry.activity_record)
            .collect::<Vec<_>>();
        assert_eq!(listed_records, recorded_records);
    }

    #[tokio::test]
    async fn concurrent_first_opens_share_one_migrated_history() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("lazaret.db");
        let opened_listings = futures::future::join_all((0..4).map(|_opener_index| {
            let opening_history = ActivityHistory::at_database_path(database_path.clone());
            tokio::spawn(async move { opening_history.list_recent_entries().await })
        }))
        .await;
        opened_listings.into_iter().for_each(|opened_listing| {
            assert!(
                opened_listing
                    .expect("opener task")
                    .expect("listed")
                    .is_empty()
            );
        });
        assert_eq!(
            inspection_connection(&database_path)
                .applied_migrations()
                .expect("applied migrations")
                .len(),
            MigrationSource::<Sqlite>::migrations(&LAZARET_MIGRATIONS)
                .expect("known migrations")
                .len()
        );
    }

    #[tokio::test]
    async fn updates_store_no_scan_rows_and_clearing_removes_every_row() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("lazaret.db");
        let history = ActivityHistory::at_database_path(database_path.clone());
        for activity_record in every_activity_record() {
            history
                .record_activity(NewActivityEntry {
                    started_at: Timestamp::constant(100, 0),
                    activity_record,
                    duration_millis: 0,
                    activity_output: String::new(),
                })
                .await
                .expect("recorded");
        }
        let mut sqlite_connection = inspection_connection(&database_path);
        assert_eq!(
            scan_activities::table
                .inner_join(
                    activity_entries::table
                        .on(activity_entries::entry_id.eq(scan_activities::entry_id)),
                )
                .filter(activity_entries::activity_status.like("update_%"))
                .count()
                .get_result::<i64>(&mut sqlite_connection)
                .expect("update scan rows"),
            0
        );
        assert_eq!(
            scan_activities::table
                .count()
                .get_result::<i64>(&mut sqlite_connection)
                .expect("scan rows"),
            16
        );
        assert_eq!(
            scan_inspections::table
                .count()
                .get_result::<i64>(&mut sqlite_connection)
                .expect("inspection rows"),
            15
        );
        assert_eq!(
            scan_threat_counts::table
                .count()
                .get_result::<i64>(&mut sqlite_connection)
                .expect("threat rows"),
            3
        );
        assert_eq!(
            scan_activity_targets::table
                .count()
                .get_result::<i64>(&mut sqlite_connection)
                .expect("target rows"),
            32
        );
        assert_eq!(
            scan_activity_targets::table
                .filter(scan_activity_targets::target_position.eq(1))
                .filter(scan_activity_targets::target_path.eq("/srv/share"))
                .count()
                .get_result::<i64>(&mut sqlite_connection)
                .expect("second target rows"),
            16
        );
        history.clear_all_entries().await.expect("cleared");
        assert!(
            history
                .list_recent_entries()
                .await
                .expect("listed")
                .is_empty()
        );
        let remaining_detail_rows = [
            scan_activities::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            scan_activity_targets::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            scan_inspections::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            scan_threat_counts::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
        ]
        .into_iter()
        .map(|counted_rows| counted_rows.expect("detail rows"))
        .sum::<i64>();
        assert_eq!(remaining_detail_rows, 0);
    }

    #[tokio::test]
    async fn the_activity_schema_refuses_rows_that_cannot_exist() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("lazaret.db");
        ActivityHistory::at_database_path(database_path.clone())
            .list_recent_entries()
            .await
            .expect("created");
        let mut checked_connection = inspection_connection(&database_path);
        checked_connection
            .batch_execute(
                "INSERT INTO activity_entries VALUES (1, 1, 'scan_infected', 0, '');
                 INSERT INTO scan_activities VALUES (1, 'scan_infected', 'manual_scan');
                 INSERT INTO scan_inspections VALUES (1, 'scan_infected', 3);
                 INSERT INTO activity_entries VALUES (2, 1, 'scan_clean', 0, '');
                 INSERT INTO scan_activities VALUES (2, 'scan_clean', 'manual_scan');
                 INSERT INTO scan_inspections VALUES (2, 'scan_clean', 3);
                 INSERT INTO activity_entries VALUES (3, 1, 'update_applied', 0, '');
                 INSERT INTO activity_entries VALUES (4, 1, 'scan_skipped', 0, '');",
            )
            .expect("valid rows");
        [
            "INSERT INTO activity_entries VALUES (9, 1, 'scheduled_scan_clean', 0, '')",
            "INSERT INTO activity_entries VALUES (9, 1, 'scan_clean', -1, '')",
            "INSERT INTO scan_activities VALUES (3, 'update_applied', 'manual_scan')",
            "INSERT INTO scan_activities VALUES (3, 'scan_clean', 'manual_scan')",
            "INSERT INTO scan_activities VALUES (4, 'scan_skipped', 'manual_scan')",
            "INSERT INTO scan_activities VALUES (4, 'scan_skipped', 'usb_scan')",
            "INSERT INTO scan_threat_counts VALUES (1, 'scan_infected', 0)",
            "INSERT INTO scan_threat_counts VALUES (2, 'scan_clean', 4)",
            "INSERT INTO scan_threat_counts VALUES (2, 'scan_infected', 4)",
            "INSERT INTO scan_inspections VALUES (4, 'scan_skipped', 0)",
            "INSERT INTO scan_inspections VALUES (1, 'scan_infected', -1)",
            "INSERT INTO scan_activity_targets VALUES (3, 0, '/home')",
            "INSERT INTO scan_activity_targets VALUES (1, -1, '/home')",
            "INSERT INTO scan_activity_targets VALUES (1, 0, '')",
        ]
        .into_iter()
        .for_each(|invalid_insert| {
            assert!(
                checked_connection.batch_execute(invalid_insert).is_err(),
                "accepted: {invalid_insert}"
            );
        });
    }

    #[tokio::test]
    async fn an_infected_scan_without_its_inspection_row_is_unreadable() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let database_path = temporary_root.path().join("lazaret.db");
        let history = ActivityHistory::at_database_path(database_path.clone());
        history.list_recent_entries().await.expect("created");
        inspection_connection(&database_path)
            .batch_execute(
                "INSERT INTO activity_entries VALUES (1, 1, 'scan_infected', 0, '');
                 INSERT INTO scan_activities VALUES (1, 'scan_infected', 'manual_scan');",
            )
            .expect("partial rows");
        assert!(matches!(
            history.list_recent_entries().await,
            Err(ActivityHistoryFailure::StoredScanDetailsInconsistent)
        ));
    }
}
