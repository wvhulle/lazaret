use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use diesel::{
    BoolExpressionMethods, Connection, ConnectionError, ExpressionMethods, JoinOnDsl,
    NullableExpressionMethods, OptionalExtension, QueryDsl, Queryable, RunQueryDsl, Selectable,
    SelectableHelper, SqliteConnection, TextExpressionMethods, connection::SimpleConnection,
    dsl::exists, sqlite::Sqlite,
};

use crate::{
    database_schema::{
        activity_entries, background_detections, detection_resolutions, quarantine,
        quarantine_signatures, submissions, trusted_contents,
    },
    vm_journeys::harness::system_commands::{holds_within, poll_until},
};

const BUSY_TIMEOUT_MILLIS: u64 = 10_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionService {
    MalwareBazaar,
}

impl SubmissionService {
    const fn stored_text(self) -> &'static str {
        match self {
            Self::MalwareBazaar => "malware_bazaar",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionKind {
    MalwareSample,
}

impl SubmissionKind {
    const fn stored_text(self) -> &'static str {
        match self {
            Self::MalwareSample => "malware_sample",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionStatus {
    UploadAccepted,
}

impl SubmissionStatus {
    const fn stored_text(self) -> &'static str {
        match self {
            Self::UploadAccepted => "upload_accepted",
        }
    }
}

pub struct SubmissionKey<'hash> {
    pub content_sha256: &'hash str,
    pub submission_service: SubmissionService,
    pub submission_kind: SubmissionKind,
}

#[derive(Clone, Debug)]
pub struct StoredDetection {
    pub signature_name: String,
    pub detection_sources: String,
    pub resolution_kind: String,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = background_detections, check_for_backend(Sqlite))]
struct ResolvedDetectionRecord {
    signature_name: String,
    detection_sources: String,
    #[diesel(select_expression = detection_resolutions::resolution_kind.nullable())]
    #[diesel(select_expression_type = diesel::dsl::Nullable<detection_resolutions::resolution_kind>)]
    resolution_kind: Option<String>,
}

impl From<ResolvedDetectionRecord> for StoredDetection {
    fn from(resolved_record: ResolvedDetectionRecord) -> Self {
        Self {
            signature_name: resolved_record.signature_name,
            detection_sources: resolved_record.detection_sources,
            resolution_kind: resolved_record.resolution_kind.unwrap_or_default(),
        }
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = quarantine, check_for_backend(Sqlite))]
struct QuarantinedSignatureRecord {
    original_path: Vec<u8>,
    #[diesel(select_expression = quarantine_signatures::signature_name)]
    signature_name: String,
}

#[derive(Debug, thiserror::Error)]
enum DatabaseReadFailure {
    #[error("opening the database failed: {0}")]
    ConnectionRefused(#[from] ConnectionError),
    #[error("querying the database failed: {0}")]
    QueryFailed(#[from] diesel::result::Error),
}

type DatabaseRead<Value> = Result<Value, DatabaseReadFailure>;

pub struct LazaretDatabase {
    database_path: PathBuf,
}

fn read_only_uri(database_path: &Path) -> String {
    let escaped_path = database_path
        .to_string_lossy()
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    format!("file:{escaped_path}?mode=ro")
}

fn contains_byte_fragment(haystack_bytes: &[u8], fragment_bytes: &[u8]) -> bool {
    fragment_bytes.is_empty()
        || haystack_bytes
            .windows(fragment_bytes.len())
            .any(|candidate_window| candidate_window == fragment_bytes)
}

fn read_outcome<Value>(read_description: &str, read_result: DatabaseRead<Value>) -> Value {
    read_result.unwrap_or_else(|read_failure| {
        panic!("reading {read_description} from the Lazaret database failed: {read_failure}")
    })
}

impl LazaretDatabase {
    pub fn for_home(home_directory: &str) -> Self {
        Self {
            database_path: PathBuf::from(home_directory).join(".local/share/lazaret/lazaret.db"),
        }
    }

    fn read_connection(&self) -> DatabaseRead<SqliteConnection> {
        let mut database_connection =
            SqliteConnection::establish(&read_only_uri(&self.database_path))?;
        database_connection
            .batch_execute(&format!("PRAGMA busy_timeout = {BUSY_TIMEOUT_MILLIS};"))?;
        Ok(database_connection)
    }

    fn signature_row(&self, path_fragment: &str) -> DatabaseRead<Option<String>> {
        let quarantined_records = quarantine::table
            .inner_join(quarantine_signatures::table)
            .select(QuarantinedSignatureRecord::as_select())
            .load(&mut self.read_connection()?)?;
        Ok(quarantined_records
            .into_iter()
            .find(|quarantined_record| {
                contains_byte_fragment(&quarantined_record.original_path, path_fragment.as_bytes())
            })
            .map(|quarantined_record| quarantined_record.signature_name))
    }

    pub fn quarantined_signature(&self, path_fragment: &str) -> Option<String> {
        read_outcome("a quarantined signature", self.signature_row(path_fragment))
    }

    pub fn wait_for_quarantined_signature(&self, path_fragment: &str) -> String {
        poll_until(
            &format!("a quarantine entry for {path_fragment}"),
            Duration::from_secs(60),
            || self.quarantined_signature(path_fragment),
        )
    }

    fn entry_count_row(&self) -> DatabaseRead<i64> {
        Ok(quarantine::table
            .count()
            .get_result(&mut self.read_connection()?)?)
    }

    pub fn quarantine_entry_count(&self) -> i64 {
        read_outcome("the quarantine entry count", self.entry_count_row())
    }

    fn original_path_rows(&self) -> DatabaseRead<Vec<Vec<u8>>> {
        Ok(quarantine::table
            .select(quarantine::original_path)
            .load(&mut self.read_connection()?)?)
    }

    pub fn quarantined_original_paths(&self) -> Vec<Vec<u8>> {
        read_outcome("the quarantined original paths", self.original_path_rows())
    }

    fn detection_row(&self, file_path: &str) -> DatabaseRead<Option<StoredDetection>> {
        let resolved_record = background_detections::table
            .left_join(
                detection_resolutions::table.on(detection_resolutions::file_path
                    .eq(background_detections::file_path)
                    .and(
                        detection_resolutions::signature_name
                            .eq(background_detections::signature_name),
                    )),
            )
            .filter(background_detections::file_path.eq(file_path.as_bytes()))
            .select(ResolvedDetectionRecord::as_select())
            .first(&mut self.read_connection()?)
            .optional()?;
        Ok(resolved_record.map(StoredDetection::from))
    }

    pub fn stored_detection(&self, file_path: &str) -> Option<StoredDetection> {
        read_outcome("a stored detection", self.detection_row(file_path))
    }

    pub fn wait_for_stored_detection(&self, file_path: &str) -> StoredDetection {
        poll_until(
            &format!("a stored detection of {file_path}"),
            Duration::from_secs(60),
            || self.stored_detection(file_path),
        )
    }

    fn submission_status_row(
        &self,
        submission_key: &SubmissionKey<'_>,
    ) -> DatabaseRead<Option<String>> {
        Ok(submissions::table
            .filter(submissions::content_sha256.eq(submission_key.content_sha256))
            .filter(
                submissions::submission_service.eq(submission_key.submission_service.stored_text()),
            )
            .filter(submissions::submission_kind.eq(submission_key.submission_kind.stored_text()))
            .select(submissions::submission_status)
            .first(&mut self.read_connection()?)
            .optional()?)
    }

    pub fn submission_status(&self, submission_key: &SubmissionKey<'_>) -> Option<String> {
        read_outcome(
            "a submission status",
            self.submission_status_row(submission_key),
        )
    }

    pub fn wait_for_submission_status(
        &self,
        submission_key: &SubmissionKey<'_>,
        expected_status: SubmissionStatus,
        timeout: Duration,
    ) {
        let reached_status = holds_within(timeout, || {
            self.submission_status(submission_key).as_deref() == Some(expected_status.stored_text())
        });
        assert!(
            reached_status,
            "the {:?} {:?} submission of {} stayed {:?}, expected {:?}",
            submission_key.submission_service,
            submission_key.submission_kind,
            submission_key.content_sha256,
            self.submission_status(submission_key),
            expected_status
        );
    }

    fn trusted_content_row(&self, content_sha256: &str) -> DatabaseRead<bool> {
        Ok(diesel::select(exists(
            trusted_contents::table.filter(trusted_contents::content_sha256.eq(content_sha256)),
        ))
        .get_result(&mut self.read_connection()?)?)
    }

    pub fn is_trusted_content(&self, content_sha256: &str) -> bool {
        read_outcome(
            "the trusted contents",
            self.trusted_content_row(content_sha256),
        )
    }

    fn update_status_rows(&self) -> DatabaseRead<Vec<String>> {
        Ok(activity_entries::table
            .filter(activity_entries::activity_status.like("update_%"))
            .select(activity_entries::activity_status)
            .load(&mut self.read_connection()?)?)
    }

    pub fn update_activity_statuses(&self) -> Vec<String> {
        read_outcome("the update activity statuses", self.update_status_rows())
    }

    fn activity_output_rows(&self) -> DatabaseRead<Vec<String>> {
        Ok(activity_entries::table
            .select(activity_entries::activity_output)
            .load(&mut self.read_connection()?)?)
    }

    pub fn activity_outputs(&self) -> String {
        read_outcome("the activity outputs", self.activity_output_rows()).join("\n")
    }

    pub fn raw_file_contents(&self) -> Vec<u8> {
        let mut database_bytes = fs::read(&self.database_path).unwrap_or_else(|read_failure| {
            panic!(
                "{} is unreadable: {read_failure}",
                self.database_path.display()
            )
        });
        let write_ahead_log = self.database_path.with_extension("db-wal");
        if let Ok(log_bytes) = fs::read(write_ahead_log) {
            database_bytes.extend(log_bytes);
        }
        database_bytes
    }
}
