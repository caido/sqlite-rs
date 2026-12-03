mod functions;

use sqlite_ffi::{Connection, SqliteError};
use sqlite_ffi_macros::sqlite_entrypoint;

pub(crate) mod ltree;
pub(crate) mod utils;

#[sqlite_entrypoint]
pub fn sqlite3_ltree_init(connection: Connection) -> Result<(), SqliteError> {

    connection.create_function("nlevel", 1, functions::sqlite_nlevel)?;
    connection.create_function("is_valid_ltree", 1, functions::sqlite_is_valid_ltree)?;


/*     define_scalar_function(db, "text2ltree", 1, functions::text2ltree, flags)?;
    define_scalar_function(db, "ltree2text", 1, functions::ltree2text, flags)?;
    define_scalar_function(
        db,
        "ltree_isancestor",
        2,
        functions::ltree_isancestor,
        flags,
    )?;
    define_scalar_function(
        db,
        "ltree_isdescendant",
        2,
        functions::ltree_isdescendant,
        flags,
    )?;
    define_scalar_function(db, "ltree_match", 2, functions::ltree_match, flags)?;
    define_scalar_function(db, "ltree_matchtext", 2, functions::ltree_matchtext, flags)?;

    define_virtual_table_writeable::<vtab::LtreeIndexTable>(db, "ltree_index", None)?;
 */
    Ok(())
}
