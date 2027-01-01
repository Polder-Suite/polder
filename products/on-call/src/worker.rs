//! Runs escalation steps when they are due.

use std::time::Duration;

use chrono::{DateTime, Utc};
use polder_core::id;
use serde_json::json;
use sqlx::{PgPool, types::Json as Jsonb};

use crate::{
    api::{alerts::add_entry, on_call::schedule_ids, schedules},
    escalation::{Outcome, Position, Step, Target, advance},
    rotation::on_call,
};

/// Never returns. Keeps trying when Postgres is away for a while.
pub async fn run(pool: PgPool) {
    loop {
        if let Err(error) = tick(&pool, Utc::now()).await {
            tracing::error!(%error, "Could not look for alerts that are due");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Handles every alert that is due. Several workers can do this side by side.
pub async fn tick(pool: &PgPool, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    // An alert that fails is skipped until the next tick, so it cannot block the others.
    let mut failed: Vec<String> = Vec::new();
    loop {
        let mut transaction = pool.begin().await?;
        let due: Option<Due> = sqlx::query_as(
            "SELECT id, organisation_id, steps, steps_start_at, next_step FROM alerts
             WHERE next_step_at <= $1 AND id <> ALL($2)
             ORDER BY next_step_at LIMIT 1 FOR UPDATE SKIP LOCKED",
        )
        .bind(now)
        .bind(&failed)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(due) = due else {
            return Ok(());
        };
        let result = match handle(&mut transaction, &due, now).await {
            Ok(()) => transaction.commit().await,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            tracing::error!(%error, alert = due.id, "Could not escalate an alert");
            failed.push(due.id);
        }
    }
}

#[derive(sqlx::FromRow)]
struct Due {
    id: String,
    organisation_id: String,
    steps: Jsonb<Vec<Step>>,
    steps_start_at: DateTime<Utc>,
    next_step: i32,
}

async fn handle(
    connection: &mut sqlx::PgConnection,
    due: &Due,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let ids = schedule_ids(&due.steps);
    let mut schedules = schedules::load(connection, &due.organisation_id, &ids, now).await?;
    // Nobody can be reached for someone who deleted their account. Their override does
    // not count, and their turn or step passes on right away.
    let deleted: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM people WHERE organisation_id = $1 AND deleted_at IS NOT NULL",
    )
    .bind(&due.organisation_id)
    .fetch_all(&mut *connection)
    .await?;
    for (_, overrides) in schedules.values_mut() {
        overrides.retain(|taken| !deleted.contains(&taken.person));
    }
    let who = |target: &Target| {
        let person = match target {
            Target::Person(key) => Some(key.clone()),
            Target::Schedule(id) => {
                let (rotation, overrides) = schedules.get(id)?;
                on_call(rotation, overrides, now).map(|shift| shift.person)
            }
        };
        person.filter(|person| !deleted.contains(person))
    };
    let position = Position {
        started_at: due.steps_start_at,
        next_step: usize::try_from(due.next_step).unwrap_or_default(),
    };
    let (outcomes, position, next_at) = advance(&due.steps, position, now, who);
    for outcome in outcomes {
        match outcome {
            Outcome::Page {
                step,
                person,
                notify,
            } => {
                let page_id = id::new("pag");
                sqlx::query(
                    "INSERT INTO pages
                        (id, organisation_id, alert_id, step, person_key, notify, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)",
                )
                .bind(&page_id)
                .bind(&due.organisation_id)
                .bind(&due.id)
                .bind(step as i32)
                .bind(&person)
                .bind(Jsonb(&notify))
                .bind(now)
                .execute(&mut *connection)
                .await?;
                let details = json!({ "step": step + 1, "notify": notify, "page": page_id });
                add_entry(
                    connection,
                    &due.id,
                    now,
                    "page_queued",
                    Some(&person),
                    details,
                )
                .await?;
            }
            Outcome::NobodyOnCall { step } => {
                tracing::warn!(alert = due.id, step = step + 1, "Nobody is on call");
                let details = json!({ "step": step + 1 });
                add_entry(connection, &due.id, now, "nobody_on_call", None, details).await?;
            }
        }
    }
    sqlx::query(
        "UPDATE alerts SET steps_start_at = $2, next_step = $3, next_step_at = $4 WHERE id = $1",
    )
    .bind(&due.id)
    .bind(position.started_at)
    .bind(position.next_step as i32)
    .bind(next_at)
    .execute(connection)
    .await?;
    Ok(())
}
