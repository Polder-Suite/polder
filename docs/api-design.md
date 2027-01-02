# Polder Suite API design

> Not covered yet: the mobile app, push relay and pairing.

Dec 30, 2026 · @Timo Willemsen

## Decisions in short

Every Polder product is a public API first. The screens, scripts and agents all use that same API, with no private endpoints behind the interface.

- **REST with JSON** under `/v1`, one API per product, described in OpenAPI.
- **One MCP server per product** at `/mcp`, with four to nine tools shaped around tasks instead of endpoints.
- **No product needs another one.** They connect through a shared key for each service, events and links.
- **Agents act as themselves, on behalf of a person.** Paging people, public updates and deleting wait for a person’s approval.
- **On-call accepts an event only after it is safely stored.** A lost alert is the one failure the design cannot allow.

## Rules every API follows

Someone who has learned one Polder API can guess the others.

| Topic | Rule |
| --- | --- |
| Keys | Things people talk about have readable keys: `checkout-api`, `PAY-142`, `INC-58`. Everything else gets a prefixed id such as `alr_01K…`. |
| Reading lists | `?limit=50&cursor=…` returns `items` and `next_cursor`. No page numbers. |
| Changing | `PATCH` sends only the changed fields. An `If-Match` header stops two people from overwriting each other; the loser gets a 412. |
| Actions | A change with consequences gets its own call, such as `POST /alerts/{id}/acknowledge`, instead of a changed status field. |
| Retries | Every `POST` accepts an `Idempotency-Key`. The same key within 24 hours returns the first answer again. |
| Time | RFC 3339 in UTC. Schedules also store a time zone such as `Europe/Amsterdam`, so shifts survive the clock change. |
| Text | A name has 1 to 100 characters, an email at most 254. Longer text that someone sends is refused with a 400. An incoming alert or the import of a source is never refused for that: what is too long is cut. |
| Limits | A 429 answer includes `Retry-After`. Incoming alerts have their own limit, so a busy script cannot block them. With `BETA_LIMITS` an organisation can keep only so much: see [Limits](../web/home/docs/limits.md) for the numbers. A new thing over a limit is refused with `limit_reached`, a 409, or a 429 when waiting helps. `GET /v1/limits` lists them with `most` and `used` |
| Versions | New fields can appear in `v1` at any time. Anything that breaks existing clients goes into `v2`. |
| Organisation | The token decides which organisation you are in. It never appears in the URL. |
| Workspace | A part of an organisation, chosen per call with `workspace` and its key. See Workspaces. |

Errors follow RFC 9457 and always say how to fix the problem, because agents read them too:

```json
{
  "type": "https://polder.example/errors/no-one-on-call",
  "status": 409,
  "code": "no_one_on_call",
  "title": "Nobody is on call for checkout-api",
  "fix": "Add a shift with POST /v1/schedules/sch_payments/overrides"
}
```

## Identity, permissions and agents

Every request has one actor: a person, an agent or a service. The audit log always shows which one, and for whom it acted.

- **People** sign in through Polder Hub, with OpenID Connect.
- **Agents** sign in to MCP with OAuth. They can never do more than the person they act for.
- **Services** such as a CI pipeline use a token that belongs to no person and is of one workspace.

### Login

Polder Hub holds the logins for the whole installation. It is our own small Rust program (`polder-hub`), and it does not include Rauthy. Login verification, sessions, permissions and the audit log are built into `polder-core`, shared by every product.

| Setup | How people log in |
| --- | --- |
| Every installation | Polder Hub (required), using OpenID Connect code flow with PKCE. People log in to Hub with the sign-in provider of the installation, GitHub or an OpenID Connect provider; there are no passwords. |
| Later | Other outside identity managers (Google, Microsoft) configured once in Polder Hub |

- **One secret joins the suite.** Hub and every product get the same `SUITE_SECRET`. Products have `HUB_URL`, and Hub has the address of each product. There is nothing to approve or connect.
- **The products are fixed.** Their client ids are `on-call`, `catalog`, `work` and `docs`. The only redirect URI is the configured address with `/signed-in`.
- **One program can run them all** (`polder-suite`), under one address: Hub at the root and each product under `/{id}`, with its own `/v1`, `/mcp` and `/health` there. The paths in this document then have that in front, such as `/on-call/v1/events`. It makes its own `SUITE_SECRET`, and the calls from a product to Hub stay in the program. The `/health` at the root answers 200 only when every product reaches its database, and lists them in `products`.
- **Once signed in, products do not wait for Hub.** Alerts, escalations, workers, API tokens and open sessions keep working when Hub is down.
- **A person is recognized by their subject in Hub,** never by key, name or email.
- **Hub decides the roles.** Everybody has a role in their organisation, `admin` or `member`, and can use every product. See Roles and private workspaces.
- **Each organisation stays by itself.** The ID token names the Hub organisation. A product makes its own organisation at the first sign-in from it, and never takes over one with the same name.

Calls on every product:

| Call | What it does |
| --- | --- |
| `POST /v1/hub/sign-in` | Starts signing in through Hub with PKCE and state |
| `POST /v1/hub/finish` | Exchanges the authorization code with Hub and signs in |
| `GET /v1/hub` | Shows the name and address of Hub |
| `GET /v1/hub/people` | For `accounts:write`: the people of your organisation in Hub, with `subject`, `key`, `name`, `blocked`, `person_key` (who they are here, or null) and `same_key` |
| `PUT /v1/hub/people/{subject}` | Says with `same_as` which person here someone from Hub is, before they first sign in. A browser session with `accounts:write`. `already_linked` when one of them is someone already |
| `POST /v1/sign-in-links/use` | Uses a single-use emergency link printed on the server when Hub is lost |
| `GET /v1/session` | Shows who is signed in, in which organisation, with which `role` and permissions, the `theme` of the profile (null when never chosen), and the products of this installation. `role` is null for a service, and before a product heard roles from Hub |
| `DELETE /v1/session` | Signs out |
| `PUT /v1/session/theme` | Takes `theme`: `system`, `light` or `dark`. It is part of the profile in Hub, so a product passes it on to Hub and answers `hub_unavailable` when that fails. Needs a browser session. |

Calls on Polder Hub:

