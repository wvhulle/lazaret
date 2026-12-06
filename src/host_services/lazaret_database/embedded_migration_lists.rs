use diesel_migrations::{EmbeddedMigrations, embed_migrations};

pub const LAZARET_MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");

#[cfg(test)]
pub const TWO_STEP_TEST_MIGRATIONS: EmbeddedMigrations =
    embed_migrations!("src/host_services/lazaret_database/test_migrations/two_steps");

#[cfg(test)]
pub const FAILING_SECOND_STEP_TEST_MIGRATIONS: EmbeddedMigrations =
    embed_migrations!("src/host_services/lazaret_database/test_migrations/failing_second_step");
