use ambra_core::dto::{BudgetBucket, BudgetStatusDto};
use ambra_core::AmbraError;
use rusqlite::{params, Connection, OptionalExtension};

use crate::repos::budget_bucket_to_str;
use crate::DbHandle;

#[derive(Clone, Debug)]
pub struct BudgetRepo {
    db: DbHandle,
}

impl BudgetRepo {
    pub fn new(db: DbHandle) -> Self {
        Self { db }
    }

    pub async fn try_consume(
        &self,
        date: String,
        bucket: BudgetBucket,
        limit: u32,
        tokens_in: u64,
        tokens_out: u64,
    ) -> Result<BudgetStatusDto, AmbraError> {
        self.db
            .write(move |conn| try_consume_tx(conn, &date, bucket, limit, tokens_in, tokens_out))
            .await
    }

    pub async fn get_usage(
        &self,
        date: String,
        bucket: BudgetBucket,
        limit: u32,
    ) -> Result<BudgetStatusDto, AmbraError> {
        self.db
            .read(move |conn| get_usage_read(conn, &date, bucket, limit))
            .await
    }

    pub async fn record_tokens(
        &self,
        date: String,
        bucket: BudgetBucket,
        tokens_in: u64,
        tokens_out: u64,
    ) -> Result<(), AmbraError> {
        self.db
            .write(move |conn| record_tokens_tx(conn, &date, bucket, tokens_in, tokens_out))
            .await
    }
}

pub fn try_consume_tx(
    conn: &mut Connection,
    date: &str,
    bucket: BudgetBucket,
    limit: u32,
    tokens_in: u64,
    tokens_out: u64,
) -> Result<BudgetStatusDto, AmbraError> {
    let bucket_str = budget_bucket_to_str(bucket);
    let current = get_usage_read(conn, date, bucket, limit)?;
    if current.calls_used >= limit {
        return Err(AmbraError::BudgetExceeded(bucket_str.to_string()));
    }

    conn.execute(
        "INSERT INTO daily_budget_ledger (date, bucket, calls_used, tokens_in, tokens_out)
         VALUES (?1, ?2, 1, ?3, ?4)
         ON CONFLICT(date, bucket) DO UPDATE SET
            calls_used = daily_budget_ledger.calls_used + 1,
            tokens_in = daily_budget_ledger.tokens_in + excluded.tokens_in,
            tokens_out = daily_budget_ledger.tokens_out + excluded.tokens_out",
        params![date, bucket_str, tokens_in as i64, tokens_out as i64],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to consume daily budget: {e}")))?;

    get_usage_read(conn, date, bucket, limit)
}

pub fn get_usage_read(
    conn: &Connection,
    date: &str,
    bucket: BudgetBucket,
    limit: u32,
) -> Result<BudgetStatusDto, AmbraError> {
    let bucket_str = budget_bucket_to_str(bucket);
    let row: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT calls_used, tokens_in, tokens_out
             FROM daily_budget_ledger
             WHERE date = ?1 AND bucket = ?2",
            params![date, bucket_str],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| AmbraError::Database(format!("Failed to query daily_budget_ledger: {e}")))?;

    let (calls_used, tokens_in, tokens_out) = row.unwrap_or((0, 0, 0));
    Ok(BudgetStatusDto {
        date: date.to_string(),
        bucket,
        calls_used: calls_used.max(0) as u32,
        limit,
        tokens_in: tokens_in.max(0) as u64,
        tokens_out: tokens_out.max(0) as u64,
    })
}

pub fn record_tokens_tx(
    conn: &mut Connection,
    date: &str,
    bucket: BudgetBucket,
    tokens_in: u64,
    tokens_out: u64,
) -> Result<(), AmbraError> {
    let bucket_str = budget_bucket_to_str(bucket);
    conn.execute(
        "INSERT INTO daily_budget_ledger (date, bucket, calls_used, tokens_in, tokens_out)
         VALUES (?1, ?2, 0, ?3, ?4)
         ON CONFLICT(date, bucket) DO UPDATE SET
            tokens_in = daily_budget_ledger.tokens_in + excluded.tokens_in,
            tokens_out = daily_budget_ledger.tokens_out + excluded.tokens_out",
        params![date, bucket_str, tokens_in as i64, tokens_out as i64],
    )
    .map_err(|e| AmbraError::Database(format!("Failed to record budget tokens: {e}")))?;
    Ok(())
}
