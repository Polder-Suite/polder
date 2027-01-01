//! What the program shows while it has no sign-in provider: a few steps that end with one.
//! The addresses that a provider asks for are often only known once the program runs, so
//! it starts and explains them instead of stopping. Nothing else works then, no database
//! is used and nothing that people do here is kept.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{StatusCode, header},
    response::{Html, IntoResponse},
    routing::get,
};
use serde_json::json;

const PAGE: &str = include_str!("setup.html");

/// A way to log in that people can choose.
struct Login {
    /// In the address of the page.
    id: &'static str,
    name: &'static str,
    /// Who should choose it.
    about: &'static str,
    /// What to do at the provider, as HTML. `{address}` is where Polder is.
    todo: &'static [&'static str],
    /// The settings that follow.
    settings: &'static str,
}

const LOGINS: [Login; 5] = [
    Login {
        id: "github",
        name: "GitHub",
        about: "Everyone logs in with their GitHub account.",
        todo: &[
            r#"<a href="https://github.com/settings/applications/new" target="_blank" rel="noreferrer">Open the form for a new OAuth app</a>. The name is up to you."#,
            r#"Homepage URL: <code class="copy">{address}</code>"#,
            r#"Authorization callback URL: <code class="copy">{address}/github</code>"#,
            "Save it, and choose “Generate a new client secret”. Keep the page open.",
        ],
        settings: "GITHUB_CLIENT_ID=the client ID\nGITHUB_CLIENT_SECRET=the client secret",
    },
    Login {
        id: "google",
        name: "Google",
        about: "Everyone logs in with a Google or Google Workspace account.",
        todo: &[
            r#"<a href="https://console.cloud.google.com/auth/clients" target="_blank" rel="noreferrer">Open Clients in Google Cloud</a>, in a project of your own. The first time, Google asks for a name and who may use it."#,
            "Create a client of the type “Web application”.",
            r#"Authorised redirect URI: <code class="copy">{address}/oidc</code>"#,
            "Create it, and keep the client ID and the client secret open.",
        ],
        settings: "OIDC_ISSUER=https://accounts.google.com\nOIDC_CLIENT_ID=the client ID\nOIDC_CLIENT_SECRET=the client secret\nOIDC_NAME=Google",
    },
    Login {
        id: "microsoft",
        name: "Microsoft",
        about: "Everyone logs in with their work account from Microsoft Entra ID.",
        todo: &[
            r#"<a href="https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade" target="_blank" rel="noreferrer">Open App registrations in Microsoft Entra</a> and choose “New registration”, for accounts in your organisation only."#,
            r#"Redirect URI, of the type “Web”: <code class="copy">{address}/oidc</code>"#,
            "Register it. The overview shows the application (client) ID and the directory (tenant) ID.",
            "Under “Certificates &amp; secrets”, make a client secret and copy its value, not its ID.",
        ],
        settings: "OIDC_ISSUER=https://login.microsoftonline.com/the tenant ID/v2.0\nOIDC_CLIENT_ID=the client ID\nOIDC_CLIENT_SECRET=the value of the secret\nOIDC_NAME=Microsoft",
    },
    Login {
        id: "gitlab",
        name: "GitLab",
        about: "Everyone logs in with their GitLab account.",
        todo: &[
            r#"<a href="https://gitlab.com/-/user_settings/applications" target="_blank" rel="noreferrer">Open Applications in GitLab</a> and add a new one. The name is up to you."#,
            r#"Redirect URI: <code class="copy">{address}/oidc</code>"#,
            "Keep “Confidential” on, and choose the scopes <code>openid</code> and <code>profile</code>.",
            "Save it, and keep the application ID and the secret open.",
        ],
        settings: "OIDC_ISSUER=https://gitlab.com\nOIDC_CLIENT_ID=the application ID\nOIDC_CLIENT_SECRET=the secret\nOIDC_NAME=GitLab",
    },
    Login {
        id: "other",
        name: "Your own login provider",
        about: "Keycloak, Authentik or another one with OpenID Connect.",
        todo: &[
            "Make a client at your provider: a web application with a client secret, that uses the authorization code flow.",
            r#"Redirect URL: <code class="copy">{address}/oidc</code>"#,
            "Allow the scopes <code>openid</code> and <code>profile</code>.",
            "Look up the issuer. It is the address before <code>/.well-known/openid-configuration</code>, written exactly as the provider does.",
        ],
        settings: "OIDC_ISSUER=the issuer\nOIDC_CLIENT_ID=the client ID\nOIDC_CLIENT_SECRET=the client secret\nOIDC_NAME=the name on the button",
    },
];

/// Every page, made once.
struct Pages {
    choose: String,
    /// For each of [`LOGINS`]: at the provider, the settings and the end.
    steps: [[String; 3]; 5],
}

