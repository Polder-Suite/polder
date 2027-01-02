//! Runs escalation steps when they are due.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use crate::{
    alerts::{self, Due, EntryKind},
    events, people,
    policies::{Outcome, Target, advance, schedules_in},
    schedules::{self, on_call},
};

/// Never returns. Keeps trying when Postgres is away for a while.
pub async fn run(pool: PgPool) {
    let mut clean_at = Utc::now();
    loop {
        if Utc::now() >= clean_at {
            clean_at = Utc::now() + clean(&pool, Utc::now()).await;
        }
        if let Err(error) = tick(&pool, Utc::now()).await {
            tracing::error!(%error, "Could not look for alerts that are due");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Deletes what is too old. Returns how long the next time can wait.
pub async fn clean(pool: &PgPool, now: DateTime<Utc>) -> TimeDelta {
    match events::forget_old(pool, now).await {
        Ok(true) => TimeDelta::seconds(1),
        Ok(false) => TimeDelta::hours(1),
        Err(error) => {
            tracing::error!(%error, "Could not delete old events");
            TimeDelta::minutes(5)
        }
    }
}

/// Handles every alert that is due. Several workers can do this side by side.
pub async fn tick(pool: &PgPool, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    // An alert that fails is skipped until the next tick, so it cannot block the others.
    let mut failed: Vec<String> = Vec::new();
    loop {
        let mut transaction = pool.begin().await?;
        let Some(due) = alerts::next_due(&mut transaction, now, &failed).await? else {
            return Ok(());
        };
        let result = match handle(&mut transaction, &due, now).await {
            Ok(()) => transaction.commit().await,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            tracing::error!(%error, alert = due.alert.id(), "Could not escalate an alert");
            failed.push(due.alert.id().to_owned());
        }
    }
}

async fn handle(
    connection: &mut PgConnection,
    due: &Due,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let alert = &due.alert;
    let ids = schedules_in(&due.steps);
    let mut schedules = schedules::load(connection, &due.organisation_id, &ids, now).await?;
    // Nobody can be reached for someone who deleted their account. Their override does
    // not count, and their turn or step passes on right away.
    let deleted = people::deleted(connection, &due.organisation_id).await?;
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
    let (outcomes, position, next_at) = advance(&due.steps, due.position, now, who);
    for outcome in outcomes {
        match outcome {
            Outcome::Page {
                step,
                person,
                notify,
            } => {
                let page = alerts::add_page(connection, due, step, &person, &notify, now).await?;
                let details = json!({ "step": step + 1, "notify": notify, "page": page });
                let kind = EntryKind::PageQueued;
                alerts::add_entry(connection, alert, now, kind, Some(&person), details).await?;
            }
            Outcome::NobodyOnCall { step } => {
                tracing::warn!(alert = alert.id(), step = step + 1, "Nobody is on call");
                let details = json!({ "step": step + 1 });
                let kind = EntryKind::NobodyOnCall;
                alerts::add_entry(connection, alert, now, kind, None, details).await?;
            }
        }
    }
    alerts::move_on(connection, alert, position, next_at).await
}