| Call | What it does |
| --- | --- |
| `GET /v1/setup` | Says whether the setup code is needed (`needed`: sign-up is off and there is no account), whether anybody can sign up (`sign_up`), and what Hub signs in with (`provider`: its `kind`, `github` or `oidc`, and its `name`) |
| `POST /v1/login/start` | Starts logging in at the provider. All fields are optional: `return_to`, a path in Hub; `invitation`, the secret of an invitation, with `accept_terms` when there are terms; or `setup` with `code` (from the server log) and `organisation`, for the first account. Returns `redirect` and sets a cookie for this browser. `wrong_code` and `already_set_up` for setup, `provider_unavailable` when the provider does not answer. |
| `POST /v1/login/finish` | Takes `state` and `code` and signs in, ending the session the browser had. Works once, in the same browser, within 15 minutes. Answers like `GET /v1/session`, with `return_to` and `is_new`. Someone without an account gets `{ "organisation_needed": { "state", "suggested_name" } }` instead, and nothing is made yet. |
| `POST /v1/login/organisation` | Takes that `state`, the `organisation` name and `accept_terms`, makes the organisation and signs in, answering like the call above. Only in the same browser, within 15 minutes. `name_taken` keeps the `state` for another name. |
| `GET /v1/session/organisations` | The organisations of your account at the provider, with `name` and `current`. Needs a browser session. |
| `PUT /v1/session/organisation` | Ends this session and starts one in the organisation with the name in `organisation`. Needs a browser session. |
| `PUT /v1/organisation` | Renames your organisation to `name`, 1 to 100 characters. For admins, in a browser session. `name_taken` when another organisation has it, whatever its capitals. The products follow at their next copy from Hub, with a number behind it when a name is taken there |
| `PUT /v1/people/{key}/sign-in-link` | Invites a person who has no linked account at the provider, and returns the secret of the link once. `role` is `member` (when left out) or `admin`. `workspaces` are the keys of those they become a member of; left out with one workspace that is not archived, it is that one. `has_account` for someone who has one. An account that exists keeps its role and workspaces, and both fields are ignored. |
| `GET /v1/people/unlinked` | Lists who has an account and no linked account at the provider, and so cannot log in |
| `DELETE /v1/people/{key}/sign-in-link` | Withdraws the open invitation |
| `POST /v1/sign-in-links/look-up` | Shows which person and organisation an invitation is for, and the `terms` to accept. Needs no token. |
| `GET /v1/people/blocked` | Lists blocked people in Hub |
| `PUT /v1/people/{key}/block` | Blocks someone in Hub, ending their sessions and personal/agent tokens. The last admin cannot be blocked: `last_account` |
| `GET /v1/people/roles` | The role of everybody with an account: `{ "items": [{ "key", "role" }] }`. Needs `people:read` |
| `PUT /v1/people/{key}/role` | `{ "role": "admin" }` or `"member"`, answers 204. A browser session with `accounts:write`. `last_account` for the last admin |
| `DELETE /v1/people/{key}/block` | Unblocks someone in Hub so they can sign in again |
| `GET /v1/account/deletion` | What deleting your account would do: `{ "organisations": [{ "name", "deleted", "needs_admin" }] }`. Needs a browser session. |
| `POST /v1/account/delete` | Deletes your account. `{ "delete_organisations": [names] }` names those that the call above says are `deleted`; otherwise `deletion_changed`. `last_account` when one needs an admin first. Answers 204 and ends the session. Needs a browser session. |
| `GET /v1/tokens` | Lists the API tokens that were not revoked, without their secrets, with those `revoked` in the last 30 days, the `products` you can make one for and your `service_workspaces` |
| `PUT /v1/tokens` | Makes a token and returns its secret once. Takes `name`, `kind`, `products` (an id with its permissions for each, `hub` included), `expires_in_days` and for a service `workspace`. Works only in a browser session |
| `PATCH /v1/tokens/{id}` | Renames a token to `name`. For whoever can revoke it, in a browser session. The products follow at their next copy |
| `PUT /v1/tokens/{id}/secret` | Gives a token a new secret, returned once, and ends the old one: at once in Hub and in the products at their next copy. Takes `expires_in_days`, counted from now. Only for the person that it acts as (`not_your_token` otherwise), and for a token of a service for whoever can make it. Works only in a browser session |
| `DELETE /v1/tokens/{id}` | Revokes a token, at once in Hub and in the products at their next copy |
| `GET /v1/suite/tokens/{product}` | For products, with `SUITE_SECRET`: the tokens that work on that product, with their hashes and never their secrets |
| `PUT /v1/suite/tokens/{product}/used` | For products, with `SUITE_SECRET`: when their copies were last used |
| `GET /v1/products` | Lists the products of this installation (`id`, `name`, `address`) |
| `GET /v1/suite/people` | For products, with `SUITE_SECRET`: everybody (`subject`, `key`, `name`, `organisation_id`, `blocked`, `deleted`), and the ids of `deleted_organisations` |
| `PUT /v1/suite/people/{subject}/theme` | For products, with `SUITE_SECRET`: keeps the `theme` that someone chose there |
| `GET /v1/suite/workspaces` | For products, with `SUITE_SECRET`: the workspaces with `private` and members, the admins of every organisation, the chosen themes, and the `revision` of the answer |
| `GET /.well-known/openid-configuration` | OpenID Connect discovery document |
| `PUT /v1/oauth/authorize` | Issues an authorization code for a product |
| `POST /v1/oauth/token` | Exchanges an authorization code (with PKCE) for an ID token |
| `GET /v1/oauth/keys` | Returns Hub's public signing keys (JWKS) |

- **The provider is GitHub or an OpenID Connect provider,** chosen by the settings of Hub, one per installation. The browser comes back to `/github` or `/oidc`, and every flow uses PKCE.
- **GitHub says who someone is by its numeric id only,** never by login, name or email. Hub asks for no scopes and does not keep the token.
- **An OpenID Connect provider says it by `sub`,** never by name or email. Hub asks for the scopes `openid profile`, checks the signature, issuer, audience, nonce and end of the ID token, and keeps no token. Accounts are kept per issuer.
- **One account at the provider can be a person in several organisations,** one in each. Logging in goes to the one used last. Someone with a new id names a new organisation when sign-up is open (`sign_up_closed` otherwise). The login is suggested, with a number when that name is taken. With an invitation it joins that organisation, also when it has an account elsewhere; someone who is in that organisation already keeps the account they have. `no_access` when blocked.
- **An installation can have terms,** with `TERMS_URL` and `PRIVACY_URL` on Hub. Without both there are none, and `terms` is null. With them, `organisation_needed` and the look-up of an invitation have `terms` with `terms_url` and `privacy_url`, and a new account needs `accept_terms: true`, or the answer is `terms_not_accepted`. Hub keeps who accepted which addresses, and when; deleting the account removes that. The first account, made with the setup code, is whoever runs Hub and is not asked.
- **The screens of Hub never go to the provider by themselves.** `/sign-in` and `/sign-up` show the button to everybody, also with a live session, so link to those from outside. A product that sends a signed-in person to Hub gets them straight back. The screens of a product go to Hub by themselves, at most once in 30 seconds. Signing out of a product also ends the session at Hub when both are at the same address, and ends on `/sign-in`; otherwise only the product's session ends.
- **A session is a cookie that ends after 30 days.** Pages cannot read it, and only the product's own pages can make changes with it. All of `/v1` accepts a session or a token.
- **MCP accepts only tokens,** never a session.
- **Only Hub has invitations.** Whoever makes one passes on `/invitation#{secret}`. It works once, for 7 days, and a new link replaces the old one. The part after the `#` never reaches a server log.
- **Managing Hub accounts needs `accounts:write`.** Nobody can give permissions they do not have, or make a link for someone who has more. `people:write` is not enough, and agents and services are refused.
- **An account without a linked account at the provider,** such as after a change of provider, cannot log in. An invitation links one. Whoever runs Hub can print such a link for someone with all permissions with `polder-hub sign-in <key> [organisation]`. It is valid for a few minutes.
- **Blocking someone** also deletes the open links that they made.
- **If Hub is lost,** an operator can run `polder-<product> sign-in <key>` on the server to print a single-use sign-in link valid for a few minutes for an existing person with all permissions. It is recorded in the audit log.
- **If nobody can log in to Hub,** an operator can run `polder-hub sign-in <key> [organisation]` for someone with all permissions and no linked account at the provider. When there is none, `polder-hub token` makes a token for a person with all permissions, to invite a new person with.
- **Making a link or a token is a `PUT`,** so the answer with the secret is not stored for an `Idempotency-Key`. Sending a link call again makes a new link; sending a token name again answers `name_taken`.
- **Only Hub makes tokens,** and one token can work on several products. Each product copies the tokens that are for it, with the hash, and checks requests against its copy. It copies every two minutes, when someone signs in and on `POST /v1/hub/refresh`, so a new or revoked token can take two minutes. A token for a person who has not opened that product yet adds them there, as signing in does. A product has no calls for tokens.
- **A token has permissions for each product** that it was made for, and works nowhere else. MCP accepts it on each of them.
- **A token has a `kind`:** `person` acts as you, `agent` acts for you, and `service` is of one workspace. A personal or agent token never does more than its person may do now. Blocking someone revokes their personal and agent tokens; service tokens keep working.
- **`last_used_at` is written about once an hour,** apart from the request, so it can be behind.
- **`GET /v1/people` shows `sign_in`:** `active` (has an account), `invited` or `none`, with `linked` on products and `link_expires_at` when an invitation is open.
- **`PUBLIC_URL` holds the address in the browser** when it is not `LISTEN_ADDR`, for example `https://on-call.acme.example`. The cookie is then marked secure.
- **`products` in the session is for links in the product switcher.** Each has a `key`, `name`, `description` and `url`, which is `null` for the product that answers. Polder Hub uses `HUB_URL`; the products use `ON_CALL_URL`, `CATALOG_URL`, `WORK_URL` and `DOCS_URL`.
- **`not_ready` with a 503** means the server is starting or cannot reach Postgres. Every call can answer this.

