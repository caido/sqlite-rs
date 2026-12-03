use std::{ffi::c_int, ptr, slice};

use libsqlite3_sys::{SQLITE_OK, sqlite3_free, sqlite3_value, sqlite3_vtab, sqlite3_vtab_cursor};

use crate::{
    SqliteError, Value,
    virtual_table::types::{CursorHandle, VTab, VTabHandle},
};

pub(crate) unsafe fn vtab_error(vtab: *mut sqlite3_vtab, err: &SqliteError) -> c_int {
    unsafe {
        let slot = ptr::addr_of_mut!((*vtab).zErrMsg);
        if !(*slot).is_null() {
            sqlite3_free((*slot).cast());
            *slot = ptr::null_mut();
        }
        err.report(slot)
    }
}

pub(crate) unsafe fn finish(vtab: *mut sqlite3_vtab, res: Result<(), SqliteError>) -> c_int {
    match res {
        Ok(()) => SQLITE_OK,
        Err(e) => unsafe { vtab_error(vtab, &e) },
    }
}

pub(crate) unsafe fn table<'a, T>(vtab: *mut sqlite3_vtab) -> &'a mut T {
    unsafe { &mut (*vtab.cast::<VTabHandle<T>>()).table }
}

pub(crate) unsafe fn cursor<'a, T: VTab>(cur: *mut sqlite3_vtab_cursor) -> &'a mut T::Cursor {
    unsafe { &mut (*cur.cast::<CursorHandle<T::Cursor>>()).cursor }
}

pub(crate) unsafe fn values_from_argv(argv: *mut *mut sqlite3_value, argc: c_int) -> Vec<Value> {
    if argv.is_null() || argc <= 0 {
        return Vec::new();
    }
    let raw = unsafe { slice::from_raw_parts(argv, argc as usize) };
    raw.iter().copied().map(Value::from_raw).collect()
}
