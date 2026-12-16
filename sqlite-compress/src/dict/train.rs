use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use sqlite_ffi::{Connection, SqlValue, first_value, sample_bytes};

use crate::{
    CodecKind, Header, SetupColumn, SetupTable,
    cache::{get_decoder_in_cache, insert_into_caches},
    dict::{
        DICT_TABLE_NAME,
        types::{ColumnKey, DictId},
    },
    functions::{CodecError, Level, ParsedBlob, decompress_raw, decompress_with_decoder},
    setup::{RetrainPolicy, SetupConfig, SetupConnection, SetupError, SqlIdent},
    state::ExtensionState,
    utils::quote_qualified,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainStage {
    Sampling,
    BuildingDictionary,
}

pub struct TrainProgress {
    pub stage: TrainStage,
    pub schema: String,
    pub table: String,
    pub column: String,
    pub samples_done: usize,
    pub samples_target: usize,
}

pub struct TrainOptions<F> {
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress_every: usize,
    pub on_progress: Option<F>,
}

impl Default for TrainOptions<fn(TrainProgress)> {
    fn default() -> Self {
        Self {
            cancel: None,
            progress_every: 0,
            on_progress: None,
        }
    }
}

const MAX_ROW_SIZE: usize = 256 * 1024;

/// Train one dictionary for every column in `config`.
///
/// Each column is handled by [`train_by_column`]. A column is skipped, and omitted from the
/// returned ids, when it has fewer than `min_samples` non-empty values, or when the sample
/// count has not grown enough under the column's [`RetrainPolicy`] since the dictionary
/// already stored for it.
/// The first dictionary for a column is trained as soon as `min_samples` is reached.
///
/// A trained column samples up to `max_samples` of random values, builds a zstd
/// dictionary of `dict_capacity` bytes, inserts it into `__compress_dicts`, and updates
/// the in-memory encoder, decoder, and current dict id. The returned [`DictId`] is the
/// new row id; later `compress` calls for that column use it.
///
/// The first error stops the walk. Columns already trained in this call stay stored.
pub fn train_all<C: SetupConnection, F: FnMut(TrainProgress)>(
    connection: &C,
    config: &SetupConfig,
    dict_capacity: usize,
    options: TrainOptions<F>,
) -> Result<Vec<DictId>, SetupError> {
    let mut dict_ids = Vec::new();

    let mut options = options;

    for (table, column) in config.iter_columns() {
        match train_by_column(
            connection,
            table,
            column,
            config.compression_level,
            dict_capacity,
            &mut options,
        )? {
            Some(dict_id) => dict_ids.push(dict_id),
            None => continue,
        }
    }

    Ok(dict_ids)
}

pub fn train_by_column<C: SetupConnection, F: FnMut(TrainProgress)>(
    connection: &C,
    table: &SetupTable,
    column: &SetupColumn,
    compression_level: Level,
    dict_capacity: usize,
    options: &mut TrainOptions<F>,
) -> Result<Option<DictId>, SetupError> {
    validate_config(table.columns.len(), dict_capacity)?;

    let key = ColumnKey::new(
        table.schema.as_str(),
        table.name.as_str(),
        column.name.as_str(),
    );

    let table_name = table.as_qualified_name();
    let column_name = column.name.quote();
    let dict_store = quote_qualified(key.schema(), DICT_TABLE_NAME);

    let state = ExtensionState::from_db(unsafe { connection.sqlite_handle() })?;

    let available = has_enough_samples(&state, &table_name, &column_name, column.min_samples)?;

    has_retrain_required(
        &state,
        &dict_store,
        key.table(),
        key.column(),
        available,
        column.retrain_policy,
    )?;

    let dictionary = build_dictionary(
        &state,
        key.schema(),
        &table_name,
        &column_name,
        column.max_samples,
        dict_capacity,
        options,
    )?;

    let dict_id = persist_dictionary(
        &state,
        &dict_store,
        key.table(),
        key.column(),
        &dictionary,
        available,
    )?;

    insert_into_caches(&state.cache, &key, dict_id, &dictionary, compression_level);

    Ok(Some(dict_id))
}

pub(crate) fn decode_sample(
    state: &ExtensionState,
    blob: Vec<u8>,
    schema: &str,
) -> Result<Vec<u8>, CodecError> {
    let ParsedBlob::Framed(header, payload) = Header::parse_blob(&blob)? else {
        return Ok(blob);
    };

    let codec = CodecKind::try_from(header.codec)?;
    let len = header.uncompressed_len.get() as usize;

    match codec {
        CodecKind::Plain => {
            if payload.len() != len {
                return Err(CodecError::PlainPayloadLengthMismatch {
                    expected: len,
                    actual: payload.len(),
                });
            }

            Ok(payload.to_vec())
        }
        CodecKind::Zstd => {
            let dict_id = DictId::from(header.dict_id.get());

            if dict_id.get() == 0 {
                return decompress_raw(payload, len);
            }

            let decoder = get_decoder_in_cache(state, schema, dict_id)?;
            decompress_with_decoder(payload, &decoder, len)
        }
    }
}

/// Rejects configurations that cannot produce a useful dictionary.
fn validate_config(column_size: usize, dict_capacity: usize) -> Result<(), SetupError> {
    if dict_capacity == 0 {
        return Err(SetupError::InvalidConfig(
            "dictionary capacity must be greater than zero",
        ));
    }

    if column_size == 0 {
        return Err(SetupError::InvalidConfig(
            "at least one column must be configured",
        ));
    }

    Ok(())
}

fn has_enough_samples<C: AsRef<Connection>>(
    connection: &C,
    table_name: &str,
    column_name: &str,
    min_samples: usize,
) -> Result<i64, SetupError> {
    let connection = connection.as_ref();

    let rows = connection
        .query(
            &format!(
                "SELECT COUNT(*) FROM {table_name} \
             WHERE {column_name} IS NOT NULL AND length({column_name}) > 0"
            ),
            &[],
        )
        .map_err(SetupError::from_conn)?;

    let count = first_value(&rows).and_then(SqlValue::as_i64).unwrap_or(0);

    if count >= min_samples as i64 {
        return Ok(count);
    }

    Err(SetupError::InsufficientSamples { count, min_samples })
}

/// Check if the retrain is required.
///
/// Compares the last stored `row_count` for this column to the current sample
/// count. No prior dict → retrain. Otherwise need
/// `last + policy.min_growth(last, dict_count)` samples.
fn has_retrain_required<C: AsRef<Connection>>(
    connection: &C,
    dict_table: &str,
    table_name: &str,
    column_name: &str,
    available: i64,
    policy: RetrainPolicy,
) -> Result<(), SetupError> {
    let connection = connection.as_ref();

    let rows = connection
        .query(
            &format!(
                "SELECT COALESCE(\
                (SELECT row_count FROM {dict_table} \
                 WHERE table_name = ?1 AND column_name = ?2 \
                 ORDER BY id DESC LIMIT 1), -1), \
                (SELECT COUNT(*) FROM {dict_table} \
                 WHERE table_name = ?1 AND column_name = ?2)",
            ),
            &[
                SqlValue::Text(table_name.to_string()),
                SqlValue::Text(column_name.to_string()),
            ],
        )
        .map_err(SetupError::from_conn)?;

    let last = first_value(&rows).and_then(SqlValue::as_i64).unwrap_or(0);

    let dict_count = rows
        .first()
        .and_then(|r| r.get(1))
        .and_then(SqlValue::as_i64)
        .unwrap_or(0);

    let required = last + policy.min_growth(last, dict_count);

    if last < 0 || available >= required {
        return Ok(());
    }

    Err(SetupError::InvalidConfig(
        "not enough samples available: {available} < {last} + {retrain_growth}",
    ))
}

/// Samples fetched per random query. Scales with `max_samples` so we keep
/// roughly ~10 rounds.
/// Cap at the max number of samples per query.
fn sample_batch_size(max_samples: usize) -> usize {
    const TARGET_ROUNDS: usize = 10;
    const MIN_BATCH: usize = 1;
    const MAX_BATCH: usize = 10_000;

    (max_samples / TARGET_ROUNDS)
        .clamp(MIN_BATCH, MAX_BATCH)
        .min(max_samples.max(1))
}

/// Build the dictionary from the samples.
/// It is done by collecting random samples from the tables, and building the dictionary.
/// Using stream approach to avoid loading all the samples into memory.
fn build_dictionary<F: FnMut(TrainProgress)>(
    state: &ExtensionState,
    schema: &str,
    table_name: &str,
    column_name: &str,
    max_samples: usize,
    dict_capacity: usize,
    options: &mut TrainOptions<F>,
) -> Result<Vec<u8>, SetupError> {
    let mut corpus = Vec::new();
    let mut sizes = Vec::new();
    let mut remaining = max_samples;

    let max_rowid = state
        .connection
        .query(
            &format!("SELECT COALESCE(MAX(rowid), 0) FROM {table_name}"),
            &[],
        )
        .map_err(SetupError::from_conn)?;

    let max_rowid = first_value(&max_rowid)
        .and_then(SqlValue::as_i64)
        .unwrap_or(0);

    if max_rowid <= 0 {
        return Err(SetupError::DictTrain(
            "no non-empty samples available".to_string(),
        ));
    }

    let mut attempts = 0;
    let batch = sample_batch_size(max_samples);
    let rounds_needed = max_samples.div_ceil(batch.max(1));
    let max_attempts = rounds_needed.saturating_mul(4).max(8);

    while remaining > 0 && attempts < max_attempts {
        attempts += 1;

        if options
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
        {
            return Err(SetupError::Cancelled);
        }

        let limit = batch.min(remaining) as i64;

        let stream = state.connection.query_stream(
            &format!(
                "SELECT {column_name} AS value FROM {table_name} \
             WHERE rowid >= (abs(random()) % ?1) + 1 \
               AND {column_name} IS NOT NULL \
               AND length({column_name}) > 0 \
               AND length({column_name}) < {MAX_ROW_SIZE} \
             ORDER BY rowid \
             LIMIT ?2"
            ),
            &[SqlValue::Integer(max_rowid), SqlValue::Integer(limit)],
        )?;

        for row in stream {
            let row = row.map_err(SetupError::from_conn)?;

            let Some(value) = row.first() else {
                continue;
            };

            let Some(blob) = sample_bytes(value) else {
                continue;
            };

            let sample = decode_sample(state, blob, schema).map_err(|e| {
                SetupError::DictTrain(format!("failed to decode training sample: {e}"))
            })?;

            corpus.extend_from_slice(&sample);
            sizes.push(sample.len());
            remaining -= 1;
        }

        let done = max_samples - remaining;
        if options.progress_every > 0
            && done > 0
            && done.is_multiple_of(options.progress_every)
            && let Some(cb) = options.on_progress.as_mut()
        {
            cb(TrainProgress {
                stage: TrainStage::Sampling,
                schema: schema.to_string(),
                table: table_name.to_string(),
                column: column_name.to_string(),
                samples_done: done,
                samples_target: max_samples,
            });
        }
    }

    if sizes.is_empty() {
        return Err(SetupError::DictTrain(
            "no non-empty samples available".to_string(),
        ));
    }

    if let Some(cb) = options.on_progress.as_mut() {
        cb(TrainProgress {
            stage: TrainStage::BuildingDictionary,
            schema: schema.to_string(),
            table: table_name.to_string(),
            column: column_name.to_string(),
            samples_done: sizes.len(),
            samples_target: max_samples,
        });
    }

    zstd::dict::from_continuous(&corpus, &sizes, dict_capacity)
        .map_err(|error| SetupError::DictTrain(error.to_string()))
}

/// Persist the dictionary in the database.
/// It is done by inserting the dictionary into the dictionary store.
/// The dictionary store is a table with the following columns:
/// - id: the id of the dictionary
/// - dict: the dictionary
/// - trained_at: the timestamp of the training
/// - row_count: the number of rows in the dictionary
fn persist_dictionary(
    state: &ExtensionState,
    schema_name: &str,
    table_name: &str,
    column_name: &str,
    dictionary: &[u8],
    row_count: i64,
) -> Result<DictId, SetupError> {
    state
        .connection
        .execute(
            &format!(
                "INSERT INTO {schema_name} (dict, trained_at, table_name, column_name, row_count) \
        VALUES (?1, strftime('%s', 'now'), ?2, ?3, ?4) \
        RETURNING id",
            ),
            &[
                SqlValue::Blob(dictionary.to_vec()),
                SqlValue::Text(table_name.to_string()),
                SqlValue::Text(column_name.to_string()),
                SqlValue::Integer(row_count),
            ],
        )
        .map_err(SetupError::from_conn)
        .and_then(|id| {
            u32::try_from(id)
                .map(DictId::new)
                .map_err(|_| SetupError::DictTrain("dictionary id overflow".to_string()))
        })
}
