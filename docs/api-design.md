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
| Limits | A 429 answer includes `Retry-After`. Incoming alerts have their own limit, so a busy script cannot block them. |
| Versions | New fields can appear in `v1` at any time. Anything that breaks existing clients goes into `v2`. |
| Workspace | The token decides which workspace you are in. It never appears in the URL. |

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

- **People** sign in through OpenID Connect, or with a local account when a product runs alone.
- **Agents** sign in to MCP with OAuth. They can never do more than the person they act for.
- **Services** such as a CI pipeline use a token that belongs to the workspace, not to a person.

### Login

There is no core service that every product needs. Login, permissions and the audit log are a shared Rust library, built into each product.

| Setup | How people log in |
| --- | --- |
| One product | Local accounts with a passkey or password, or the company’s own login |
| Several products | The same company login for all of them, such as Entra ID, Google or Keycloak |
| Several products, no company login | Polder Hub, an optional small app that provides one login for all |

- **Each product checks a login token itself.** Once someone is signed in, On-call keeps working when Hub or the company login is down.
- **A person is recognized by the login provider and their id there,** not by email address alone, because addresses change and get reused.
- **Connected products get their own token,** with only the permissions that connection needs. When one asks something for a person, it passes along who that is.

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/setup` | Says whether the first account still has to be made |
| `POST /v1/setup` | Makes the first account, with a code from the server log, and signs in |
| `GET /v1/session` | Shows who is signed in, in which workspace and with which permissions, and the products of this installation |
| `POST /v1/session` | Signs in with a password |
| `DELETE /v1/session` | Signs out |
| `PUT /v1/session/password` | Changes your own password. Needs the current one, and ends your other sessions. |
| `PUT /v1/people/{key}/sign-in-link` | Makes a link to choose a password, and returns its secret once |
| `DELETE /v1/people/{key}/sign-in-link` | Withdraws the open link |
| `DELETE /v1/people/{key}/sign-in` | Removes the account, its sessions, the personal and agent tokens, and the links for and by this person |
| `POST /v1/sign-in-links/look-up` | Shows which person and workspace a link is for. Needs no token. |
| `POST /v1/sign-in-links/use` | Saves the password and signs in. Needs no token. |
| `GET /v1/tokens` | Lists the API tokens that were not revoked, without their secrets |
| `PUT /v1/tokens` | Makes a token and returns its secret once. Works only in a browser session. |
| `DELETE /v1/tokens/{id}` | Revokes a token at once, also for MCP |

- **Every product has these calls.** Only passwords work for now. Passkeys and the company login come later.
- **A session is a cookie that ends after 30 days.** Pages cannot read it, and only the product’s own pages can make changes with it. All of `/v1` accepts a session or a token.
- **MCP accepts only tokens,** never a session.
- **The first person makes an account at setup, others through a link.** Nothing is sent: whoever makes the link passes on `/set-password#{secret}`. It works once, for 7 days, and a new link replaces the old one. The part after the `#` never reaches a server log.
- **An invitation needs `permissions`:** `["all"]`, which includes those of later versions, or a list of names. For someone with an account the same call makes a link for a new password. It takes no permissions, and using it ends all sessions of that person.
- **Links and accounts need `accounts:write`,** because whoever makes a link can sign in as that person. Nobody can give permissions they do not have, or make a link for or remove someone who has more. Someone with all permissions always stays. `people:write` is not enough, and agents and services are refused.
- **A personal token with `accounts:write` works too,** but never does more than the account of its person, and nothing without one. It is the way back in when the only account forgot its password. Changing your own password works only in a browser.
- **A session follows the account.** It has the permissions that the account has now.
- **Making a link is a `PUT`,** so the answer with the secret is not stored for an `Idempotency-Key`. Sending it again makes a new link.
- **A token has a `kind`:** `person` acts as you, `agent` acts for you, and `service` belongs to the workspace. You make the first two only for yourself, because a token for someone else would let you act as them. Making a service token needs `accounts:write`. No token gets a permission that its maker does not have.
- **A token expires after 90 days,** or after `expires_in_days` from 1 to 365. Only `"never"` makes one that does not expire. The names of working tokens are unique per person, and among services.
- **A personal or agent token never does more than the account of its person,** also when the account changes later. When the person has no account, as with tokens from the command line, the token has the permissions it was made with. That limit starts when the person accepts an invitation.
- **Removing someone’s sign-in revokes their personal and agent tokens,** also those from the command line. Service tokens keep working, also when that person made them: `made_by` in the list shows which to check. Tokens of people who never had an account stay as they are.
- **In a browser you see and revoke your own tokens.** With `accounts:write` you see all of them, and revoke those that can do no more than you. A token sees and revokes only itself, unless it is a personal token that may manage accounts. A new password ends sessions, but not tokens.
- **Making a token is a `PUT`,** for the same reason as making a link. Sending it again answers `name_taken`, so a lost answer never leaves a second token behind. Revoke the first one and make a new one.
- **`last_used_at` is written about once an hour,** apart from the request, so it can be behind.
- **`GET /v1/people` shows `sign_in`:** `active`, `invited` or `none`, with the end of an open link in `link_expires_at`.
- **Ten wrong passwords for one person** stop new tries for up to 15 minutes. A browser where that person signed in before has its own count, so someone else cannot lock them out there.
- **`PUBLIC_URL` holds the address in the browser** when it is not `LISTEN_ADDR`, for example `https://on-call.acme.example`. The cookie is then marked secure.
- **`products` in the session is only for links.** Each has a `key`, `name`, `description` and `url`, which is `null` for the product that answers. The other addresses come from `ON_CALL_URL`, `CATALOG_URL` and `WORK_URL`, and a product without one is left out. The servers do not call each other, and each product has its own sign-in. Products that come later are only a fixed list in the screens.
- **`not_ready` with a 503** means the server is starting or cannot reach Postgres. Every call can answer this.

