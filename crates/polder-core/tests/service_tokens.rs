//! A token of a service is of one workspace.

#![allow(clippy::unwrap_used)]

use sqlx::PgPool;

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
