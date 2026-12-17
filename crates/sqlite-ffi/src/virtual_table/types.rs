use std::{
    ffi::{CStr, c_char, c_int},
    slice,
};

use libsqlite3_sys::{sqlite3_module, sqlite3_vtab, sqlite3_vtab_cursor};

use crate::{Connection, Context, SqliteError, Value, virtual_table::index::IndexInfo};

pub struct VTabArgs<'a> {
    pub module: &'a str,
    pub database: &'a str,
    pub table: &'a str,
    pub args: Vec<&'a str>,
}

pub trait VTab: Sized + 'static {
    type Aux: 'static;
    type Cursor: VTabCursor;

    fn connect(
        db: &Connection,
        aux: Option<&Self::Aux>,
        args: &VTabArgs<'_>,
    ) -> Result<(String, Self), SqliteError>;

    fn create(
        db: &Connection,
        aux: Option<&Self::Aux>,
        args: &VTabArgs<'_>,
    ) -> Result<(String, Self), SqliteError> {
        Self::connect(db, aux, args)
    }

    fn best_index(&self, info: &mut IndexInfo<'_>) -> Result<(), SqliteError>;

    fn open(&self) -> Result<Self::Cursor, SqliteError>;

    fn disconnect(&mut self) {}

    fn destroy(&mut self) -> Result<(), SqliteError> {
        Ok(())
    }
}

pub trait VTabCursor: Sized + 'static {
    fn filter(
        &mut self,
        idx_num: i32,
        idx_str: Option<&str>,
        args: &[Value],
    ) -> Result<(), SqliteError>;

    fn next(&mut self) -> Result<(), SqliteError>;

    fn eof(&self) -> bool;

    fn column(&self, ctx: &Context, index: i32) -> Result<(), SqliteError>;

    fn rowid(&self) -> Result<i64, SqliteError>;
}

pub trait UpdateVTab: VTab {
    fn delete(&mut self, rowid: i64) -> Result<(), SqliteError>;

    fn insert(&mut self, rowid: Option<i64>, values: &[Value]) -> Result<i64, SqliteError>;

    fn update(
        &mut self,
        old_rowid: i64,
        new_rowid: i64,
        values: &[Value],
    ) -> Result<(), SqliteError>;
}

pub(crate) struct ModuleData<T: VTab> {
    pub(crate) module: sqlite3_module,
    pub(crate) aux: Option<T::Aux>,
}

#[repr(C)]
pub(crate) struct VTabHandle<T> {
    pub(crate) base: sqlite3_vtab,
    pub(crate) table: T,
}

#[repr(C)]
pub(crate) struct CursorHandle<C> {
    pub(crate) base: sqlite3_vtab_cursor,
    pub(crate) cursor: C,
}

impl<'a> VTabArgs<'a> {
    pub(crate) unsafe fn from_raw(
        argc: c_int,
        argv: *const *const c_char,
    ) -> Result<Self, SqliteError> {
        let raw = unsafe { slice::from_raw_parts(argv, argc.max(0) as usize) };
        let mut all = Vec::with_capacity(raw.len());
        for p in raw {
            all.push(unsafe { CStr::from_ptr(*p) }.to_str()?);
        }
        if all.len() < 3 {
            return Err(SqliteError::Message(
                "virtual table: missing module arguments".into(),
            ));
        }
        let args = all.split_off(3);
        Ok(Self {
            module: all[0],
            database: all[1],
            table: all[2],
            args,
        })
    }
}
