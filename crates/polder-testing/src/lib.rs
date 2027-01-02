//! Helpers for the integration tests of the products.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use polder_core::{
    auth::{self, ActorKind, NewToken, create_token},
    erasure, id,
    server::Product,
    sign_in::SignIn,
};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool};
use tower::ServiceExt;

/// The person of [`Api::add_leaver`]. Their key and name have letters that no id or hash
/// has, so that a search for them finds only what is about them.
pub const LEAVER: &str = "per_leaver";
pub const LEAVER_WORDS: [&str; 2] = ["luuk", "olivier"];

pub struct Api {
    pub pool: PgPool,
    pub router: Router,
    pub noor: String,
    pub eva: String,
    pub agent: String,
    pub service: String,
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// Null when the answer is not JSON.
    pub body: Value,
    pub text: String,
}

impl Api {
    /// An organisation with Noor and Eva, an agent for Noor and a monitoring tool.
    pub async fn new(product: &'static Product, pool: PgPool) -> Self {
        polder_core::database::migrate(&pool, (product.migrations)())
            .await
            .unwrap();
        for (id, name) in [("org_1", "acme"), ("org_2", "other")] {
            sqlx::query("INSERT INTO organisations (id, name) VALUES ($1, $2)")
                .bind(id)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
            for key in ["noor", "eva"] {
                sqlx::query(
                    "INSERT INTO people (id, organisation_id, key, name) VALUES ($1, $2, $3, $3)",
                )
                .bind(format!("per_{id}_{key}"))
                .bind(id)
                .bind(key)
                .execute(&pool)
                .await
                .unwrap();
            }
        }
        Self {
            noor: token(
                &pool,
                "org_1",
                ActorKind::Person,
                Some("noor"),
                product.permissions,
            )
            .await,
            eva: token(
                &pool,
                "org_1",
                ActorKind::Person,
                Some("eva"),
                product.permissions,
            )
            .await,
            agent: token(
                &pool,
                "org_1",
                ActorKind::Agent,
                Some("noor"),
                product.permissions,
            )
            .await,
            service: token(
                &pool,
                "org_1",
                ActorKind::Service,
                None,
                product.permissions,
            )
            .await,
            router: (product.router)(pool.clone(), SignIn::new(product, None)),
            pool,
        }
    }

