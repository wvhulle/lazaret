use diesel::{prelude::*, sqlite::Sqlite};
use jiff::Timestamp;

use crate::host_services::{
    activity_history::activity_history_database::{
        ActivityHistory, ActivityHistoryFailure, storable_count,
    },
    clamav_scanner::scanner_output_parser::sanitize_scanner_line,
    lazaret_database::database_schema::{
        clamav_review_settlements, false_positive_signatures, settled_database_versions,
        submissions, upload_refusals, virustotal_analyses, virustotal_verdicts,
    },
};

const MALWARE_BAZAAR_SAMPLE_URL: &str = "https://bazaar.abuse.ch/sample";
const VIRUSTOTAL_FILE_URL: &str = "https://www.virustotal.com/gui/file";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionService {
    ClamavProject,
    MalwareBazaar,
    VirusTotal,
}

pub const ALL_SUBMISSION_SERVICES: [SubmissionService; 3] = [
    SubmissionService::ClamavProject,
    SubmissionService::MalwareBazaar,
    SubmissionService::VirusTotal,
];

impl SubmissionService {
    const fn stored_service_text(self) -> &'static str {
        match self {
            Self::ClamavProject => "clamav",
            Self::MalwareBazaar => "malware_bazaar",
            Self::VirusTotal => "virustotal",
        }
    }

    fn from_stored_service_text(stored_text: &str) -> Result<Self, ActivityHistoryFailure> {
        ALL_SUBMISSION_SERVICES
            .into_iter()
            .find(|submission_service| submission_service.stored_service_text() == stored_text)
            .ok_or(ActivityHistoryFailure::StoredSubmissionUnreadable)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionKind {
    FalsePositive,
    MissedMalware,
    MalwareSample,
}

impl SubmissionKind {
    const fn stored_kind_text(self) -> &'static str {
        match self {
            Self::FalsePositive => "false_positive",
            Self::MissedMalware => "missed_malware",
            Self::MalwareSample => "malware_sample",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionTarget {
    ClamavFalsePositive,
    ClamavMissedMalware,
    MalwareBazaarSample,
    VirusTotalSample,
}

pub const ALL_SUBMISSION_TARGETS: [SubmissionTarget; 4] = [
    SubmissionTarget::ClamavFalsePositive,
    SubmissionTarget::ClamavMissedMalware,
    SubmissionTarget::MalwareBazaarSample,
    SubmissionTarget::VirusTotalSample,
];

impl SubmissionTarget {
    pub const fn submission_service(self) -> SubmissionService {
        match self {
            Self::ClamavFalsePositive | Self::ClamavMissedMalware => {
                SubmissionService::ClamavProject
            }
            Self::MalwareBazaarSample => SubmissionService::MalwareBazaar,
            Self::VirusTotalSample => SubmissionService::VirusTotal,
        }
    }

    pub const fn submission_kind(self) -> SubmissionKind {
        match self {
            Self::ClamavFalsePositive => SubmissionKind::FalsePositive,
            Self::ClamavMissedMalware => SubmissionKind::MissedMalware,
            Self::MalwareBazaarSample | Self::VirusTotalSample => SubmissionKind::MalwareSample,
        }
    }

    fn from_stored_columns(
        stored_service: &str,
        stored_kind: &str,
    ) -> Result<Self, ActivityHistoryFailure> {
        let submission_service = SubmissionService::from_stored_service_text(stored_service)?;
        ALL_SUBMISSION_TARGETS
            .into_iter()
            .find(|submission_target| {
                submission_target.submission_service() == submission_service
                    && submission_target.submission_kind().stored_kind_text() == stored_kind
            })
            .ok_or(ActivityHistoryFailure::StoredSubmissionUnreadable)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureDatabaseVersion {
    DailyVersion { version_number: u64 },
    VersionUnreadable,
}

impl SignatureDatabaseVersion {
    fn from_stored_version(stored_version: Option<i64>) -> Result<Self, ActivityHistoryFailure> {
        match stored_version {
            None => Ok(Self::VersionUnreadable),
            Some(stored_number) => u64::try_from(stored_number)
                .map(|version_number| Self::DailyVersion { version_number })
                .map_err(|_negative_version| ActivityHistoryFailure::StoredSubmissionUnreadable),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FalsePositiveReview {
    AwaitingClamavReview,
    FixedInDatabase {
        database_version: SignatureDatabaseVersion,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MissedMalwareReview {
    AwaitingClamavReview,
    NowDetected {
        database_version: SignatureDatabaseVersion,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BazaarSampleStatus {
    UploadAccepted,
    ListedOnMalwareBazaar,
    SubmissionRefused { refusal_reason: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VirusTotalSampleStatus {
    VirusTotalAnalysisQueued {
        analysis_id: String,
    },
    VirusTotalAnalysed {
        analysis_id: String,
        malicious_count: u64,
        engine_count: u64,
    },
    SubmissionRefused {
        refusal_reason: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubmissionState {
    ClamavFalsePositive {
        reported_signature: String,
        review_status: FalsePositiveReview,
    },
    ClamavMissedMalware {
        review_status: MissedMalwareReview,
    },
    MalwareBazaarSample {
        bazaar_status: BazaarSampleStatus,
    },
    VirusTotalSample {
        virustotal_status: VirusTotalSampleStatus,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionProgress {
    AwaitingOutcome,
    OutcomeKnown,
    RefusedByService,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteEntryLink {
    NoRemoteEntry,
    RemoteEntryAt { entry_url: String },
}

enum StatusDetail<'state> {
    ReportedSignature {
        reported_signature: &'state str,
    },
    ReviewSettlement {
        database_version: SignatureDatabaseVersion,
    },
    VirusTotalAnalysis {
        analysis_id: &'state str,
    },
    VirusTotalVerdict {
        malicious_count: u64,
        engine_count: u64,
    },
    UploadRefusal {
        refusal_reason: &'state str,
    },
}

impl SubmissionState {
    pub const fn submission_target(&self) -> SubmissionTarget {
        match self {
            Self::ClamavFalsePositive { .. } => SubmissionTarget::ClamavFalsePositive,
            Self::ClamavMissedMalware { .. } => SubmissionTarget::ClamavMissedMalware,
            Self::MalwareBazaarSample { .. } => SubmissionTarget::MalwareBazaarSample,
            Self::VirusTotalSample { .. } => SubmissionTarget::VirusTotalSample,
        }
    }

    pub const fn submission_progress(&self) -> SubmissionProgress {
        match self {
            Self::ClamavFalsePositive {
                review_status: FalsePositiveReview::AwaitingClamavReview,
                ..
            }
            | Self::ClamavMissedMalware {
                review_status: MissedMalwareReview::AwaitingClamavReview,
            }
            | Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::UploadAccepted,
            }
            | Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued { .. },
            } => SubmissionProgress::AwaitingOutcome,
            Self::ClamavFalsePositive {
                review_status: FalsePositiveReview::FixedInDatabase { .. },
                ..
            }
            | Self::ClamavMissedMalware {
                review_status: MissedMalwareReview::NowDetected { .. },
            }
            | Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
            }
            | Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysed { .. },
            } => SubmissionProgress::OutcomeKnown,
            Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::SubmissionRefused { .. },
            }
            | Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::SubmissionRefused { .. },
            } => SubmissionProgress::RefusedByService,
        }
    }

    pub fn remote_entry_link(&self, content_sha256: &str) -> RemoteEntryLink {
        match self {
            Self::ClamavFalsePositive { .. }
            | Self::ClamavMissedMalware { .. }
            | Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::SubmissionRefused { .. },
            }
            | Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::SubmissionRefused { .. },
            } => RemoteEntryLink::NoRemoteEntry,
            Self::MalwareBazaarSample {
                bazaar_status:
                    BazaarSampleStatus::UploadAccepted | BazaarSampleStatus::ListedOnMalwareBazaar,
            } => RemoteEntryLink::RemoteEntryAt {
                entry_url: format!("{MALWARE_BAZAAR_SAMPLE_URL}/{content_sha256}/"),
            },
            Self::VirusTotalSample {
                virustotal_status:
                    VirusTotalSampleStatus::VirusTotalAnalysisQueued { .. }
                    | VirusTotalSampleStatus::VirusTotalAnalysed { .. },
            } => RemoteEntryLink::RemoteEntryAt {
                entry_url: format!("{VIRUSTOTAL_FILE_URL}/{content_sha256}"),
            },
        }
    }

    const fn stored_status_name(&self) -> &'static str {
        match self {
            Self::ClamavFalsePositive {
                review_status: FalsePositiveReview::AwaitingClamavReview,
                ..
            }
            | Self::ClamavMissedMalware {
                review_status: MissedMalwareReview::AwaitingClamavReview,
            } => "awaiting_review",
            Self::ClamavFalsePositive {
                review_status: FalsePositiveReview::FixedInDatabase { .. },
                ..
            } => "fixed_in_database",
            Self::ClamavMissedMalware {
                review_status: MissedMalwareReview::NowDetected { .. },
            } => "now_detected",
            Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::UploadAccepted,
            } => "upload_accepted",
            Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
            } => "listed",
            Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued { .. },
            } => "analysis_queued",
            Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysed { .. },
            } => "analysed",
            Self::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::SubmissionRefused { .. },
            }
            | Self::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::SubmissionRefused { .. },
            } => "refused",
        }
    }

    fn status_details(&self) -> Vec<StatusDetail<'_>> {
        match self {
            Self::ClamavFalsePositive {
                reported_signature,
                review_status,
            } => [StatusDetail::ReportedSignature { reported_signature }]
                .into_iter()
                .chain(match review_status {
                    FalsePositiveReview::AwaitingClamavReview => None,
                    FalsePositiveReview::FixedInDatabase { database_version } => {
                        Some(StatusDetail::ReviewSettlement {
                            database_version: *database_version,
                        })
                    }
                })
                .collect(),
            Self::ClamavMissedMalware { review_status } => match review_status {
                MissedMalwareReview::AwaitingClamavReview => Vec::new(),
                MissedMalwareReview::NowDetected { database_version } => {
                    vec![StatusDetail::ReviewSettlement {
                        database_version: *database_version,
                    }]
                }
            },
            Self::MalwareBazaarSample { bazaar_status } => match bazaar_status {
                BazaarSampleStatus::UploadAccepted | BazaarSampleStatus::ListedOnMalwareBazaar => {
                    Vec::new()
                }
                BazaarSampleStatus::SubmissionRefused { refusal_reason } => {
                    vec![StatusDetail::UploadRefusal { refusal_reason }]
                }
            },
            Self::VirusTotalSample { virustotal_status } => match virustotal_status {
                VirusTotalSampleStatus::VirusTotalAnalysisQueued { analysis_id } => {
                    vec![StatusDetail::VirusTotalAnalysis { analysis_id }]
                }
                VirusTotalSampleStatus::VirusTotalAnalysed {
                    analysis_id,
                    malicious_count,
                    engine_count,
                } => vec![
                    StatusDetail::VirusTotalAnalysis { analysis_id },
                    StatusDetail::VirusTotalVerdict {
                        malicious_count: *malicious_count,
                        engine_count: *engine_count,
                    },
                ],
                VirusTotalSampleStatus::SubmissionRefused { refusal_reason } => {
                    vec![StatusDetail::UploadRefusal { refusal_reason }]
                }
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubmittedFile {
    pub content_sha256: String,
    pub file_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewSubmission {
    pub submitted_file: SubmittedFile,
    pub submitted_at: Timestamp,
    pub submission_state: SubmissionState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubmissionRecord {
    pub submitted_file: SubmittedFile,
    pub submitted_at: Timestamp,
    pub submission_state: SubmissionState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubmissionRecording {
    SubmissionRecorded(SubmissionRecord),
    AlreadySubmitted(SubmissionRecord),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EarlierSubmission {
    NotSubmittedBefore,
    SubmittedBefore(SubmissionRecord),
}

#[derive(Queryable, Selectable, Insertable)]
#[diesel(table_name = submissions, check_for_backend(Sqlite))]
struct SubmissionColumns {
    content_sha256: String,
    submission_service: String,
    submission_kind: String,
    file_name: String,
    submitted_at_unix: i64,
    submission_status: String,
}

#[derive(Insertable)]
#[diesel(table_name = false_positive_signatures)]
struct FalsePositiveSignatureColumns<'key> {
    content_sha256: &'key str,
    submission_service: &'static str,
    submission_kind: &'static str,
    submission_status: &'static str,
    reported_signature: String,
}

#[derive(Insertable)]
#[diesel(table_name = clamav_review_settlements)]
struct ReviewSettlementColumns<'key> {
    content_sha256: &'key str,
    submission_service: &'static str,
    submission_kind: &'static str,
    submission_status: &'static str,
}

#[derive(Insertable)]
#[diesel(table_name = settled_database_versions)]
struct SettledVersionColumns<'key> {
    content_sha256: &'key str,
    submission_service: &'static str,
    submission_kind: &'static str,
    settled_database_version: i64,
}

#[derive(Insertable)]
#[diesel(table_name = virustotal_analyses)]
struct VirusTotalAnalysisColumns<'key> {
    content_sha256: &'key str,
    submission_service: &'static str,
    submission_kind: &'static str,
    submission_status: &'static str,
    analysis_id: String,
}

#[derive(Insertable)]
#[diesel(table_name = virustotal_verdicts)]
struct VirusTotalVerdictColumns<'key> {
    content_sha256: &'key str,
    submission_service: &'static str,
    submission_kind: &'static str,
    submission_status: &'static str,
    malicious_count: i64,
    engine_count: i64,
}

#[derive(Insertable)]
#[diesel(table_name = upload_refusals)]
struct UploadRefusalColumns<'key> {
    content_sha256: &'key str,
    submission_service: &'static str,
    submission_kind: &'static str,
    submission_status: &'static str,
    refusal_reason: String,
}

struct SubmissionKey {
    content_sha256: String,
    submission_service: &'static str,
    submission_kind: &'static str,
}

impl SubmissionKey {
    fn for_target(content_sha256: &str, submission_target: SubmissionTarget) -> Self {
        Self {
            content_sha256: content_sha256.to_ascii_lowercase(),
            submission_service: submission_target.submission_service().stored_service_text(),
            submission_kind: submission_target.submission_kind().stored_kind_text(),
        }
    }

    fn primary_key(&self) -> (&str, &'static str, &'static str) {
        (
            self.content_sha256.as_str(),
            self.submission_service,
            self.submission_kind,
        )
    }
}

fn count_from_stored(stored_count: i64) -> Result<u64, ActivityHistoryFailure> {
    u64::try_from(stored_count)
        .map_err(|_negative_count| ActivityHistoryFailure::StoredSubmissionUnreadable)
}

fn required_detail<DetailValue>(
    stored_detail: Option<DetailValue>,
) -> Result<DetailValue, ActivityHistoryFailure> {
    stored_detail.ok_or(ActivityHistoryFailure::StoredSubmissionUnreadable)
}

fn stored_reported_signature(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<String, ActivityHistoryFailure> {
    required_detail(
        false_positive_signatures::table
            .find(submission_key.primary_key())
            .select(false_positive_signatures::reported_signature)
            .first(sqlite_connection)
            .optional()?,
    )
}

fn stored_analysis_id(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<String, ActivityHistoryFailure> {
    required_detail(
        virustotal_analyses::table
            .find(submission_key.primary_key())
            .select(virustotal_analyses::analysis_id)
            .first(sqlite_connection)
            .optional()?,
    )
}

fn stored_refusal_reason(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<String, ActivityHistoryFailure> {
    required_detail(
        upload_refusals::table
            .find(submission_key.primary_key())
            .select(upload_refusals::refusal_reason)
            .first(sqlite_connection)
            .optional()?,
    )
}

fn stored_verdict_counts(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<(u64, u64), ActivityHistoryFailure> {
    let (malicious_count, engine_count) = required_detail(
        virustotal_verdicts::table
            .find(submission_key.primary_key())
            .select((
                virustotal_verdicts::malicious_count,
                virustotal_verdicts::engine_count,
            ))
            .first::<(i64, i64)>(sqlite_connection)
            .optional()?,
    )?;
    Ok((
        count_from_stored(malicious_count)?,
        count_from_stored(engine_count)?,
    ))
}

fn stored_settlement_version(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<SignatureDatabaseVersion, ActivityHistoryFailure> {
    SignatureDatabaseVersion::from_stored_version(required_detail(
        clamav_review_settlements::table
            .left_join(
                settled_database_versions::table.on(settled_database_versions::content_sha256
                    .eq(clamav_review_settlements::content_sha256)
                    .and(
                        settled_database_versions::submission_service
                            .eq(clamav_review_settlements::submission_service),
                    )
                    .and(
                        settled_database_versions::submission_kind
                            .eq(clamav_review_settlements::submission_kind),
                    )),
            )
            .filter(clamav_review_settlements::content_sha256.eq(&submission_key.content_sha256))
            .filter(
                clamav_review_settlements::submission_service.eq(submission_key.submission_service),
            )
            .filter(clamav_review_settlements::submission_kind.eq(submission_key.submission_kind))
            .select(settled_database_versions::settled_database_version.nullable())
            .first::<Option<i64>>(sqlite_connection)
            .optional()?,
    )?)
}

fn stored_submission_state(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
    submission_target: SubmissionTarget,
    stored_status: &str,
) -> Result<SubmissionState, ActivityHistoryFailure> {
    Ok(match (submission_target, stored_status) {
        (SubmissionTarget::ClamavFalsePositive, "awaiting_review" | "fixed_in_database") => {
            SubmissionState::ClamavFalsePositive {
                reported_signature: stored_reported_signature(sqlite_connection, submission_key)?,
                review_status: match stored_status {
                    "fixed_in_database" => FalsePositiveReview::FixedInDatabase {
                        database_version: stored_settlement_version(
                            sqlite_connection,
                            submission_key,
                        )?,
                    },
                    _awaiting_review => FalsePositiveReview::AwaitingClamavReview,
                },
            }
        }
        (SubmissionTarget::ClamavMissedMalware, "awaiting_review") => {
            SubmissionState::ClamavMissedMalware {
                review_status: MissedMalwareReview::AwaitingClamavReview,
            }
        }
        (SubmissionTarget::ClamavMissedMalware, "now_detected") => {
            SubmissionState::ClamavMissedMalware {
                review_status: MissedMalwareReview::NowDetected {
                    database_version: stored_settlement_version(sqlite_connection, submission_key)?,
                },
            }
        }
        (SubmissionTarget::MalwareBazaarSample, "upload_accepted") => {
            SubmissionState::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::UploadAccepted,
            }
        }
        (SubmissionTarget::MalwareBazaarSample, "listed") => SubmissionState::MalwareBazaarSample {
            bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
        },
        (SubmissionTarget::MalwareBazaarSample, "refused") => {
            SubmissionState::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::SubmissionRefused {
                    refusal_reason: stored_refusal_reason(sqlite_connection, submission_key)?,
                },
            }
        }
        (SubmissionTarget::VirusTotalSample, "analysis_queued") => {
            SubmissionState::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued {
                    analysis_id: stored_analysis_id(sqlite_connection, submission_key)?,
                },
            }
        }
        (SubmissionTarget::VirusTotalSample, "analysed") => {
            let (malicious_count, engine_count) =
                stored_verdict_counts(sqlite_connection, submission_key)?;
            SubmissionState::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysed {
                    analysis_id: stored_analysis_id(sqlite_connection, submission_key)?,
                    malicious_count,
                    engine_count,
                },
            }
        }
        (SubmissionTarget::VirusTotalSample, "refused") => SubmissionState::VirusTotalSample {
            virustotal_status: VirusTotalSampleStatus::SubmissionRefused {
                refusal_reason: stored_refusal_reason(sqlite_connection, submission_key)?,
            },
        },
        (
            SubmissionTarget::ClamavFalsePositive
            | SubmissionTarget::ClamavMissedMalware
            | SubmissionTarget::MalwareBazaarSample
            | SubmissionTarget::VirusTotalSample,
            _unknown_status,
        ) => return Err(ActivityHistoryFailure::StoredSubmissionUnreadable),
    })
}

fn submission_from_columns(
    sqlite_connection: &mut SqliteConnection,
    submission_columns: SubmissionColumns,
) -> Result<SubmissionRecord, ActivityHistoryFailure> {
    let submission_target = SubmissionTarget::from_stored_columns(
        &submission_columns.submission_service,
        &submission_columns.submission_kind,
    )?;
    let submission_key =
        SubmissionKey::for_target(&submission_columns.content_sha256, submission_target);
    Ok(SubmissionRecord {
        submission_state: stored_submission_state(
            sqlite_connection,
            &submission_key,
            submission_target,
            &submission_columns.submission_status,
        )?,
        submitted_file: SubmittedFile {
            content_sha256: submission_columns.content_sha256,
            file_name: submission_columns.file_name,
        },
        submitted_at: Timestamp::from_second(submission_columns.submitted_at_unix)?,
    })
}

fn submission_with_key(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<EarlierSubmission, ActivityHistoryFailure> {
    let stored_columns = submissions::table
        .find(submission_key.primary_key())
        .select(SubmissionColumns::as_select())
        .first(sqlite_connection)
        .optional()?;
    Ok(match stored_columns {
        Some(submission_columns) => EarlierSubmission::SubmittedBefore(submission_from_columns(
            sqlite_connection,
            submission_columns,
        )?),
        None => EarlierSubmission::NotSubmittedBefore,
    })
}

fn delete_status_details(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
) -> Result<(), ActivityHistoryFailure> {
    let primary_key = submission_key.primary_key();
    diesel::delete(settled_database_versions::table.find(primary_key))
        .execute(sqlite_connection)?;
    diesel::delete(false_positive_signatures::table.find(primary_key))
        .execute(sqlite_connection)?;
    diesel::delete(clamav_review_settlements::table.find(primary_key))
        .execute(sqlite_connection)?;
    diesel::delete(virustotal_analyses::table.find(primary_key)).execute(sqlite_connection)?;
    diesel::delete(virustotal_verdicts::table.find(primary_key)).execute(sqlite_connection)?;
    diesel::delete(upload_refusals::table.find(primary_key)).execute(sqlite_connection)?;
    Ok(())
}

fn insert_status_details(
    sqlite_connection: &mut SqliteConnection,
    submission_key: &SubmissionKey,
    submission_state: &SubmissionState,
) -> Result<(), ActivityHistoryFailure> {
    let content_sha256 = submission_key.content_sha256.as_str();
    let submission_service = submission_key.submission_service;
    let submission_kind = submission_key.submission_kind;
    let submission_status = submission_state.stored_status_name();
    for status_detail in submission_state.status_details() {
        match status_detail {
            StatusDetail::ReportedSignature { reported_signature } => {
                diesel::insert_into(false_positive_signatures::table)
                    .values(&FalsePositiveSignatureColumns {
                        content_sha256,
                        submission_service,
                        submission_kind,
                        submission_status,
                        reported_signature: sanitize_scanner_line(reported_signature),
                    })
                    .execute(sqlite_connection)?;
            }
            StatusDetail::ReviewSettlement { database_version } => {
                diesel::insert_into(clamav_review_settlements::table)
                    .values(&ReviewSettlementColumns {
                        content_sha256,
                        submission_service,
                        submission_kind,
                        submission_status,
                    })
                    .execute(sqlite_connection)?;
                if let SignatureDatabaseVersion::DailyVersion { version_number } = database_version
                {
                    diesel::insert_into(settled_database_versions::table)
                        .values(&SettledVersionColumns {
                            content_sha256,
                            submission_service,
                            submission_kind,
                            settled_database_version: storable_count(version_number),
                        })
                        .execute(sqlite_connection)?;
                }
            }
            StatusDetail::VirusTotalAnalysis { analysis_id } => {
                diesel::insert_into(virustotal_analyses::table)
                    .values(&VirusTotalAnalysisColumns {
                        content_sha256,
                        submission_service,
                        submission_kind,
                        submission_status,
                        analysis_id: sanitize_scanner_line(analysis_id),
                    })
                    .execute(sqlite_connection)?;
            }
            StatusDetail::VirusTotalVerdict {
                malicious_count,
                engine_count,
            } => {
                diesel::insert_into(virustotal_verdicts::table)
                    .values(&VirusTotalVerdictColumns {
                        content_sha256,
                        submission_service,
                        submission_kind,
                        submission_status,
                        malicious_count: storable_count(malicious_count),
                        engine_count: storable_count(engine_count),
                    })
                    .execute(sqlite_connection)?;
            }
            StatusDetail::UploadRefusal { refusal_reason } => {
                diesel::insert_into(upload_refusals::table)
                    .values(&UploadRefusalColumns {
                        content_sha256,
                        submission_service,
                        submission_kind,
                        submission_status,
                        refusal_reason: sanitize_scanner_line(refusal_reason),
                    })
                    .execute(sqlite_connection)?;
            }
        }
    }
    Ok(())
}

impl ActivityHistory {
    pub async fn find_earlier_submission(
        &self,
        content_sha256: &str,
        submission_target: SubmissionTarget,
    ) -> Result<EarlierSubmission, ActivityHistoryFailure> {
        let submission_key = SubmissionKey::for_target(content_sha256, submission_target);
        let earlier_submission = self
            .open_connection()
            .await?
            .interact(move |sqlite_connection| {
                submission_with_key(sqlite_connection, &submission_key)
            })
            .await?;
        Ok(match earlier_submission {
            EarlierSubmission::SubmittedBefore(earlier_submission)
                if earlier_submission.submission_state.submission_progress()
                    != SubmissionProgress::RefusedByService =>
            {
                EarlierSubmission::SubmittedBefore(earlier_submission)
            }
            EarlierSubmission::SubmittedBefore(_) | EarlierSubmission::NotSubmittedBefore => {
                EarlierSubmission::NotSubmittedBefore
            }
        })
    }

    pub async fn record_submission(
        &self,
        new_submission: NewSubmission,
    ) -> Result<SubmissionRecording, ActivityHistoryFailure> {
        let submission_key = SubmissionKey::for_target(
            &new_submission.submitted_file.content_sha256,
            new_submission.submission_state.submission_target(),
        );
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                if let EarlierSubmission::SubmittedBefore(earlier_submission) =
                    submission_with_key(sqlite_connection, &submission_key)?
                    && earlier_submission.submission_state.submission_progress()
                        != SubmissionProgress::RefusedByService
                {
                    return Ok(SubmissionRecording::AlreadySubmitted(earlier_submission));
                }
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    diesel::delete(submissions::table.find(submission_key.primary_key()))
                        .execute(transaction_connection)?;
                    diesel::insert_into(submissions::table)
                        .values(&SubmissionColumns {
                            content_sha256: submission_key.content_sha256.clone(),
                            submission_service: submission_key.submission_service.to_owned(),
                            submission_kind: submission_key.submission_kind.to_owned(),
                            file_name: sanitize_scanner_line(
                                &new_submission.submitted_file.file_name,
                            ),
                            submitted_at_unix: new_submission.submitted_at.as_second(),
                            submission_status: new_submission
                                .submission_state
                                .stored_status_name()
                                .to_owned(),
                        })
                        .execute(transaction_connection)?;
                    insert_status_details(
                        transaction_connection,
                        &submission_key,
                        &new_submission.submission_state,
                    )
                })?;
                match submission_with_key(sqlite_connection, &submission_key)? {
                    EarlierSubmission::SubmittedBefore(recorded_submission) => {
                        Ok(SubmissionRecording::SubmissionRecorded(recorded_submission))
                    }
                    EarlierSubmission::NotSubmittedBefore => {
                        Err(ActivityHistoryFailure::StoredSubmissionUnreadable)
                    }
                }
            })
            .await
    }

    pub async fn list_submissions(&self) -> Result<Vec<SubmissionRecord>, ActivityHistoryFailure> {
        self.open_connection()
            .await?
            .interact(|sqlite_connection| {
                submissions::table
                    .order((
                        submissions::submitted_at_unix.desc(),
                        submissions::content_sha256,
                        submissions::submission_service,
                        submissions::submission_kind,
                    ))
                    .select(SubmissionColumns::as_select())
                    .load(sqlite_connection)?
                    .into_iter()
                    .map(|submission_columns| {
                        submission_from_columns(sqlite_connection, submission_columns)
                    })
                    .collect()
            })
            .await
    }

    pub async fn update_submission_state(
        &self,
        content_sha256: &str,
        submission_state: SubmissionState,
    ) -> Result<(), ActivityHistoryFailure> {
        let submission_key =
            SubmissionKey::for_target(content_sha256, submission_state.submission_target());
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    delete_status_details(transaction_connection, &submission_key)?;
                    let updated_submissions =
                        diesel::update(submissions::table.find(submission_key.primary_key()))
                            .set(
                                submissions::submission_status
                                    .eq(submission_state.stored_status_name()),
                            )
                            .execute(transaction_connection)?;
                    if updated_submissions == 0 {
                        return Err(ActivityHistoryFailure::StoredSubmissionUnreadable);
                    }
                    insert_status_details(
                        transaction_connection,
                        &submission_key,
                        &submission_state,
                    )
                })
            })
            .await
    }
}

