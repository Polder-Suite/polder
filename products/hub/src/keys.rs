//! The key that signs who someone is. Products check it with the public half.

use ed25519_dalek::{
    SigningKey,
    pkcs8::{EncodePrivateKey, spki::der::pem::LineEnding},
};
use openidconnect::{
    JsonWebKeyId, PrivateSigningKey,
    core::{CoreEdDsaPrivateSigningKey, CoreJsonWebKeySet},
};
use polder_core::{auth, error::ApiError, id};
use sqlx::{PgConnection, PgPool};

#[derive(sqlx::FromRow)]
struct Stored {
    id: String,
    private_key: String,
}

impl Stored {
    fn read(&self) -> Result<CoreEdDsaPrivateSigningKey, ApiError> {
        let id = JsonWebKeyId::new(self.id.clone());
        CoreEdDsaPrivateSigningKey::from_ed25519_pem(&self.private_key, Some(id))
            // The cause could repeat a part of the key.
            .map_err(|_| ApiError::internal("a signing key cannot be read"))
    }
}

/// Makes the first one when there is none. The newest comes first.
async fn all(pool: &PgPool) -> Result<Vec<Stored>, ApiError> {
    let mut connection = pool.acquire().await?;
    let found = read(&mut connection).await?;
    if !found.is_empty() {
        return Ok(found);
    }
    let mut transaction = pool.begin().await?;
    // Of two requests at once, the second waits here and finds the key of the first.
    sqlx::query("LOCK TABLE signing_keys IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    if read(&mut transaction).await?.is_empty() {
        let key = SigningKey::from_bytes(&auth::random()?);
        let pem = key
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|_| ApiError::internal("a signing key cannot be made"))?;
        sqlx::query("INSERT INTO signing_keys (id, private_key) VALUES ($1, $2)")
            .bind(id::new("key"))
            .bind(pem.as_str())
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(read(&mut connection).await?)
}

async fn read(connection: &mut PgConnection) -> Result<Vec<Stored>, sqlx::Error> {
    sqlx::query_as("SELECT id, private_key FROM signing_keys ORDER BY created_at DESC, id DESC")
        .fetch_all(connection)
        .await
}

pub(crate) async fn signing(pool: &PgPool) -> Result<CoreEdDsaPrivateSigningKey, ApiError> {
    let keys = all(pool).await?;
    keys.first()
        .ok_or_else(|| ApiError::internal("there is no signing key"))?
        .read()
}

/// Only the public halves.
pub(crate) async fn public(pool: &PgPool) -> Result<CoreJsonWebKeySet, ApiError> {
    let keys: Result<Vec<_>, ApiError> = all(pool)
        .await?
        .iter()
        .map(|key| Ok(key.read()?.as_verification_key()))
        .collect();
    Ok(CoreJsonWebKeySet::new(keys?))
}