    /// Another workspace next to `general`, as if it was copied from Hub.
    pub async fn workspace(&self, organisation_id: &str, key: &str) {
        sqlx::query(
            "INSERT INTO workspaces (id, organisation_id, key, name)
             VALUES ('wsk_' || $1 || '_' || $2, $1, $2, initcap($2))",
        )
        .bind(organisation_id)
        .bind(key)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// As after a copy from Hub with roles: everybody in `org_1` is a member of it and
    /// Noor an admin. Eva and Mia are members of `general`. The workspace `secret` is
    /// private and `open` is open: Mia is a member of both, Eva of neither. Returns a
    /// token of Mia.
    pub async fn roles(&self, product: &Product) -> String {
        sqlx::raw_sql(
            "INSERT INTO people (id, organisation_id, key, name)
                 VALUES ('per_org_1_mia', 'org_1', 'mia', 'mia');
             INSERT INTO hub_organisations (hub_organisation_id, organisation_id, has_roles)
                 VALUES ('hub_1', 'org_1', true);
             INSERT INTO linked_people (subject, person_id) VALUES
                 ('sub_noor', 'per_org_1_noor'), ('sub_eva', 'per_org_1_eva'),
                 ('sub_mia', 'per_org_1_mia');
             INSERT INTO organisation_admins (organisation_id, subject)
                 VALUES ('org_1', 'sub_noor');",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        self.workspace("org_1", "secret").await;
        self.workspace("org_1", "open").await;
        sqlx::raw_sql(
            "UPDATE workspaces SET is_private = true WHERE id = 'wsk_org_1_secret';
             INSERT INTO workspace_members (organisation_id, workspace_id, subject, role) VALUES
                 ('org_1', 'wsk_org_1_secret', 'sub_mia', 'member'),
                 ('org_1', 'wsk_org_1_open', 'sub_mia', 'member');
             INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
                 SELECT 'org_1', w.id, s.subject, 'member' FROM workspaces w,
                     unnest(ARRAY['sub_eva', 'sub_mia']) AS s (subject)
                 WHERE w.organisation_id = 'org_1' AND w.key = 'general';",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        let person = Some("mia");
        token(
            &self.pool,
            "org_1",
            ActorKind::Person,
            person,
            product.permissions,
        )
        .await
    }

    /// Something hidden answers exactly like something that does not exist. In `path` and
    /// in `body` the text `{}` stands for what is asked for.
    pub async fn same_as_unknown(
        &self,
        token: &str,
        method: &str,
        path: &str,
        hidden: &str,
        unknown: &str,
        body: Value,
    ) {
        let ask = async |name: &str| {
            let path = path.replace("{}", name);
            // An empty object stays one.
            let body = match &body {
                Value::Object(fields) if fields.is_empty() => body.clone(),
                _ => serde_json::from_str(&body.to_string().replace("{}", name)).unwrap(),
            };
            let any = [("if-match", "*")];
            self.send(token, method, &path, &any, body).await
        };
        let (of_hidden, of_unknown) = (ask(hidden).await, ask(unknown).await);
        assert!(
            of_unknown.status.is_client_error(),
            "{method} {path}: {}",
            of_unknown.text
        );
        assert_eq!(
            (of_hidden.status, of_hidden.text.replace(hidden, unknown)),
            (of_unknown.status, of_unknown.text),
            "{method} {path}"
        );
    }

    /// Adds Luuk to `org_1`, who is known in Hub as `sub_leaver` and has an account and
    /// an email address. Returns a token.
    pub async fn add_leaver(&self, product: &Product) -> String {
        sqlx::raw_sql(
            "INSERT INTO people (id, organisation_id, key, name, email)
                 VALUES ('per_leaver', 'org_1', 'luuk', 'Olivier', 'luuk@example.com');
             INSERT INTO local_accounts (person_id) VALUES ('per_leaver');
             INSERT INTO linked_people (subject, person_id)
                 VALUES ('sub_leaver', 'per_leaver');",
        )
        .execute(&self.pool)
        .await
        .unwrap();
        let person = Some("luuk");
        token(
            &self.pool,
            "org_1",
            ActorKind::Person,
            person,
            product.permissions,
        )
        .await
    }

    /// As when Hub says that they deleted their account.
    pub async fn delete_account(&self, product: &Product, person_id: &str) {
        let mut transaction = self.pool.begin().await.unwrap();
        erasure::person(&mut transaction, &product.erasure, "org_1", person_id)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }

    /// As when Hub says that the organisation is deleted.
    pub async fn delete_organisation(&self, product: &Product, organisation_id: &str) {
        let mut transaction = self.pool.begin().await.unwrap();
        erasure::organisation(&mut transaction, &product.erasure, organisation_id)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }

    /// Every row of every table, as the name of the table and the row as JSON.
    pub async fn rows(&self) -> BTreeSet<(String, String)> {
        rows(&self.pool).await
    }

    /// The rows that still name Luuk, apart from the `typed` texts, which stay.
    pub async fn naming_the_leaver(&self, typed: &[&str]) -> Vec<(String, String)> {
        naming(self.rows().await, &LEAVER_WORDS, typed)
    }

    /// Turns the limits of this product on, with this one at `most`.
    pub async fn limit(&self, product: &Product, resource: &str, most: i64) {
        limit(&self.pool, product, resource, most).await;
    }

    /// Every limit of this product can be counted. `resources` are all that it has itself.
    pub async fn assert_limits(&self, product: &Product, resources: &[&str]) {
        let none = self.get("/v1/limits").await;
        assert_eq!(none.body["items"], json!([]), "off unless they are set");
        polder_core::limits::apply(&self.pool, product.limits, true)
            .await
            .unwrap();
        let answer = self.get("/v1/limits").await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        let mut found: Vec<&str> = answer.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|limit| limit["resource"].as_str().unwrap())
            .collect();
        found.sort_unstable();
        let mut expected = [resources, &["changes", "people", "tokens"]].concat();
        expected.sort_unstable();
        assert_eq!(found, expected);
        // The numbers count private workspaces too.
        for token in [&self.service, &self.agent] {
            let refused = self
                .send(token, "GET", "/v1/limits", &[], Value::Null)
                .await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
        }
        // A limit without a trigger on its table would never be reached.
        let checked: Vec<String> = sqlx::query_scalar(
            "SELECT resource FROM limits WHERE NOT EXISTS (SELECT 1 FROM pg_trigger
                WHERE tgname = 'limit_' || resource AND tgrelid = source::regclass)
             ORDER BY resource",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();
        let known: Vec<&str> = resources
            .iter()
            .copied()
            .filter(|resource| resource.starts_with("events_"))
            .collect();
        assert_eq!(checked, known, "without a trigger");
    }

    /// Archives a workspace, as if Hub did.
    pub async fn archive_workspace(&self, organisation_id: &str, key: &str) {
        let changed = sqlx::query(
            "UPDATE workspaces SET archived_at = now(), version = version + 1
             WHERE organisation_id = $1 AND key = $2",
        )
        .bind(organisation_id)
        .bind(key)
        .execute(&self.pool)
        .await
        .unwrap();
        assert_eq!(changed.rows_affected(), 1);
    }

    pub async fn send(
        &self,
        token: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Value,
    ) -> Answer {
        let token = format!("Bearer {token}");
        let mut all = vec![("authorization", token.as_str())];
        all.extend(headers);
        send(&self.router, method, path, &all, body).await
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.send(&self.noor, "GET", path, &[], Value::Null).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Answer {
        self.send(&self.noor, "PUT", path, &[], body).await
    }

    pub async fn post(&self, token: &str, path: &str, body: Value) -> Answer {
        self.send(token, "POST", path, &[], body).await
    }

    pub async fn tool(&self, token: &str, name: &str, arguments: Value) -> (bool, Value) {
        let params = json!({ "name": name, "arguments": arguments });
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
        let answer = self.post(token, "/mcp", body).await;
        assert_eq!(answer.status, StatusCode::OK);
        let result = &answer.body["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        (
            result["isError"].as_bool().unwrap(),
            serde_json::from_str(text).unwrap(),
        )
    }
}

/// See [`Api::limit`].
pub async fn limit(pool: &PgPool, product: &Product, resource: &str, most: i64) {
    polder_core::limits::apply(pool, product.limits, true)
        .await
        .unwrap();
    let changed = sqlx::query("UPDATE limits SET most = $2 WHERE resource = $1")
        .bind(resource)
        .bind(most)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(changed.rows_affected(), 1, "{resource}");
}

/// See [`Api::rows`].
pub async fn rows(pool: &PgPool) -> BTreeSet<(String, String)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
         WHERE table_schema = current_schema() AND table_type = 'BASE TABLE'
           AND table_name <> '_sqlx_migrations'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut found = BTreeSet::new();
    for table in tables {
        // Kept answers are bytes, which would not be read as text.
        let row = match table.as_str() {
            "idempotency_keys" => {
                "to_jsonb(t) || jsonb_build_object('body',
                convert_from(t.body, 'UTF8'))"
            }
            _ => "to_jsonb(t)",
        };
        let query = format!("SELECT ({row})::text FROM {table} t");
        let of_table: Vec<String> = sqlx::query_scalar(AssertSqlSafe(query))
            .fetch_all(pool)
            .await
            .unwrap();
        found.extend(of_table.into_iter().map(|row| (table.clone(), row)));
    }
    found
}

/// The rows that have one of the words, without regard to capitals, also when the
/// `typed` texts are left out.
pub fn naming(
    rows: BTreeSet<(String, String)>,
    words: &[&str],
    typed: &[&str],
) -> Vec<(String, String)> {
    rows.into_iter()
        .filter(|(_, row)| {
            let mut row = row.clone();
            for text in typed {
                row = row.replace(text, "");
            }
            let row = row.to_lowercase();
            words.iter().any(|word| row.contains(&word.to_lowercase()))
        })
        .collect()
}

/// Sends a request with only these headers, and the type of the body.
pub async fn send(
    router: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Value,
) -> Answer {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    answer(router, request.body(Body::from(body.to_string())).unwrap()).await
}

/// Sends the fields of a form, as OAuth wants it.
pub async fn send_form(router: &Router, path: &str, host: &str, form: &str) -> Answer {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::HOST, host)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    answer(router, request.body(Body::from(form.to_owned())).unwrap()).await
}

