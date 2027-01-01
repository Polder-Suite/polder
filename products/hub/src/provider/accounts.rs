//! Who gets in with an account at the provider, and the accounts that are made for it.
//!
//! Every function here works in the transaction of its caller, and the order matters: the
//! lock on all linked accounts first, then the one on an organisation, then the checks.

use polder_core::{
    accounts::{self, end_sessions},
    audit,
    auth::Actor,
    domain::Name,
    error::ApiError,
    people,
    sign_in::{self, Account, SignIn},
};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{Wanted, Who},
    store,
};
use crate::{
    blocking,
    invitations::{self, Invitation, LinkHash},
    organisations,
    terms::{self, Terms},
    workspaces,
};

pub(super) fn already_set_up() -> ApiError {
    ApiError::conflict(
        "already_set_up",
        "There is nothing to set up",
        "Sign in, or sign up when this Hub allows that",
    )
}

/// A new session, and whether the account is new.
pub(super) struct Entered {
    pub actor: Actor,
    pub secret: String,
    pub is_new: bool,
}

impl Entered {
    fn new((actor, secret): (Actor, String)) -> Self {
        Self {
            actor,
            secret,
            is_new: true,
        }
    }
}

pub(super) enum SignedIn {
    As(Entered),
    /// Someone without an account, who may make an organisation.
    Nobody {
        suggested_name: String,
    },
}

/// As someone who has an account. The caller holds [`organisations::lock_accounts`].
pub(super) async fn enter(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    person_id: &str,
) -> Result<Entered, ApiError> {
    let (actor, secret) = organisations::enter(connection, sign_in, person_id).await?;
    Ok(Entered {
        actor,
        secret,
        is_new: false,
    })
}

pub(super) async fn sign_in_as(
    pool: &PgPool,
    sign_in: &SignIn,
    terms: Option<&Terms>,
    who: &Who,
    wanted: Wanted,
) -> Result<SignedIn, ApiError> {
    let mut transaction = pool.begin().await?;
    // Of two sign-ins of one new person, the second waits here and finds them.
    organisations::lock_accounts(&mut transaction).await?;
    store::save_login(&mut transaction, who).await?;
    let entered = match wanted {
        Wanted::Setup(organisation) => {
            set_up(&mut transaction, sign_in, who, &organisation).await?
        }
        Wanted::Invitation { hash, accepted } => {
            accept(&mut transaction, sign_in, terms, who, &hash, accepted).await?
        }
        Wanted::SignIn => {
            match organisations::last_used(&mut transaction, &who.provider, &who.subject).await? {
                Some(person_id) => enter(&mut transaction, sign_in, &person_id).await?,
                None => {
                    check_sign_up(sign_in)?;
                    let suggested_name =
                        store::free_name(&mut transaction, &who.login.short()).await?;
                    transaction.commit().await?;
                    return Ok(SignedIn::Nobody { suggested_name });
                }
            }
        }
    };
    transaction.commit().await?;
    Ok(SignedIn::As(entered))
}

async fn accept(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    terms: Option<&Terms>,
    who: &Who,
    hash: &LinkHash,
    accepted: bool,
) -> Result<Entered, ApiError> {
    let invited = invitations::find_open(connection, hash)
        .await?
        .ok_or_else(invitations::not_valid)?;
    // Someone who is in this organisation already gets no second account there, also
    // not when they are blocked. The invitation then stays.
    let here = organisations::person_in(
        connection,
        &who.provider,
        &who.subject,
        &invited.organisation_id,
    )
    .await?;
    if let Some(person_id) = here {
        return enter(connection, sign_in, &person_id).await;
    }
    if terms.is_some() && !accepted {
        return Err(terms::not_accepted());
    }
    let entered = join(connection, sign_in, who, &invited, hash).await?;
    if let Some(terms) = terms {
        terms::record(connection, terms, &invited.organisation_id, &invited.key).await?;
    }
    Ok(entered)
}