### Where users are kept

Polder Hub decides who someone is. Each product keeps its own small list of the people who use it.

| Data | Kept in |
| --- | --- |
| Accounts at the provider, invitations | Polder Hub |
| Name, key | Polder Hub, copied into each product at the first sign-in |
| Email | Each product (optional) |
| Roles, private workspaces and their members | Polder Hub, copied into each product |
| Phone numbers and notification choices | On-call only |
| Teams | Catalog when connected, otherwise each product |

- **A product keeps people who are not in Hub,** such as someone who is only on a schedule.
- **When someone is blocked in Hub,** Hub ends their sessions and personal/agent tokens at once. Connected products check Hub every two minutes in the background and end their sessions and personal/agent tokens there too; service tokens keep working. If Hub is unreachable or returns an empty list, nothing changes.
- **Outside identity managers** are planned in Polder Hub (see below).
- **`GET /v1/people` has `deleted`** for someone who deleted their account. They cannot be changed: `person_deleted`.

### Deleting your account

Someone deletes their own account in Hub. It cannot be undone. There is no export of their data yet.

- **It is for the account at the provider,** so for every organisation that it is in.
- **An organisation where nobody else has an account is deleted** with everything in it, in Hub and every product.
- **In the others the work of the team stays.** The person is shown as "Deleted person". Their key becomes `deleted-person`, or `deleted-person-2` and so on, also in history and the audit log. Their email address, the link with the provider, sessions, personal and agent tokens, theme, invitations they made and workspace memberships are removed. Service tokens belong to their workspace and keep working.
- **Text that people typed is not changed,** such as a name in a page, a comment or a title. The name of an organisation stays too.
- **The only admin of an organisation with others** makes someone else an admin first.
- **Nobody is paged for them.** Their place in a rotation or escalation policy stays, and their turn goes to the next step.
- **Products follow within about two minutes,** when they ask Hub, and later when Hub cannot be reached. Until then they still accept the person's sessions and tokens there. A product only knows who is who for people that came from Hub.
- **A kept answer for an `Idempotency-Key`** that named them is not given again: `answer_not_available`.

### Identity provider

Polder Hub is our own small, required program written in Rust. It does not include Rauthy.

- **Hub signs OpenID Connect ID tokens** with Ed25519 keys stored in Postgres so keys survive container restarts.
- **Products speak OpenID Connect (authorization code flow with PKCE)** and check ID tokens against the public keys that Hub publishes.
- **Outside identity managers** are sign-in methods inside Hub, so teams configure them once instead of per product. GitHub and any OpenID Connect provider, such as Google, Microsoft Entra ID, Keycloak or Authentik.

### Asking and telling

Products ask each other questions over REST and tell each other about changes through events. Each keeps a local copy of what it needs, so paging someone never waits for another product.

Permissions are named after the thing and the action: `alerts:read`, `alerts:write`, `people:page`.

Three levels decide what an agent may do:

| Level | Examples | What happens |
| --- | --- | --- |
| Read | Who is on call, search docs | Runs straight away |
| Write | Create work, add an internal update | Runs if the permission was granted, and is logged |
| Approval | Page a person, publish to customers, delete | Waits until a person says yes |

A call that needs approval answers with 202 and an approval to follow:

```json
{
  "status": "needs_approval",
  "approval": {
    "id": "apr_01K7",
    "summary": "Page Eva Smit about INC-58",
    "requested_by": { "type": "agent", "name": "Triage agent", "on_behalf_of": "noor" },
    "expires_at": "2027-01-04T14:20:00Z"
  }
}
```

Only a signed-in person can approve, through `POST /v1/approvals/{id}/approve`. An agent token is always refused there.

Text from alerts, pages and comments reaches agents marked as outside content. Tools never treat it as an instruction.

## Workspaces

A workspace is a part of an organisation, such as one for each team or product. Everyone in the organisation reads an open workspace. A private one is only for its members and the admins of the organisation. Only members and admins change what is in a workspace, open or private.

Every organisation has at least one that is not archived. A new one has `general`, named General, and so does every organisation from before workspaces, with all that it had in it.

### Making and changing them

Only Polder Hub makes and changes workspaces.

| Call | What it does |
| --- | --- |
| `GET /v1/workspaces` | Lists them, in Hub and in every product. For everyone who is in the organisation, also with a token |
| `PUT /v1/workspaces/{key}` | Hub only. Creates one, or changes its `name` and, when sent, `private` |
| `POST /v1/workspaces/{key}/archive` and `.../restore` | Hub only. Archives one, and brings it back |
| `GET /v1/workspaces/{key}/members` | Hub only. The members (`key`, `name`, `role`), `can_manage`, and for whoever can manage also `others`, who could be added |
| `PUT /v1/workspaces/{key}/members/{person}` | Hub only. Adds someone of the organisation or changes their `role`, `member` when left out. 204 |
| `DELETE /v1/workspaces/{key}/members/{person}` | Hub only. Takes someone out. 204, or 404 for someone who is not a member |
| `POST /v1/hub/refresh` | Products only. Copies the workspaces from Hub now |

```http
GET /v1/workspaces

{ "items": [{ "key": "general", "name": "General", "archived": false, "private": false, "can_change": true }], "next_cursor": null }
```

- **A workspace has a `key`** like that of a service, which is unique in the organisation and never changes, and a `name`. The list is in order of name, with the archived ones in it.
- **Organisation admins make, archive and restore workspaces,** and whoever makes one is its admin. They and the admins of a workspace rename it, manage its members and make it private or open; a workspace admin only in a browser session. Agents and services can do none of this. The last one that is not archived cannot be archived: `last_workspace`. An organisation has at most 500, with the archived ones: `too_many_workspaces`.
- **A product keeps a copy** and never waits for Hub. It copies when someone signs in through Hub, every two minutes, and on `POST /v1/hub/refresh`, which only works with the session of a person (`session_required` otherwise). The answer is `{ "refreshed": true }`, or `false` when Hub did not answer within 3 seconds, with the `theme` of the person when they chose one. A copy that is still running goes on. A failed or empty answer changes nothing.
- **Workspaces are matched by their id in Hub,** never by key or name. Before a product heard from Hub, an organisation has a local `general`, which becomes the oldest workspace of Hub with all that is in it. A local workspace that is in the way of a key of Hub gets `-2` behind its key.

### Roles and private workspaces

