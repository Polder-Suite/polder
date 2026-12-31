//! What a product does with answers that are not right, from something that has the
//! address of Hub.

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    routing::{get, post},
};
use chrono::{Duration, Utc};
use ed25519_dalek::{
    SigningKey,
    pkcs8::{EncodePrivateKey, spki::der::pem::LineEnding},
};
use openidconnect::{
    Audience, EmptyAdditionalClaims, IdToken, IdTokenClaims, IssuerUrl, JsonWebKeyId, Nonce,
    PrivateSigningKey, StandardClaims, SubjectIdentifier,
    core::{
        CoreEdDsaPrivateSigningKey, CoreGenderClaim, CoreHmacKey, CoreIdToken, CoreIdTokenClaims,
        CoreJsonWebKeySet, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm,
    },
};
use polder_core::hub::HubClaims;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server, parse, redirect},
};

fn key(seed: u8) -> CoreEdDsaPrivateSigningKey {
    let pem = SigningKey::from_bytes(&[seed; 32])
        .to_pkcs8_pem(LineEnding::LF)
        .unwrap();
    let id = JsonWebKeyId::new("key_1".to_owned());
    CoreEdDsaPrivateSigningKey::from_ed25519_pem(&pem, Some(id)).unwrap()
}

/// Answers every code with the token that a test put in `next`.
async fn fake(next: Arc<Mutex<String>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let found = json!({
        "issuer": address,
        "polder_hub_id": "hub_1",
        "authorization_endpoint": format!("{address}/authorize"),
        "token_endpoint": format!("{address}/token"),
        "jwks_uri": format!("{address}/keys"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["EdDSA", "HS256", "none"],
    });
    // It has its own key next to the right one, which the product does not know.
    let keys = CoreJsonWebKeySet::new(vec![
        key(2).as_verification_key(),
        key(1).as_verification_key(),
    ]);
    let router = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(async || Json(found)),
        )
        .route("/keys", get(async || Json(keys)))
        .route(
            "/token",
            post(async move || {
                let token = next.lock().unwrap().clone();
                Json(json!({ "access_token": "x", "token_type": "Bearer", "id_token": token }))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await });
    address
}

type HubToken =
    IdToken<HubClaims, CoreGenderClaim, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm>;

struct Token {
    issuer: String,
    audience: &'static str,
    nonce: Option<String>,
    minutes: i64,
}

impl Token {
    fn claims(self) -> IdTokenClaims<HubClaims, CoreGenderClaim> {
        let now = Utc::now();
        let workspace = HubClaims {
            polder_workspace_id: "wsp_there".to_owned(),
            polder_workspace: "old".to_owned(),
            polder_admin: false,
        };
        IdTokenClaims::new(
            IssuerUrl::new(self.issuer).unwrap(),
            vec![Audience::new(self.audience.to_owned())],
            now + Duration::minutes(self.minutes),
            now,
            StandardClaims::new(SubjectIdentifier::new("per_noor".to_owned())),
            workspace,
        )
        .set_nonce(self.nonce.map(Nonce::new))
    }

    /// As the standard has it, without what Hub adds.
    fn sign_without_workspace(self, seed: u8) -> String {
        let claims = self.claims();
        let claims = CoreIdTokenClaims::new(
            claims.issuer().clone(),
            claims.audiences().clone(),
            claims.expiration(),
            claims.issue_time(),
            StandardClaims::new(claims.subject().clone()),
            EmptyAdditionalClaims {},
        )
        .set_nonce(claims.nonce().cloned());
        let algorithm = CoreJwsSigningAlgorithm::EdDsa;
        let token = CoreIdToken::new(claims, &key(seed), algorithm, None, None);
        token.unwrap().to_string()
    }

    fn sign(self, seed: u8) -> String {
        let algorithm = CoreJwsSigningAlgorithm::EdDsa;
        let token = HubToken::new(self.claims(), &key(seed), algorithm, None, None);
        token.unwrap().to_string()
    }
}

#[sqlx::test(migrations = false)]
async fn a_token_that_is_not_right_opens_nothing(pool: PgPool) {
    let next = Arc::new(Mutex::new(String::new()));
    let address = fake(next.clone()).await;
    let hub = Server::hub(&pool).await;
    let mut work = Server::product(&pool, &WORK, 4001, &hub).await;
    work.use_hub_at(&WORK, &address).await;
    work.old_accounts().await;
    let keys = CoreJsonWebKeySet::new(vec![key(1).as_verification_key()]);
    sqlx::query(
        "INSERT INTO hub_connection (hub_id, keys, client_id, client_secret, workspace_id)
         VALUES ('hub_1', $1, 'us', 's', 'wsp_1')",
    )
    .bind(json!(keys))
    .execute(&work.pool)
    .await
    .unwrap();
    work.sql("INSERT INTO hub_workspaces VALUES ('hub_1', 'wsp_there', 'wsp_1')")
        .await;
    work.sql("INSERT INTO linked_people VALUES ('per_1', 'hub_1', 'per_noor')")
        .await;
    let noor = Browser::default();

    let good = |nonce: &str| Token {
        issuer: address.clone(),
        audience: "us",
        nonce: Some(nonce.to_owned()),
        minutes: 5,
    };
    let other_issuer = "http://127.0.0.1:1".to_owned();
    // The secret of the client is known to both sides, so it must not count as a key.
    let secret = CoreHmacKey::new("s".to_owned());
    type Make<'a> = &'a dyn Fn(&str) -> String;
    let cases: [(&str, Make, bool); 10] = [
        ("right", &|nonce| good(nonce).sign(1), true),
        (
            "no workspace",
            &|nonce| good(nonce).sign_without_workspace(1),
            false,
        ),
        ("another key", &|nonce| good(nonce).sign(2), false),
        ("another nonce", &|_| good("x").sign(1), false),
        (
            "no nonce",
            &|n| {
                Token {
                    nonce: None,
                    ..good(n)
                }
                .sign(1)
            },
            false,
        ),
        (
            "another product",
            &|n| {
                Token {
                    audience: "them",
                    ..good(n)
                }
                .sign(1)
            },
            false,
        ),
        (
            "another issuer",
            &|n| {
                Token {
                    issuer: other_issuer.clone(),
                    ..good(n)
                }
                .sign(1)
            },
            false,
        ),
        (
            "too old",
            &|n| {
                Token {
                    minutes: -1,
                    ..good(n)
                }
                .sign(1)
            },
            false,
        ),
        (
            "a shared secret",
            &|n| {
                let algorithm = CoreJwsSigningAlgorithm::HmacSha256;
                let token = HubToken::new(good(n).claims(), &secret, algorithm, None, None);
                token.unwrap().to_string()
            },
            false,
        ),
        (
            "no signature",
            &|nonce| {
                let token = good(nonce).sign(1);
                let claims = token.split('.').nth(1).unwrap();
                // {"alg":"none"}
                format!("eyJhbGciOiJub25lIn0.{claims}.")
            },
            false,
        ),
    ];
    for (name, make, works) in cases {
        let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
        let asked = parse(redirect(&start).split_once('?').unwrap().1);
        *next.lock().unwrap() = make(asked["nonce"].as_str().unwrap());
        let body = json!({ "state": asked["state"], "code": "x" });
        let answer = noor.send(&work, "POST", "/v1/hub/finish", body).await;
        let code = answer.body["code"].clone();
        let expected = if works {
            Value::Null
        } else {
            json!("hub_unavailable")
        };
        assert_eq!(code, expected, "{name}: {}", answer.body);
        assert_eq!(noor.is_in(&work).await, works, "{name}");
        if works {
            noor.log_out(&work).await;
        }
    }
}
