mod functions;

use sqlite_ffi::{Connection, SqliteError};
use sqlite_ffi_macros::sqlite_entrypoint;

pub(crate) mod lquery;
pub(crate) mod ltree;
pub(crate) mod utils;

#[sqlite_entrypoint]
pub fn sqlite3_ltree_init(connection: Connection) -> Result<(), SqliteError> {
    connection.create_function("ltree_nlevel", 1, functions::sqlite_ltree_nlevel)?;
    connection.create_function("ltree_is_valid", 1, functions::sqlite_ltree_is_valid)?;
    connection.create_function("ltree_match", 2, functions::sqlite_ltree_match)?;
    connection.create_function("ltree_is_ancestor", 2, functions::sqlite_ltree_is_ancestor)?;
    connection.create_function(
        "ltree_is_descendant",
        2,
        functions::sqlite_ltree_is_descendant,
    )?;
    Ok(())
}