- **An organisation has admins and members.** An admin has every permission in every product, a member all except `accounts:write`. An admin is who has `accounts:write` in Hub, and there is always one. Before the upgrade to roles everyone in an organisation becomes a member of every workspace.
- **A product follows at the next copy,** also for sessions, tokens and agents: when someone is made a member instead of an admin, or taken out of a workspace. An answer of Hub that is older than what is there changes nothing. Until the first copy with roles, everything is as it was before.
- **A person and their agent** read the open workspaces and those they are a member of, and change those they are a member of. An admin reads and changes all. **A token of a service** reads and changes one workspace only.
- **A token of a service is of one workspace,** everywhere: API, MCP, events and syncs. Every other one is unknown to it, and it never has to send `workspace`. An organisation admin makes one for any workspace and an admin of a workspace for theirs, with `workspace` in `PUT /v1/tokens` in Hub, which can be left out when there is only one to choose. It is the same workspace in every product of the token, and it cannot move. `GET /v1/tokens` names the workspace, shows someone only those of workspaces they manage, and lists in `service_workspaces` where they can make one. In Hub itself a service token is of the organisation.
- **Someone who is not known in Hub,** such as a person who only has a token made on the server, reads and changes the open workspaces.
- **What is hidden answers like what does not exist:** the same status, code and words, also in filters and MCP tools, and it is left out of lists, counts, search and history. A key that is taken by something hidden only says that it is taken: `key_taken` or `id_taken`.
- **What can be seen but not changed** answers 403 `not_a_member`. Moving needs both.
- **Whoever was paged for an alert** can see and handle that alert, also when they are not a member of its workspace. The workspace is not named then, and nothing else of it is shown. The alert is also in their list of alerts, with and without `?workspace=`.
- **Without a workspace** (teams and people) it is for every member of the organisation.
- **Events, paging and escalation never depend on membership.**
- **A repeated `Idempotency-Key`** answers 409 `answer_not_available` when the sender can no longer see all that they saw.

### In the products

| Product | What is in a workspace |
| --- | --- |
| Work | Projects. Items follow their project |
| Docs | Pages |
| On-call | Schedules, escalation policies, alerts and incidents |
| Catalog | Items, and so services. Changes follow their item |

- **Keys stay unique in the whole organisation.**
- **Nothing connects two workspaces.** A relation, a parent page or a policy step points to something in the same workspace, also for admins and service tokens. A service named as plain text, such as on an alert or a page, stays text.
- **Making something takes `workspace`,** a key. It can be left out when only one workspace is not archived, and otherwise the answer is `workspace_required`, which names those you can change.
- **Answers show `workspace`,** and lists take `?workspace={key}`. Without it they show all workspaces that you can see.
- **Nothing moves to another workspace.** Workspaces keep things apart, for admins too. A change that names another `workspace`, or a collection of another one, is refused with 409 `workspace_fixed` and saves nothing. Naming the one it is in is fine. What was made in the wrong workspace is made again in the right one.
- **Nothing new goes into an archived workspace:** `workspace_archived`. What is in it stays, can be read and can still be changed.
- **A key that does not exist** is `unknown_workspace` with status 400, also in a filter.
- **The MCP servers** take the same optional `workspace` where the API does, and have the tool `list_workspaces`.

### In the screens

- **You are always in one workspace,** chosen with the switcher in the top bar. Lists, search, counts, menus and pickers show only that one. It is the one in the address, else the one you used last, else the first by name that you can change, else the first that you can see.
- **Something new is made in the workspace you are in.** No form asks for it, and the screens send the key.
- **A link to something in another workspace** switches to that one.
- **Archived workspaces** are folded away at the bottom of the switcher. You can look in them, and there is nothing to make. With one open workspace and no archived ones there is no switcher.

## Events, webhooks and links

Products connect in three ways: they find each other, they tell each other what changed, and they link to each other’s things.

### Finding each other

Every product serves `/.well-known/polder.json` with its name, version and API address. You paste a URL into `POST /v1/connections`, approve it on the other side, and both products know each other.

Added while building: until connections exist, the screens link to the other products with the addresses in `GET /v1/session`. On-call links a service to `{catalog}/services/{key}`, and Catalog links to `{on-call}/?service={key}`.

### Telling each other what changed

Every change is stored together with its event, so an event is never lost when a server stops halfway. Events use the CloudEvents format:

```json
{
  "specversion": "1.0",
  "id": "evt_01K7",
  "type": "polder.oncall.alert.acknowledged",
  "source": "https://oncall.acme.example",
  "time": "2027-01-04T14:04:00Z",
  "subject": "alr_01K7",
  "data": { "service": "checkout-api", "acknowledged_by": "noor" }
}
```

- **Webhooks** push events out, signed, and retry for 24 hours. The same event can arrive twice, so receivers check the `id`.
- **`GET /v1/feed?after={cursor}`** returns the same events in order. A product that was offline uses it to catch up.

### Linking

```http
POST /v1/links

{
  "from": "INC-58",
  "type": "follow_up",
  "to": "https://work.acme.example/PAY-151"
}
```

A link points to a URL, so it also works with tools outside Polder. The types are `affects`, `caused_by`, `follow_up`, `documents` and `relates_to`.

### Working alone

The service key is the shared language. On-call, Work and Docs each keep a small list with only a key, a name and an owner. When Catalog is connected, it takes over that list and the others read from a local copy, so they keep working if Catalog is down.

## On-call

On-call turns an event from a monitoring tool into the right person’s phone ringing. When it is serious, the same product guides the team until it is fixed.

**Main things:** event, alert, schedule, override, escalation policy, contact method, incident, timeline entry, role, follow-up, postmortem.

| Call | What it does |
| --- | --- |
| `POST /v1/events` | Receives an event from any monitoring tool |
| `GET /v1/alerts?status=triggered` | Lists alerts |
| `POST /v1/alerts/{id}/acknowledge` | Takes the alert and stops the escalation |
| `POST /v1/alerts/{id}/escalate` | Goes to the next step now |
| `POST /v1/alerts/{id}/resolve` | Closes the alert |
| `GET /v1/on-call?service={key}&at={time}` | Shows who is on call, now or at another moment |
| `PUT /v1/schedules/{id}` | Saves a rotation |
| `POST /v1/schedules/{id}/overrides` | Swaps a shift |
| `PUT /v1/escalation-policies/{id}` | Saves who is paged, how, and after how many minutes |
| `POST /v1/pages` | Pages someone by hand |

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the organisation |
| `GET /v1/alerts/{id}` and `GET /v1/alerts/{id}/timeline` | Shows one alert and everything that happened to it |
| `GET /v1/schedules/{id}` and `GET /v1/escalation-policies/{id}` | Reads what the `PUT` saved. The `ETag` goes into `If-Match`. |
| `GET /v1/schedules` | Lists the schedules, with who is on call now |
| `GET /v1/schedules/{id}/shifts?from={time}&until={time}` | Shows who is on call in a period of at most 92 days |
| `DELETE /v1/schedules/{id}/overrides/{override_id}` | Removes an override |
| `GET /v1/escalation-policies` | Lists the escalation policies |

- **Shifts are cut off at `from` and `until`,** and a time without anyone is left out. Turns of one person after each other are one shift. An override is always its own shift, with its `override_id`.
- **A policy lists its services.** One policy can be the default, for every other service.
- **A step that reaches nobody passes on right away.** The waits after it stay the same.
- **A running alert keeps its own copy of the policy,** so a change applies to new alerts only.
- **Permissions:** `events:write`, `alerts:read`, `alerts:write`, `people:read`, `people:write`, `accounts:write`, `schedules:read`, `schedules:write`, `policies:read`, `policies:write`.
- **Until approvals exist,** agents cannot escalate, swap shifts or change people, schedules and policies.

### Receiving an event

