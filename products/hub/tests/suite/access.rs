//! Who from Hub gets in to a product, and as whom.

use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server, assert_code},
};

/// Noor has all permissions in both. Eva is only in Hub.
async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    (hub, work, noor, eva)
}

/// Only people who were given access get in.
async fn close(noor: &Browser, work: &Server) {
    let nobody = json!({ "permissions": null });
    noor.ok(work, "PUT", "/v1/hub/everyone", nobody).await;
}

fn may(permissions: &[&str]) -> Value {
    json!({ "permissions": permissions })
}

async fn person_in_hub(noor: &Browser, work: &Server, key: &str) -> Value {
    let people = noor.get(work, "/v1/hub/people").await;
    let mut people = people["items"].as_array().unwrap().clone();
    people.retain(|person| person["key"] == key);
    let mut person = people.pop().unwrap();
    person.as_object_mut().unwrap().remove("subject");
    person
}

#[sqlx::test(migrations = false)]
async fn someone_gets_in_after_they_were_given_access(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    close(&noor, &work).await;
    assert_code(&eva.sign_in(&work, &hub).await, "no_access");
    let shown = person_in_hub(&noor, &work, "eva").await;
    let expected = json!({
        "key": "eva", "name": "eva", "blocked": false, "person_key": null, "has_access": false, "same_key": false,
    });
    assert_eq!(shown, expected);

    let answer = noor.give(&work, "eva", may(&["people:read"])).await;
    assert_eq!(answer.body, json!({ "key": "eva" }), "the key from Hub");
    let shown = person_in_hub(&noor, &work, "eva").await;
    assert_eq!(shown["person_key"], "eva");
    assert_eq!(shown["has_access"], true);
    let answer = eva.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["person"]["key"], "eva");
    assert_eq!(session["permissions"], json!(["people:read"]));

    // Other permissions count at once, and taking the access away ends everything.
    let more = may(&["people:read", "people:write"]);
    noor.give(&work, "eva", more.clone()).await;
    let session = eva.get(&work, "/v1/session").await;
    assert_eq!(session["permissions"], more["permissions"]);
    let path = "/v1/people/eva/sign-in";
    noor.ok(&work, "DELETE", path, Value::Null).await;
    assert!(!eva.is_in(&work).await);
    assert_code(&eva.sign_in(&work, &hub).await, "no_access");
    // Also when everybody gets in, until someone gives it again.
    let everyone = may(&["people:read"]);
    noor.ok(&work, "PUT", "/v1/hub/everyone", everyone).await;
    assert_code(&eva.sign_in(&work, &hub).await, "no_access");
    noor.give(&work, "eva", may(&["people:read"])).await;
    let answer = eva.sign_in(&work, &hub).await;
    assert_eq!(answer.body["session"]["person"]["key"], "eva");
}

#[sqlx::test(migrations = false)]
async fn nobody_gives_more_than_they_have(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    close(&noor, &work).await;
    noor.invite(&hub, "tom", &["products:use"]).await;
    let some = may(&["people:read"]);
    let path = format!("/v1/hub/people/{}", noor.subject(&work, "tom").await);
    noor.give(&work, "eva", some.clone()).await;
    eva.sign_in(&work, &hub).await;
    let answer = eva.send(&work, "PUT", &path, some.clone()).await;
    assert_code(&answer, "missing_permission");
    let answer = eva.send(&work, "GET", "/v1/hub/people", Value::Null).await;
    assert_code(&answer, "missing_permission");

    noor.give(&work, "eva", may(&["people:read", "accounts:write"]))
        .await;
    for permissions in [
        &["all"][..],
        &["people:read", "people:write"],
        &["people:write"],
    ] {
        let answer = eva.give(&work, "tom", may(permissions)).await;
        assert_code(&answer, "more_than_you_have");
    }
    // Not for someone who has more either, and not to get those by being them.
    let answer = eva.give(&work, "noor", some.clone()).await;
    assert_code(&answer, "more_than_you_have");
    let as_noor = json!({ "permissions": ["people:read"], "same_as": "noor" });
    assert_code(&eva.give(&work, "tom", as_noor).await, "more_than_you_have");
    assert_eq!(eva.give(&work, "tom", some.clone()).await.status, 200);

    // The last one who can give all permissions keeps them.
    let answer = noor.give(&work, "noor", some).await;
    assert_code(&answer, "last_account");
    for wrong in [may(&[]), may(&["people:fly"]), may(&["all", "people:read"])] {
        assert_code(&noor.give(&work, "tom", wrong).await, "invalid_request");
    }
    let path = "/v1/hub/people/per_unknown";
    let answer = noor.send(&work, "PUT", path, may(&["people:read"])).await;
    assert_code(&answer, "not_found");
}

