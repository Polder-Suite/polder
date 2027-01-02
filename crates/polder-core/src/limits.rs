//! How much one organisation can keep, for an installation that is free for everybody. Off
//! unless `BETA_LIMITS` is `true`.
//!
//! Each product names its limits in [`Limit`]s. The server writes them to the table `limits`
//! when it starts, and a trigger on each table refuses a new row that goes over one. So every
//! way in has the same limits: the API, the tools, batches and syncs. Only new rows are
//! refused, so what is there can still be read, changed and deleted. Two requests at the same
//! moment can go over a limit by a few.

use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, postgres::PgDatabaseError};

use crate::{accounts::MANAGE, auth::Actor, error::ApiError};

const ORGANISATION: &[&str] = &["organisation_id"];

/// The names of columns and the conditions become part of a query, so they are only ever
/// written in the code.
pub struct Limit {
    pub resource: &'static str,
    /// Comes after the number, such as `items`.
    pub what: &'static str,
    pub most: i64,
    table: &'static str,
    /// The columns that say what the limit is for.
    scope: &'static [&'static str],
    /// Which rows count. The table is `t`.
    condition: &'static str,
    amount: &'static str,
    /// For a limit on how many are made in a while: whether that is a day. Then waiting helps.
    period: Option<Period>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Period {
    Day,
    Minute,
}

impl Limit {
    /// At most so many rows in this table for an organisation.
    pub const fn new(
        resource: &'static str,
        most: i64,
        what: &'static str,
        table: &'static str,
    ) -> Self {
        Self {
            resource,
            what,
            most,
            table,
            scope: ORGANISATION,
            condition: "true",
            amount: "count(*)",
            period: None,
        }
    }

    /// For each combination of these columns instead of for an organisation.
    pub const fn for_each(mut self, scope: &'static [&'static str]) -> Self {
        self.scope = scope;
        self
    }

    pub const fn only(mut self, condition: &'static str) -> Self {
        self.condition = condition;
        self
    }

    /// Instead of counting rows.
    pub const fn measured_by(mut self, amount: &'static str) -> Self {
        self.amount = amount;
        self
    }

    /// Counted from midnight UTC. `only` must say so too.
    pub const fn a_day(mut self) -> Self {
        self.period = Some(Period::Day);
        self
    }

    /// Counted over the last minute. `only` must say so too.
    pub const fn a_minute(mut self) -> Self {
        self.period = Some(Period::Minute);
        self
    }
}

/// Public, because Hub can bring an expired token back, which no trigger sees.
pub const TOKENS: Limit = Limit::new("tokens", 100, "active tokens", "tokens")
    .only("NOT t.is_session AND t.revoked_at IS NULL AND coalesce(t.expires_at > now(), true)");

/// What every product has.
const COMMON: &[Limit] = &[
    Limit::new("people", 200, "people on the list", "people").only("t.deleted_at IS NULL"),
    TOKENS,
    // Signing in, and taking access away, always work.
    Limit::new("changes", 20_000, "changes a day", "audit_log")
        .only(
            "t.at >= date_trunc('day', now(), 'UTC') AND t.actor_kind <> 'server'
             AND t.action !~ '^(session|sign_in_link|account|setup|signup)[.]'
             AND t.action NOT IN ('person.blocked', 'person.unblocked', 'person.connected',
                 'token.revoked', 'link.withdrawn', 'member.removed', 'role.changed')",
        )
        .a_day(),
];