```http
POST /v1/events
Authorization: Bearer {integration token}

{
  "action": "trigger",
  "service": "checkout-api",
  "dedup_key": "checkout-error-rate",
  "severity": 1,
  "title": "Payment error rate above 5%",
  "details": { "value": "12.4%" },
  "links": ["https://grafana.acme.example/d/checkout"]
}

202 Accepted
{ "event_id": "evt_01K7", "alert_id": "alr_01K7", "result": "created" }
```

- **202 means stored.** On-call answers only after the event is saved.
- **A limit never stops an open alert.** With `BETA_LIMITS`, an event that would make a new alert over a limit gets a 429. One for an open alert is handled, but not kept, and then `event_id` is null.
- **The `dedup_key` joins repeats.** A second event with the same key adds to the open alert, and `result` says `merged`.
- **`"action": "resolve"`** with the same key closes the alert.
- **Every alert is in one workspace,** and everything about it happens there: the service names, the `dedup_key`, the policy, its schedules and incidents. Two workspaces can use the same service and key without touching each other.
- **The workspace is that of the token.** For a service token it is its own, also when archived, so no alert is lost; a different `workspace` in the body is `unknown_workspace`. A person or agent sends `workspace`, which can be left out when they can change only one: otherwise `workspace_required`.
- **The policy is the one of that workspace** that names the service, else the default there, and never one of another. Without either, the alert is stored and `warning` says that nobody is paged.

### Who is on call

```http
GET /v1/on-call?service=checkout-api

{
  "service": "checkout-api",
  "at": "2027-01-04T14:02:00Z",
  "steps": [
    { "after_minutes": 0, "person": "noor", "until": "2027-01-08T08:00:00Z" },
    { "after_minutes": 5, "person": "eva", "until": "2027-01-08T08:00:00Z" }
  ]
}
```

It only looks in one workspace: `&workspace={key}`, which can be left out like for something new. The answer also has the `workspace`.

- **Schedules and policies** take `workspace` in their `PUT`. Left out keeps them where they are.
- **Each workspace has its own default policy,** and says for itself which policy handles a service.
- **Only members of the workspace and organisation admins** can be put in its schedules, overrides and policies: `not_in_workspace`. `GET /v1/people?workspace={key}` lists them. Who leaves stays where they are and is still paged, and the schedule and policy name them in `not_members`. Someone who is not known in Hub is not one of them once roles are there.
- **A policy pages only schedules of its own workspace.** Another one is refused like one that does not exist.
- **Every alert and incident is in one workspace.** Neither moves. An incident from an alert is in that of the alert, and naming another one is refused: 409 `other_workspace`. Without an alert it takes `workspace`, which can be left out when you can change only one.

An alert moves from `triggered` to `acknowledged` to `resolved`. Two people acknowledging at once is fine: the first one gets it, and the second sees who that is.

### Incidents

An alert can become an incident, and an incident is one shared timeline. Everything that happens becomes an entry, and entries are never changed or removed.

| Call | What it does |
| --- | --- |
| `POST /v1/incidents` | Declares an incident |
| `GET /v1/incidents?status=open` | Lists incidents |
| `POST /v1/incidents/{key}/updates` | Adds an update, internal or public |
| `GET /v1/incidents/{key}/timeline` | Reads everything that happened, in order |
| `PUT /v1/incidents/{key}/roles/{role}` | Gives someone a role: lead, investigator or communication |
| `POST /v1/incidents/{key}/follow-ups` | Adds something to fix later |
| `POST /v1/incidents/{key}/resolve` | Ends the incident |
| `GET /v1/incidents/{key}/postmortem` | Returns a draft made from the timeline |

### Declaring and updating

```http
POST /v1/incidents

{
  "title": "Checkout payments failing",
  "severity": 1,
  "services": ["checkout-api"],
  "from_alert": "alr_01K7"
}

201 Created
{ "key": "INC-58", "status": "investigating", "lead": "noor" }
```

```http
POST /v1/incidents/INC-58/updates

{
  "text": "Rolled back to v212. Failures are dropping.",
  "status": "monitoring",
  "audience": "internal"
}
```

- **The status moves with an update:** `investigating`, `fixing`, `monitoring`, `resolved`. That way every change comes with a reason.
- **A mistake gets a new entry** that corrects the old one. The original stays visible.
- **A follow-up becomes work** in Polder Work when it is connected. Otherwise it stays a checklist on the incident.
- **Alerts appear in the timeline by themselves.** Releases do too when Catalog is connected.

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/incidents/{key}` | Shows one incident with its roles, linked alert and follow-ups. The `ETag` goes into `If-Match`. |
| `POST /v1/incidents/{key}/follow-ups/{id}/done` and `/reopen` | Ticks a follow-up off, or back |

- **Lists take `status`** (`open`, or one status), `service` and `alert`, newest first, with the last key as cursor.
- **Keys count per organisation** from `INC-1` and are never used again.
- **Open incidents move between statuses freely,** also back. A resolved one takes no status change and cannot be reopened yet. Updates without a status, corrections, roles and follow-ups still work.
- **`resolve` needs a `text`,** like every status change. A correction is an update with `corrects` set to the `id` of an entry.
- **Postgres refuses to change or remove timeline entries.** Entries of the linked alert are read from the alert when asked, have no `id` and are not stored twice.
- **One alert has at most one open incident.** A second declaration gets `incident_exists`. Declaring copies the service of the alert, and does not acknowledge it or stop paging. `from_alert` also needs `alerts:read`.
- **Public updates go nowhere:** there is no status page yet. They are stored and marked public.
- **Severity and services cannot be changed** after declaring, and alerts cannot be linked later.
- **The postmortem is `{ "key", "markdown" }`.** Text that someone typed is escaped or put in a code block.
- **Permissions:** `incidents:read`, which includes the history of the linked alert, and `incidents:write`. Tokens made before need a new one; accounts with all permissions have them.
- **Changing incidents needs a person,** or an agent acting for one. A service token can only read.
- **Until approvals exist,** agents cannot declare severity 1, post public updates, end an incident (with `resolve` or an update) or give someone a role. Declaring still makes their person lead. They may tick off follow-ups.

### The pager stays separate

Paging is meant to run as its own small process, apart from incidents, the status page and postmortems, so that a bug or a slow query there can never hold up a phone call. Today it is part of On-call. The program that runs every product gives up even the separation between products: they share a process, and running out of memory stops them all. A worker that crashes ends the program, so that it gets restarted.

- The pager owns events, alerts, schedules and escalation, with its own tables. It never waits for the incident side.
- Schedules are optional. A team that already has a pager can use only the incident part.

### MCP tools

| Tool | Question or task |
| --- | --- |
| who\_is\_on\_call | Who is on duty for this service or team, now or later? |
| list\_open | Which alerts and incidents are open, and how serious are they? |
| get\_details | What happened, who does what, what has been tried, and is there a runbook? |
| acknowledge\_alert | Take this alert for the person I act for |
| swap\_shift | Let someone else take these hours |
| page\_person | Wake someone up |
| declare\_incident | Start an incident, from an alert or from nothing |
| post\_update | Add an update for the team or for customers, or end the incident |
| add\_follow\_up | Remember this for later |

`list_open` also returns `incidents`, and `get_details` takes `alert_id` or `incident_key`.

Needs approval: `page_person`, `swap_shift` when the other person has not agreed yet, `declare_incident` for severity 1, and `post_update` for customers or to end an incident.

## Catalog

Catalog knows what you run and use, who owns it and what depends on it. Most of it is filled by machines, so writing the same thing twice must be harmless.

**Main things:** item, relation, team, change, source.

| Call | What it does |
| --- | --- |
| `GET /v1/items?kind=&owner=&lifecycle=&property=name:value&q=` | Finds items. Without `lifecycle`, retired items are left out |
| `GET /v1/items/{key}` | Shows one item, what people set, its sources and its relations both ways |
| `PUT /v1/items/{key}` | Saves what people set: name, description, owner, kind, properties and lifecycle |
| `PUT /v1/items/{key}/relations` | Saves all the relations that people declare for the item |
| `GET /v1/items/{key}/impact?direction=up&depth=3` | Shows what is affected if it breaks, or with `down` what it depends on |
| `POST /v1/items/{key}/changes` | Records a release or another change |
| `DELETE /v1/items/{key}` | Deletes a retired item that no source sees, with its relations and changes |
| `PUT /v1/sources/{name}/items` | Syncs everything one source knows, such as AWS or Kubernetes |
| `GET /v1/changes?since={time}` | Shows recent changes across all items |
| `GET /v1/teams` and `PUT /v1/teams/{key}` | Lists, creates and updates teams |
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the organisation |

### Items

A service and every other thing is an item, and all items in an organisation share one set of keys.

- **Kind** is `service`, `server`, `cluster`, `database`, `queue`, `storage`, `domain`, `certificate`, `vendor` or `other`.
- **Properties** are a flat object of text, numbers, `true` and `false`, such as `{"environment": "production"}`. A name has 1 to 64 lowercase letters, digits, hyphens or underscores. An item takes at most 50, with at most 1000 characters of text each.
- **Lifecycle** is `planned`, `live` or `retired`. Only people set it, and it is `live` unless they say otherwise.
- **People win from machines,** field by field and property by property. A field that nobody set is filled in by a source, and a kind that nobody gives is `service`. When sources disagree, one that still sees the item wins, and then the first by name.
- **`PUT /v1/items/{key}` holds what people set.** A field that is left out is filled in by a source, and a lifecycle that is left out is `live`. `GET /v1/items/{key}` shows what people set in `set_by_hand`.

```http
PUT /v1/items/cluster-1

