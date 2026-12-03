use libsqlite3_sys::sqlite3;

pub trait SetupConnection {
    unsafe fn sqlite_handle(&self) -> *mut sqlite3;
}

pub struct SetupConfig {
    pub schema: String,
    pub table: String,
}