/// Uses up the invitation and links the account at the provider to the invited person. Makes their account
/// when they have none.
async fn join(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    invited: &Invitation,
    hash: &LinkHash,
) -> Result<Entered, ApiError> {
    let Invitation {
        organisation_id,
        person_id,
        key,
    } = invited;
    accounts::lock(connection, organisation_id).await?;
    // Read before the link goes, which takes them with it.
    let invited_to = invitations::invited_to(connection, person_id).await?;
    let permissions = invitations::use_up(connection, person_id, hash)
        .await?
        .ok_or_else(invitations::not_valid)?;
    if blocking::is_blocked(connection, person_id).await?
        || store::is_linked(connection, person_id, &who.provider).await?
    {
        return Err(invitations::not_valid());
    }
    let is_new = store::add_account(connection, person_id, &permissions).await?;
    if is_new {
        workspaces::add_member_of(connection, organisation_id, person_id, &invited_to).await?;
    }
    // An account that exists keeps its own permissions, not those of the link.
    let permissions = store::permissions(connection, person_id).await?;
    end_sessions(connection, organisation_id, key, None).await?;
    let account = Account {
        person_id: person_id.clone(),
        organisation_id: organisation_id.clone(),
        permissions,
    };
    let (actor, secret) = sign_in::start_session(connection, sign_in, account, key).await?;
    store::link(connection, who, &actor).await?;
    // Both keys are forgotten with the person.
    let details = match who.provider.as_str() {
        "github" => json!({ "github": who.login }),
        _ => json!({ "account": who.login }),
    };
    let action = if is_new {
        "account.made"
    } else {
        "account.linked"
    };
    audit::record(connection, &actor, action, key, details).await?;
    Ok(Entered::new((actor, secret)))
}

// Not limited here: the provider already limits who gets this far.
fn check_sign_up(sign_in: &SignIn) -> Result<(), ApiError> {
    if sign_in.is_sign_up_allowed() {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "sign_up_closed",
        "Making a new organisation is not possible on this Hub",
        "Ask someone who has an account to invite you",
    ))
}

/// A new person with an organisation of their own.
pub(super) async fn new_organisation(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    organisation: &Name,
) -> Result<Entered, ApiError> {
    check_sign_up(sign_in)?;
    store::lock_names(connection).await?;
    if store::is_name_taken(connection, organisation.as_str()).await? {
        return Err(ApiError::conflict(
            "name_taken",
            "There is an organisation with this name already",
            "Choose another name, or ask someone there to invite you",
        ));
    }
    add_administrator(connection, sign_in, who, organisation, "signup.done").await
}

/// The first account on this server, in an organisation with the chosen name.
async fn set_up(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    organisation: &Name,
) -> Result<Entered, ApiError> {
    if store::lock_setup(connection).await? {
        return Err(already_set_up());
    }
    add_administrator(connection, sign_in, who, organisation, "setup.done").await
}

/// Makes the first account of an organisation, with all permissions, and signs them in.
/// Both the organisation and the person can exist already, because the `token` command
/// makes them too.
async fn add_administrator(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    organisation: &Name,
    action: &str,
) -> Result<Entered, ApiError> {
    let (key, name) = (who.login.key()?, who.name()?);
    let organisation_id = people::ensure_organisation(connection, organisation).await?;
    people::ensure_person(connection, &organisation_id, &key).await?;
    let person_id = store::save_name(connection, &organisation_id, &key, &name).await?;
    store::add_administrator(connection, &person_id).await?;
    workspaces::add_admin_of_all(connection, &organisation_id, &person_id).await?;
    let account = Account {
        person_id,
        organisation_id,
        permissions: None,
    };
    let (actor, secret) =
        sign_in::start_session(connection, sign_in, account, key.as_str()).await?;
    let details = json!({ "organisation": organisation, "name": name });
    audit::record(connection, &actor, action, key.as_str(), details).await?;
    store::link(connection, who, &actor).await?;
    Ok(Entered::new((actor, secret)))
}
