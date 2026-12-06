use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use diesel::{Connection, ConnectionError, connection::SimpleConnection, sqlite::SqliteConnection};
use tokio::task::{JoinError, spawn_blocking};

use crate::host_services::{
    desktop::file_process_lock::{ProcessFileLock, wait_for_file_lock},
    lazaret_database::{
        database_migration_runner::{DatabaseMigrationFailure, apply_pending_migrations},
        embedded_migration_lists::LAZARET_MIGRATIONS,
    },
    quarantine_vault::quarantine_file_moves::{
        QuarantineMoveFailure, pin_database_file, secure_database_files,
    },
};

pub const LAZARET_DATABASE_FILE_NAME: &str = "lazaret.db";
const CONNECTION_PRAGMAS: &str =
    "PRAGMA busy_timeout = 30000; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;";

pub fn lazaret_database_path(data_directory: &Path) -> PathBuf {
    data_directory.join(LAZARET_DATABASE_FILE_NAME)
}

pub fn quarantine_owner_lock_path(data_directory: &Path) -> PathBuf {
    data_directory.join("quarantine.lock")
}

pub fn database_access_lock_path(database_path: &Path) -> PathBuf {
    database_path.with_extension("lock")
}

#[derive(Debug)]
pub struct DatabasePathNotUtf8;

struct LockedSqliteSession {
    sqlite_connection: SqliteConnection,
    _access_lock: ProcessFileLock,
}

pub struct LockedDatabaseConnection {
    locked_session: Arc<Mutex<LockedSqliteSession>>,
}

impl LockedDatabaseConnection {
    pub async fn interact<Outcome, StoreFailure>(
        &self,
        database_work: impl FnOnce(&mut SqliteConnection) -> Result<Outcome, StoreFailure>
        + Send
        + 'static,
    ) -> Result<Outcome, StoreFailure>
    where
        Outcome: Send + 'static,
        StoreFailure: From<JoinError> + Send + 'static,
    {
        let locked_session = Arc::clone(&self.locked_session);
        spawn_blocking(move || {
            let mut session_guard = locked_session
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            database_work(&mut session_guard.sqlite_connection)
        })
        .await?
    }
}

fn open_locked_session<StoreFailure>(
    database_path: &Path,
) -> Result<LockedSqliteSession, StoreFailure>
where
    StoreFailure: From<std::io::Error>
        + From<QuarantineMoveFailure>
        + From<ConnectionError>
        + From<diesel::result::Error>
        + From<DatabaseMigrationFailure>
        + From<DatabasePathNotUtf8>,
{
    let access_lock = wait_for_file_lock(&database_access_lock_path(database_path))?;
    pin_database_file(database_path)?;
    let database_text_path = database_path.to_str().ok_or(DatabasePathNotUtf8)?;
    let mut sqlite_connection = SqliteConnection::establish(database_text_path)?;
    sqlite_connection.batch_execute(CONNECTION_PRAGMAS)?;
    apply_pending_migrations(&mut sqlite_connection, LAZARET_MIGRATIONS)?;
    sqlite_connection.batch_execute("PRAGMA journal_mode = WAL")?;
    secure_database_files(database_path);
    Ok(LockedSqliteSession {
        sqlite_connection,
        _access_lock: access_lock,
    })
}

pub async fn open_locked_connection<StoreFailure>(
    database_path: &Path,
) -> Result<LockedDatabaseConnection, StoreFailure>
where
    StoreFailure: From<std::io::Error>
        + From<JoinError>
        + From<QuarantineMoveFailure>
        + From<ConnectionError>
        + From<diesel::result::Error>
        + From<DatabaseMigrationFailure>
        + From<DatabasePathNotUtf8>
        + Send
        + 'static,
{
    let opened_path = database_path.to_path_buf();
    let locked_session =
        spawn_blocking(move || open_locked_session::<StoreFailure>(&opened_path)).await??;
    Ok(LockedDatabaseConnection {
        locked_session: Arc::new(Mutex::new(locked_session)),
    })
}