#[sqlx::test(migrations = false)]
async fn a_person_with_the_same_key_is_never_taken_silently(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    for key in ["eva", "e-visser"] {
        let path = format!("/v1/people/{key}");
        noor.ok(&work, "PUT", &path, json!({ "name": "Eva" })).await;
    }
    assert_eq!(person_in_hub(&noor, &work, "eva").await["same_key"], true);
    let answer = noor.give(&work, "eva", may(&["people:read"])).await;
    assert_code(&answer, "same_key");
    assert!(!eva.is_in(&work).await);

    // An administrator can say which person here it is, also with another key.
    let is = |key: &str| json!({ "permissions": ["people:read"], "same_as": key });
    let answer = noor.give(&work, "eva", is("ghost")).await;
    assert_code(&answer, "not_found");
    let answer = noor.give(&work, "eva", is("e-visser")).await;
    assert_eq!(answer.body["key"], "e-visser", "{}", answer.body);
    eva.sign_in(&work, &hub).await;
    let session = eva.get(&work, "/v1/session").await;
    assert_eq!(session["person"]["key"], "e-visser");
    // One human is one person on both sides.
    assert_code(&noor.give(&work, "eva", is("eva")).await, "already_linked");
    noor.invite(&hub, "tom", &["products:use"]).await;
    let answer = noor.give(&work, "tom", is("e-visser")).await;
    assert_code(&answer, "already_linked");

    // Or that it is somebody else.
    noor.ok(&work, "PUT", "/v1/people/tom", json!({ "name": "Tom" }))
        .await;
    let new = json!({ "permissions": ["people:read"], "someone_new": true });
    assert_eq!(noor.give(&work, "tom", new).await.body["key"], "tom-2");
}

#[sqlx::test(migrations = false)]
async fn everybody_in_hub_gets_in_unless_an_administrator_closes_it(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    let sam = noor.invite(&hub, "sam", &["products:use"]).await;
    noor.give(&work, "sam", may(&["people:read", "accounts:write"]))
        .await;
    sam.sign_in(&work, &hub).await;
    let path = "/v1/hub/everyone";
    for (names, code) in [
        (&["people:write"][..], "more_than_you_have"),
        (&["all"], "invalid_request"),
        (&[], "invalid_request"),
    ] {
        let answer = sam.send(&work, "PUT", path, may(names)).await;
        assert_code(&answer, code);
    }
    sam.ok(&work, "PUT", path, may(&["people:read"])).await;
    // A person with her key may be someone else, so she gets another one.
    noor.ok(&work, "PUT", "/v1/people/eva", json!({ "name": "Eva" }))
        .await;
    let answer = eva.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["person"], json!({ "key": "eva-2", "name": "eva" }));
    assert_eq!(session["permissions"], json!(["people:read"]));

    let settings = noor.get(&work, "/v1/hub").await;
    let expected = json!({
        "hub": { "name": "Polder Hub", "address": hub.address() },
        "everyone_permissions": ["people:read"],
    });
    assert_eq!(settings, expected);

    close(&noor, &work).await;
    assert!(eva.is_in(&work).await);
    let tom = noor.invite(&hub, "tom", &["products:use"]).await;
    assert_code(&tom.sign_in(&work, &hub).await, "no_access");
}
