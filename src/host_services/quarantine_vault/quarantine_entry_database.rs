use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use bytesize::ByteSize;
use diesel::{prelude::*, sqlite::Sqlite};
use jiff::Timestamp;
use tokio::task::spawn_blocking;

use crate::host_services::{
    clamav_scanner::scanner_output_parser::ThreatIdentity,
    lazaret_database::{
        database_schema::{
            file_contents, pending_payload_hashes, pending_signatures, quarantine,
            quarantine_pending, quarantine_signatures, trusted_contents,
        },
        locked_database_connection::{LockedDatabaseConnection, open_locked_connection},
    },
    quarantine_vault::{
        quarantine_file_moves::{
            QuarantineMoveFailure, RecordedPayloadHash, copy_file_into_quarantine,
            delete_payload_file, discard_copied_payload, ensure_quarantine_directory,
            lexically_normalized_path, neutralize_payload_in_place, open_payload_plaintext,
            parsed_sha256_hex, payload_content_hash, plan_blocked_file_rename,
            read_verified_payload_bytes, remove_quarantined_source,
            remove_stale_neutralizing_copies, rename_blocked_file_into_quarantine,
            restore_payload_file,
        },
        quarantine_payload_format::PlaintextReader,
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StoredDetectionDate {
    DetectedAt(Timestamp),
    UnreadableText(String),
}

impl From<String> for StoredDetectionDate {
    fn from(stored_text: String) -> Self {
        stored_text.parse().map_or_else(
            |_unparseable| Self::UnreadableText(stored_text),
            Self::DetectedAt,
        )
    }
}

fn threat_identity_from_stored(stored_signature: Option<String>) -> ThreatIdentity {
    match stored_signature {
        Some(signature_name) => ThreatIdentity::Signature { signature_name },
        None => ThreatIdentity::BlockedByOnAccess,
    }
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = quarantine, check_for_backend(Sqlite))]
struct StoredEntryColumns {
    entry_id: i64,
    original_path: Vec<u8>,
    quarantine_path: Vec<u8>,
    #[diesel(select_expression = quarantine_signatures::signature_name.nullable())]
    #[diesel(select_expression_type = diesel::dsl::Nullable<quarantine_signatures::signature_name>)]
    signature_name: Option<String>,
    detection_date: String,
    #[diesel(select_expression = file_contents::byte_size)]
    byte_size: i64,
    content_sha256: String,
    original_permissions: i64,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = quarantine_pending, check_for_backend(Sqlite))]
struct StoredPendingColumns {
    quarantine_path: Vec<u8>,
    original_path: Vec<u8>,
    #[diesel(select_expression = pending_signatures::signature_name.nullable())]
    #[diesel(select_expression_type = diesel::dsl::Nullable<pending_signatures::signature_name>)]
    signature_name: Option<String>,
    byte_size: i64,
    #[diesel(select_expression = pending_payload_hashes::content_sha256.nullable())]
    #[diesel(
        select_expression_type = diesel::dsl::Nullable<pending_payload_hashes::content_sha256>
    )]
    content_sha256: Option<String>,
    original_permissions: i64,
}

#[derive(Insertable)]
#[diesel(table_name = quarantine_pending)]
struct NewPendingMove {
    quarantine_path: Vec<u8>,
    original_path: Vec<u8>,
    byte_size: i64,
    original_permissions: i64,
}

#[derive(Insertable)]
#[diesel(table_name = pending_payload_hashes)]
struct NewPendingPayloadHash {
    quarantine_path: Vec<u8>,
    content_sha256: String,
}

#[derive(Insertable)]
#[diesel(table_name = pending_signatures)]
struct NewPendingSignature {
    quarantine_path: Vec<u8>,
    signature_name: String,
}

#[derive(Insertable)]
#[diesel(table_name = file_contents)]
struct NewFileContent<'entry> {
    content_sha256: &'entry str,
    byte_size: i64,
}

#[derive(Insertable)]
#[diesel(table_name = quarantine)]
struct NewQuarantineEntry<'entry> {
    original_path: &'entry [u8],
    quarantine_path: &'entry [u8],
    content_sha256: &'entry str,
    detection_date: String,
    original_permissions: i64,
}

#[diesel::dsl::auto_type]
fn entries_with_contents_and_signatures() -> _ {
    quarantine::table
        .inner_join(file_contents::table)
        .left_join(quarantine_signatures::table)
}