{ "kind": "cluster", "owner": "platform", "properties": { "region": "eu" } }
```

### Relations

A relation points from an item to another item of the same workspace. Any other target is refused like one that does not exist.

```http
PUT /v1/items/checkout-api/relations

{ "relations": [{ "type": "runs_on", "item": "cluster-1" }] }
```

| Type | Which one is affected when the other breaks |
| --- | --- |
| `needs`, `runs_on`, `stored_in` | The item, when its target breaks |
| `part_of` | The target: when a part breaks, the whole is affected, and not the other way round |

**`known_from` shows how sure we are:** `declared` by a person, seen in `traffic` for a `needs` relation from a source, or `found` for the other types from a source. Saving the relations replaces only what people declared.

### What breaks if this breaks

```http
GET /v1/items/cluster-1/impact?direction=up&depth=2

{
  "item": "cluster-1",
  "direction": "up",
  "items": [
    { "key": "checkout-api", "kind": "service", "depth": 1, "owner": "orders", "known_from": "declared" },
    { "key": "web-shop", "kind": "service", "depth": 2, "owner": "storefront", "known_from": "traffic" }
  ]
}
```

Retired items are left out, and nothing is reached through them. The impact of a retired item itself can still be asked for.

### Syncing a source

```http
PUT /v1/sources/aws/items

{ "items": [{ "key": "orders-db", "kind": "database", "properties": { "region": "eu" },
              "relations": [{ "type": "runs_on", "item": "cluster-1" }] }] }
```

- **A sync replaces only its own part.** An item that disappears from a source is marked `missing` and not deleted.
- **A sync reports what it could not use,** such as `unknown_teams` and `unknown_items`, and saves the rest. An item of another workspace is one of the unknown ones. An invalid kind, type of relation or property refuses the whole request and says why.
- **A source uses one of the two syncs,** items or services, because each replaces everything that the source knows.

### Workspaces

- **`PUT /v1/items/{key}` and `PUT /v1/services/{key}` take `workspace`.** Left out keeps the item where it is.
- **A sync takes `workspace` for the whole list or per item,** only for items that are new. Where an item is already stays. `workspace_required`, `unknown_workspace` and `workspace_archived` only refuse a sync that has new items.
- **`GET /v1/items`, `/v1/services` and `/v1/changes` take `?workspace=`.** Relations and impact stay within the workspace of the item.
- **A change can still be recorded** for an item in an archived workspace, so a release is not lost.

### Services

`/v1/services` is a view of the items of kind `service`.

| Call | What it does |
| --- | --- |
| `GET /v1/services?owner={team}&q={text}` | Finds services. Retired ones are left out |
| `GET /v1/services/{key}` | Shows one service, its sources and in `depends_on` what people declared it needs |
| `PUT /v1/services/{key}` | Saves name, description and owner. Kind, properties and lifecycle stay |
| `PUT /v1/services/{key}/dependencies` | Saves what it needs. Other relations stay |
| `GET /v1/services/{key}/impact` | Walks the whole map and lists the services in it |
| `POST /v1/services/{key}/changes` | Records a release, usually from CI |
| `PUT /v1/sources/{name}/services` | The same sync as for items, with every item a service and `depends_on` for what it needs |

A key that belongs to another kind answers 404, and a `PUT` on it answers 409. A `PUT` also sets the kind by hand, so no source can turn the service into something else.

- **Permissions** are the same for items and services: `services:read` (also for changes), `services:write`, `sources:write`, `changes:write`, `teams:read`, `teams:write`, `people:read`, `people:write`, `accounts:write`.
- **Until approvals exist,** agents cannot change who owns an item or what kind it is, cannot retire it or bring it back, and cannot delete it. There is no `set_owner` tool.

### MCP tools

| Tool | Question or task |
| --- | --- |
| `find_service` | Which service is this, and who owns it? |
| `find_item` | Which server, database, domain or other item is this, and who owns it? |
| `what_breaks_if` | What is affected if this service or other item goes down? |
| `recent_changes` | What went live around this time? |
| `register_service` | Add or update a service |
| `register_item` | Add or update an item of any kind |
| `set_owner` | Hand a service to another team |

Needs approval: `set_owner`, because it changes who gets paged.

## Work

Work keeps one simple item for everything: a task, a bug or a story is the same thing with a different `type`.

**Main things:** item, project, status, cycle, comment.

| Call | What it does |
| --- | --- |
| `POST /v1/items` | Creates an item |
| `GET /v1/items?project=PAY&status_group=todo&assignee=me` | Finds items |
| `PATCH /v1/items/{key}` | Changes fields |
| `POST /v1/items/{key}/move` | Moves it to another status or place on the board |
| `POST /v1/items/{key}/comments` | Adds a comment |
| `POST /v1/items/batch` | Creates or changes up to 100 items at once |
| `PUT /v1/projects/{key}` | Saves a project and its statuses |
| `POST /v1/projects/{key}/cycles` | Plans a sprint |

```http
POST /v1/items

{
  "project": "PAY",
  "type": "task",
  "title": "Check currency codes in tests",
  "priority": "urgent",
  "assignee": "eva",
  "services": ["checkout-api"]
}

