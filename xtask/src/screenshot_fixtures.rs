use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use diesel::{Connection, SqliteConnection, connection::SimpleConnection};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

use crate::{fixture_clamav_programs::FIXTURE_PROGRAM_NAMES, task_failure::TaskFailure};

const XTASK_EMBEDDED_MIGRATIONS: EmbeddedMigrations = embed_migrations!("../migrations");
const DIESEL_MANAGED_USER_VERSION: i32 = 1000;
const QUARANTINE_FIXTURE_NAME: &str = "0123456789abcdef_invoice.pdf.exe";
const SCAN_FIXTURE_NAMES: [&str; 3] = [
    "eicar-test.txt",
    "eicar-<b>markup<i>&name.txt",
    "report.pdf",
];

pub struct ScreenshotFixtures {
    pub scan_directory: PathBuf,
    pub search_path: std::ffi::OsString,
}

fn sql_text_literal(literal_text: &str) -> String {
    format!("'{}'", literal_text.replace('\'', "''"))
}

struct SeededFixturePaths {
    payload_path: PathBuf,
    unresolved_path: PathBuf,
    scheduled_path: PathBuf,
}

fn fixture_seed_sql(seeded_paths: &SeededFixturePaths) -> String {
    include_str!("../assets/quarantine-seed.sql").replace(
        "@PAYLOAD_PATH@",
        &sql_text_literal(&seeded_paths.payload_path.to_string_lossy()),
    ) + &include_str!("../assets/detections-seed.sql")
        .replace(
            "@UNRESOLVED_PATH@",
            &sql_text_literal(&seeded_paths.unresolved_path.to_string_lossy()),
        )
        .replace(
            "@SCHEDULED_PATH@",
            &sql_text_literal(&seeded_paths.scheduled_path.to_string_lossy()),
        )
}

fn write_fixture_database(
    database_path: &Path,
    seeded_paths: &SeededFixturePaths,
) -> Result<(), TaskFailure> {
    let mut fixture_connection = SqliteConnection::establish(&database_path.to_string_lossy())?;
    fixture_connection
        .run_pending_migrations(XTASK_EMBEDDED_MIGRATIONS)
        .map_err(|migration_failure| TaskFailure::FixtureMigrationFailed { migration_failure })?;
    fixture_connection.batch_execute(&format!(
        "PRAGMA user_version = {DIESEL_MANAGED_USER_VERSION};"
    ))?;
    fixture_connection.batch_execute(&fixture_seed_sql(seeded_paths))?;
    Ok(())
}

fn seed_lazaret_database(session_root: &Path) -> Result<(), TaskFailure> {
    let application_data = session_root.join("data/lazaret");
    let quarantine_directory = application_data.join("quarantine");
    fs::create_dir_all(&quarantine_directory)?;
    let downloads_directory = session_root.join("home/Downloads");
    fs::create_dir_all(&downloads_directory)?;
    let seeded_paths = SeededFixturePaths {
        payload_path: quarantine_directory.join(QUARANTINE_FIXTURE_NAME),
        unresolved_path: downloads_directory.join("invoice.pdf.exe"),
        scheduled_path: downloads_directory.join("setup-admin_service.bin"),
    };
    fs::write(&seeded_paths.payload_path, b"fixture payload")?;
    fs::write(&seeded_paths.unresolved_path, b"fixture")?;
    fs::write(&seeded_paths.scheduled_path, b"fixture")?;
    write_fixture_database(&application_data.join("lazaret.db"), &seeded_paths)
}

const INSTALLED_FIXTURE_DIRECTORY_VARIABLE: &str = "LAZARET_FIXTURE_PROGRAM_DIRECTORY";

fn fixture_program_directory(session_root: &Path) -> Result<PathBuf, TaskFailure> {
    env::var_os(INSTALLED_FIXTURE_DIRECTORY_VARIABLE).map_or_else(
        || install_fixture_programs(session_root),
        |installed_directory| Ok(PathBuf::from(installed_directory)),
    )
}

fn install_fixture_programs(session_root: &Path) -> Result<PathBuf, TaskFailure> {
    let fixture_directory = session_root.join("fixture-programs");
    fs::create_dir_all(&fixture_directory)?;
    let xtask_executable = env::current_exe()?;
    FIXTURE_PROGRAM_NAMES.iter().try_for_each(|program_name| {
        symlink(&xtask_executable, fixture_directory.join(program_name))
    })?;
    Ok(fixture_directory)
}

pub fn prepare_screenshot_fixtures(session_root: &Path) -> Result<ScreenshotFixtures, TaskFailure> {
    seed_lazaret_database(session_root)?;
    let scan_directory = session_root.join("scan");
    fs::create_dir_all(&scan_directory)?;
    SCAN_FIXTURE_NAMES
        .iter()
        .try_for_each(|fixture_name| fs::write(scan_directory.join(fixture_name), b"fixture"))?;
    let fixture_directory = fixture_program_directory(session_root)?;
    let inherited_paths = env::var_os("PATH").unwrap_or_default();
    let search_path = env::join_paths(
        std::iter::once(fixture_directory).chain(env::split_paths(&inherited_paths)),
    )
    .unwrap_or(inherited_paths);
    Ok(ScreenshotFixtures {
        scan_directory,
        search_path,
    })
}

#[cfg(test)]
mod screenshot_fixtures_tests {
    use diesel::{QueryDsl, RunQueryDsl, dsl::sql, sql_types::Integer};

    use super::*;
    use crate::database_schema::{background_detections, quarantine};

    #[test]
    fn the_seeded_fixture_database_is_fully_migrated_and_quoted() {
        let session_directory = tempfile::Builder::new()
            .prefix("alex's session")
            .tempdir()
            .expect("temporary session directory");
        seed_lazaret_database(session_directory.path()).expect("seeded fixture database");
        let mut seeded_connection = SqliteConnection::establish(
            &session_directory
                .path()
                .join("data/lazaret/lazaret.db")
                .to_string_lossy(),
        )
        .expect("reopened fixture database");
        assert!(
            !seeded_connection
                .has_pending_migration(XTASK_EMBEDDED_MIGRATIONS)
                .expect("pending migration check")
        );
        let stored_user_version: i32 = diesel::select(sql::<Integer>(
            "(SELECT user_version FROM pragma_user_version())",
        ))
        .get_result(&mut seeded_connection)
        .expect("user version");
        assert_eq!(stored_user_version, DIESEL_MANAGED_USER_VERSION);
        let stored_quarantine_path: Vec<u8> = quarantine::table
            .select(quarantine::quarantine_path)
            .first(&mut seeded_connection)
            .expect("seeded quarantine entry");
        assert!(String::from_utf8_lossy(&stored_quarantine_path).contains("alex's session"));
        let seeded_detection_count: i64 = background_detections::table
            .count()
            .get_result(&mut seeded_connection)
            .expect("seeded detection count");
        assert_eq!(seeded_detection_count, 3);
    }
}
