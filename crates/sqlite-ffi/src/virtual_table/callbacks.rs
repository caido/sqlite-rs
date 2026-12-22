use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    mem,
};

use libsqlite3_sys::{
    SQLITE_OK, sqlite3, sqlite3_context, sqlite3_declare_vtab, sqlite3_index_info, sqlite3_int64,
    sqlite3_value, sqlite3_vtab, sqlite3_vtab_cursor,
};

use crate::{
    Connection, Context, SqliteError, ValueType,
    virtual_table::{
        index::IndexInfo,
        types::{CursorHandle, ModuleData, UpdateVTab, VTab, VTabArgs, VTabCursor, VTabHandle},
        utils::{cursor, finish, table, values_from_argv, vtab_error},
    },
};

type InitFn<T> =
    fn(&Connection, Option<&<T as VTab>::Aux>, &VTabArgs<'_>) -> Result<(String, T), SqliteError>;

unsafe fn init<T: VTab>(
    db: *mut sqlite3,
    p_aux: *mut c_void,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
    pz_err: *mut *mut c_char,
    init: InitFn<T>,
) -> c_int {
    let res = (|| {
        let data = unsafe { &*p_aux.cast::<ModuleData<T>>() };
        let args = unsafe { VTabArgs::from_raw(argc, argv)? };
        let conn = Connection::from_raw(db);

        let (schema, table) = init(&conn, data.aux.as_ref(), &args)?;

        let schema = CString::new(schema)?;
        let rc = unsafe { sqlite3_declare_vtab(db, schema.as_ptr()) };
        if rc != SQLITE_OK {
            return Err(unsafe { SqliteError::from_db(db, "sqlite3_declare_vtab", rc) });
        }
        Ok(table)
    })();

    match res {
        Ok(table) => {
            let handle = Box::new(VTabHandle {
                base: unsafe { mem::zeroed::<sqlite3_vtab>() },
                table,
            });
            unsafe { *pp_vtab = Box::into_raw(handle).cast() };
            SQLITE_OK
        }
        Err(e) => unsafe { e.report(pz_err) },
    }
}

pub(crate) unsafe extern "C" fn x_create<T: VTab>(
    db: *mut sqlite3,
    p_aux: *mut c_void,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
    pz_err: *mut *mut c_char,
) -> c_int {
    unsafe { init::<T>(db, p_aux, argc, argv, pp_vtab, pz_err, T::create) }
}

pub(crate) unsafe extern "C" fn x_connect<T: VTab>(
    db: *mut sqlite3,
    p_aux: *mut c_void,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
    pz_err: *mut *mut c_char,
) -> c_int {
    unsafe { init::<T>(db, p_aux, argc, argv, pp_vtab, pz_err, T::connect) }
}

pub(crate) unsafe extern "C" fn x_best_index<T: VTab>(
    vtab: *mut sqlite3_vtab,
    info: *mut sqlite3_index_info,
) -> c_int {
    let res = unsafe {
        let mut info = IndexInfo { raw: &mut *info };
        table::<T>(vtab).best_index(&mut info)
    };
    unsafe { finish(vtab, res) }
}

pub(crate) unsafe extern "C" fn x_disconnect<T: VTab>(vtab: *mut sqlite3_vtab) -> c_int {
    unsafe {
        let mut handle = Box::from_raw(vtab.cast::<VTabHandle<T>>());
        handle.table.disconnect();
    }
    SQLITE_OK
}

pub(crate) unsafe extern "C" fn x_destroy<T: VTab>(vtab: *mut sqlite3_vtab) -> c_int {
    let res = unsafe { table::<T>(vtab).destroy() };
    match res {
        Ok(()) => {
            unsafe { drop(Box::from_raw(vtab.cast::<VTabHandle<T>>())) };
            SQLITE_OK
        }
        Err(e) => unsafe { vtab_error(vtab, &e) },
    }
}

pub(crate) unsafe extern "C" fn x_open<T: VTab>(
    vtab: *mut sqlite3_vtab,
    pp_cursor: *mut *mut sqlite3_vtab_cursor,
) -> c_int {
    match unsafe { table::<T>(vtab).open() } {
        Ok(cursor) => {
            let handle = Box::new(CursorHandle {
                base: unsafe { mem::zeroed::<sqlite3_vtab_cursor>() },
                cursor,
            });
            unsafe { *pp_cursor = Box::into_raw(handle).cast() };
            SQLITE_OK
        }
        Err(e) => unsafe { vtab_error(vtab, &e) },
    }
}

pub(crate) unsafe extern "C" fn x_update<T: UpdateVTab>(
    vtab: *mut sqlite3_vtab,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
    p_rowid: *mut sqlite3_int64,
) -> c_int {
    let values = unsafe { values_from_argv(argv, argc) };
    let table = unsafe { table::<T>(vtab) };

    let res = match values.as_slice() {
        [old] => table.delete(old.to_i64()).map(|()| None),
        [old, new, cols @ ..] if matches!(old.value_type(), ValueType::Null) => {
            let rowid = match new.value_type() {
                ValueType::Null => None,
                _ => Some(new.to_i64()),
            };
            table.insert(rowid, cols).map(Some)
        }
        [old, new, cols @ ..] => table
            .update(old.to_i64(), new.to_i64(), cols)
            .map(|()| None),
        [] => Err(SqliteError::Message(
            "xUpdate called without arguments".into(),
        )),
    };

    match res {
        Ok(Some(rowid)) => {
            unsafe { *p_rowid = rowid };
            SQLITE_OK
        }
        Ok(None) => SQLITE_OK,
        Err(e) => unsafe { vtab_error(vtab, &e) },
    }
}

pub(crate) unsafe extern "C" fn x_close<T: VTab>(cur: *mut sqlite3_vtab_cursor) -> c_int {
    unsafe { drop(Box::from_raw(cur.cast::<CursorHandle<T::Cursor>>())) };
    SQLITE_OK
}

pub(crate) unsafe extern "C" fn x_filter<T: VTab>(
    cur: *mut sqlite3_vtab_cursor,
    idx_num: c_int,
    idx_str: *const c_char,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
) -> c_int {
    let res = (|| {
        let idx_str = if idx_str.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(idx_str) }.to_str()?)
        };
        let values = unsafe { values_from_argv(argv, argc) };
        unsafe { cursor::<T>(cur) }.filter(idx_num, idx_str, &values)
    })();
    unsafe { finish((*cur).pVtab, res) }
}