### Where users are kept

The login provider decides who someone is. Each product keeps its own small list of the people who use it.

| Data | Kept in |
| --- | --- |
| Password, passkey, two-factor | The login provider: the company login, Polder Hub, or the product itself when it runs alone |
| Name, email, photo | A copy in each product, refreshed at login |
| Roles and permissions | Each product, for itself |
| Phone numbers and notification choices | On-call only |
| Teams | Catalog when connected, otherwise each product |

- **A product adds someone at their first login,** or earlier through an invitation or SCIM.
- **When someone leaves,** the login provider blocks new logins and SCIM switches off their account in every product. On-call then warns about shifts that are left empty.
- **Removing a person** replaces their name with “Former colleague” in old timelines, so the history stays readable.

### Identity provider

Polder Hub uses [Rauthy](https://github.com/sebadob/rauthy) for login. It is written in Rust, licensed under Apache 2.0, supports passkeys and runs on Postgres.

- **Rauthy knows people, Hub knows workspaces.** Which company someone belongs to, and who invited them, stays in Polder’s own tables.
- **Products only speak OpenID Connect,** so a company can use Entra ID, Google or Keycloak without Hub.
- **Polder gives every person its own id** and links it to the account at the login provider. Switching providers then changes the link and not the person.
- **Zitadel is the fallback** if the hosted version needs separate login settings per company. It has organizations built in and is licensed under AGPL 3.0.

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
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the workspace |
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
- **The `dedup_key` joins repeats.** A second event with the same key adds to the open alert, and `result` says `merged`.
- **`"action": "resolve"`** with the same key closes the alert.
- **An unknown service still pages someone.** The event goes to the workspace’s default policy instead of being refused.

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
- **Keys count per workspace** from `INC-1` and are never used again.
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

Paging runs as its own small process, apart from incidents, the status page and postmortems. A bug or a slow query there can never hold up a phone call.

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

Catalog knows what you run, who owns it and what depends on it. Most of it is filled by machines, so writing the same thing twice must be harmless.

**Main things:** service, resource, team, dependency, change, source.

| Call | What it does |
| --- | --- |
| `PUT /v1/services/{key}` | Creates or updates a service |
| `GET /v1/services?owner={team}&q={text}` | Finds services |
| `GET /v1/services/{key}/impact?direction=up&depth=3` | Shows what uses it, or with `down` what it needs |
| `PUT /v1/services/{key}/dependencies` | Saves what it depends on |
| `POST /v1/services/{key}/changes` | Records a release, usually from CI |
| `GET /v1/changes?since={time}` | Shows recent changes across all services |
| `PUT /v1/sources/{name}/services` | Syncs everything one source knows, such as AWS or Kubernetes |
| `PUT /v1/teams/{key}` | Creates or updates a team |

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/services/{key}` | Shows one service, its sources and what people declared it depends on |
| `GET /v1/teams` | Lists the teams |
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the workspace |

- **`PUT /v1/services/{key}` holds what people set.** A field that is left out is filled in by a source. `GET /v1/services/{key}` shows what people set in `set_by_hand`, with `null` for what they left out.
- **A sync reports what it could not use,** such as an unknown team, and saves the rest.
- **Permissions:** `services:read` (also for changes), `services:write`, `sources:write`, `changes:write`, `teams:read`, `teams:write`, `people:read`, `people:write`, `accounts:write`.
- **Until approvals exist,** agents cannot change who owns a service, and there is no `set_owner` tool.

### What breaks if this breaks

```http
GET /v1/services/checkout-api/impact?direction=up&depth=2

{
  "service": "checkout-api",
  "items": [
    { "key": "web-shop", "depth": 1, "owner": "storefront", "known_from": "traffic" },
    { "key": "order-service", "depth": 1, "owner": "orders", "known_from": "declared" }
  ]
}
```

- **`known_from` shows how sure we are:** `declared` by a person, or seen in `traffic`.
- **People win from machines.** A sync never overwrites a field that someone set by hand.
- **A sync replaces only its own part.** A service that disappears from AWS is marked `missing` and not deleted.

### MCP tools

| Tool | Question or task |
| --- | --- |
| `find_service` | Which service is this, and who owns it? |
| `what_breaks_if` | What is affected if this service goes down? |
| `recent_changes` | What went live around this time? |
| `register_service` | Add or update a service |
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
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the workspace |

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

**Main things:** space, page, revision, suggestion.

| Call | What it does |
| --- | --- |
| `GET /v1/search?q={text}&space={key}` | Finds passages, with a link to the exact section |
| `GET /v1/pages/{id}` | Reads a page as Markdown |
| `POST /v1/pages` | Creates a page |
| `PATCH /v1/pages/{id}` | Changes part of a page |
| `GET /v1/pages/{id}/revisions` | Shows who changed what |
| `POST /v1/pages/{id}/suggestions` | Proposes a change that someone can accept |
| `GET /v1/spaces/{key}/tree` | Shows how pages are organized |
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

Agents suggest changes to existing pages and don’t edit them directly. A person accepts with one click. Teams can allow direct edits per space.

Added while building:

| Call | What it does |
| --- | --- |
| `GET /v1/spaces` and `GET /v1/spaces/{key}` | Reads the spaces |
| `PUT /v1/spaces/{key}` | Creates or changes a space |
| `GET /v1/pages?space=&kind=&service=&archived=` | Lists pages without their text, newest first |
| `POST /v1/pages/{id}/archive` and `POST /v1/pages/{id}/unarchive` | Hides a page, and brings it back |
| `GET /v1/pages/{id}/revisions/{number}` | Shows one revision with its text |
| `POST /v1/pages/{id}/revisions/{number}/restore` | Makes a new revision from an old one |
| `GET /v1/pages/{id}/suggestions?state=` | Lists the suggestions for a page, newest first |
| `GET /v1/suggestions?state=&space=` and `GET /v1/suggestions/{id}` | Lists the suggestions of all pages, and reads one |
| `POST /v1/suggestions/{id}/accept` and `POST /v1/suggestions/{id}/reject` | Decides on a suggestion |
| `GET /v1/people` and `PUT /v1/people/{key}` | Lists and saves the people in the workspace |

- **A space** has a `key` like that of a service, a `name`, a `description` and `agents_edit_directly`, which is `false` at first. In a `PUT`, what is left out stays as it is.
- **A new page** needs `space` and `title`. It can have `body`, `parent`, `position`, `kind`, `services` and `note`. A page stays in its space.
- **The tree** comes at once, with `children` in order and without archived pages. `position` counts from 0 among the pages with the same parent, and leaving it out means last. A page can be 20 deep. A page that shifts because another one moved gets no new revision.
- **`PATCH` changes `edits`, `title`, `parent`, `position`, `kind` and `services`,** all in one revision with the `note`. `If-Match` is required: without it the answer is 428. A change without a difference makes no revision.
- **An edit** has a `find` that must occur exactly once. Edits apply in order, each on the result of the one before. `edit_does_not_apply` says which edit failed, and then nothing is saved. An empty `find` only works on an empty page. To replace a whole page, send its whole text as `find`.
- **Text is stored as it was sent,** except that line endings become `\n`. Docs never makes or stores HTML. Who shows a page must make its Markdown safe.
- **Archiving** counts as a revision. It is refused with `page_has_children` while there are pages under it. A page comes back as the last one under its old parent, or at the top of the space when that parent is archived.
- **A revision** holds the whole page. `action` is `created`, `changed`, `suggestion_accepted`, `restored`, `archived` or `unarchived`, and `changed` names the fields that differ from the one before. Postgres refuses to change or remove a revision. Restoring takes the title, text, kind and services, and not the place in the tree.
- **A suggestion** has `edits`, a `note` and the `revision` it was written for, which is the current one when it is left out. The edits must fit that revision. `applies` says if they fit the page as it is now.
- **Accepting applies the edits to the current text.** When they no longer fit, the answer is `suggestion_does_not_apply` and the suggestion stays open. A second decision gets `suggestion_already_decided`. The new revision names the suggestion and the person who accepted it.
- **An agent** can create pages and suggest changes. Where `agents_edit_directly` is on, it can also change pages and restore revisions through the API. It can never accept or reject a suggestion, archive a page or change a space. The tool `suggest_edit` always makes a suggestion.
- **A service token** can create pages and suggest changes, and nothing else that changes.
- **Permissions:** `pages:read` (also for search, runbooks, revisions and suggestions), `pages:write` (also for suggestions), `spaces:read`, `spaces:write`, `people:read`, `people:write`, `accounts:write`. The tree needs `pages:read` and `spaces:read`. There are no private spaces: who has `pages:read` can read every page in the workspace.
- **Sizes:** title 200 characters, body 100,000, note 500, 50 edits, 20 services. A request is at most 2 MB.

How search works:

- **A passage is a heading with the text up to the next heading,** read as CommonMark with tables. A `#` in code, a list or a quote does not start one. The passages are replaced in the same transaction as the page.
- **All words must occur in one passage,** together with its headings and the title of the page. `"quotes"`, `OR` and `-word` work. Pages with all words in the title come first. A page gives at most 3 passages.
- **Every answer** has `page`, `title`, `space`, `kind`, `heading`, `anchor`, `excerpt` and `link`. The excerpt is plain text and must be shown as text. The link is a path in the screens of Docs, such as `/pages/pag_01K7#roll-back`. The text before the first heading has no `heading` and no `anchor`.
- **An anchor** is the heading in lowercase without punctuation and with hyphens for spaces. A second one gets `-1`. A page lists its headings with their anchors in `sections`. A link breaks when its heading changes.
- **The text search configuration is `english`,** for every page. It finds `deploying` with `deploy` and skips words such as `the` and `how`, so a question in a sentence still works. Text in another language is found too, because the page and the question are treated alike, but only without help for its word forms. A question with only skipped words finds nothing. The configuration `simple` would treat all languages the same, but then every form and every small word has to match. A choice per space can come later: it only needs the passages to be made again.
- **Words joined by a dot, slash, colon, hyphen or underscore are also found apart,** so `deploy` finds `deploy.sh`.

**Not built yet:** the screens, a rich editor, comments, attachments, private spaces, moving a page to another space, deleting a page for good, suggestions for a title or place, and links with the other products.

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