#[cfg(test)]
mod submission_history_store_tests {
    use diesel::connection::SimpleConnection;

    use super::*;

    const SAMPLE_SHA256: &str = "275a021bbfb6489e54d471899f7db9d1663fc695ec2fe2a2c4538aabf651fd0f";

    fn every_submission_state() -> Vec<SubmissionState> {
        let daily_version = SignatureDatabaseVersion::DailyVersion {
            version_number: 28_173,
        };
        vec![
            SubmissionState::ClamavFalsePositive {
                reported_signature: "Win.Test.EICAR_HDB-1".to_owned(),
                review_status: FalsePositiveReview::AwaitingClamavReview,
            },
            SubmissionState::ClamavFalsePositive {
                reported_signature: "Win.Test.EICAR_HDB-1".to_owned(),
                review_status: FalsePositiveReview::FixedInDatabase {
                    database_version: daily_version,
                },
            },
            SubmissionState::ClamavFalsePositive {
                reported_signature: "Doc.Macro:Odd-1".to_owned(),
                review_status: FalsePositiveReview::FixedInDatabase {
                    database_version: SignatureDatabaseVersion::VersionUnreadable,
                },
            },
            SubmissionState::ClamavMissedMalware {
                review_status: MissedMalwareReview::AwaitingClamavReview,
            },
            SubmissionState::ClamavMissedMalware {
                review_status: MissedMalwareReview::NowDetected {
                    database_version: daily_version,
                },
            },
            SubmissionState::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::UploadAccepted,
            },
            SubmissionState::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
            },
            SubmissionState::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::SubmissionRefused {
                    refusal_reason: "illegal_tags: a:b".to_owned(),
                },
            },
            SubmissionState::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued {
                    analysis_id: "OTFiMDcwMjVjZDIzZTI0NGU4ZDlmMjI2NjkzZDczNGE6MTY1MzY1NDM3Nw=="
                        .to_owned(),
                },
            },
            SubmissionState::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysed {
                    analysis_id: "analysis-1".to_owned(),
                    malicious_count: 41,
                    engine_count: 70,
                },
            },
            SubmissionState::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::SubmissionRefused {
                    refusal_reason: "BadRequestError".to_owned(),
                },
            },
        ]
    }

    fn new_submission(content_sha256: &str, submission_state: SubmissionState) -> NewSubmission {
        NewSubmission {
            submitted_file: SubmittedFile {
                content_sha256: content_sha256.to_owned(),
                file_name: "invoice.exe".to_owned(),
            },
            submitted_at: Timestamp::constant(1_793_869_222, 0),
            submission_state,
        }
    }

    fn fixture_history(temporary_root: &tempfile::TempDir) -> ActivityHistory {
        ActivityHistory::at_database_path(temporary_root.path().join("lazaret.db"))
    }

    fn inspection_connection(temporary_root: &tempfile::TempDir) -> SqliteConnection {
        let mut sqlite_connection = SqliteConnection::establish(
            temporary_root
                .path()
                .join("lazaret.db")
                .to_str()
                .expect("utf-8 path"),
        )
        .expect("sqlite");
        sqlite_connection
            .batch_execute("PRAGMA foreign_keys = ON")
            .expect("foreign keys");
        sqlite_connection
    }

    fn detail_row_count(temporary_root: &tempfile::TempDir) -> i64 {
        let mut sqlite_connection = inspection_connection(temporary_root);
        [
            settled_database_versions::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            false_positive_signatures::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            clamav_review_settlements::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            virustotal_analyses::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            virustotal_verdicts::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
            upload_refusals::table
                .count()
                .get_result::<i64>(&mut sqlite_connection),
        ]
        .into_iter()
        .map(|counted_rows| counted_rows.expect("detail count"))
        .sum()
    }

    #[tokio::test]
    async fn every_kind_and_status_round_trips_through_the_tables() {
        for submission_state in every_submission_state() {
            let temporary_root = tempfile::tempdir().expect("temporary root");
            let history = fixture_history(&temporary_root);
            let recording = history
                .record_submission(new_submission(SAMPLE_SHA256, submission_state.clone()))
                .await
                .expect("recorded");
            assert!(matches!(
                recording,
                SubmissionRecording::SubmissionRecorded(_)
            ));
            let listed_submissions = history.list_submissions().await.expect("listed");
            assert_eq!(listed_submissions.len(), 1);
            assert_eq!(listed_submissions[0].submission_state, submission_state);
            assert_eq!(
                listed_submissions[0].submitted_file.file_name,
                "invoice.exe"
            );
            assert_eq!(
                listed_submissions[0].submitted_at,
                Timestamp::constant(1_793_869_222, 0)
            );
        }
    }

    #[tokio::test]
    async fn a_second_submission_of_the_same_hash_to_the_same_target_is_refused() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        let first_state = SubmissionState::MalwareBazaarSample {
            bazaar_status: BazaarSampleStatus::UploadAccepted,
        };
        history
            .record_submission(new_submission(SAMPLE_SHA256, first_state.clone()))
            .await
            .expect("first");
        let second_recording = history
            .record_submission(new_submission(
                &SAMPLE_SHA256.to_ascii_uppercase(),
                SubmissionState::MalwareBazaarSample {
                    bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
                },
            ))
            .await
            .expect("second");
        assert!(matches!(
            second_recording,
            SubmissionRecording::AlreadySubmitted(earlier_submission)
                if earlier_submission.submission_state == first_state
        ));
        assert_eq!(history.list_submissions().await.expect("listed").len(), 1);
    }

    #[tokio::test]
    async fn duplicates_are_per_hash_service_and_kind() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        let false_positive = SubmissionState::ClamavFalsePositive {
            reported_signature: "Win.Trojan.Agent".to_owned(),
            review_status: FalsePositiveReview::AwaitingClamavReview,
        };
        let missed_malware = SubmissionState::ClamavMissedMalware {
            review_status: MissedMalwareReview::AwaitingClamavReview,
        };
        let virustotal_sample = SubmissionState::VirusTotalSample {
            virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued {
                analysis_id: "analysis-1".to_owned(),
            },
        };
        for submission_state in [&false_positive, &missed_malware, &virustotal_sample] {
            assert!(matches!(
                history
                    .record_submission(new_submission(SAMPLE_SHA256, submission_state.clone()))
                    .await
                    .expect("recorded"),
                SubmissionRecording::SubmissionRecorded(_)
            ));
        }
        assert!(matches!(
            history
                .record_submission(new_submission(&"a".repeat(64), false_positive.clone()))
                .await
                .expect("other hash"),
            SubmissionRecording::SubmissionRecorded(_)
        ));
        assert!(matches!(
            history
                .record_submission(new_submission(SAMPLE_SHA256, missed_malware))
                .await
                .expect("duplicate"),
            SubmissionRecording::AlreadySubmitted(_)
        ));
        assert!(matches!(
            history
                .find_earlier_submission(SAMPLE_SHA256, SubmissionTarget::ClamavFalsePositive)
                .await
                .expect("found"),
            EarlierSubmission::SubmittedBefore(_)
        ));
        assert_eq!(
            history
                .find_earlier_submission(SAMPLE_SHA256, SubmissionTarget::MalwareBazaarSample)
                .await
                .expect("searched"),
            EarlierSubmission::NotSubmittedBefore
        );
        assert_eq!(history.list_submissions().await.expect("listed").len(), 4);
    }

    #[tokio::test]
    async fn a_refused_submission_can_be_tried_again_and_is_replaced() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        history
            .record_submission(new_submission(
                SAMPLE_SHA256,
                SubmissionState::VirusTotalSample {
                    virustotal_status: VirusTotalSampleStatus::SubmissionRefused {
                        refusal_reason: "BadRequestError".to_owned(),
                    },
                },
            ))
            .await
            .expect("refused");
        assert_eq!(
            history
                .find_earlier_submission(SAMPLE_SHA256, SubmissionTarget::VirusTotalSample)
                .await
                .expect("searched"),
            EarlierSubmission::NotSubmittedBefore
        );
        let queued_state = SubmissionState::VirusTotalSample {
            virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued {
                analysis_id: "analysis-2".to_owned(),
            },
        };
        assert!(matches!(
            history
                .record_submission(new_submission(SAMPLE_SHA256, queued_state.clone()))
                .await
                .expect("retried"),
            SubmissionRecording::SubmissionRecorded(_)
        ));
        let listed_submissions = history.list_submissions().await.expect("listed");
        assert_eq!(listed_submissions.len(), 1);
        assert_eq!(listed_submissions[0].submission_state, queued_state);
        assert_eq!(detail_row_count(&temporary_root), 1);
    }

    #[tokio::test]
    async fn a_status_update_replaces_its_details_under_the_same_key() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        history
            .record_submission(new_submission(
                SAMPLE_SHA256,
                SubmissionState::VirusTotalSample {
                    virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued {
                        analysis_id: "analysis-3".to_owned(),
                    },
                },
            ))
            .await
            .expect("recorded");
        let analysed_state = SubmissionState::VirusTotalSample {
            virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysed {
                analysis_id: "analysis-3".to_owned(),
                malicious_count: 12,
                engine_count: 68,
            },
        };
        history
            .update_submission_state(SAMPLE_SHA256, analysed_state.clone())
            .await
            .expect("updated");
        let listed_submissions = history.list_submissions().await.expect("listed");
        assert_eq!(listed_submissions.len(), 1);
        assert_eq!(listed_submissions[0].submission_state, analysed_state);
        assert_eq!(detail_row_count(&temporary_root), 2);
        assert!(matches!(
            history
                .update_submission_state(
                    &"c".repeat(64),
                    SubmissionState::MalwareBazaarSample {
                        bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
                    },
                )
                .await,
            Err(ActivityHistoryFailure::StoredSubmissionUnreadable)
        ));
    }

    #[tokio::test]
    async fn the_schema_refuses_rows_that_cannot_exist() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        drop(history.list_submissions().await.expect("schema created"));
        let mut sqlite_connection = inspection_connection(&temporary_root);
        sqlite_connection
            .batch_execute(&format!(
                "INSERT INTO submissions VALUES ('{SAMPLE_SHA256}', 'clamav', 'missed_malware', \
                 'a', 1, 'awaiting_review');
                 INSERT INTO submissions VALUES ('{SAMPLE_SHA256}', 'virustotal', \
                 'malware_sample', 'a', 1, 'analysis_queued');
                 INSERT INTO virustotal_analyses VALUES ('{SAMPLE_SHA256}', 'virustotal', \
                 'malware_sample', 'analysis_queued', 'analysis-1');"
            ))
            .expect("valid rows");
        [
            format!(
                "INSERT INTO submissions VALUES ('{SAMPLE_SHA256}', 'virustotal', 'shredded', \
                 'a', 1, 'analysed')"
            ),
            "INSERT INTO submissions VALUES ('ab', 'malware_bazaar', 'malware_sample', 'a', 1, \
             'listed')"
                .to_owned(),
            format!(
                "INSERT INTO submissions VALUES ('{SAMPLE_SHA256}', 'malware_bazaar', \
                 'malware_sample', 'a', 1, 'analysed')"
            ),
            format!(
                "INSERT INTO submissions VALUES ('{SAMPLE_SHA256}', 'clamav', 'malware_sample', \
                 'a', 1, 'awaiting_review')"
            ),
            format!(
                "INSERT INTO false_positive_signatures VALUES ('{SAMPLE_SHA256}', 'clamav', \
                 'missed_malware', 'awaiting_review', 'Win.Trojan.Agent')"
            ),
            format!(
                "INSERT INTO clamav_review_settlements VALUES ('{SAMPLE_SHA256}', 'clamav', \
                 'missed_malware', 'now_detected')"
            ),
            format!(
                "INSERT INTO settled_database_versions VALUES ('{SAMPLE_SHA256}', 'clamav', \
                 'missed_malware', 28173)"
            ),
            format!(
                "INSERT INTO virustotal_verdicts VALUES ('{SAMPLE_SHA256}', 'virustotal', \
                 'malware_sample', 'analysed', 1, 70)"
            ),
            format!(
                "INSERT INTO upload_refusals VALUES ('{SAMPLE_SHA256}', 'virustotal', \
                 'malware_sample', 'refused', 'BadRequestError')"
            ),
        ]
        .into_iter()
        .for_each(|invalid_insert| {
            assert!(
                sqlite_connection.batch_execute(&invalid_insert).is_err(),
                "accepted: {invalid_insert}"
            );
        });
        assert!(
            diesel::update(
                submissions::table
                    .filter(submissions::submission_service.eq("virustotal"))
                    .filter(submissions::content_sha256.eq(SAMPLE_SHA256)),
            )
            .set(submissions::submission_status.eq("refused"))
            .execute(&mut sqlite_connection)
            .is_err()
        );
    }

    #[tokio::test]
    async fn a_settlement_without_a_readable_version_stores_no_version_row() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        history
            .record_submission(new_submission(
                SAMPLE_SHA256,
                SubmissionState::ClamavMissedMalware {
                    review_status: MissedMalwareReview::NowDetected {
                        database_version: SignatureDatabaseVersion::VersionUnreadable,
                    },
                },
            ))
            .await
            .expect("recorded");
        let version_rows = settled_database_versions::table
            .count()
            .get_result::<i64>(&mut inspection_connection(&temporary_root))
            .expect("count");
        assert_eq!(version_rows, 0);
    }

    #[tokio::test]
    async fn a_status_without_its_detail_row_is_unreadable() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let history = fixture_history(&temporary_root);
        drop(history.list_submissions().await.expect("schema created"));
        diesel::insert_into(submissions::table)
            .values(&SubmissionColumns {
                content_sha256: SAMPLE_SHA256.to_owned(),
                submission_service: "virustotal".to_owned(),
                submission_kind: "malware_sample".to_owned(),
                file_name: "a".to_owned(),
                submitted_at_unix: 1,
                submission_status: "analysis_queued".to_owned(),
            })
            .execute(&mut inspection_connection(&temporary_root))
            .expect("orphaned status");
        assert!(matches!(
            history.list_submissions().await,
            Err(ActivityHistoryFailure::StoredSubmissionUnreadable)
        ));
    }

    #[test]
    fn stored_combinations_that_cannot_exist_are_unreadable() {
        assert!(matches!(
            SubmissionTarget::from_stored_columns("virustotal", "false_positive"),
            Err(ActivityHistoryFailure::StoredSubmissionUnreadable)
        ));
        assert!(matches!(
            SubmissionTarget::from_stored_columns("clamav", "malware_sample"),
            Err(ActivityHistoryFailure::StoredSubmissionUnreadable)
        ));
        assert!(matches!(
            SignatureDatabaseVersion::from_stored_version(Some(-1)),
            Err(ActivityHistoryFailure::StoredSubmissionUnreadable)
        ));
    }

    #[test]
    fn only_uploads_that_reached_a_service_link_to_its_entry() {
        assert_eq!(
            SubmissionState::MalwareBazaarSample {
                bazaar_status: BazaarSampleStatus::ListedOnMalwareBazaar,
            }
            .remote_entry_link("ab12"),
            RemoteEntryLink::RemoteEntryAt {
                entry_url: "https://bazaar.abuse.ch/sample/ab12/".to_owned()
            }
        );
        assert_eq!(
            SubmissionState::VirusTotalSample {
                virustotal_status: VirusTotalSampleStatus::VirusTotalAnalysisQueued {
                    analysis_id: "analysis-1".to_owned(),
                },
            }
            .remote_entry_link("ab12"),
            RemoteEntryLink::RemoteEntryAt {
                entry_url: "https://www.virustotal.com/gui/file/ab12".to_owned()
            }
        );
        assert_eq!(
            SubmissionState::ClamavMissedMalware {
                review_status: MissedMalwareReview::AwaitingClamavReview,
            }
            .remote_entry_link("ab12"),
            RemoteEntryLink::NoRemoteEntry
        );
    }
}
