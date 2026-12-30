use anyhow::{Context, bail};
use polder_core::{
    auth::{ActorKind, NewToken, create_token},
    config::Config,
    database, id, logging,
};
use sqlx::PgPool;

const USAGE: &str = "usage:
  polder-on-call                 start the server
  polder-on-call token <workspace> <kind> <name> <permissions>
      Makes a token, and the workspace if it is new.
      kind         person, agent or service
      name         the key of a person, or a name for the service
      permissions  separated by commas, for example alerts:read,alerts:write";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    logging::init();
    let config = Config::from_env()?;
    let pool = database::pool(config.database.clone());
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        [] => serve(config, pool).await,
        ["token", workspace, kind, name, permissions] => {
            database::migrate(&pool, polder_on_call::migrations()).await?;
            let token = make_token(&pool, workspace, kind, name, permissions).await?;
            println!("{token}");
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

async fn serve(config: Config, pool: PgPool) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
    tracing::info!(
        "Polder On-call listens on http://{}",
        listener.local_addr()?
    );
    tracing::warn!("Pages are only stored for now: nobody gets a message or a call yet");
    let server = axum::serve(listener, polder_on_call::router(pool.clone()));
    // When either one stops, the whole process stops, so that it gets restarted.
    tokio::select! {
        result = server => result.context("the server stopped"),
        result = tokio::spawn(work(pool)) => result.context("the worker stopped")?,
    }
}

async fn work(pool: PgPool) -> anyhow::Result<()> {
    while !database::is_reachable(&pool).await {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    database::migrate(&pool, polder_on_call::migrations())
        .await
        .context("could not update the tables")?;
    polder_on_call::worker::run(pool).await;
    Ok(())
}

async fn make_token(
    pool: &PgPool,
    workspace: &str,
    kind: &str,
    name: &str,
    permissions: &str,
) -> anyhow::Result<String> {
    let kind = match kind {
        "person" => ActorKind::Person,
        "agent" => ActorKind::Agent,
        "service" => ActorKind::Service,
        _ => bail!("{USAGE}"),
    };
    let permissions: Vec<String> = permissions.split(',').map(str::to_owned).collect();
    let mut transaction = pool.begin().await?;
    sqlx::query("INSERT INTO workspaces (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING")
        .bind(id::new("wsp"))
        .bind(workspace)
        .execute(&mut *transaction)
        .await?;
    let workspace_id: String = sqlx::query_scalar("SELECT id FROM workspaces WHERE name = $1")
        .bind(workspace)
        .fetch_one(&mut *transaction)
        .await?;
    let person_key = (kind != ActorKind::Service).then_some(name);
    if let Some(key) = person_key {
        polder_core::http::check_key("person", key)
            .map_err(|error| anyhow::anyhow!("{}. {}", error.title, error.fix))?;
        sqlx::query(
            "INSERT INTO people (id, workspace_id, key, name) VALUES ($1, $2, $3, $3)
             ON CONFLICT (workspace_id, key) DO NOTHING",
        )
        .bind(id::new("per"))
        .bind(&workspace_id)
        .bind(key)
        .execute(&mut *transaction)
        .await?;
    }
    let new = NewToken {
        workspace_id: &workspace_id,
        name,
        kind,
        person_key,
        permissions: &permissions,
    };
    let token = create_token(&mut transaction, new).await?;
    transaction.commit().await?;
    Ok(token)
}