pub(crate) unsafe extern "C" fn x_next<T: VTab>(cur: *mut sqlite3_vtab_cursor) -> c_int {
    let res = unsafe { cursor::<T>(cur).next() };
    unsafe { finish((*cur).pVtab, res) }
}

pub(crate) unsafe extern "C" fn x_eof<T: VTab>(cur: *mut sqlite3_vtab_cursor) -> c_int {
    unsafe { cursor::<T>(cur).eof() as c_int }
}

pub(crate) unsafe extern "C" fn x_column<T: VTab>(
    cur: *mut sqlite3_vtab_cursor,
    ctx: *mut sqlite3_context,
    index: c_int,
) -> c_int {
    let res = unsafe { cursor::<T>(cur).column(&Context::from_raw(ctx), index) };
    unsafe { finish((*cur).pVtab, res) }
}

pub(crate) unsafe extern "C" fn x_rowid<T: VTab>(
    cur: *mut sqlite3_vtab_cursor,
    p_rowid: *mut sqlite3_int64,
) -> c_int {
    match unsafe { cursor::<T>(cur).rowid() } {
        Ok(rowid) => {
            unsafe { *p_rowid = rowid };
            SQLITE_OK
        }
        Err(e) => unsafe { vtab_error((*cur).pVtab, &e) },
    }
}
