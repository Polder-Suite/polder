//! A sync of services from one source: `PUT /v1/sources/{name}/services`.
//!
//! It is the sync of items with every item a service. Both replace all that the source
//! knows, so a source uses one of the two.

use crate::{
    domain::{item::Kind, relation::RelationType},
    features::sources::sync_items::{self, SyncResult, Synced, Target},
};
use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{auth::Actor, error::ApiError, http::Body};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Deserialize)]
pub(super) struct Sync {
    /// For new services. A service can name its own.
    workspace: Option<String>,
    services: Vec<SyncedService>,
}

/// Unknown fields are ignored, because machines often send more.
#[derive(Deserialize)]
struct SyncedService {
    key: String,
    /// Only used when the service is new.
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    owner: Option<String>,
    /// Other services it was seen talking to.
    #[serde(default)]
    depends_on: Vec<String>,
}

impl From<SyncedService> for Synced {
    fn from(service: SyncedService) -> Self {
        let needs = |item| Target {
            kind: RelationType::Needs.as_str().to_owned(),
            item,
        };
        Self {
            key: service.key,
            workspace: service.workspace,
            name: service.name,
            description: service.description,
            owner: service.owner,
            kind: Some(Kind::Service.as_str().to_owned()),
            properties: None,
            relations: service.depends_on.into_iter().map(needs).collect(),
        }
    }
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(source): Path<String>,
    Body(Sync {
        workspace,
        services,
    }): Body<Sync>,
) -> Result<Json<Value>, ApiError> {
    let services = services.into_iter().map(Synced::from).collect();
    let what = Kind::Service.as_str();
    let answer = |result: SyncResult| {
        json!({
            "synced": result.synced,
            "missing": result.missing,
            "unknown_teams": result.unknown_teams,
            "unknown_services": result.unknown_items,
        })
    };
    sync_items::sync(&pool, &actor, &source, what, workspace, services, answer)
        .await
        .map(Json)
}
