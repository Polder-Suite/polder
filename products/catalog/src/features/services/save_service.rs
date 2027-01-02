//! Adds or changes a service: `PUT /v1/services/{key}` and the tool `register_service`.
//!
//! It saves an item of kind `service`, so the checks are those of
//! [`save_item`](crate::features::items::save_item).

use crate::{
    domain::item::{Description, Kind, parse_name},
    features::items::save_item::{self, SetByHand},
};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::{Body, etag},
    mcp::{Tool, parse},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewService {
    /// The key of a workspace. Left out keeps the service where it is, or for a new one
    /// is the only workspace.
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    /// The key of a team.
    owner: Option<String>,
}

#[derive(Serialize)]
struct Service {
    key: Key,
    /// The key of its workspace.
    workspace: String,
    name: String,
    description: Option<String>,
    owner: Option<Key>,
    missing: bool,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewService>,
) -> Result<impl IntoResponse, ApiError> {
    let fields = Fields {
        workspace: new.workspace,
        name: new.name,
        description: new.description,
        owner: new.owner,
    };
    // What is left out is no longer set.
    let empty = |before| SetByHand {
        name: None,
        description: None,
        owner: None,
        ..before
    };
    let (service, version) = save(&pool, &actor, &key, &headers, fields, empty).await?;
    Ok((etag(version), Json(service)))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "register_service",
        description: "Add a service or update it. Fields you leave out stay the same.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text(
                    "The key of a workspace. Needed for something new when there is more than one.",
                ),
                "key": text("Lowercase, for example checkout-api"),
                "name": text("For people"),
                "description": text("What it does"),
                "owner": text("The key of a team, for a new service"),
            },
            "required": ["key"],
        }),
        read_only: false,
    }
}

#[derive(Deserialize)]
struct Register {
    key: String,
    #[serde(flatten)]
    fields: Fields,
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let Register { key, fields } = parse(arguments)?;
    let headers = HeaderMap::new();
    let (service, _) = save(pool, actor, &key, &headers, fields, |before| before).await?;
    // A source may have written the name and the description.
    Ok(json!({
        "key": service.key,
        "workspace": service.workspace,
        "owner": service.owner,
        "missing": service.missing,
        "outside_content": { "name": service.name, "description": service.description },
    }))
}

/// Fields that are kept when they are left out.
#[derive(Deserialize)]
struct Fields {
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    owner: Option<String>,
}

impl Fields {
    fn change(self, set: &mut SetByHand) -> Result<(), ApiError> {
        if self.workspace.is_some() {
            set.workspace = self.workspace;
        }
        if self.name.is_some() {
            set.name = parse_name(self.name.as_deref())?;
        }
        if let Some(text) = self.description {
            set.description = Some(Description::parse("description", text)?);
        }
        if let Some(owner) = self.owner {
            // What cannot be a key is no team either.
            let key = Key::parse("team", &owner).map_err(|_| no_team(&owner))?;
            set.owner = Some(key);
        }
        Ok(())
    }
}

/// Puts `fields` over what `keep` leaves of what people set before. The properties and
/// the lifecycle of the item stay.
async fn save(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    fields: Fields,
    keep: impl FnOnce(SetByHand) -> SetByHand,
) -> Result<(Service, i32), ApiError> {
    let only = Some(Kind::Service);
    let (item, version) = save_item::save(pool, actor, key, headers, only, |set| {
        let mut set = keep(set);
        // Saving it here says that it is a service. No source may change that.
        set.kind = only;
        fields.change(&mut set)?;
        Ok(set)
    })
    .await?;
    let service = Service {
        key: item.key,
        workspace: item.workspace,
        name: item.name,
        description: item.description,
        owner: item.owner,
        missing: item.missing,
    };
    Ok((service, version))
}

fn no_team(key: &str) -> ApiError {
    ApiError::invalid(
        format!("There is no team {key}"),
        "Create it first with PUT /v1/teams/{key}",
    )
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
