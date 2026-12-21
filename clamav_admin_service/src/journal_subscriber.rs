use std::io;

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

pub fn install_journal_subscriber() -> io::Result<()> {
    let journal_layer = tracing_journald::layer()?.with_field_prefix(None);
    tracing_subscriber::registry().with(journal_layer).init();
    Ok(())
}