/// `public_url` has no slash at the end. Shows only that address, never a setting.
pub fn router(public_url: &str, open_sign_up: bool) -> Router {
    let pages = Pages {
        choose: page(&choose(&escape(public_url))),
        steps: LOGINS.each_ref().map(|login| {
            [
                page(&at_provider(login, &escape(public_url))),
                page(&settings(login)),
                page(&end(login, open_sign_up)),
            ]
        }),
    };
    Router::new()
        // 200, because a host only shows a program to people once it is healthy.
        .route(
            "/health",
            get(|| async { Json(json!({ "status": "setup" })) }),
        )
        .fallback(show)
        .with_state(Arc::new(pages))
}

/// On every path, and never as a success: a script must not think that its call worked.
async fn show(
    State(pages): State<Arc<Pages>>,
    asked: Result<Query<HashMap<String, String>>, QueryRejection>,
) -> impl IntoResponse {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; \
                 form-action 'none'; frame-ancestors 'none'",
            ),
        ],
        Html(pages.find(asked.ok().map(|Query(asked)| asked)).to_owned()),
    )
}

impl Pages {
    /// The first page for everything that is not a step.
    fn find(&self, asked: Option<HashMap<String, String>>) -> &str {
        let find = || {
            let asked = asked?;
            let login = asked.get("login")?;
            let at = LOGINS.iter().position(|one| one.id == login)?;
            let step: usize = asked.get("step")?.parse().ok()?;
            self.steps[at].get(step.checked_sub(2)?)
        };
        find().unwrap_or(&self.choose)
    }
}

fn page(content: &str) -> String {
    PAGE.replace("{content}", content)
}

fn choose(address: &str) -> String {
    let choices: String = LOGINS
        .iter()
        .map(|login| {
            format!(
                r#"<li><a href="/?login={}&amp;step=2"><b>{}</b><span>{}</span></a></li>"#,
                login.id, login.name, login.about
            )
        })
        .collect();
    format!(
        r#"<p class="step">Polder Suite is running. Step 1 of 4</p>
<h1>How do people log in?</h1>
<p>Polder keeps no passwords. Everyone uses an account they have already.</p>
<ul class="choices">{choices}</ul>
<p class="step">Polder is at <code>{address}</code>. Is that wrong? Set <code>PUBLIC_URL</code> to the address in your browser first, and restart.</p>"#
    )
}

fn at_provider(login: &Login, address: &str) -> String {
    let todo: String = login
        .todo
        .iter()
        .map(|one| format!("<li>{}</li>", one.replace("{address}", address)))
        .collect();
    format!(
        r#"<p class="step">{}. Step 2 of 4</p>
<h1>Tell {} about Polder</h1>
<ol class="todo">{todo}</ol>
{}"#,
        login.name,
        in_sentence(login),
        links("/", &link(login, 3), "I have done this")
    )
}

fn settings(login: &Login) -> String {
    format!(
        r#"<p class="step">{}. Step 3 of 4</p>
<h1>Give Polder the values</h1>
<p>Set these environment variables, with your own values after the equals signs:</p>
<pre>{}</pre>
<dl>
<dt>On Railway</dt>
<dd>Open the Polder service, then Variables. Add them there and press Deploy.</dd>
<dt>On Kubernetes</dt>
<dd>Add them to the secret of the Helm chart and restart the deployment.</dd>
<dt>With Docker Compose</dt>
<dd>Add them under <code>environment</code> and run <code>docker compose up -d</code>.</dd>
</dl>
{}"#,
        login.name,
        login.settings,
        links(&link(login, 2), &link(login, 4), "I have done this")
    )
}

fn end(login: &Login, open_sign_up: bool) -> String {
    let next = if open_sign_up {
        "<p>You can then log in and make your organisation.</p>"
    } else {
        "<p>Polder then asks for a setup code. It is in the log of the server, in the line with “setup code”. \
         With it you make the first account. Others need an invitation from you, also when they have an account there.</p>"
    };
    format!(
        r#"<p class="step">{}. Step 4 of 4</p>
<h1>Wait for the restart</h1>
<p>Polder starts again with the new values, which can take a minute. As long as you see this page, it does not have them yet.</p>
{next}
{}"#,
        login.name,
        links(&link(login, 3), &link(login, 4), "Check again")
    )
}

fn in_sentence(login: &Login) -> &str {
    if login.id == "other" {
        "your login provider"
    } else {
        login.name
    }
}

fn link(login: &Login, step: u8) -> String {
    format!("/?login={}&amp;step={step}", login.id)
}

fn links(back: &str, next: &str, label: &str) -> String {
    format!(r#"<nav><a class="next" href="{next}">{label}</a><a href="{back}">Back</a></nav>"#)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
