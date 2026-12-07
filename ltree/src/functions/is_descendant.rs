use sqlite_ffi::{Context, SqliteError, Value};

use crate::ltree::Ltree;

pub fn sqlite_ltree_is_descendant(context: Context, values: &[Value]) -> Result<(), SqliteError> {
    let first = values[0].to_text()?;
    let second = values[1].to_text()?;

    let first = Ltree::new(first).map_err(|e| SqliteError::Message(e.to_string()))?;
    let second = Ltree::new(second).map_err(|e| SqliteError::Message(e.to_string()))?;

    context.result_bool(second.is_ancestor_of(&first));

    Ok(())
}