/// Makes the limits those of this version, or takes them away.
pub async fn apply(pool: &PgPool, own: &'static [Limit], are_on: bool) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("LOCK TABLE limits IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM limits")
        .execute(&mut *transaction)
        .await?;
    let all = COMMON.iter().chain(own).filter(|_| are_on);
    for limit in all {
        sqlx::query(
            "INSERT INTO limits (resource, what, most, source, scope, condition, amount, a_day)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(limit.resource)
        .bind(limit.what)
        .bind(limit.most)
        .bind(limit.table)
        .bind(limit.scope)
        .bind(limit.condition)
        .bind(limit.amount)
        .bind(limit.period == Some(Period::Day))
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

pub async fn are_on(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM limits)")
        .fetch_one(pool)
        .await
}

/// How many there may be and how much there is now, or nothing when limits are off. `ids` are
/// the values of the columns of the limit.
async fn measure(
    connection: &mut PgConnection,
    limit: &Limit,
    ids: &[&str],
) -> Result<Option<(i64, i64)>, sqlx::Error> {
    let most: Option<i64> = sqlx::query_scalar("SELECT most FROM limits WHERE resource = $1")
        .bind(limit.resource)
        .fetch_optional(&mut *connection)
        .await?;
    let Some(most) = most else {
        return Ok(None);
    };
    let mut query = format!(
        "SELECT ({})::bigint FROM {} t WHERE {}",
        limit.amount, limit.table, limit.condition
    );
    for (at, column) in limit.scope.iter().enumerate() {
        query.push_str(&format!(" AND t.{column} = ${}", at + 1));
    }
    let mut query = sqlx::query_scalar(AssertSqlSafe(query));
    for id in ids {
        query = query.bind(*id);
    }
    let used = query.fetch_one(connection).await?;
    Ok(Some((most, used)))
}

/// For a limit that no trigger checks: the answer when nothing more fits.
pub async fn reached(
    connection: &mut PgConnection,
    limit: &Limit,
    ids: &[&str],
) -> Result<Option<ApiError>, sqlx::Error> {
    let measured = measure(connection, limit, ids).await?;
    Ok(measured
        .filter(|(most, used)| used >= most)
        .map(|(most, _)| refusal(limit.what, most, limit.period)))
}

/// For a limit that no trigger checks. Call this after the change, in its transaction.
pub async fn refuse_over(
    connection: &mut PgConnection,
    limit: &Limit,
    ids: &[&str],
) -> Result<(), ApiError> {
    match measure(connection, limit, ids).await? {
        Some((most, used)) if used > most => Err(refusal(limit.what, most, limit.period)),
        _ => Ok(()),
    }
}

/// `20000` becomes `20,000`.
fn with_commas(number: i64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn refusal(what: &str, most: i64, period: Option<Period>) -> ApiError {
    let title = format!("The limit of {} {what} is reached", with_commas(most));
    let Some(period) = period else {
        return ApiError::conflict(
            "limit_reached",
            title,
            "Remove what you do not need, where that is possible, or ask whoever runs this \
             installation for more",
        );
    };
    let (seconds, fix) = match period {
        Period::Minute => (60, "Try again in a minute"),
        Period::Day => {
            let passed = chrono::Utc::now().timestamp().rem_euclid(86_400);
            (86_400 - passed, "Try again after midnight UTC")
        }
    };
    ApiError::too_many_requests("limit_reached", title, fix, seconds.unsigned_abs())
}

/// The answer for a row that a trigger refused.
pub(crate) fn from_database(error: &sqlx::Error) -> Option<ApiError> {
    let error = error
        .as_database_error()?
        .try_downcast_ref::<PgDatabaseError>()?;
    let period = match error.code() {
        "PL409" => None,
        "PL429" => Some(Period::Day),
        _ => return None,
    };
    let most = error.detail()?.parse().ok()?;
    Some(refusal(error.message(), most, period))
}

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/limits", get(list))
}

#[derive(Serialize)]
struct Use {
    resource: String,
    what: String,
    most: i64,
    /// Nothing for a limit that is not for the whole organisation, such as comments on one
    /// item.
    used: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    resource: String,
    what: String,
    most: i64,
    source: String,
    scope: Vec<String>,
    condition: String,
    amount: String,
}

/// The limits of this product and what the organisation uses. Empty without limits. Only for
/// who manages the organisation, because the numbers count private workspaces too.
async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require(MANAGE)?;
    actor.refuse_agent()?;
    actor.person()?;
    let limits: Vec<Row> = sqlx::query_as(
        "SELECT resource, what, most, source, scope, condition, amount FROM limits
         ORDER BY cardinality(scope), resource",
    )
    .fetch_all(&pool)
    .await?;
    let mut items = Vec::new();
    for limit in limits {
        let used = if limit.scope == ORGANISATION {
            // Only the server writes these, see `apply`.
            let query = format!(
                "SELECT ({})::bigint FROM {} t WHERE t.organisation_id = $1 AND {}",
                limit.amount, limit.source, limit.condition
            );
            let used: i64 = sqlx::query_scalar(AssertSqlSafe(query))
                .bind(&actor.organisation_id)
                .fetch_one(&pool)
                .await?;
            Some(used)
        } else {
            None
        };
        items.push(Use {
            resource: limit.resource,
            what: limit.what,
            most: limit.most,
            used,
        });
    }
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_full_and_when_waiting_helps() {
        let error = refusal("items", 20_000, None);
        assert_eq!(error.status, 409);
        assert_eq!(error.title, "The limit of 20,000 items is reached");
        assert_eq!(error.retry_after, None);
        let error = refusal("events a minute", 300, Some(Period::Minute));
        assert_eq!(error.status, 429);
        assert_eq!(error.title, "The limit of 300 events a minute is reached");
        assert_eq!(error.retry_after, Some(60));
        let error = refusal("x", 1_234_567, Some(Period::Day));
        assert_eq!(error.title, "The limit of 1,234,567 x is reached");
        assert!(
            error
                .retry_after
                .is_some_and(|wait| (1..=86_400).contains(&wait))
        );
    }
}
