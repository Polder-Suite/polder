//! Password hashing with Argon2id.

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::error::ApiError;

/// Every hash takes 19 MB of memory, so many logins at once have to wait.
static RUNNING: Semaphore = Semaphore::const_new(4);

pub fn check_length(password: &str) -> Result<(), ApiError> {
    if (12..=200).contains(&password.chars().count()) {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "The password is too short or too long",
            "Use 12 to 200 characters",
        ))
    }
}

pub async fn hash(password: String) -> Result<String, ApiError> {
    run(move || create(&password)).await?
}

/// Without a hash the answer is no, after the same amount of work. The time it
/// takes then does not show whether someone exists.
pub async fn matches(password: String, hash: Option<String>) -> Result<bool, ApiError> {
    run(move || {
        let Some(hash) = hash else {
            return create(&password).map(|_| false);
        };
        let hash = PasswordHash::new(&hash).map_err(ApiError::internal)?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok())
    })
    .await?
}

fn create(password: &str) -> Result<String, ApiError> {
    // The default is Argon2id with 19 MB, two passes and a random salt.
    let hash: PasswordHash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(ApiError::internal)?;
    Ok(hash.to_string())
}

/// Hashing would block the other requests on an async thread.
async fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    let permit = RUNNING.acquire().await.map_err(ApiError::internal)?;
    spawn_blocking(move || {
        // Held here, because the work goes on when the caller hangs up.
        let _permit = permit;
        work()
    })
    .await
    .map_err(ApiError::internal)
}