async fn answer(router: &Router, request: Request<Body>) -> Answer {
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&body).into_owned(),
    }
}

pub async fn token(
    pool: &PgPool,
    organisation_id: &str,
    kind: ActorKind,
    person_key: Option<&str>,
    permissions: &[&str],
) -> String {
    let workspace: Option<String> = if kind == ActorKind::Service {
        sqlx::query_scalar(
            "SELECT id FROM workspaces WHERE organisation_id = $1
             ORDER BY archived_at IS NOT NULL, created_at, id LIMIT 1",
        )
        .bind(organisation_id)
        .fetch_optional(pool)
        .await
        .unwrap()
    } else {
        None
    };
    new_token(
        pool,
        organisation_id,
        kind,
        person_key,
        permissions,
        workspace.as_deref(),
    )
    .await
}

/// A token of a service of the workspace with this key.
pub async fn service_token(
    pool: &PgPool,
    organisation_id: &str,
    workspace: &str,
    permissions: &[&str],
) -> String {
    let id: String =
        sqlx::query_scalar("SELECT id FROM workspaces WHERE organisation_id = $1 AND key = $2")
            .bind(organisation_id)
            .bind(workspace)
            .fetch_one(pool)
            .await
            .unwrap();
    new_token(
        pool,
        organisation_id,
        ActorKind::Service,
        None,
        permissions,
        Some(&id),
    )
    .await
}

