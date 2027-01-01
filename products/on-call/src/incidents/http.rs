//! The routes for incidents. The MCP tools use the same functions.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::Utc;
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::{Body, Query, check_version, etag},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;

use super::{
    domain::{
        self, Audience, Declaration, EntryKind, FollowUpText, Number, Services, Status, Title,
        UpdateText, change,
    },
    postmortem::{self, Postmortem, line, postmortem},
    store::{self, Detail, Entry, FollowUp, Incident, NewEntry, Wanted},
};
use crate::{
    page::Page,
    people::{self, Person},
    severity::Severity,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declare {
    title: String,
    severity: i64,
    #[serde(default)]
    services: Vec<String>,
    from_alert: Option<String>,
    /// The key of a workspace. From an alert it is that of the alert, and naming another
    /// one is refused. Without an alert, left out is the only one you can change.
    workspace: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    text: String,
    status: Option<String>,
    /// `internal`, the default, or `public`.
    audience: Option<String>,
    /// The id of an entry of this incident that was wrong.
    corrects: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resolve {
    text: String,
    audience: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Role {
    /// Null takes the role away, which is not possible for the lead.
    person: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewFollowUp {
    pub text: String,
}

#[derive(Deserialize, Default)]
pub(crate) struct Filter {
    /// `open` for every status but `resolved`, or one status.
    pub status: Option<String>,
    pub service: Option<String>,
    /// The key of a workspace.
    pub workspace: Option<String>,
    /// Only those declared from this alert.
    pub alert: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Draft {
    key: String,
    markdown: String,
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Incident>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

/// Newest first. The cursor is the key of the last one.
pub(crate) async fn find(
    pool: &PgPool,
    actor: &Actor,
    filter: Filter,
) -> Result<Page<Incident>, ApiError> {
    actor.require("incidents:read")?;
    let statuses = Status::asked(filter.status.as_deref())?;
    let before = match &filter.cursor {
        None => None,
        Some(cursor) => Some(Number::parse(cursor).ok_or_else(|| {
            ApiError::invalid("The cursor is not valid", "Send next_cursor as you got it")
        })?),
    };
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let wanted = Wanted {
        statuses,
        service: filter.service.as_deref(),
        alert: filter.alert.as_deref(),
        workspace_id: workspace.as_deref(),
        before,
        // One more, to know whether there is a next page.
        limit: limit + 1,
    };
    let mut items = store::list(&mut connection, actor, wanted).await?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(|i| i.key.clone());
    Ok(Page { items, next_cursor })
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = one(&pool, &actor, &key).await?;
    Ok((etag(detail.incident.version), Json(detail)))
}

pub(crate) async fn one(pool: &PgPool, actor: &Actor, key: &str) -> Result<Detail, ApiError> {
    actor.require("incidents:read")?;
    let mut connection = pool.acquire().await?;
    store::detail(&mut connection, actor, key).await
}

pub(super) async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<Declare>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = declare(&pool, &actor, new).await?;
    Ok((
        StatusCode::CREATED,
        etag(detail.incident.version),
        Json(detail),
    ))
}

pub(super) async fn declare(
    pool: &PgPool,
    actor: &Actor,
    new: Declare,
) -> Result<Detail, ApiError> {
    actor.require("incidents:write")?;
    if new.from_alert.is_some() {
        actor.require("alerts:read")?;
    }
    let person = Person::acting(actor)?;
    let title = Title::parse("title", &new.title)?;
    let severity = Severity::parse(new.severity)?;
    if severity == Severity::MOST_SERIOUS {
        refuse_agent(
            actor,
            "An agent cannot declare a severity 1 incident",
            "Ask the person you act for to declare it, or declare severity 2 to 4",
        )?;
    }
    let mut declaration = Declaration {
        title,
        severity,
        services: Services::parse(&new.services)?,
    };

    let mut transaction = pool.begin().await?;
    let number = store::next_number(&mut transaction, actor).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    let asked = match &new.workspace {
        None => None,
        Some(key) => Some(workspaces::find(&mut transaction, actor, key).await?),
    };
    let from_alert = new.from_alert.as_deref();
    let workspace_id = match from_alert {
        // Also an archived one: nothing may keep an incident from being handled.
        Some(alert_id) => {
            let (service, of_alert) = store::alert(&mut transaction, actor, alert_id)
                .await?
                .ok_or_else(|| {
                    ApiError::not_found(
                        format!("There is no alert {alert_id}"),
                        "Find the id with GET /v1/alerts, or leave from_alert out",
                    )
                })?;
            declaration.services.add(service);
            if asked.is_some_and(|asked| asked.id != of_alert) {
                return Err(ApiError::conflict(
                    "other_workspace",
                    "An incident is in the workspace of its alert",
                    "Leave out workspace",
                ));
            }
            let open = store::open_for_alert(&mut transaction, actor, alert_id).await?;
            if let Some((existing, at)) = open {
                return Err(already_open(actor, existing, &at));
            }
            of_alert
        }
        None => {
            let key = asked.as_ref().map(|asked| asked.key.as_str());
            workspaces::for_new(&mut transaction, actor, key).await?.id
        }
    };
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    let incident = store::insert(
        &mut transaction,
        actor,
        &workspace,
        number,
        &declaration,
        from_alert,
        &person,
        now,
    )
    .await?;
    let lead = domain::Role::Lead;
    store::save_role(&mut transaction, actor, &incident, lead, &person).await?;
    let entry = NewEntry {
        at: now,
        kind: EntryKind::Declared,
        details: json!({
            "title": declaration.title,
            "severity": severity,
            "services": declaration.services,
            "from_alert": from_alert,
        }),
        corrects: None,
    };
    store::add_entry(&mut transaction, actor, &incident, entry).await?;
    let key = number.to_string();
    audit::record(
        &mut transaction,
        actor,
        "incident.declared",
        &key,
        json!({ "severity": severity }),
    )
    .await?;
    let detail = store::detail(&mut transaction, actor, &key).await?;
    transaction.commit().await?;
    Ok(detail)
}

/// One that cannot be seen is not named.
fn already_open(actor: &Actor, existing: Number, workspace_id: &str) -> ApiError {
    if actor.may_read(Some(workspace_id)) {
        ApiError::conflict(
            "incident_exists",
            format!("{existing} is already open for this alert"),
            format!("Add to it with POST /v1/incidents/{existing}/updates"),
        )
    } else {
        ApiError::conflict(
            "incident_exists",
            "An incident is already open for this alert",
            "Ask someone who can see it",
        )
    }
}

pub(super) async fn post_update(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<Update>,
) -> Result<impl IntoResponse, ApiError> {
    let entry = update(&pool, &actor, &key, &headers, new).await?;
    Ok((StatusCode::CREATED, Json(entry)))
}

pub(super) async fn resolve(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(body): Body<Resolve>,
) -> Result<impl IntoResponse, ApiError> {
    let new = Update {
        text: body.text,
        status: Some(Status::Resolved.as_str().to_owned()),
        audience: body.audience,
        corrects: None,
    };
    update(&pool, &actor, &key, &headers, new).await?;
    // Not `one`: resolving needs only the permission to write.
    let mut connection = pool.acquire().await?;
    let detail = store::detail(&mut connection, &actor, &key).await?;
    Ok((etag(detail.incident.version), Json(detail)))
}

/// Adds an update, the only way the status moves.
pub(super) async fn update(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    new: Update,
) -> Result<Entry, ApiError> {
    actor.require("incidents:write")?;
    actor.person()?;
    let text = UpdateText::parse("text", &new.text)?;
    let audience = Audience::parse(new.audience.as_deref())?;
    if audience == Audience::Public {
        refuse_agent(
            actor,
            "An agent cannot post a public update",
            "Post it with the audience internal, and ask the person you act for to publish it",
        )?;
    }
    let asked = match new.status.as_deref() {
        None => None,
        Some(status) => Some(Status::parse(status).ok_or_else(|| {
            ApiError::invalid(
                format!("There is no status {status:?}"),
                "Use investigating, fixing, monitoring or resolved, or leave status out",
            )
        })?),
    };
    if asked == Some(Status::Resolved) {
        refuse_agent(
            actor,
            "An agent cannot end an incident",
            "Post the update without a status, and ask the person you act for to resolve it",
        )?;
    }

    let mut transaction = pool.begin().await?;
    let (changeable, incident) = store::lock(&mut transaction, actor, key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    check_version(headers, Some(incident.version))?;
    let current = incident.status;
    let change = change(current, asked).map_err(|_| {
        ApiError::conflict(
            "incident_resolved",
            format!("{key} is already resolved"),
            "Send the update without a status. It stays in the timeline.",
        )
    })?;
    if let Some(corrects) = &new.corrects
        && !store::has_entry(&mut transaction, actor, &changeable, corrects).await?
    {
        return Err(ApiError::invalid(
            format!("{key} has no entry {corrects}"),
            format!("Find the id with GET /v1/incidents/{key}/timeline"),
        ));
    }
    let mut details = json!({ "text": text, "audience": audience });
    if let Some(status) = change {
        details["status"] = json!(status);
        details["from_status"] = json!(current);
        store::save_status(&mut transaction, actor, &changeable, status, now).await?;
    }
    let entry = NewEntry {
        at: now,
        kind: EntryKind::Update,
        details,
        corrects: new.corrects.as_deref(),
    };
    let entry = store::add_entry(&mut transaction, actor, &changeable, entry).await?;
    audit::record(
        &mut transaction,
        actor,
        "incident.updated",
        key,
        json!({ "audience": audience, "status": change }),
    )
    .await?;
    transaction.commit().await?;
    Ok(entry)
}

pub(super) async fn put_role(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((key, role)): Path<(String, String)>,
    headers: HeaderMap,
    Body(body): Body<Role>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("incidents:write")?;
    refuse_agent(
        &actor,
        "An agent cannot give someone a role",
        "Ask the person you act for to do it",
    )?;
    actor.person()?;
    let role = domain::Role::parse(&role).ok_or_else(|| {
        ApiError::not_found(
            format!("There is no role {role:?}"),
            "Use lead, investigator or communication",
        )
    })?;
    if role == domain::Role::Lead && body.person.is_none() {
        return Err(ApiError::invalid(
            "An incident always has a lead",
            "Send the key of the new lead",
        ));
    }
    let mut transaction = pool.begin().await?;
    let (changeable, incident) = store::lock(&mut transaction, &actor, &key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    check_version(&headers, Some(incident.version))?;
    let person = match &body.person {
        Some(person) => Some(Person::find(&mut transaction, &actor, person).await?),
        None => None,
    };
    let previous = incident.holder(role);
    if previous != person.as_ref().map(Person::as_str) {
        match &person {
            Some(person) => {
                store::save_role(&mut transaction, &actor, &changeable, role, person).await?;
            }
            None => store::clear_role(&mut transaction, &actor, &changeable, role).await?,
        }
        store::raise_version(&mut transaction, &actor, &changeable).await?;
        let details = json!({ "role": role, "person": person, "previous": previous });
        let entry = NewEntry {
            at: now,
            kind: EntryKind::Role,
            details: details.clone(),
            corrects: None,
        };
        store::add_entry(&mut transaction, &actor, &changeable, entry).await?;
        audit::record(&mut transaction, &actor, "incident.role", &key, details).await?;
    }
    let detail = store::detail(&mut transaction, &actor, &key).await?;
    transaction.commit().await?;
    Ok((etag(detail.incident.version), Json(detail)))
}

pub(super) async fn post_follow_up(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewFollowUp>,
) -> Result<impl IntoResponse, ApiError> {
    let follow_up = add_follow_up(&pool, &actor, &key, new).await?;
    Ok((StatusCode::CREATED, Json(follow_up)))
}

pub(super) async fn add_follow_up(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    new: NewFollowUp,
) -> Result<FollowUp, ApiError> {
    actor.require("incidents:write")?;
    actor.person()?;
    let text = FollowUpText::parse("text", &new.text)?;
    let mut transaction = pool.begin().await?;
    let (changeable, _) = store::lock(&mut transaction, actor, key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    let follow_up = store::add_follow_up(&mut transaction, actor, &changeable, &text, now).await?;
    let entry = NewEntry {
        at: now,
        kind: EntryKind::FollowUp,
        details: json!({ "follow_up": follow_up.id, "text": text }),
        corrects: None,
    };
    store::add_entry(&mut transaction, actor, &changeable, entry).await?;
    audit::record(
        &mut transaction,
        actor,
        "incident.follow_up",
        key,
        json!({ "follow_up": follow_up.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(follow_up)
}

pub(super) async fn finish_follow_up(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((key, follow_up)): Path<(String, String)>,
) -> Result<Json<FollowUp>, ApiError> {
    tick(&pool, &actor, &key, &follow_up, true).await.map(Json)
}

pub(super) async fn reopen_follow_up(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((key, follow_up)): Path<(String, String)>,
) -> Result<Json<FollowUp>, ApiError> {
    tick(&pool, &actor, &key, &follow_up, false).await.map(Json)
}

/// Ticks a follow-up off, or back. Doing it twice changes nothing.
async fn tick(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    follow_up: &str,
    done: bool,
) -> Result<FollowUp, ApiError> {
    actor.require("incidents:write")?;
    let person = Person::acting(actor)?;
    let mut transaction = pool.begin().await?;
    let (changeable, _) = store::lock(&mut transaction, actor, key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    let found = store::find_follow_up(&mut transaction, actor, &changeable, follow_up)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(
                format!("{key} has no follow-up {follow_up}"),
                format!("Find the id with GET /v1/incidents/{key}"),
            )
        })?;
    if found.done_at.is_some() == done {
        return Ok(found);
    }
    let by = done.then_some((&person, now));
    let changed = store::tick_follow_up(&mut transaction, actor, &changeable, &found, by).await?;
    let kind = if done {
        EntryKind::FollowUpDone
    } else {
        EntryKind::FollowUpReopened
    };
    let entry = NewEntry {
        at: now,
        kind,
        details: json!({ "follow_up": changed.id, "text": changed.text }),
        corrects: None,
    };
    store::add_entry(&mut transaction, actor, &changeable, entry).await?;
    audit::record(
        &mut transaction,
        actor,
        &format!("incident.{}", kind.as_str()),
        key,
        json!({ "follow_up": changed.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(changed)
}

pub(super) async fn get_timeline(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Page<Entry>>, ApiError> {
    let items = timeline(&pool, &actor, &key).await?;
    Ok(Json(Page {
        items,
        next_cursor: None,
    }))
}

/// With the entries of its alert.
pub(crate) async fn timeline(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
) -> Result<Vec<Entry>, ApiError> {
    actor.require("incidents:read")?;
    let mut connection = pool.acquire().await?;
    let incident = store::find(&mut connection, actor, key).await?;
    Ok(store::entries(&mut connection, actor, &incident).await?)
}

pub(super) async fn get_postmortem(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Draft>, ApiError> {
    actor.require("incidents:read")?;
    let mut connection = pool.acquire().await?;
    let Detail {
        incident,
        follow_ups,
        ..
    } = store::detail(&mut connection, &actor, &key).await?;
    let entries = store::entries(&mut connection, &actor, &incident).await?;
    let names = people::names(&mut connection, &actor).await?;
    let name = |person: &str| {
        names
            .iter()
            .find(|(key, _)| key == person)
            .map_or_else(|| person.to_owned(), |(_, name)| name.clone())
    };
    let draft = Postmortem {
        key: incident.key.clone(),
        title: incident.title,
        severity: incident.severity,
        status: incident.status,
        services: incident.services,
        lead: incident.lead.as_deref().map(name),
        investigator: incident.investigator.as_deref().map(name),
        communication: incident.communication.as_deref().map(name),
        declared_at: incident.declared_at,
        resolved_at: incident.resolved_at,
        timeline: entries.iter().map(|e| line(e, &entries, &name)).collect(),
        follow_ups: follow_ups
            .into_iter()
            .map(|item| postmortem::FollowUp {
                done: item.done_at.is_some(),
                text: item.text,
            })
            .collect(),
    };
    Ok(Json(Draft {
        markdown: postmortem(&draft),
        key: incident.key,
    }))
}

/// Like [`Actor::refuse_agent`], with what to do instead.
fn refuse_agent(actor: &Actor, title: &str, fix: &str) -> Result<(), ApiError> {
    if actor.kind == ActorKind::Agent {
        return Err(ApiError::forbidden("agent_not_allowed", title, fix));
    }
    Ok(())
}
