use sqlite_ffi::{Context, SqliteError, Value};

use crate::ltree::Ltree;

pub fn sqlite_ltree_nlevel(context: Context, values: &[Value]) -> Result<(), SqliteError> {
    let text = values[0].to_text()?;

    let ltree = Ltree::new(text).map_err(|e| SqliteError::Message(e.to_string()))?;

    context.result_int64(ltree.nlevel() as i64);

    Ok(())
}