async fn new_token(
    pool: &PgPool,
    organisation_id: &str,
    kind: ActorKind,
    person_key: Option<&str>,
    permissions: &[&str],
    workspace_id: Option<&str>,
) -> String {
    let permissions: Vec<String> = permissions.iter().map(|p| (*p).to_owned()).collect();
    let new = NewToken {
        organisation_id,
        name: "test",
        kind,
        person_key,
        permissions: &permissions,
        workspace_id,
    };
    let mut connection = pool.acquire().await.unwrap();
    create_token(&mut connection, new).await.unwrap()
}

/// Signs someone in without Hub. Returns the secret for the cookie.
pub async fn session(pool: &PgPool, person_id: &str) -> String {
    let secret = auth::new_secret().unwrap();
    let made = sqlx::query(
        "INSERT INTO tokens (id, organisation_id, name, hash, kind, person_key, permissions,
            is_session, expires_at)
         SELECT $1, organisation_id, 'Browser session', $2, 'person', key, '{}', true,
            now() + interval '30 days'
         FROM people WHERE id = $3",
    )
    .bind(id::new("tok"))
    .bind(auth::hash(&secret))
    .bind(person_id)
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(made.rows_affected(), 1);
    secret
}

/// The API token and the session of Noor in [`before_organisations`].
pub const OLD_TOKEN: &str = "old-token";
pub const OLD_SESSION: &str = "old-session";

/// The tables as they were when an organisation was still called a workspace: core up to
/// 0006 and the product up to `last`. In them is the workspace "old" with Noor, who has an
/// account, a token, a session and a link with Hub, and then what `data` adds.
pub async fn before_organisations(pool: &PgPool, product: &Product, last: i64, data: &'static str) {
    let mut core = sqlx::migrate!("../polder-core/migrations");
    core.set_ignore_missing(true);
    core.run_to(6, pool).await.unwrap();
    let mut own = (product.migrations)();
    own.set_ignore_missing(true);
    own.run_to(last, pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_old', 'old');
         INSERT INTO people (id, workspace_id, key, name)
             VALUES ('per_old', 'wsp_old', 'noor', 'Noor');
         INSERT INTO local_accounts (person_id) VALUES ('per_old');
         INSERT INTO hub_workspaces (hub_workspace_id, workspace_id) VALUES ('wsp_hub', 'wsp_old');
         INSERT INTO linked_people (subject, person_id) VALUES ('per_hub', 'per_old');",
    )
    .execute(pool)
    .await
    .unwrap();
    for (id, secret, is_session) in [
        ("tok_old", OLD_TOKEN, false),
        ("tok_session", OLD_SESSION, true),
    ] {
        sqlx::query(
            "INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions,
                is_session, expires_at)
             VALUES ($1, 'wsp_old', 'old', $2, 'person', 'noor', $3, $4, now() + interval '1 day')",
        )
        .bind(id)
        .bind(auth::hash(secret))
        .bind(product.permissions)
        .bind(is_session)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO audit_log (workspace_id, token_id, actor_kind, person_key, action, target,
             details)
         VALUES ('wsp_old', 'tok_old', 'person', 'noor', 'person.saved', 'noor', '{}')",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::raw_sql(data).execute(pool).await.unwrap();
}

