use sqlite_ffi::Connection;

use crate::{
    setup::{SetupConfig, SetupError},
    utils::quote_identifier,
};

pub const MODULE_NAME: &str = "ltree_index";

/// Called by `setup`: creates the virtual table if it is missing.
/// The module must already be registered on this connection (`sqlite3_ltree_init`).
pub(crate) fn init_virtual_table(
    conn: &Connection,
    config: &SetupConfig,
) -> Result<(), SetupError> {
    conn.batch_execute(&format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS {}.{} USING {MODULE_NAME}",
        quote_identifier(&config.schema),
        quote_identifier(&config.table),
    ))?;
    Ok(())
}
