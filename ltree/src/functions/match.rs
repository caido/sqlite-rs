use sqlite_ffi::{Context, SqliteError, Value};

use crate::{lquery::Lquery, ltree::Ltree};

pub fn sqlite_ltree_match(mut context: Context, values: &[Value]) -> Result<(), SqliteError> {
    let text = values[0].to_text()?;

    Ltree::new(text).map_err(|e| SqliteError::Message(e.to_string()))?;

    let aux = context.aux::<Lquery>(1);

    let matched = match aux.get() {
        Ok(lquery) => lquery.matches(text),

        Err(SqliteError::PointerNotValid(_)) => {
            let lquery_text = values[1].to_text()?;
            let lquery =
                Lquery::new(lquery_text).map_err(|e| SqliteError::Message(e.to_string()))?;

            let matched = lquery.matches(text);
            aux.set(lquery);
            matched
        }

        Err(err) => return Err(err),
    };

    context.result_bool(matched);

    Ok(())
}
