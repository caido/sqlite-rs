mod config;
mod error;
mod virtual_table;

pub use error::SetupError;
use sqlite_ffi::Connection;
use virtual_table::init_virtual_table;

use crate::setup::config::{SetupConfig, SetupConnection};

pub fn setup<C: SetupConnection>(conn: &C, config: &SetupConfig) -> Result<(), SetupError> {
    let conn = Connection::from_raw(unsafe { conn.sqlite_handle() });

    init_virtual_table(&conn, config)?;
    //init_trigger(&conn, config);
    Ok(())
}