#[diesel::dsl::auto_type]
fn pending_moves_with_hashes_and_signatures() -> _ {
    quarantine_pending::table
        .left_join(pending_signatures::table)
        .left_join(pending_payload_hashes::table)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuarantineEntryRecord {
    pub entry_id: i64,
    pub original_path: PathBuf,
    pub quarantine_path: PathBuf,
    pub threat_identity: ThreatIdentity,
    pub detection_date: StoredDetectionDate,
    pub file_size: ByteSize,
    pub payload_hash: RecordedPayloadHash,
    pub original_permissions: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PendingPayloadHash {
    NotYetHashed,
    Hashed { sha256_hex: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum StoredPendingHash {
    NotYetHashed,
    Hashed { sha256_hex: String },
    UnrecognisedText,
}

impl StoredPendingHash {
    fn from_stored_hash(stored_hash: Option<String>) -> Self {
        match stored_hash {
            None => Self::NotYetHashed,
            Some(stored_text) => parsed_sha256_hex(&stored_text)
                .map_or(Self::UnrecognisedText, |sha256_hex| Self::Hashed {
                    sha256_hex,
                }),
        }
    }
}

struct PendingQuarantineRow {
    quarantine_path: PathBuf,
    original_path: PathBuf,
    threat_identity: ThreatIdentity,
    file_size: ByteSize,
    stored_hash: StoredPendingHash,
    original_permissions: u32,
}

impl From<StoredPendingColumns> for PendingQuarantineRow {
    fn from(pending_columns: StoredPendingColumns) -> Self {
        Self {
            quarantine_path: path_from_stored_bytes(pending_columns.quarantine_path),
            original_path: path_from_stored_bytes(pending_columns.original_path),
            threat_identity: threat_identity_from_stored(pending_columns.signature_name),
            file_size: file_size_from_stored(pending_columns.byte_size),
            stored_hash: StoredPendingHash::from_stored_hash(pending_columns.content_sha256),
            original_permissions: permission_bits_from_stored(pending_columns.original_permissions),
        }
    }
}

struct PendingMove {
    source_path: PathBuf,
    destination_path: PathBuf,
    file_size: ByteSize,
    pending_hash: PendingPayloadHash,
    original_permissions: u32,
}

pub struct VerifiedPayload {
    pub entry_record: QuarantineEntryRecord,
    pub content_sha256: String,
    pub payload_bytes: Vec<u8>,
}

impl std::fmt::Debug for VerifiedPayload {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VerifiedPayload")
            .field("entry_record", &self.entry_record)
            .field("content_sha256", &self.content_sha256)
            .field("payload_size", &self.payload_bytes.len())
            .finish()
    }
}

#[derive(Clone)]
pub struct QuarantineVault {
    database_path: PathBuf,
    quarantine_directory: PathBuf,
}

impl std::fmt::Debug for QuarantineVault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QuarantineVault")
            .field("database_path", &self.database_path)
            .field("quarantine_directory", &self.quarantine_directory)
            .finish_non_exhaustive()
    }
}

fn stored_path_bytes(stored_path: &Path) -> Vec<u8> {
    stored_path.as_os_str().as_bytes().to_vec()
}

fn path_from_stored_bytes(stored_bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(OsString::from_vec(stored_bytes))
}

fn stored_byte_size(file_size: ByteSize) -> i64 {
    i64::try_from(file_size.as_u64()).unwrap_or(i64::MAX)
}

fn file_size_from_stored(stored_byte_size: i64) -> ByteSize {
    ByteSize::b(u64::try_from(stored_byte_size).unwrap_or_default())
}

fn permission_bits_from_stored(stored_permissions: i64) -> u32 {
    u32::try_from(stored_permissions & 0o777).unwrap_or_default()
}

fn entry_record_from_columns(entry_columns: StoredEntryColumns) -> QuarantineEntryRecord {
    QuarantineEntryRecord {
        entry_id: entry_columns.entry_id,
        original_path: path_from_stored_bytes(entry_columns.original_path),
        quarantine_path: path_from_stored_bytes(entry_columns.quarantine_path),
        threat_identity: threat_identity_from_stored(entry_columns.signature_name),
        detection_date: StoredDetectionDate::from(entry_columns.detection_date),
        file_size: file_size_from_stored(entry_columns.byte_size),
        payload_hash: RecordedPayloadHash::from(entry_columns.content_sha256),
        original_permissions: permission_bits_from_stored(entry_columns.original_permissions),
    }
}

fn forget_pending_row(
    sqlite_connection: &mut SqliteConnection,
    payload_path: &Path,
) -> QueryResult<usize> {
    diesel::delete(quarantine_pending::table.find(stored_path_bytes(payload_path)))
        .execute(sqlite_connection)
}

impl QuarantineVault {
    pub async fn open_vault(
        database_path: PathBuf,
        quarantine_directory: PathBuf,
    ) -> Result<Self, QuarantineMoveFailure> {
        let prepared_quarantine_directory = quarantine_directory.clone();
        spawn_blocking(move || ensure_quarantine_directory(&prepared_quarantine_directory))
            .await??;
        let quarantine_vault = Self {
            database_path,
            quarantine_directory,
        };
        let reconciling_connection = quarantine_vault.open_connection().await?;
        quarantine_vault
            .reconcile_pending_entries(&reconciling_connection)
            .await?;
        drop(reconciling_connection);
        quarantine_vault.neutralize_listed_payloads().await;
        Ok(quarantine_vault)
    }

    async fn neutralize_listed_payloads(&self) {
        let quarantine_directory = self.quarantine_directory.clone();
        let listed_entries = self.list_quarantine_entries().await.unwrap_or_default();
        let _interrupted_neutralizing = spawn_blocking(move || {
            remove_stale_neutralizing_copies(&quarantine_directory);
            listed_entries.iter().for_each(|listed_entry| {
                let _payload_stays_raw = neutralize_payload_in_place(
                    &quarantine_directory,
                    &listed_entry.quarantine_path,
                    &listed_entry.payload_hash,
                );
            });
        })
        .await;
    }

    async fn neutralize_committed_payload(&self, recorded_payload: &RecordedPayload) {
        let quarantine_directory = self.quarantine_directory.clone();
        let payload_path = recorded_payload.destination_path.clone();
        let recorded_hash = RecordedPayloadHash::KnownSha256 {
            sha256_hex: recorded_payload.sha256_hex.clone(),
        };
        let _payload_stays_raw = spawn_blocking(move || {
            neutralize_payload_in_place(&quarantine_directory, &payload_path, &recorded_hash)
        })
        .await;
    }

    pub async fn read_payload_plaintext(
        &self,
        entry_id: i64,
    ) -> Result<PlaintextReader<std::fs::File>, QuarantineMoveFailure> {
        let database_connection = self.open_connection().await?;
        let entry_record = self
            .find_quarantine_entry(&database_connection, entry_id)
            .await?;
        drop(database_connection);
        let quarantine_directory = self.quarantine_directory.clone();
        spawn_blocking(move || {
            open_payload_plaintext(&quarantine_directory, &entry_record.quarantine_path)
        })
        .await?
    }

    pub async fn read_verified_payload(
        &self,
        entry_id: i64,
        maximum_size: ByteSize,
    ) -> Result<VerifiedPayload, QuarantineMoveFailure> {
        let database_connection = self.open_connection().await?;
        let entry_record = self
            .find_quarantine_entry(&database_connection, entry_id)
            .await?;
        drop(database_connection);
        let RecordedPayloadHash::KnownSha256 { sha256_hex } = entry_record.payload_hash.clone()
        else {
            return Err(QuarantineMoveFailure::UploadRefusedIntegrityUnknown);
        };
        let quarantine_directory = self.quarantine_directory.clone();
        let payload_path = entry_record.quarantine_path.clone();
        let verified_sha256 = sha256_hex.clone();
        let payload_bytes = spawn_blocking(move || {
            read_verified_payload_bytes(
                &quarantine_directory,
                &payload_path,
                &verified_sha256,
                maximum_size,
            )
        })
        .await??;
        Ok(VerifiedPayload {
            entry_record,
            content_sha256: sha256_hex,
            payload_bytes,
        })
    }

    async fn open_connection(&self) -> Result<LockedDatabaseConnection, QuarantineMoveFailure> {
        open_locked_connection(&self.database_path).await
    }

    async fn reconcile_pending_entries(
        &self,
        database_connection: &LockedDatabaseConnection,
    ) -> Result<(), QuarantineMoveFailure> {
        let pending_entries = database_connection
            .interact(|sqlite_connection| -> Result<_, QuarantineMoveFailure> {
                Ok(pending_moves_with_hashes_and_signatures()
                    .select(StoredPendingColumns::as_select())
                    .load(sqlite_connection)?)
            })
            .await?;
        for pending_columns in pending_entries {
            recover_verified_pending_entry(
                database_connection,
                PendingQuarantineRow::from(pending_columns),
            )
            .await?;
        }
        Ok(())
    }

    pub async fn list_quarantine_entries(
        &self,
    ) -> Result<Vec<QuarantineEntryRecord>, QuarantineMoveFailure> {
        self.open_connection()
            .await?
            .interact(|sqlite_connection| {
                Ok(entries_with_contents_and_signatures()
                    .order((
                        quarantine::detection_date.desc(),
                        quarantine::entry_id.desc(),
                    ))
                    .select(StoredEntryColumns::as_select())
                    .load(sqlite_connection)?
                    .into_iter()
                    .map(entry_record_from_columns)
                    .collect())
            })
            .await
    }

    async fn find_quarantine_entry(
        &self,
        database_connection: &LockedDatabaseConnection,
        entry_id: i64,
    ) -> Result<QuarantineEntryRecord, QuarantineMoveFailure> {
        database_connection
            .interact(move |sqlite_connection| {
                entries_with_contents_and_signatures()
                    .filter(quarantine::entry_id.eq(entry_id))
                    .select(StoredEntryColumns::as_select())
                    .first(sqlite_connection)
                    .optional()?
                    .map(entry_record_from_columns)
                    .ok_or(QuarantineMoveFailure::EntryNotFound { entry_id })
            })
            .await
    }

    async fn record_pending_move(
        &self,
        pending_move: &PendingMove,
        threat_identity: &ThreatIdentity,
    ) -> Result<(), QuarantineMoveFailure> {
        let destination_bytes = stored_path_bytes(&pending_move.destination_path);
        let new_pending_move = NewPendingMove {
            quarantine_path: destination_bytes.clone(),
            original_path: stored_path_bytes(&pending_move.source_path),
            byte_size: stored_byte_size(pending_move.file_size),
            original_permissions: i64::from(pending_move.original_permissions & 0o777),
        };
        let new_pending_hash = match &pending_move.pending_hash {
            PendingPayloadHash::Hashed { sha256_hex } => Some(NewPendingPayloadHash {
                quarantine_path: destination_bytes.clone(),
                content_sha256: sha256_hex.clone(),
            }),
            PendingPayloadHash::NotYetHashed => None,
        };
        let new_pending_signature = match threat_identity {
            ThreatIdentity::Signature { signature_name } => Some(NewPendingSignature {
                quarantine_path: destination_bytes,
                signature_name: signature_name.clone(),
            }),
            ThreatIdentity::BlockedByOnAccess => None,
        };
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    diesel::insert_into(quarantine_pending::table)
                        .values(&new_pending_move)
                        .execute(transaction_connection)?;
                    if let Some(new_pending_hash) = &new_pending_hash {
                        diesel::insert_into(pending_payload_hashes::table)
                            .values(new_pending_hash)
                            .execute(transaction_connection)?;
                    }
                    if let Some(new_pending_signature) = &new_pending_signature {
                        diesel::insert_into(pending_signatures::table)
                            .values(new_pending_signature)
                            .execute(transaction_connection)?;
                    }
                    Ok(())
                })
            })
            .await
    }

    async fn forget_pending_move(&self, destination_path: &Path) {
        if let Ok(database_connection) = self.open_connection().await {
            let forgotten_path = destination_path.to_path_buf();
            let _pending_row_kept = database_connection
                .interact(move |sqlite_connection| {
                    forget_pending_row(sqlite_connection, &forgotten_path)
                        .map_err(QuarantineMoveFailure::from)
                })
                .await;
        }
    }

    pub(super) async fn rename_and_record_blocked_source(
        &self,
        source_path: &Path,
        threat_identity: &ThreatIdentity,
    ) -> Result<RecordedPayload, QuarantineMoveFailure> {
        let normalized_source = lexically_normalized_path(source_path);
        let quarantine_directory = self.quarantine_directory.clone();
        let planned_rename = spawn_blocking(move || {
            plan_blocked_file_rename(&quarantine_directory, &normalized_source)
        })
        .await??;
        let pending_move = PendingMove {
            source_path: planned_rename.source_path.clone(),
            destination_path: planned_rename.destination_path.clone(),
            file_size: planned_rename.file_size,
            pending_hash: PendingPayloadHash::NotYetHashed,
            original_permissions: planned_rename.original_permissions,
        };
        self.record_pending_move(&pending_move, threat_identity)
            .await?;
        let rename_outcome =
            spawn_blocking(move || rename_blocked_file_into_quarantine(&planned_rename))
                .await
                .map_err(QuarantineMoveFailure::from)
                .and_then(|rename_outcome| rename_outcome);
        match rename_outcome {
            Ok(sha256_hex) => Ok(RecordedPayload {
                source_path: pending_move.source_path,
                destination_path: pending_move.destination_path,
                file_size: pending_move.file_size,
                sha256_hex,
                original_permissions: pending_move.original_permissions,
            }),
            Err(rename_failure) => {
                self.forget_pending_move(&pending_move.destination_path)
                    .await;
                Err(rename_failure)
            }
        }
    }

    async fn commit_quarantine_entry(
        &self,
        recorded_payload: &RecordedPayload,
        threat_identity: &ThreatIdentity,
    ) -> Result<i64, QuarantineMoveFailure> {
        let committed_entry = CommittedEntry {
            original_path: recorded_payload.source_path.clone(),
            quarantine_path: recorded_payload.destination_path.clone(),
            threat_identity: threat_identity.clone(),
            file_size: recorded_payload.file_size,
            sha256_hex: recorded_payload.sha256_hex.clone(),
            original_permissions: recorded_payload.original_permissions,
            path_conflict: QuarantinePathConflict::FailOnExistingEntry,
        };
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    insert_committed_entry(transaction_connection, &committed_entry)?;
                    Ok(quarantine::table
                        .filter(
                            quarantine::quarantine_path
                                .eq(stored_path_bytes(&committed_entry.quarantine_path)),
                        )
                        .select(quarantine::entry_id)
                        .first(transaction_connection)?)
                })
            })
            .await
    }

    async fn roll_back_recording_failure(
        &self,
        recorded_payload: &RecordedPayload,
        recording_failure: QuarantineMoveFailure,
    ) -> QuarantineMoveFailure {
        let quarantine_directory = self.quarantine_directory.clone();
        let payload_path = recorded_payload.destination_path.clone();
        let source_path = recorded_payload.source_path.clone();
        let original_permissions = recorded_payload.original_permissions;
        let sha256_hex = recorded_payload.sha256_hex.clone();
        let rollback_outcome = spawn_blocking(move || {
            restore_payload_file(
                &quarantine_directory,
                &payload_path,
                &source_path,
                original_permissions,
                &sha256_hex,
            )
        })
        .await
        .map_err(QuarantineMoveFailure::from)
        .and_then(|restore_outcome| restore_outcome);
        match rollback_outcome {
            Ok(()) => {
                self.forget_pending_move(&recorded_payload.destination_path)
                    .await;
                QuarantineMoveFailure::RecordingFailedFileRestored {
                    recording_failure: Box::new(recording_failure),
                }
            }
            Err(rollback_failure) => QuarantineMoveFailure::RecordingFailedRollbackFailed {
                recording_failure: Box::new(recording_failure),
                rollback_failure: Box::new(rollback_failure),
                payload_path: recorded_payload.destination_path.clone(),
            },
        }
    }

    pub(super) async fn copy_record_and_remove_source(
        &self,
        source_path: &Path,
        threat_identity: &ThreatIdentity,
    ) -> Result<RecordedPayload, QuarantineMoveFailure> {
        let normalized_source = lexically_normalized_path(source_path);
        let quarantine_directory = self.quarantine_directory.clone();
        let copied_payload = spawn_blocking(move || {
            copy_file_into_quarantine(&quarantine_directory, &normalized_source)
        })
        .await??;
        let pending_outcome = self
            .record_pending_move(
                &PendingMove {
                    source_path: copied_payload.source_path.clone(),
                    destination_path: copied_payload.destination_path.clone(),
                    file_size: copied_payload.file_size,
                    pending_hash: PendingPayloadHash::Hashed {
                        sha256_hex: copied_payload.sha256_hex.clone(),
                    },
                    original_permissions: copied_payload.original_permissions,
                },
                threat_identity,
            )
            .await;
        if let Err(pending_failure) = pending_outcome {
            spawn_blocking(move || discard_copied_payload(&copied_payload)).await?;
            return Err(pending_failure);
        }
        let pending_destination = copied_payload.destination_path.clone();
        let removal_outcome = spawn_blocking(move || {
            if let Err(removal_failure) = remove_quarantined_source(&copied_payload) {
                discard_copied_payload(&copied_payload);
                return Err(removal_failure);
            }
            Ok(RecordedPayload {
                source_path: copied_payload.source_path,
                destination_path: copied_payload.destination_path,
                file_size: copied_payload.file_size,
                sha256_hex: copied_payload.sha256_hex,
                original_permissions: copied_payload.original_permissions,
            })
        })
        .await?;
        if removal_outcome.is_err() {
            self.forget_pending_move(&pending_destination).await;
        }
        removal_outcome
    }

    pub async fn move_file_into_quarantine(
        &self,
        source_path: &Path,
        threat_identity: &ThreatIdentity,
    ) -> Result<QuarantineEntryRecord, QuarantineMoveFailure> {
        let recorded_payload = match self
            .copy_record_and_remove_source(source_path, threat_identity)
            .await
        {
            Err(QuarantineMoveFailure::SourceBlockedByOnAccess) => {
                self.rename_and_record_blocked_source(source_path, threat_identity)
                    .await?
            }
            copy_outcome => copy_outcome?,
        };
        match self
            .commit_quarantine_entry(&recorded_payload, threat_identity)
            .await
        {
            Ok(entry_id) => {
                self.neutralize_committed_payload(&recorded_payload).await;
                let database_connection = self.open_connection().await?;
                self.find_quarantine_entry(&database_connection, entry_id)
                    .await
            }
            Err(recording_failure) => Err(self
                .roll_back_recording_failure(&recorded_payload, recording_failure)
                .await),
        }
    }

    async fn remove_entry_record(&self, entry_id: i64) -> Result<(), QuarantineMoveFailure> {
        self.open_connection()
            .await?
            .interact(move |sqlite_connection| {
                sqlite_connection.immediate_transaction(|transaction_connection| {
                    let removed_rows = diesel::delete(quarantine::table.find(entry_id))
                        .execute(transaction_connection)?;
                    if removed_rows == 0 {
                        return Err(QuarantineMoveFailure::EntryRecordNotRemoved);
                    }
                    diesel::delete(
                        file_contents::table
                            .filter(
                                file_contents::content_sha256
                                    .ne_all(quarantine::table.select(quarantine::content_sha256)),
                            )
                            .filter(file_contents::content_sha256.ne_all(
                                trusted_contents::table.select(trusted_contents::content_sha256),
                            )),
                    )
                    .execute(transaction_connection)?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn restore_quarantined_file(
        &self,
        entry_id: i64,
    ) -> Result<QuarantineEntryRecord, QuarantineMoveFailure> {
        let database_connection = self.open_connection().await?;
        let entry_record = self
            .find_quarantine_entry(&database_connection, entry_id)
            .await?;
        drop(database_connection);
        let RecordedPayloadHash::KnownSha256 { sha256_hex } = entry_record.payload_hash.clone()
        else {
            return Err(QuarantineMoveFailure::RestoreRefusedIntegrityUnknown);
        };
        let quarantine_directory = self.quarantine_directory.clone();
        let restored_record = entry_record.clone();
        spawn_blocking(move || {
            restore_payload_file(
                &quarantine_directory,
                &restored_record.quarantine_path,
                &restored_record.original_path,
                restored_record.original_permissions,
                &sha256_hex,
            )
        })
        .await??;
        self.remove_entry_record(entry_id)
            .await
            .map_err(|_removal_failure| QuarantineMoveFailure::EntryRecordNotRemoved)?;
        Ok(entry_record)
    }

    pub async fn delete_quarantined_file(
        &self,
        entry_id: i64,
    ) -> Result<QuarantineEntryRecord, QuarantineMoveFailure> {
        let database_connection = self.open_connection().await?;
        let entry_record = self
            .find_quarantine_entry(&database_connection, entry_id)
            .await?;
        drop(database_connection);
        let quarantine_directory = self.quarantine_directory.clone();
        let payload_path = entry_record.quarantine_path.clone();
        spawn_blocking(move || delete_payload_file(&quarantine_directory, &payload_path)).await??;
        self.remove_entry_record(entry_id)
            .await
            .map_err(|_removal_failure| QuarantineMoveFailure::EntryRecordNotRemoved)?;
        Ok(entry_record)
    }
}

pub(super) struct RecordedPayload {
    source_path: PathBuf,
    destination_path: PathBuf,
    file_size: ByteSize,
    sha256_hex: String,
    original_permissions: u32,
}

enum PendingEntryAssessment {
    RecoverEntry { committed_sha256_hex: String },
    DiscardPendingRow,
    KeepForManualRecovery,
}

fn assess_pending_entry(
    original_path: &Path,
    payload_path: &Path,
    stored_hash: &StoredPendingHash,
) -> PendingEntryAssessment {
    let original_confirmed_missing = matches!(
        std::fs::symlink_metadata(original_path),
        Err(metadata_failure) if metadata_failure.kind() == std::io::ErrorKind::NotFound
    );
    let payload_confirmed_missing = matches!(
        std::fs::symlink_metadata(payload_path),
        Err(metadata_failure) if metadata_failure.kind() == std::io::ErrorKind::NotFound
    );
    match stored_hash {
        StoredPendingHash::NotYetHashed if payload_confirmed_missing => {
            PendingEntryAssessment::DiscardPendingRow
        }
        _payload_may_exist if !original_confirmed_missing => {
            PendingEntryAssessment::KeepForManualRecovery
        }
        StoredPendingHash::NotYetHashed => payload_content_hash(payload_path).map_or(
            PendingEntryAssessment::KeepForManualRecovery,
            |first_sha256_hex| PendingEntryAssessment::RecoverEntry {
                committed_sha256_hex: first_sha256_hex,
            },
        ),
        StoredPendingHash::Hashed { sha256_hex } => match payload_content_hash(payload_path) {
            Ok(actual_sha256_hex) if actual_sha256_hex == *sha256_hex => {
                PendingEntryAssessment::RecoverEntry {
                    committed_sha256_hex: actual_sha256_hex,
                }
            }
            _unverified_payload => PendingEntryAssessment::KeepForManualRecovery,
        },
        StoredPendingHash::UnrecognisedText => PendingEntryAssessment::KeepForManualRecovery,
    }
}

async fn recover_verified_pending_entry(
    database_connection: &LockedDatabaseConnection,
    pending_entry: PendingQuarantineRow,
) -> Result<(), QuarantineMoveFailure> {
    let original_path = pending_entry.original_path.clone();
    let payload_path = pending_entry.quarantine_path.clone();
    let stored_hash = pending_entry.stored_hash.clone();
    let pending_assessment =
        spawn_blocking(move || assess_pending_entry(&original_path, &payload_path, &stored_hash))
            .await?;
    let committed_sha256_hex = match pending_assessment {
        PendingEntryAssessment::KeepForManualRecovery => return Ok(()),
        PendingEntryAssessment::DiscardPendingRow => {
            return database_connection
                .interact(move |sqlite_connection| {
                    forget_pending_row(sqlite_connection, &pending_entry.quarantine_path)?;
                    Ok(())
                })
                .await;
        }
        PendingEntryAssessment::RecoverEntry {
            committed_sha256_hex,
        } => committed_sha256_hex,
    };
    let committed_entry = CommittedEntry {
        original_path: pending_entry.original_path,
        quarantine_path: pending_entry.quarantine_path,
        threat_identity: pending_entry.threat_identity,
        file_size: pending_entry.file_size,
        sha256_hex: committed_sha256_hex,
        original_permissions: pending_entry.original_permissions,
        path_conflict: QuarantinePathConflict::KeepExistingEntry,
    };
    database_connection
        .interact(move |sqlite_connection| {
            sqlite_connection.transaction(|transaction_connection| {
                insert_committed_entry(transaction_connection, &committed_entry)
            })
        })
        .await
}

enum QuarantinePathConflict {
    FailOnExistingEntry,
    KeepExistingEntry,
}

struct CommittedEntry {
    original_path: PathBuf,
    quarantine_path: PathBuf,
    threat_identity: ThreatIdentity,
    file_size: ByteSize,
    sha256_hex: String,
    original_permissions: u32,
    path_conflict: QuarantinePathConflict,
}

fn insert_committed_entry(
    sqlite_connection: &mut SqliteConnection,
    committed_entry: &CommittedEntry,
) -> Result<(), QuarantineMoveFailure> {
    let quarantine_path_bytes = stored_path_bytes(&committed_entry.quarantine_path);
    diesel::insert_or_ignore_into(file_contents::table)
        .values(NewFileContent {
            content_sha256: &committed_entry.sha256_hex,
            byte_size: stored_byte_size(committed_entry.file_size),
        })
        .execute(sqlite_connection)?;
    let new_quarantine_entry = NewQuarantineEntry {
        original_path: committed_entry.original_path.as_os_str().as_bytes(),
        quarantine_path: &quarantine_path_bytes,
        content_sha256: &committed_entry.sha256_hex,
        detection_date: format!("{:.3}", Timestamp::now()),
        original_permissions: i64::from(committed_entry.original_permissions & 0o777),
    };
    match committed_entry.path_conflict {
        QuarantinePathConflict::FailOnExistingEntry => diesel::insert_into(quarantine::table)
            .values(&new_quarantine_entry)
            .execute(sqlite_connection)?,
        QuarantinePathConflict::KeepExistingEntry => {
            diesel::insert_or_ignore_into(quarantine::table)
                .values(&new_quarantine_entry)
                .execute(sqlite_connection)?
        }
    };
    if let ThreatIdentity::Signature { signature_name } = &committed_entry.threat_identity {
        diesel::insert_or_ignore_into(quarantine_signatures::table)
            .values(
                quarantine::table
                    .filter(quarantine::quarantine_path.eq(&quarantine_path_bytes))
                    .select((
                        quarantine::entry_id,
                        signature_name
                            .as_str()
                            .into_sql::<diesel::sql_types::Text>(),
                    )),
            )
            .into_columns((
                quarantine_signatures::entry_id,
                quarantine_signatures::signature_name,
            ))
            .execute(sqlite_connection)?;
    }
    diesel::delete(quarantine_pending::table.find(&quarantine_path_bytes))
        .execute(sqlite_connection)?;
    Ok(())
}

#[cfg(test)]
mod quarantine_entry_database_tests {
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    use diesel::{connection::SimpleConnection, dsl::count_star, sql_query, sql_types::Text};
    use sha2::{Digest, Sha256};
    use tempfile::TempDir;

    use super::*;
    use crate::host_services::{
        activity_history::activity_history_database::{
            ActivityHistory, ActivityRecord, NewActivityEntry, UpdateActivityStatus,
        },
        lazaret_database::{
            database_migration_runner::create_migrated_test_database,
            database_schema::activity_entries, embedded_migration_lists::LAZARET_MIGRATIONS,
        },
    };

    #[derive(QueryableByName)]
    struct IntegrityReport {
        #[diesel(sql_type = Text)]
        integrity_check: String,
    }

    fn signature_identity(signature_name: &str) -> ThreatIdentity {
        ThreatIdentity::Signature {
            signature_name: signature_name.to_owned(),
        }
    }

    fn stored_plaintext(payload_path: &Path) -> Vec<u8> {
        use std::io::Read;
        let mut plaintext = Vec::new();
        crate::host_services::quarantine_vault::quarantine_payload_format::open_plaintext_reader(
            std::fs::File::open(payload_path).expect("payload"),
        )
        .expect("payload reader")
        .read_to_end(&mut plaintext)
        .expect("plaintext");
        plaintext
    }

    struct VaultFixture {
        temporary_root: TempDir,
        quarantine_vault: QuarantineVault,
    }

    impl VaultFixture {
        fn database_path(temporary_root: &TempDir) -> PathBuf {
            temporary_root.path().join("data/lazaret.db")
        }

        fn quarantine_directory(temporary_root: &TempDir) -> PathBuf {
            temporary_root.path().join("data/quarantine")
        }

        async fn open_fixture() -> Self {
            let temporary_root = tempfile::tempdir().expect("temporary root");
            let quarantine_vault = open_fixture_vault(&temporary_root).await;
            Self {
                temporary_root,
                quarantine_vault,
            }
        }

        fn source_file(&self, file_name: &str, file_bytes: &[u8]) -> PathBuf {
            let source_path = self.temporary_root.path().join(file_name);
            fs::write(&source_path, file_bytes).expect("source file");
            source_path
        }
    }

    async fn open_fixture_vault(temporary_root: &TempDir) -> QuarantineVault {
        QuarantineVault::open_vault(
            VaultFixture::database_path(temporary_root),
            VaultFixture::quarantine_directory(temporary_root),
        )
        .await
        .expect("opened vault")
    }

    fn sha256_text(file_bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(file_bytes))
    }

    enum SeededPendingHash<'seeded> {
        NotYetHashed,
        Hashed { sha256_hex: &'seeded str },
        TamperedHash { stored_text: &'seeded str },
    }

    fn open_test_connection(temporary_root: &TempDir) -> SqliteConnection {
        let mut test_connection = SqliteConnection::establish(
            VaultFixture::database_path(temporary_root)
                .to_str()
                .expect("utf-8 path"),
        )
        .expect("sqlite connection");
        test_connection
            .batch_execute("PRAGMA busy_timeout = 30000")
            .expect("busy timeout");
        test_connection
    }

    fn seed_pending_row(
        temporary_root: &TempDir,
        payload_path: &Path,
        original_path: &Path,
        seeded_hash: SeededPendingHash<'_>,
    ) {
        create_migrated_test_database(
            &VaultFixture::database_path(temporary_root),
            LAZARET_MIGRATIONS,
        );
        let mut sqlite_connection = open_test_connection(temporary_root);
        diesel::insert_into(quarantine_pending::table)
            .values(NewPendingMove {
                quarantine_path: stored_path_bytes(payload_path),
                original_path: stored_path_bytes(original_path),
                byte_size: 15,
                original_permissions: 420,
            })
            .execute(&mut sqlite_connection)
            .expect("pending row");
        diesel::insert_into(pending_signatures::table)
            .values(NewPendingSignature {
                quarantine_path: stored_path_bytes(payload_path),
                signature_name: "Crash.Test".to_owned(),
            })
            .execute(&mut sqlite_connection)
            .expect("pending signature");
        let stored_hash = match seeded_hash {
            SeededPendingHash::NotYetHashed => return,
            SeededPendingHash::Hashed { sha256_hex } => sha256_hex,
            SeededPendingHash::TamperedHash { stored_text } => {
                sqlite_connection
                    .batch_execute("PRAGMA ignore_check_constraints=ON")
                    .expect("ignore checks");
                stored_text
            }
        };
        diesel::insert_into(pending_payload_hashes::table)
            .values(NewPendingPayloadHash {
                quarantine_path: stored_path_bytes(payload_path),
                content_sha256: stored_hash.to_owned(),
            })
            .execute(&mut sqlite_connection)
            .expect("pending hash");
    }

    fn insert_tampered_entry(
        temporary_root: &TempDir,
        original_path: &Path,
        payload_path: &Path,
        byte_size: i64,
    ) {
        let mut sqlite_connection = open_test_connection(temporary_root);
        sqlite_connection
            .batch_execute(
                "PRAGMA ignore_check_constraints=ON; PRAGMA foreign_keys=ON; INSERT OR IGNORE \
                 INTO file_contents VALUES ('', 0);",
            )
            .expect("tampered content row");
        diesel::update(file_contents::table.find(""))
            .set(file_contents::byte_size.eq(byte_size))
            .execute(&mut sqlite_connection)
            .expect("tampered size");
        let tampered_entry_id = diesel::insert_into(quarantine::table)
            .values(NewQuarantineEntry {
                original_path: original_path.as_os_str().as_bytes(),
                quarantine_path: payload_path.as_os_str().as_bytes(),
                content_sha256: "",
                detection_date: "2020-01-01T00:00:00Z".to_owned(),
                original_permissions: 420,
            })
            .returning(quarantine::entry_id)
            .get_result::<i64>(&mut sqlite_connection)
            .expect("tampered row");
        diesel::insert_into(quarantine_signatures::table)
            .values((
                quarantine_signatures::entry_id.eq(tampered_entry_id),
                quarantine_signatures::signature_name.eq("Tampered.Test"),
            ))
            .execute(&mut sqlite_connection)
            .expect("tampered signature");
    }

    fn pending_row_count(temporary_root: &TempDir) -> i64 {
        quarantine_pending::table
            .select(count_star())
            .get_result(&mut open_test_connection(temporary_root))
            .expect("pending count")
    }

    #[tokio::test]
    async fn the_screenshot_fixture_loads_as_a_verified_entry() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let quarantine_directory = VaultFixture::quarantine_directory(&temporary_root);
        fs::create_dir_all(&quarantine_directory).expect("quarantine directory");
        let payload_path = quarantine_directory.join("0123456789abcdef_invoice.pdf.exe");
        fs::write(&payload_path, b"fixture payload").expect("payload");
        create_migrated_test_database(
            &VaultFixture::database_path(&temporary_root),
            LAZARET_MIGRATIONS,
        );
        open_test_connection(&temporary_root)
            .batch_execute(
                &include_str!("../../../xtask/assets/quarantine-seed.sql").replace(
                    "@PAYLOAD_PATH@",
                    &format!("'{}'", payload_path.to_string_lossy()),
                ),
            )
            .expect("fixture rows");
        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        let listed_entries = quarantine_vault
            .list_quarantine_entries()
            .await
            .expect("listed");
        assert_eq!(listed_entries.len(), 1);
        assert_eq!(
            listed_entries[0].threat_identity,
            signature_identity("Win.Trojan.Agent")
        );
        assert_eq!(listed_entries[0].file_size, ByteSize::b(15));
        assert_eq!(
            quarantine_vault
                .read_verified_payload(listed_entries[0].entry_id, ByteSize::mib(1))
                .await
                .expect("verified")
                .payload_bytes,
            b"fixture payload"
        );
    }

    #[tokio::test]
    async fn a_source_that_cannot_be_removed_leaves_no_payload_and_no_pending_row() {
        use std::os::unix::fs::PermissionsExt;

        let vault_fixture = VaultFixture::open_fixture().await;
        let locked_folder = vault_fixture.temporary_root.path().join("locked-folder");
        fs::create_dir_all(&locked_folder).expect("locked folder");
        let source_path = locked_folder.join("shared-report.exe");
        fs::write(&source_path, b"readable but not removable").expect("source file");
        fs::set_permissions(&locked_folder, fs::Permissions::from_mode(0o555))
            .expect("read-only folder");
        let move_outcome = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await;
        fs::set_permissions(&locked_folder, fs::Permissions::from_mode(0o755))
            .expect("writable folder");
        assert!(
            move_outcome.is_err(),
            "a file that stays in place was reported as moved"
        );
        assert!(source_path.exists(), "the original file disappeared");
        assert_eq!(pending_row_count(&vault_fixture.temporary_root), 0);
        let left_payloads = fs::read_dir(VaultFixture::quarantine_directory(
            &vault_fixture.temporary_root,
        ))
        .expect("quarantine directory")
        .count();
        assert_eq!(left_payloads, 0, "a payload was left in the quarantine");
    }

    #[tokio::test]
    async fn equal_contents_share_one_content_row_until_the_last_entry_leaves() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let first_source = vault_fixture.source_file("first-copy.bin", b"same bytes");
        let second_source = vault_fixture.source_file("second-copy.bin", b"same bytes");
        let first_entry = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&first_source, &signature_identity("Test.Signature"))
            .await
            .expect("first quarantined");
        let second_entry = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&second_source, &ThreatIdentity::BlockedByOnAccess)
            .await
            .expect("second quarantined");
        let content_rows = || -> i64 {
            file_contents::table
                .select(count_star())
                .get_result(&mut open_test_connection(&vault_fixture.temporary_root))
                .expect("content rows")
        };
        assert_eq!(content_rows(), 1);
        assert_eq!(first_entry.payload_hash, second_entry.payload_hash);
        vault_fixture
            .quarantine_vault
            .delete_quarantined_file(first_entry.entry_id)
            .await
            .expect("first deleted");
        assert_eq!(content_rows(), 1);
        vault_fixture
            .quarantine_vault
            .restore_quarantined_file(second_entry.entry_id)
            .await
            .expect("second restored");
        assert_eq!(content_rows(), 0);
    }

    #[tokio::test]
    async fn deleting_an_entry_keeps_the_content_row_of_trusted_contents() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let activity_history = ActivityHistory::at_database_path(VaultFixture::database_path(
            &vault_fixture.temporary_root,
        ));
        let trusted_source = vault_fixture.source_file("trusted-copy.bin", b"trusted bytes");
        let trusted_entry = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&trusted_source, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        let RecordedPayloadHash::KnownSha256 { sha256_hex } = trusted_entry.payload_hash.clone()
        else {
            panic!("quarantined entry has a known hash");
        };
        activity_history
            .trust_content_for_user(&sha256_hex, 13)
            .await
            .expect("trusted");
        vault_fixture
            .quarantine_vault
            .delete_quarantined_file(trusted_entry.entry_id)
            .await
            .expect("deleted");
        let trusted_list = activity_history.load_user_trust().await.expect("loaded");
        assert_eq!(
            trusted_list.trusted_content_sizes.get(&sha256_hex),
            Some(&13)
        );
    }

    #[tokio::test]
    async fn the_vault_and_the_history_share_one_database_file() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let activity_history = ActivityHistory::at_database_path(VaultFixture::database_path(
            &vault_fixture.temporary_root,
        ));
        let source_path = vault_fixture.source_file("shared.bin", b"shared database bytes");
        let shared_threat = signature_identity("Shared.Test");
        let (quarantine_outcome, history_outcome) = futures::join!(
            vault_fixture
                .quarantine_vault
                .move_file_into_quarantine(&source_path, &shared_threat),
            activity_history.record_activity(applied_update_entry()),
        );
        quarantine_outcome.expect("quarantined");
        history_outcome.expect("recorded");
        let mut shared_connection = open_test_connection(&vault_fixture.temporary_root);
        let quarantine_rows: i64 = quarantine::table
            .select(count_star())
            .get_result(&mut shared_connection)
            .expect("quarantine count");
        let activity_rows: i64 = activity_entries::table
            .select(count_star())
            .get_result(&mut shared_connection)
            .expect("activity count");
        assert_eq!((quarantine_rows, activity_rows), (1, 1));
    }

    fn applied_update_entry() -> NewActivityEntry {
        NewActivityEntry {
            started_at: Timestamp::constant(100, 0),
            activity_record: ActivityRecord::UpdateActivity {
                update_status: UpdateActivityStatus::UpdateApplied,
            },
            duration_millis: 0,
            activity_output: String::new(),
        }
    }

    #[tokio::test]
    async fn another_process_records_history_while_the_vault_stays_open() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let writer_status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "--ignored",
                "host_services::quarantine_vault::quarantine_entry_database::quarantine_entry_database_tests::history_writer_in_another_process",
            ])
            .env("SHARED_DATABASE_ROOT", vault_fixture.temporary_root.path())
            .status()
            .expect("history writer");
        assert!(
            writer_status.success(),
            "the second process could not write"
        );
        let recorded_entries = ActivityHistory::at_database_path(VaultFixture::database_path(
            &vault_fixture.temporary_root,
        ))
        .list_recent_entries()
        .await
        .expect("listed");
        assert_eq!(recorded_entries.len(), 1);
        assert!(
            vault_fixture
                .quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("vault still usable")
                .is_empty()
        );
    }

    #[tokio::test]
    #[ignore = "run only as a child of the shared database test"]
    async fn history_writer_in_another_process() {
        let shared_root =
            PathBuf::from(std::env::var_os("SHARED_DATABASE_ROOT").expect("shared root"));
        ActivityHistory::at_database_path(shared_root.join("data/lazaret.db"))
            .record_activity(applied_update_entry())
            .await
            .expect("recorded from the second process");
    }

    #[tokio::test]
    async fn the_quarantine_schema_refuses_rows_that_cannot_exist() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        drop(open_fixture_vault(&temporary_root).await);
        let mut checked_connection = open_test_connection(&temporary_root);
        let valid_sha256 = sha256_text(b"valid");
        checked_connection
            .batch_execute("PRAGMA foreign_keys = ON")
            .expect("foreign keys");
        diesel::insert_into(file_contents::table)
            .values(NewFileContent {
                content_sha256: &valid_sha256,
                byte_size: 5,
            })
            .execute(&mut checked_connection)
            .expect("valid content row");
        diesel::insert_into(quarantine::table)
            .values((
                quarantine::entry_id.eq(1),
                NewQuarantineEntry {
                    original_path: b"/a",
                    quarantine_path: b"/q/a",
                    content_sha256: &valid_sha256,
                    detection_date: "2026-11-04T12:00:00.000Z".to_owned(),
                    original_permissions: 420,
                },
            ))
            .execute(&mut checked_connection)
            .expect("valid entry row");
        diesel::insert_into(quarantine_pending::table)
            .values(NewPendingMove {
                quarantine_path: b"/q/b".to_vec(),
                original_path: b"/b".to_vec(),
                byte_size: 5,
                original_permissions: 420,
            })
            .execute(&mut checked_connection)
            .expect("valid pending row");
        [
            "INSERT INTO file_contents VALUES ('', 5)".to_owned(),
            format!(
                "INSERT INTO file_contents VALUES ('{}', 5)",
                valid_sha256.to_uppercase()
            ),
            format!(
                "INSERT INTO file_contents VALUES ('{}', -1)",
                sha256_text(b"other")
            ),
            format!(
                "INSERT INTO quarantine VALUES (2, CAST('/c' AS BLOB), CAST('/q/c' AS BLOB), \
                 '{}', '2026-11-04T12:00:00.000Z', 420)",
                sha256_text(b"missing")
            ),
            format!(
                "INSERT INTO quarantine VALUES (2, CAST('/c' AS BLOB), CAST('/q/a' AS BLOB), \
                 '{valid_sha256}', '2026-11-04T12:00:00.000Z', 420)"
            ),
            format!(
                "INSERT INTO quarantine VALUES (2, CAST('/c' AS BLOB), CAST('/q/c' AS BLOB), \
                 '{valid_sha256}', 'yesterday', 420)"
            ),
            format!(
                "INSERT INTO quarantine VALUES (2, CAST('/c' AS BLOB), CAST('/q/c' AS BLOB), \
                 '{valid_sha256}', '2026-11-04T12:00:00.000Z', 3565)"
            ),
            "INSERT INTO quarantine_signatures VALUES (9, 'Orphan.Signature')".to_owned(),
            "INSERT INTO pending_payload_hashes VALUES (CAST('/q/b' AS BLOB), '')".to_owned(),
            format!(
                "INSERT INTO pending_payload_hashes VALUES (CAST('/q/z' AS BLOB), \
                 '{valid_sha256}')"
            ),
            "INSERT INTO pending_signatures VALUES (CAST('/q/z' AS BLOB), 'Orphan')".to_owned(),
            "INSERT INTO quarantine_pending VALUES (CAST('/q/d' AS BLOB), CAST('/d' AS BLOB), -1, \
             420)"
                .to_owned(),
        ]
        .into_iter()
        .for_each(|invalid_insert| {
            assert!(
                checked_connection.batch_execute(&invalid_insert).is_err(),
                "accepted: {invalid_insert}"
            );
        });
        diesel::delete(quarantine_pending::table)
            .execute(&mut checked_connection)
            .expect("pending removed");
        assert!(
            diesel::delete(file_contents::table.find(&valid_sha256))
                .execute(&mut checked_connection)
                .is_err()
        );
    }

    #[tokio::test]
    async fn quarantines_and_restores_with_hash_permissions_and_secure_payload_modes() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("infected.bin", b"malicious bytes");
        fs::set_permissions(&source_path, fs::Permissions::from_mode(0o755)).expect("mode");

        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        assert!(!source_path.exists());
        assert_eq!(
            stored_plaintext(&entry_record.quarantine_path),
            b"malicious bytes"
        );
        assert_eq!(
            fs::metadata(&entry_record.quarantine_path)
                .expect("payload metadata")
                .permissions()
                .mode()
                & 0o777,
            0o400
        );
        assert_eq!(
            fs::metadata(VaultFixture::quarantine_directory(
                &vault_fixture.temporary_root
            ))
            .expect("directory metadata")
            .permissions()
            .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            entry_record.payload_hash,
            RecordedPayloadHash::KnownSha256 {
                sha256_hex: sha256_text(b"malicious bytes")
            }
        );

        vault_fixture
            .quarantine_vault
            .restore_quarantined_file(entry_record.entry_id)
            .await
            .expect("restored");
        assert_eq!(
            fs::read(&source_path).expect("restored"),
            b"malicious bytes"
        );
        assert_eq!(
            fs::metadata(&source_path)
                .expect("restored metadata")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert!(!entry_record.quarantine_path.exists());
        assert!(
            vault_fixture
                .quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("listed")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn on_access_blocks_are_stored_without_a_signature_row_and_read_back() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("blocked.bin", b"blocked bytes");
        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &ThreatIdentity::BlockedByOnAccess)
            .await
            .expect("quarantined");
        assert_eq!(
            entry_record.threat_identity,
            ThreatIdentity::BlockedByOnAccess
        );
        let signature_rows: i64 = quarantine_signatures::table
            .filter(quarantine_signatures::entry_id.eq(entry_record.entry_id))
            .select(count_star())
            .get_result(&mut open_test_connection(&vault_fixture.temporary_root))
            .expect("signature rows");
        assert_eq!(signature_rows, 0);
    }

    #[tokio::test]
    async fn non_utf8_original_paths_round_trip_through_the_database() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture
            .temporary_root
            .path()
            .join(OsString::from_vec(b"restored-\xff.bin".to_vec()));
        fs::write(&source_path, b"legacy bytes").expect("source");
        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Legacy.Signature"))
            .await
            .expect("quarantined");
        assert_eq!(entry_record.original_path, source_path);
        vault_fixture
            .quarantine_vault
            .restore_quarantined_file(entry_record.entry_id)
            .await
            .expect("restored");
        assert_eq!(
            source_path.file_name().expect("file name").as_bytes(),
            b"restored-\xff.bin"
        );
        assert_eq!(fs::read(&source_path).expect("restored"), b"legacy bytes");
    }

    #[tokio::test]
    async fn hash_tampering_blocks_restore_and_preserves_the_payload() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("infected.bin", b"original payload");
        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        fs::set_permissions(
            &entry_record.quarantine_path,
            fs::Permissions::from_mode(0o600),
        )
        .expect("payload mode");
        fs::write(&entry_record.quarantine_path, b"tampered payload").expect("tamper");

        let restore_outcome = vault_fixture
            .quarantine_vault
            .restore_quarantined_file(entry_record.entry_id)
            .await;
        assert!(matches!(
            restore_outcome,
            Err(QuarantineMoveFailure::FileHashMismatch)
        ));
        assert!(!source_path.exists());
        assert_eq!(
            stored_plaintext(&entry_record.quarantine_path),
            b"tampered payload"
        );
        assert_eq!(
            vault_fixture
                .quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("listed"),
            vec![entry_record]
        );
    }

    #[tokio::test]
    async fn verified_reads_return_the_original_bytes_and_leave_the_entry_in_place() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("sample.bin", b"sample payload");
        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        let verified_payload = vault_fixture
            .quarantine_vault
            .read_verified_payload(entry_record.entry_id, ByteSize::mib(1))
            .await
            .expect("verified read");
        assert_eq!(verified_payload.payload_bytes, b"sample payload");
        assert_eq!(
            verified_payload.content_sha256,
            sha256_text(b"sample payload")
        );
        assert!(entry_record.quarantine_path.exists());
        assert!(!source_path.exists());
        assert!(matches!(
            vault_fixture
                .quarantine_vault
                .read_verified_payload(entry_record.entry_id, ByteSize::b(4))
                .await,
            Err(QuarantineMoveFailure::PayloadTooLargeToSend { .. })
        ));
    }

    #[tokio::test]
    async fn verified_reads_refuse_tampered_and_unhashed_payloads() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("tampered.bin", b"original payload");
        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        fs::set_permissions(
            &entry_record.quarantine_path,
            fs::Permissions::from_mode(0o600),
        )
        .expect("payload mode");
        fs::write(&entry_record.quarantine_path, b"tampered payload").expect("tamper");
        assert!(matches!(
            vault_fixture
                .quarantine_vault
                .read_verified_payload(entry_record.entry_id, ByteSize::mib(1))
                .await,
            Err(QuarantineMoveFailure::FileHashMismatch)
        ));

        let temporary_root = tempfile::tempdir().expect("temporary root");
        drop(open_fixture_vault(&temporary_root).await);
        let payload_path =
            VaultFixture::quarantine_directory(&temporary_root).join("unhashed-payload");
        fs::write(&payload_path, b"unhashed payload").expect("payload");
        insert_tampered_entry(
            &temporary_root,
            Path::new("/home/user/unhashed.bin"),
            &payload_path,
            16,
        );
        let unhashed_vault = open_fixture_vault(&temporary_root).await;
        let unhashed_entry = unhashed_vault
            .list_quarantine_entries()
            .await
            .expect("listed")
            .remove(0);
        assert!(matches!(
            unhashed_vault
                .read_verified_payload(unhashed_entry.entry_id, ByteSize::mib(1))
                .await,
            Err(QuarantineMoveFailure::UploadRefusedIntegrityUnknown)
        ));
    }

    #[tokio::test]
    async fn restore_never_overwrites_an_existing_file_or_destination_symlink() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("infected.bin", b"quarantined payload");
        let victim_path = vault_fixture.source_file("victim.txt", b"do not touch");
        let entry_record = vault_fixture
            .quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        symlink(&victim_path, &source_path).expect("destination symlink");

        let restore_outcome = vault_fixture
            .quarantine_vault
            .restore_quarantined_file(entry_record.entry_id)
            .await;
        assert!(matches!(
            restore_outcome,
            Err(QuarantineMoveFailure::SystemCallFailed(
                rustix::io::Errno::EXIST
            ))
        ));
        assert_eq!(fs::read(&victim_path).expect("victim"), b"do not touch");
        assert!(entry_record.quarantine_path.exists());
    }

    #[tokio::test]
    async fn rejects_source_symlinks_without_touching_their_targets() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let target_path = vault_fixture.source_file("target.bin", b"target bytes");
        let link_path = vault_fixture
            .temporary_root
            .path()
            .join("infected-link.bin");
        symlink(&target_path, &link_path).expect("source symlink");

        assert!(
            vault_fixture
                .quarantine_vault
                .move_file_into_quarantine(&link_path, &signature_identity("Test.Signature"))
                .await
                .is_err()
        );
        assert_eq!(fs::read(&target_path).expect("target"), b"target bytes");
        assert!(
            link_path
                .symlink_metadata()
                .expect("link metadata")
                .file_type()
                .is_symlink()
        );
    }

    #[tokio::test]
    async fn restore_masks_tampered_permission_bits_before_creating_the_destination() {
        let VaultFixture {
            temporary_root,
            quarantine_vault,
        } = VaultFixture::open_fixture().await;
        let source_path = temporary_root.path().join("permission-mask.bin");
        fs::write(&source_path, b"payload").expect("source");
        let entry_record = quarantine_vault
            .move_file_into_quarantine(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("quarantined");
        drop(quarantine_vault);
        let mut sqlite_connection = open_test_connection(&temporary_root);
        sqlite_connection
            .batch_execute("PRAGMA ignore_check_constraints=ON")
            .expect("ignore checks");
        diesel::update(quarantine::table.find(entry_record.entry_id))
            .set(quarantine::original_permissions.eq(3565))
            .execute(&mut sqlite_connection)
            .expect("tamper permissions");
        drop(sqlite_connection);

        let reopened_vault = open_fixture_vault(&temporary_root).await;
        reopened_vault
            .restore_quarantined_file(entry_record.entry_id)
            .await
            .expect("restored");
        assert_eq!(
            fs::metadata(source_path)
                .expect("restored metadata")
                .permissions()
                .mode()
                & 0o7777,
            0o755
        );
    }

    #[tokio::test]
    async fn startup_preserves_pending_payload_when_an_original_replacement_exists() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let original_path = temporary_root.path().join("replacement.bin");
        let quarantine_directory = VaultFixture::quarantine_directory(&temporary_root);
        let payload_path = quarantine_directory.join("pending-replacement");
        fs::create_dir_all(&quarantine_directory).expect("quarantine directory");
        fs::write(&original_path, b"replacement").expect("replacement");
        fs::write(&payload_path, b"pending payload").expect("payload");
        seed_pending_row(
            &temporary_root,
            &payload_path,
            &original_path,
            SeededPendingHash::Hashed {
                sha256_hex: &sha256_text(b"pending payload"),
            },
        );

        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        assert!(
            quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("listed")
                .is_empty()
        );
        assert_eq!(fs::read(&original_path).expect("original"), b"replacement");
        assert_eq!(
            fs::read(&payload_path).expect("payload"),
            b"pending payload"
        );
        assert_eq!(pending_row_count(&temporary_root), 1);
    }

    #[tokio::test]
    async fn startup_preserves_an_unverified_pending_payload_for_manual_recovery() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let original_path = temporary_root.path().join("missing-original.bin");
        let quarantine_directory = VaultFixture::quarantine_directory(&temporary_root);
        let payload_path = quarantine_directory.join("unverified-pending");
        fs::create_dir_all(&quarantine_directory).expect("quarantine directory");
        fs::write(&payload_path, b"payload changed after crash").expect("payload");
        seed_pending_row(
            &temporary_root,
            &payload_path,
            &original_path,
            SeededPendingHash::TamperedHash {
                stored_text: "not-a-valid-hash",
            },
        );

        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        assert!(
            quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("listed")
                .is_empty()
        );
        assert!(payload_path.exists());
        assert_eq!(pending_row_count(&temporary_root), 1);
    }

    #[tokio::test]
    async fn failed_recording_restores_the_file_to_its_original_location() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("rollback.bin", b"rollback payload");
        let recorded_payload = vault_fixture
            .quarantine_vault
            .copy_record_and_remove_source(&source_path, &signature_identity("Test.Signature"))
            .await
            .expect("copied and recorded");
        assert!(!source_path.exists());
        let recording_failure = vault_fixture
            .quarantine_vault
            .roll_back_recording_failure(
                &recorded_payload,
                QuarantineMoveFailure::EntryRecordNotRemoved,
            )
            .await;
        assert!(matches!(
            recording_failure,
            QuarantineMoveFailure::RecordingFailedFileRestored { .. }
        ));
        assert_eq!(
            fs::read(&source_path).expect("restored"),
            b"rollback payload"
        );
        assert_eq!(pending_row_count(&vault_fixture.temporary_root), 0);
    }

    #[tokio::test]
    async fn blocked_source_is_renamed_recorded_and_restorable() {
        let vault_fixture = VaultFixture::open_fixture().await;
        let source_path = vault_fixture.source_file("blocked.bin", b"blocked payload");
        fs::set_permissions(&source_path, fs::Permissions::from_mode(0o640)).expect("mode");
        let recorded_payload = vault_fixture
            .quarantine_vault
            .rename_and_record_blocked_source(&source_path, &signature_identity("Blocked.Test"))
            .await
            .expect("renamed");
        assert!(!source_path.exists());
        assert_eq!(recorded_payload.sha256_hex, sha256_text(b"blocked payload"));
        assert_eq!(
            fs::metadata(&recorded_payload.destination_path)
                .expect("payload metadata")
                .permissions()
                .mode()
                & 0o777,
            0o400
        );
        let entry_id = vault_fixture
            .quarantine_vault
            .commit_quarantine_entry(&recorded_payload, &signature_identity("Blocked.Test"))
            .await
            .expect("committed");
        assert_eq!(pending_row_count(&vault_fixture.temporary_root), 0);
        vault_fixture
            .quarantine_vault
            .restore_quarantined_file(entry_id)
            .await
            .expect("restored");
        assert_eq!(
            fs::read(&source_path).expect("restored"),
            b"blocked payload"
        );
        assert_eq!(
            fs::metadata(&source_path)
                .expect("restored metadata")
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
    }

    #[tokio::test]
    async fn startup_recovers_a_blocked_rename_interrupted_before_commit() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let original_path = temporary_root.path().join("renamed-before-commit.bin");
        let quarantine_directory = VaultFixture::quarantine_directory(&temporary_root);
        let payload_path = quarantine_directory.join("renamed-payload");
        fs::create_dir_all(&quarantine_directory).expect("quarantine directory");
        fs::write(&payload_path, b"pending payload").expect("payload");
        seed_pending_row(
            &temporary_root,
            &payload_path,
            &original_path,
            SeededPendingHash::NotYetHashed,
        );

        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        let listed_entries = quarantine_vault
            .list_quarantine_entries()
            .await
            .expect("listed");
        assert_eq!(listed_entries.len(), 1);
        assert_eq!(
            listed_entries[0].payload_hash,
            RecordedPayloadHash::KnownSha256 {
                sha256_hex: sha256_text(b"pending payload")
            }
        );
        assert_eq!(pending_row_count(&temporary_root), 0);

        quarantine_vault
            .restore_quarantined_file(listed_entries[0].entry_id)
            .await
            .expect("restored");
        assert_eq!(
            fs::read(&original_path).expect("restored"),
            b"pending payload"
        );
    }

    #[tokio::test]
    async fn tampered_entry_without_a_usable_hash_stays_listed_and_is_never_restored() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        drop(open_fixture_vault(&temporary_root).await);
        let original_path = temporary_root.path().join("legacy-unhashed.bin");
        let payload_path =
            VaultFixture::quarantine_directory(&temporary_root).join("legacy-unhashed-payload");
        fs::write(&payload_path, b"legacy unhashed payload").expect("payload");
        insert_tampered_entry(&temporary_root, &original_path, &payload_path, 23);

        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        let listed_entries = quarantine_vault
            .list_quarantine_entries()
            .await
            .expect("listed");
        assert_eq!(listed_entries.len(), 1);
        assert_eq!(
            listed_entries[0].payload_hash,
            RecordedPayloadHash::IntegrityUnknown
        );
        assert_ne!(
            fs::read(&payload_path).expect("payload"),
            b"legacy unhashed payload"
        );
        assert_eq!(stored_plaintext(&payload_path), b"legacy unhashed payload");

        let restore_outcome = quarantine_vault
            .restore_quarantined_file(listed_entries[0].entry_id)
            .await;
        assert!(matches!(
            restore_outcome,
            Err(QuarantineMoveFailure::RestoreRefusedIntegrityUnknown)
        ));
        assert!(!original_path.exists());
        assert!(payload_path.exists());
        assert_eq!(
            quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("listed"),
            listed_entries
        );

        quarantine_vault
            .delete_quarantined_file(listed_entries[0].entry_id)
            .await
            .expect("deleted");
        assert!(!payload_path.exists());
    }

    #[tokio::test]
    async fn startup_discards_a_blocked_rename_interrupted_before_moving() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let original_path = temporary_root.path().join("not-yet-renamed.bin");
        let quarantine_directory = VaultFixture::quarantine_directory(&temporary_root);
        fs::create_dir_all(&quarantine_directory).expect("quarantine directory");
        let payload_path = quarantine_directory.join("never-written");
        fs::write(&original_path, b"still in place").expect("original");
        seed_pending_row(
            &temporary_root,
            &payload_path,
            &original_path,
            SeededPendingHash::NotYetHashed,
        );

        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        assert!(
            quarantine_vault
                .list_quarantine_entries()
                .await
                .expect("listed")
                .is_empty()
        );
        assert_eq!(
            fs::read(&original_path).expect("original"),
            b"still in place"
        );
        assert_eq!(pending_row_count(&temporary_root), 0);
    }

    #[tokio::test]
    async fn sigkill_between_source_removal_and_commit_recovers_the_entry() {
        let temporary_root = tempfile::tempdir().expect("temporary root");
        let source_path = temporary_root.path().join("crash.bin");
        fs::write(&source_path, b"crash payload").expect("source");
        let crash_status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "--ignored",
                "host_services::quarantine_vault::quarantine_entry_database::quarantine_entry_database_tests::crash_helper_stops_before_commit",
            ])
            .env("CRASH_HELPER_ROOT", temporary_root.path())
            .status()
            .expect("crash helper");
        assert_eq!(
            std::os::unix::process::ExitStatusExt::signal(&crash_status),
            Some(9),
            "helper must die by SIGKILL"
        );
        assert!(!source_path.exists());
        assert_eq!(pending_row_count(&temporary_root), 1);

        let quarantine_vault = open_fixture_vault(&temporary_root).await;
        let listed_entries = quarantine_vault
            .list_quarantine_entries()
            .await
            .expect("listed");
        assert_eq!(listed_entries.len(), 1);
        assert_eq!(listed_entries[0].original_path, source_path);
        assert_eq!(
            stored_plaintext(&listed_entries[0].quarantine_path),
            b"crash payload"
        );
        assert_eq!(pending_row_count(&temporary_root), 0);
        drop(quarantine_vault);

        let integrity_report = sql_query("PRAGMA integrity_check")
            .get_result::<IntegrityReport>(&mut open_test_connection(&temporary_root))
            .expect("integrity check");
        assert_eq!(integrity_report.integrity_check, "ok");
    }

    #[tokio::test]
    #[ignore = "run only as a child of the SIGKILL recovery test"]
    async fn crash_helper_stops_before_commit() {
        let crash_root = PathBuf::from(std::env::var_os("CRASH_HELPER_ROOT").expect("crash root"));
        let quarantine_vault = QuarantineVault::open_vault(
            crash_root.join("data/lazaret.db"),
            crash_root.join("data/quarantine"),
        )
        .await
        .expect("opened vault");
        let _recorded_payload = quarantine_vault
            .copy_record_and_remove_source(
                &crash_root.join("crash.bin"),
                &signature_identity("Crash.Test"),
            )
            .await
            .expect("copied and recorded");
        rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::KILL)
            .expect("self kill");
    }
}