201 Created
{ "key": "PAY-151", "status": "To do", "status_group": "todo" }
```

- **Teams name their own statuses,** but each one belongs to a fixed group: `todo`, `doing` or `done`. Reports and agents use the group, so they work for every team.
- **Moving is its own call,** because the order on a board matters: `{ "status": "In review", "after": "PAY-136" }`.
- **No required custom fields through the API.** A missing field gives a warning in the answer and never blocks an alert or incident from creating work.

### Workspaces

`PUT /v1/projects/{key}` takes `workspace` for a new project. `GET /v1/items`, `/v1/projects` and `/v1/projects/{key}/board` take `?workspace=`, and so do `find_work` and `what_is_next`. The board of a project in another workspace has empty columns. An archived workspace gets no new projects, items or cycles.

### MCP tools

| Tool | Question or task |
| --- | --- |
| `find_work` | Is there already an item for this? |
| `get_work` | What is the full story, with comments and links? |
| `what_is_next` | What should this person or agent pick up now? |
| `create_work` | Add an item |
| `update_work` | Change, move or comment on an item |

`create_work` answers with items that look the same, so agents don’t fill the backlog with duplicates.

Needs approval: deleting an item, and changing more than 20 at once.

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/items/{key}` | Shows one item. The `ETag` goes into `If-Match`. |
| `DELETE /v1/items/{key}` | Deletes an item and its comments. Its history stays. |
| `GET /v1/items/{key}/comments` | Lists the comments, oldest first |
| `GET /v1/items/{key}/history` | Shows who changed what, from what to what |
| `GET /v1/projects` and `GET /v1/projects/{key}` | Reads the projects and their statuses |
| `GET /v1/projects/{key}/board?cycle=` | Shows the statuses with their items in order |
| `GET /v1/projects/{key}/cycles` and `GET /v1/projects/{key}/cycles/{id}` | Reads the cycles, latest start first |
| `PATCH /v1/projects/{key}/cycles/{id}` | Changes a cycle |
| `POST /v1/projects/{key}/cycles/{id}/start` | Makes it the active cycle |
| `POST /v1/projects/{key}/cycles/{id}/complete` | Ends it and moves what is not done |
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the organisation |

- **A project key** is 2 to 10 capitals and digits, starts with a letter and never changes. Items count from 1 in each project, and a number is never used again.
- **A new project has To do, In progress, In review and Done.** Every group keeps at least one status. Names are unique in a project, ignoring capitals.
- **`PUT /v1/projects/{key}` takes `name` and `statuses`,** a list in board order of `{ "id", "name", "group" }`. With an `id` it is that status, so another name renames it and its items stay. Without an `id` it is the status that has that name now, if no other entry claims it by id, and otherwise a new one. A status that is left out is removed, and `status_in_use` refuses that while it has items. Without `statuses` only the name changes.
- **A new item** needs `project` and `title`. It is a `task` with priority `medium` in the first `todo` status. `warnings` says what was filled in or missing.
- **Work has no list of services.** `services` takes any key. A key that no other item has gets a warning, and one that cannot be a key is left out with a warning.
- **`PATCH` changes `type`, `title`, `description`, `priority`, `assignee`, `services` and `cycle`.** The status changes with a move, or in a batch.
- **A move** takes `status` (a name or id), and at most one of `after`, `before` and `position` (`first` or `last`). A new status without a place puts the card last. An `after` or `before` that is no longer in that column answers `not_in_that_status`: read the board again. A new place in the same column changes the history but not the `version`.
- **Lists of items are newest first,** in the order they were made, and the cursor stays valid when items change or go. The board is in card order, with at most 100 cards per column (`limit`, up to 500), `total` and `more`. Its cards have no `description`.
- **A batch** is `{ "operations": [ { "create": {...} }, { "update": { "key", "version", "status", ... } } ] }`. The error of the first operation that fails has its `index`, counted from 0, and nothing is saved.
- **A cycle** is `planned`, `active` or `completed`, with at most one active per project. Only the active one can be completed, with `unfinished_to`: the id of a cycle that is not completed, or `backlog`. Unfinished means not in a `done` status. A completed cycle gets no items and cannot be changed.
- **Until approvals exist,** agents cannot delete items, change more than 20 different items in one batch, or change projects and cycles. Creating does not count towards the 20.
- **A service token** can create and comment, and nothing else that changes.
- **Permissions:** `items:read`, `items:write` (also for comments), `projects:read` (also for cycles), `projects:write`, `people:read`, `people:write`, `accounts:write`. The board needs `items:read` and `projects:read`.
- **Sizes:** title 200 characters, description 50,000, comment 20,000, 20 services. A request is at most 2 MB.
- **`what_is_next`** gives at most 5 items for a person: their own in `doing`, then their `todo`, then unassigned `todo` in an active cycle. Within each, by priority, then the active cycle, then age.
- **`create_work` returns `looks_like`:** up to 5 open items of the same project that share at least half of the words of the title. Words are compared by their English stem, with the full text search in Postgres.
- **Not built yet:** parents and links.

## Docs

Docs stores pages that people edit in a rich editor and that machines read and write as Markdown.

**Main things:** collection, page, revision, suggestion. A workspace has collections, and every page is in one of them.

| Call | What it does |
| --- | --- |
| `GET /v1/search?q={text}&workspace={key}` | Finds passages, with a link to the exact section |
| `GET /v1/collections?workspace={key}` | Lists the collections |
| `GET /v1/pages/{id}` | Reads a page as Markdown |
| `POST /v1/pages` | Creates a page |
| `PATCH /v1/pages/{id}` | Changes part of a page |
| `GET /v1/pages/{id}/revisions` | Shows who changed what |
| `POST /v1/pages/{id}/suggestions` | Proposes a change that someone can accept |
| `GET /v1/tree?workspace={key}` | Shows how pages are organized |
| `GET /v1/runbooks?service={key}` | Finds the runbooks for a service |

### Changing part of a page

```http
PATCH /v1/pages/pag_01K7
If-Match: "rev-41"

{
  "edits": [
    { "find": "Page the Platform team", "replace": "Page the Payments team" }
  ],
  "note": "Payments owns this since January"
}
```

- **Small edits instead of whole pages.** Two people or agents can work on the same page without wiping out each other’s text.
- **Every change can be undone** through its revision.
- **A runbook is a normal page** with `"kind": "runbook"` and a list of services. That is how On-call finds it.
- **Search returns only what the reader may see,** also for agents.

### MCP tools

| Tool | Question or task |
| --- | --- |
| `search_docs` | What do we know about this? |
| `read_page` | Give me this page, or one section of it |
| `find_runbook` | What should I do when this service breaks? |
| `write_page` | Create a new page |
| `suggest_edit` | Propose a change to an existing page |
| `list_collections` | Which collections are there? |

