//! A token of a service is of one workspace.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use axum::http::StatusCode;
use common::PRODUCT;
use polder_core::server::command;
use serde_json::{Value, json};
use site::{Site, assert_code};
use sqlx::PgPool;

/// Noor manages the organisation, Eva is an admin of `ops`, and Tom a member of it.
async fn world(pool: PgPool) -> (Site, [String; 3]) {
    let (site, noor) = Site::with_people(pool).await;
    let member = &["people:read", "people:write"];
    let eva = site.join("eva", member).await;
    let tom = site.join("tom", member).await;
    site.sql(
        "INSERT INTO workspaces (id, organisation_id, key, name) VALUES
             ('wsk_ops', 'org_1', 'ops', 'Ops'), ('wsk_web', 'org_1', 'web', 'Web');
         INSERT INTO workspace_members (organisation_id, workspace_id, subject, role) VALUES
             ('org_1', 'wsk_ops', 'per_eva', 'admin'), ('org_1', 'wsk_ops', 'per_tom', 'member');",
    )
    .await;
    (site, [noor, eva, tom])
}

fn service(name: &str, workspace: Option<&str>) -> Value {
    let mut body = json!({ "name": name, "kind": "service", "permissions": ["people:read"] });
    if let Some(workspace) = workspace {
        body["workspace"] = json!(workspace);
    }
    body
}

async fn names(site: &Site, cookie: &str) -> Vec<String> {
    let answer = site.send("GET", "/v1/tokens", cookie, Value::Null).await;
    let items = answer.body["items"].as_array().unwrap();
    let mut names: Vec<String> = items
        .iter()
        .map(|token| {
            let workspace = token["workspace"].as_str().unwrap_or("-");
            format!("{} {workspace}", token["name"].as_str().unwrap())
        })
        .collect();
    names.sort();
    names
}

#[sqlx::test(migrations = false)]
async fn admins_make_them_for_what_they_manage(pool: PgPool) {
    let (site, [noor, eva, tom]) = world(pool).await;
    let make = async |cookie: &str, body: Value| site.send("PUT", "/v1/tokens", cookie, body).await;
    // With more than one, an organisation admin says which.
    let refused = make(&noor, service("ci", None)).await;
    assert_code(&refused, StatusCode::BAD_REQUEST, "workspace_required");
    let made = make(&noor, service("ci", Some("web"))).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["token"]["workspace"], "web");
    // The same name in another workspace is another one.
    let secret = make(&eva, service("ci", None)).await;
    assert_eq!(secret.status, StatusCode::CREATED, "{}", secret.body);
    assert_eq!(secret.body["token"]["workspace"], "ops");
    let other = make(&eva, service("x", Some("web"))).await;
    assert_code(&other, StatusCode::FORBIDDEN, "not_a_workspace_admin");
    let member = make(&tom, service("x", Some("ops"))).await;
    assert_code(&member, StatusCode::FORBIDDEN, "missing_permission");
    let mut body = service("mine", Some("ops"));
    body["kind"] = json!("person");
    let refused = make(&eva, body).await;
    assert_code(&refused, StatusCode::BAD_REQUEST, "invalid_request");

    // It only knows its own workspace.
    let token = secret.body["secret"].as_str().unwrap();
    let answer = site
        .with_token(token, "GET", "/v1/workspaces", Value::Null)
        .await;
    assert_eq!(
        answer.body["items"].as_array().unwrap().len(),
        1,
        "{}",
        answer.body
    );
    assert_eq!(answer.body["items"][0]["key"], "ops");

    assert_eq!(names(&site, &noor).await, ["ci ops", "ci web"]);
    assert_eq!(names(&site, &eva).await, ["ci ops"]);
    assert_eq!(names(&site, &tom).await, [""; 0]);
    for (cookie, expected) in [
        (&noor, json!(["general", "ops", "web"])),
        (&eva, json!(["ops"])),
        (&tom, json!([])),
    ] {
        let answer = site.send("GET", "/v1/tokens", cookie, Value::Null).await;
        assert_eq!(
            answer.body["service_workspaces"], expected,
            "{}",
            answer.body
        );
    }
    let in_web = format!("/v1/tokens/{}", made.body["token"]["id"].as_str().unwrap());
    let in_ops = format!(
        "/v1/tokens/{}",
        secret.body["token"]["id"].as_str().unwrap()
    );
    for (cookie, path) in [(&eva, &in_web), (&tom, &in_web), (&tom, &in_ops)] {
        let refused = site.send("DELETE", path, cookie, Value::Null).await;
        assert_code(&refused, StatusCode::NOT_FOUND, "not_found");
    }
    let revoked = site.send("DELETE", &in_ops, &eva, Value::Null).await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT, "{}", revoked.body);
}

#[sqlx::test(migrations = false)]
async fn the_command_takes_a_workspace(pool: PgPool) {
    let (site, [noor, ..]) = world(pool).await;
    let run = async |arguments: &[&str]| {
        let options = site.pool.connect_options();
        command(
            &PRODUCT, "x", &options, &site.pool, "http://x", None, arguments,
        )
        .await
    };
    let token = ["token", "acme", "service", "old", "people:read"];
    run(&token).await.unwrap();
    let mut chosen = token.to_vec();
    chosen[3] = "new";
    chosen.extend(["--workspace", "web"]);
    run(&chosen).await.unwrap();
    assert_eq!(names(&site, &noor).await, ["new web", "old general"]);
    chosen[6] = "nope";
    assert!(run(&chosen).await.is_err());
    chosen[2] = "person";
    chosen[6] = "web";
    assert!(run(&chosen).await.is_err());
}

/// The database from before this version.
#[sqlx::test(migrations = false)]
async fn a_token_of_a_service_that_exists_gets_the_oldest_workspace(pool: PgPool) {
    let core = sqlx::migrate!("./migrations");
    core.run_to(9, &pool).await.unwrap();
    sqlx::raw_sql(
        r#"INSERT INTO organisations (id, name) VALUES ('org_x', 'x');
        INSERT INTO workspaces (id, organisation_id, key, name, created_at, archived_at) VALUES
            ('wsk_gone', 'org_x', 'gone', 'Gone', '2020-01-01', now()),
            ('wsk_old', 'org_x', 'old', 'Old', '2021-01-01', NULL),
            ('wsk_new', 'org_x', 'new', 'New', '2022-01-01', NULL);
        DELETE FROM workspaces WHERE organisation_id = 'org_x' AND key = 'general';
        INSERT INTO people (id, organisation_id, key, name)
            VALUES ('per_x', 'org_x', 'noor', 'Noor');
        INSERT INTO tokens (id, organisation_id, name, hash, kind, person_key, permissions,
                is_session)
            VALUES ('tok_s', 'org_x', 's', 's', 'service', NULL, '{}', false),
                   ('tok_p', 'org_x', 'p', 'p', 'person', 'noor', '{}', false);"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    core.run(&pool).await.unwrap();
    let found: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT id, workspace_id FROM tokens ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        found,
        [
            ("tok_p".to_owned(), None),
            ("tok_s".to_owned(), Some("wsk_old".to_owned())),
        ]
    );
}
