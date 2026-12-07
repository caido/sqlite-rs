mod callbacks;
mod index;
mod types;
mod utils;

use std::{
    ffi::{CString, c_char, c_int, c_void},
    mem, ptr,
};

pub use index::{ConstraintOp, IndexConstraint, IndexInfo, IndexOrderBy};
use libsqlite3_sys::{SQLITE_OK, sqlite3, sqlite3_create_module_v2, sqlite3_module};
pub use types::{UpdateVTab, VTab, VTabArgs, VTabCursor};

use crate::{
    Connection, SqliteError,
    virtual_table::{callbacks::*, types::ModuleData},
};

impl Connection {
    pub fn create_module<T: UpdateVTab>(
        &self,
        name: &str,
        aux: Option<T::Aux>,
    ) -> Result<(), SqliteError> {
        let mut module: sqlite3_module = unsafe { mem::zeroed() };

        module.iVersion = 1;
        module.xCreate = Some(x_create::<T>);
        module.xConnect = Some(x_connect::<T>);
        module.xBestIndex = Some(x_best_index::<T>);
        module.xDisconnect = Some(x_disconnect::<T>);
        module.xDestroy = Some(x_destroy::<T>);
        module.xOpen = Some(x_open::<T>);
        module.xClose = Some(x_close::<T>);
        module.xFilter = Some(x_filter::<T>);
        module.xNext = Some(x_next::<T>);
        module.xEof = Some(x_eof::<T>);
        module.xColumn = Some(x_column::<T>);
        module.xRowid = Some(x_rowid::<T>);
        module.xUpdate = Some(x_update::<T>);

        let c_name = CString::new(name)?;

        let data = Box::into_raw(Box::new(ModuleData::<T> { module, aux }));

        let rc = unsafe {
            create_module_v2_raw(
                self.conn.as_ptr(),
                c_name.as_ptr(),
                ptr::addr_of!((*data).module),
                data.cast(),
                Some(drop_module_data::<T>),
            )
        };

        if rc != SQLITE_OK {
            return Err(unsafe {
                SqliteError::from_db(self.conn.as_ptr(), "sqlite3_create_module_v2", rc)
            });
        }

        Ok(())
    }
}

unsafe fn create_module_v2_raw(
    db: *mut sqlite3,
    name: *const c_char,
    module: *const sqlite3_module,
    client_data: *mut c_void,
    x_destroy: Option<unsafe extern "C" fn(*mut c_void)>,
) -> c_int {
    unsafe { sqlite3_create_module_v2(db, name, module, client_data, x_destroy) }
}

unsafe extern "C" fn drop_module_data<T: VTab>(p: *mut c_void) {
    if !p.is_null() {
        unsafe { drop(Box::from_raw(p.cast::<ModuleData<T>>())) };
    }
}