Agents suggest changes to existing pages and don’t edit them directly. A person accepts with one click. Teams can allow direct edits per workspace.

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/workspaces/{key}/settings` and `PUT` | Reads and saves if agents may edit directly there |
| `POST /v1/collections`, `PATCH` and `DELETE /v1/collections/{id}` | Makes, renames and removes a collection |
| `GET /v1/pages?workspace=&collection=&kind=&service=&archived=` | Lists pages without their text, newest first |
| `POST /v1/pages/{id}/archive` and `POST /v1/pages/{id}/unarchive` | Hides a page, and brings it back |
| `GET /v1/pages/{id}/revisions/{number}` | Shows one revision with its text |
| `POST /v1/pages/{id}/revisions/{number}/restore` | Makes a new revision from an old one |
| `GET /v1/pages/{id}/suggestions?state=` | Lists the suggestions for a page, newest first |
| `GET /v1/suggestions?state=&workspace=` and `GET /v1/suggestions/{id}` | Lists the suggestions of all pages, and reads one |
| `POST /v1/suggestions/{id}/accept` and `POST /v1/suggestions/{id}/reject` | Decides on a suggestion |
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the organisation |

- **The settings of a workspace** are `{ "workspace": "general", "agents_edit_directly": false }`, which is `false` at first. Reading needs `spaces:read`, saving `spaces:write` and a person who is not an agent.
- **A collection** is `{ "id": "col_01K7", "workspace": "general", "name": "Guides" }`. Who sees and changes it follows from its workspace. A name is used once per workspace, without regard to capitals: `name_taken`. Only a person who is not an agent can make, rename or remove one, and only one without pages, archived ones included, can be removed: `collection_has_pages`.
- **A new page** needs `title`. It can have `emoji`, `workspace`, `collection`, `body`, `parent`, `position`, `kind`, `services` and `note`. Under a parent it is in the collection of the parent, and naming another one is refused. Without a parent or `collection` it goes to the only collection of the workspace, which is made as `General` when there is none. With more than one the answer is `collection_required`.
- **A page and its parent are always in the same collection,** and the database enforces it. `PATCH` with `collection` moves a page with everything under it to another collection of its workspace, also the archived pages, to the top or under a `parent` there. Each of them gets a revision. A collection says its workspace.
- **The tree** has all workspaces that you can see, one after the other, or with `?workspace=` or `?collection=` one of them. Collections come by name.
- **The tree comes at once, with `children` in order and without archived pages. `position` counts from 0 among the pages with the same parent in a collection, and leaving it out means last. A page can be 20 deep. A page that shifts because another one moved gets no new revision.
- **A page can have an `emoji`,** one emoji that is shown in front of its title. It is `null` without one, and `PATCH` with `null` takes it away.
- **`PATCH` changes `edits`, `title`, `emoji`, `workspace`, `collection`, `parent`, `position`, `kind` and `services`,** all in one revision with the `note`. `If-Match` is required: without it the answer is 428. A change without a difference makes no revision.
- **An edit** has a `find` that must occur exactly once. Edits apply in order, each on the result of the one before. `edit_does_not_apply` says which edit failed, and then nothing is saved. An empty `find` only works on an empty page. To replace a whole page, send its whole text as `find`.
- **Text is stored as it was sent,** except that line endings become `\n`. Docs never makes or stores HTML. Who shows a page must make its Markdown safe.
- **Archiving** counts as a revision. It is refused with `page_has_children` while there are pages under it. A page comes back as the last one under its old parent, or at the top of the workspace when that parent is archived.
- **A revision** holds the whole page. `action` is `created`, `changed`, `suggestion_accepted`, `restored`, `archived` or `unarchived`, and `changed` names the fields that differ from the one before. Postgres refuses to change or remove a revision. Restoring takes the title, emoji, text, kind and services, and not the place in the tree.
- **A suggestion** has `edits`, a `note` and the `revision` it was written for, which is the current one when it is left out. The edits must fit that revision. `applies` says if they fit the page as it is now.
- **Accepting applies the edits to the current text.** When they no longer fit, the answer is `suggestion_does_not_apply` and the suggestion stays open. A second decision gets `suggestion_already_decided`. The new revision names the suggestion and the person who accepted it.
- **An agent** can create pages and suggest changes. Where `agents_edit_directly` is on, it can also change pages and restore revisions through the API. It can never accept or reject a suggestion, archive a page or change settings. The tool `suggest_edit` always makes a suggestion.
- **A service token** can create pages and suggest changes, and nothing else that changes.
- **Permissions:** `pages:read` (also for search, runbooks, revisions and suggestions), `pages:write` (also for suggestions), `spaces:read`, `spaces:write`, `people:read`, `people:write`, `accounts:write`. The tree needs `pages:read`. What someone reads also depends on the workspace, see Roles and private workspaces. A revision that was written in a private workspace stays hidden from others, also of a page that moved to another workspace when that was still possible.
- **Sizes:** title 200 characters, body 100,000, note 500, 50 edits, 20 services. A request is at most 2 MB.

How search works:

- **A passage is a heading with the text up to the next heading,** read as CommonMark with tables. A `#` in code, a list or a quote does not start one. The passages are replaced in the same transaction as the page.
- **All words must occur in one passage,** together with its headings and the title of the page. `"quotes"`, `OR` and `-word` work. Pages with all words in the title come first. A page gives at most 3 passages.
- **Every answer** has `page`, `title`, `workspace`, `kind`, `heading`, `anchor`, `excerpt` and `link`. The excerpt is plain text and must be shown as text. The link is a path in the screens of Docs, such as `/pages/pag_01K7#roll-back`. Every `link` in the API and in MCP is such a path, also where Docs itself is under a path: put the address of Docs in front, such as `https://polder.acme.example/docs/pages/pag_01K7`. The text before the first heading has no `heading` and no `anchor`.
- **An anchor** is the heading in lowercase without punctuation and with hyphens for spaces. A second one gets `-1`. A page lists its headings with their anchors in `sections`. A link breaks when its heading changes.
- **The text search configuration is `english`,** for every page. It finds `deploying` with `deploy` and skips words such as `the` and `how`, so a question in a sentence still works. Text in another language is found too, because the page and the question are treated alike, but only without help for its word forms. A question with only skipped words finds nothing. The configuration `simple` would treat all languages the same, but then every form and every small word has to match. A choice per workspace can come later: it only needs the passages to be made again.
- **Words joined by a dot, slash, colon, hyphen or underscore are also found apart,** so `deploy` finds `deploy.sh`.

**Spaces are gone.** When Docs was upgraded, every space became a page at the top of `general`, with its name as title and its description as text, and its pages under it in the same order. Agents may edit directly in `general` only where every space allowed it. `/v1/spaces` and the `space` fields no longer exist.

**Collections came later.** The pages that were there went into one collection per workspace, `General`.

**Not built yet:** a rich editor, comments, attachments, deleting a page for good, suggestions for a title or place, and links with the other products.

## One outage from start to finish

This is the test for the whole design: a failing checkout, from the first alert to the fix on the board.

1. **CI tells Catalog** that v213 went live: `POST /v1/services/checkout-api/changes`.
2. **Grafana tells On-call** that payments fail: `POST /v1/events`. On-call stores it and pages Noor.
3. **Noor acknowledges** on her phone: `POST /v1/alerts/alr_01K7/acknowledge`. The runbook from Docs is already on the alert.
4. **She declares an incident** from that alert: `POST /v1/incidents`. The v213 release appears in the timeline by itself.
5. **An agent looks for the cause** with `recent_changes`, `what_breaks_if` and `find_runbook`, and adds an internal update.
6. **Noor rolls back** and posts the update. The agent proposes a message for customers, and Noor approves it.
7. **Eva adds a follow-up:** `POST /v1/incidents/INC-58/follow-ups`. It becomes `PAY-151` in Work.
8. **Noor resolves the incident.** The draft postmortem is saved as a page in Docs.

Take away Catalog, Docs or Work and every other step still works. That is the rule each new endpoint has to pass.

## Open decisions and build order

Four choices are hard to change after the first users, so they come before any code.

| Decision | Proposal | Why it matters |
| --- | --- | --- |
| May an agent acknowledge an alert by itself? | No. It takes the alert only for a person who asked for it. | An acknowledged alert stops waking people up. |
| Who sets the service key? | Catalog when connected, otherwise the product itself. | Renaming a key later touches every product. |
| How long is `v1` supported after `v2`? | At least 12 months. | People who self-host update slowly. |
| Is there one MCP server for everything? | One per product, and later a combined one in Polder Hub. | Agents work better with fewer tools at once. |

### Build order

1. Shared rules: tokens, errors, idempotency, events and the audit log.
2. `POST /v1/events`, `GET /v1/on-call` and acknowledge, with their MCP tools.
3. Catalog services, impact and changes.
4. Connections and links between On-call and Catalog.
5. Incidents inside On-call, then Work and Docs.
