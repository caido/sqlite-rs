use std::{
    ffi::{CString, c_char, c_int},
    ptr, slice,
};

use libsqlite3_sys::{
    SQLITE_INDEX_CONSTRAINT_EQ, SQLITE_INDEX_CONSTRAINT_FUNCTION, SQLITE_INDEX_CONSTRAINT_GE,
    SQLITE_INDEX_CONSTRAINT_GLOB, SQLITE_INDEX_CONSTRAINT_GT, SQLITE_INDEX_CONSTRAINT_IS,
    SQLITE_INDEX_CONSTRAINT_ISNOT, SQLITE_INDEX_CONSTRAINT_ISNOTNULL,
    SQLITE_INDEX_CONSTRAINT_ISNULL, SQLITE_INDEX_CONSTRAINT_LE, SQLITE_INDEX_CONSTRAINT_LIKE,
    SQLITE_INDEX_CONSTRAINT_LIMIT, SQLITE_INDEX_CONSTRAINT_LT, SQLITE_INDEX_CONSTRAINT_MATCH,
    SQLITE_INDEX_CONSTRAINT_NE, SQLITE_INDEX_CONSTRAINT_OFFSET, SQLITE_INDEX_CONSTRAINT_REGEXP,
    SQLITE_INDEX_SCAN_UNIQUE, sqlite3_free, sqlite3_index_info, sqlite3_malloc,
};

use crate::SqliteError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintOp {
    Eq,
    Gt,
    Le,
    Lt,
    Ge,
    Match,
    Like,
    Glob,
    Regexp,
    Ne,
    IsNot,
    IsNotNull,
    IsNull,
    Is,
    Limit,
    Offset,
    Function(u8),
    Other(u8),
}

impl From<u8> for ConstraintOp {
    fn from(op: u8) -> Self {
        match op as c_int {
            SQLITE_INDEX_CONSTRAINT_EQ => Self::Eq,
            SQLITE_INDEX_CONSTRAINT_GT => Self::Gt,
            SQLITE_INDEX_CONSTRAINT_LE => Self::Le,
            SQLITE_INDEX_CONSTRAINT_LT => Self::Lt,
            SQLITE_INDEX_CONSTRAINT_GE => Self::Ge,
            SQLITE_INDEX_CONSTRAINT_MATCH => Self::Match,
            SQLITE_INDEX_CONSTRAINT_LIKE => Self::Like,
            SQLITE_INDEX_CONSTRAINT_GLOB => Self::Glob,
            SQLITE_INDEX_CONSTRAINT_REGEXP => Self::Regexp,
            SQLITE_INDEX_CONSTRAINT_NE => Self::Ne,
            SQLITE_INDEX_CONSTRAINT_ISNOT => Self::IsNot,
            SQLITE_INDEX_CONSTRAINT_ISNOTNULL => Self::IsNotNull,
            SQLITE_INDEX_CONSTRAINT_ISNULL => Self::IsNull,
            SQLITE_INDEX_CONSTRAINT_IS => Self::Is,
            SQLITE_INDEX_CONSTRAINT_LIMIT => Self::Limit,
            SQLITE_INDEX_CONSTRAINT_OFFSET => Self::Offset,
            n if n >= SQLITE_INDEX_CONSTRAINT_FUNCTION => Self::Function(op),
            _ => Self::Other(op),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IndexConstraint {
    pub column: i32,
    pub op: ConstraintOp,
    pub usable: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct IndexOrderBy {
    pub column: i32,
    pub desc: bool,
}

pub struct IndexInfo<'a> {
    pub(crate) raw: &'a mut sqlite3_index_info,
}

impl IndexInfo<'_> {
    pub fn constraints(&self) -> Vec<IndexConstraint> {
        let raw = unsafe { raw_slice(self.raw.aConstraint, self.raw.nConstraint) };
        raw.iter()
            .map(|c| IndexConstraint {
                column: c.iColumn,
                op: ConstraintOp::from(c.op),
                usable: c.usable != 0,
            })
            .collect()
    }

    pub fn order_bys(&self) -> Vec<IndexOrderBy> {
        let raw = unsafe { raw_slice(self.raw.aOrderBy, self.raw.nOrderBy) };
        raw.iter()
            .map(|o| IndexOrderBy {
                column: o.iColumn,
                desc: o.desc != 0,
            })
            .collect()
    }

    pub fn columns_used(&self) -> u64 {
        self.raw.colUsed
    }

    pub fn set_argv_index(&mut self, constraint: usize, argv_index: i32) {
        self.usage(constraint).argvIndex = argv_index;
    }

    pub fn set_omit(&mut self, constraint: usize, omit: bool) {
        self.usage(constraint).omit = omit as u8;
    }

    pub fn set_idx_num(&mut self, idx_num: i32) {
        self.raw.idxNum = idx_num;
    }

    pub fn set_idx_str(&mut self, idx_str: &str) -> Result<(), SqliteError> {
        let c_str = CString::new(idx_str)?;
        let bytes = c_str.as_bytes_with_nul();
        let p = unsafe { sqlite3_malloc(bytes.len() as c_int) }.cast::<c_char>();
        if p.is_null() {
            return Err(SqliteError::Message("sqlite3_malloc failed".into()));
        }
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr().cast(), p, bytes.len());
            if self.raw.needToFreeIdxStr != 0 && !self.raw.idxStr.is_null() {
                sqlite3_free(self.raw.idxStr.cast());
            }
        }
        self.raw.idxStr = p;
        self.raw.needToFreeIdxStr = 1;
        Ok(())
    }

    pub fn set_order_by_consumed(&mut self, consumed: bool) {
        self.raw.orderByConsumed = consumed as c_int;
    }

    pub fn set_estimated_cost(&mut self, cost: f64) {
        self.raw.estimatedCost = cost;
    }

    pub fn set_estimated_rows(&mut self, rows: i64) {
        self.raw.estimatedRows = rows;
    }

    /// The plan returns at most one row.
    pub fn set_unique(&mut self, unique: bool) {
        if unique {
            self.raw.idxFlags |= SQLITE_INDEX_SCAN_UNIQUE;
        } else {
            self.raw.idxFlags &= !SQLITE_INDEX_SCAN_UNIQUE;
        }
    }

    fn usage(&mut self, constraint: usize) -> &mut libsqlite3_sys::sqlite3_index_constraint_usage {
        assert!(
            constraint < self.raw.nConstraint as usize,
            "constraint index out of range"
        );
        unsafe { &mut *self.raw.aConstraintUsage.add(constraint) }
    }
}

unsafe fn raw_slice<'a, T>(p: *const T, n: c_int) -> &'a [T] {
    if p.is_null() || n <= 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(p, n as usize) }
    }
}