/// After the upgrade the session from before still works, and what core had is under the
/// new names. The token from before does not, because tokens come from Hub now. It is
/// turned on again, so that the caller can read with it.
pub async fn assert_organisation_kept(product: &Product, api: &Api) {
    let old = api
        .send(OLD_TOKEN, "GET", "/v1/session", &[], Value::Null)
        .await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED, "{}", old.body);
    sqlx::query("UPDATE tokens SET revoked_at = NULL WHERE id = 'tok_old'")
        .execute(&api.pool)
        .await
        .unwrap();
    let token = api
        .send(OLD_TOKEN, "GET", "/v1/session", &[], Value::Null)
        .await;
    let cookie = format!("{}={OLD_SESSION}", product.command);
    let headers = [("cookie", cookie.as_str())];
    let session = send(&api.router, "GET", "/v1/session", &headers, Value::Null).await;
    for answer in [token, session] {
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        assert_eq!(answer.body["organisation"]["name"], "old");
        assert_eq!(answer.body["person"]["name"], "Noor");
    }
    let found: (String, String, i64) = sqlx::query_as(
        "SELECT h.organisation_id, p.key,
             (SELECT count(*) FROM audit_log a WHERE a.organisation_id = h.organisation_id)
         FROM hub_organisations h
         JOIN people p ON p.organisation_id = h.organisation_id
         JOIN linked_people l ON l.person_id = p.id
         WHERE h.hub_organisation_id = 'wsp_hub'",
    )
    .fetch_one(&api.pool)
    .await
    .unwrap();
    assert_eq!(found, ("wsp_old".to_owned(), "noor".to_owned(), 1));
    // Workspaces are something else now. No name from when the word meant organisation
    // is left.
    let old_names: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class
         WHERE relnamespace = 'public'::regnamespace
           AND (relname LIKE '%workspace\\_id%' OR relname = 'hub_workspaces')
         UNION ALL SELECT conname::text FROM pg_constraint
         WHERE connamespace = 'public'::regnamespace AND conname LIKE '%workspace\\_id%'
         -- A column of this name points to a workspace, and not to an organisation.
         UNION ALL SELECT c.table_name || '.' || c.column_name
         FROM information_schema.columns c
         JOIN information_schema.tables t USING (table_schema, table_name)
         WHERE c.table_schema = 'public' AND c.column_name LIKE '%workspace%'
           AND t.table_type = 'BASE TABLE'
           AND NOT EXISTS (
               SELECT 1 FROM pg_constraint f
               JOIN pg_attribute a ON a.attrelid = f.conrelid AND a.attnum = ANY(f.conkey)
               WHERE f.contype = 'f' AND f.conrelid = c.table_name::regclass
                 AND f.confrelid = 'workspaces'::regclass AND a.attname = c.column_name)",
    )
    .fetch_all(&api.pool)
    .await
    .unwrap();
    assert_eq!(old_names, Vec::<String>::new());
    // Every organisation has its first workspace.
    let without: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM organisations o WHERE NOT EXISTS
            (SELECT 1 FROM workspaces w
             WHERE w.organisation_id = o.id AND w.key = 'general' AND w.name = 'General')",
    )
    .fetch_one(&api.pool)
    .await
    .unwrap();
    assert_eq!(without, 0);
}
