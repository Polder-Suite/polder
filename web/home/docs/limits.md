# Limits

The version we host at app.poldersuite.com is free during the beta. So that it stays usable for everyone, each organisation has limits. They are meant for teams of up to 50 people.

If you host Polder yourself, these limits are off. [Limits on your own server](#limits-on-your-own-server) says how to turn them on.

## What happens at a limit

- **Nothing is removed.** Everything that is there can still be read, changed and deleted. Only making something new is refused, with an error that names the limit. Docs has one exception: when the text is full, pages can no longer be changed either, because every version is kept.
- **Limits for a day** start again at midnight UTC.
- **An open alert keeps working.** Repeats of it and the event that resolves it are always accepted. Only an event that would make a new alert is refused.

An admin sees what the organisation uses in Hub, under **Limits**.

Do you need more? [Open an issue](https://github.com/Polder-Suite/polder/issues) and say what for. Do not put private information there.

## Hub

| What | At most |
| --- | --- |
| People who can log in, with open invitations. Blocked people do not count. | 50 |
| Workspaces, with the archived ones | 20 |

## On-call

| What | At most |
| --- | --- |
| Schedules | 50 |
| Escalation policies | 50 |
| Overrides on one schedule that have not ended | 200 |
| Events a day | 10,000 |
| Events a minute from one token | 300 |
| Incidents | 2,000 |
| Updates on one incident. An update that changes the status is always accepted. | 500 |
| Follow-ups on one incident | 500 |

Events are deleted after 90 days. Alerts and incidents stay.

## Catalog

| What | At most |
| --- | --- |
| Items | 2,000 |
| Items found by sources. An item that two sources find counts twice. | 10,000 |
| Relations | 10,000 |
| Teams | 100 |
| Recorded changes of items, such as deployments | 50,000 |

## Work

| What | At most |
| --- | --- |
| Projects | 50 |
| Items | 20,000 |
| Comments on one item | 500 |
| Cycles in one project | 200 |

## Docs

| What | At most |
| --- | --- |
| Collections | 100 |
| Pages that are not archived | 2,000 |
| Open suggestions on one page | 50 |
| Text, with every older version | 500 MB |
| Changes to pages a day | 20,000 |

## Every product

| What | At most |
| --- | --- |
| People on the list, also those who never log in | 200 |
| Active API tokens | 100 |
| Changes a day | 20,000 |

Signing in, blocking someone and revoking a token always work.

## Requests

At app.poldersuite.com, one IP address can send 300 requests in 10 seconds. After that it gets an error for 10 seconds. Events for On-call are left out of this.

## For scripts

A refused call answers with the code `limit_reached`:

- `409` when something is full. Trying again does not help.
- `429` when waiting helps. `Retry-After` says how many seconds. Sending the call again with the same `Idempotency-Key` is safe.

When there are too many requests from one address, the 429 has no code, but it does have `Retry-After`.

`GET /v1/limits` of each product lists its limits with `most` and `used`. It needs a personal token with the permission `accounts:write`, and is empty without limits.

When an event is over a limit but belongs to an open alert, the answer is `202` with `event_id` set to `null`. The event counts for the alert, and is not kept itself.

## Limits on your own server

Set `BETA_LIMITS=true` to have the same limits, for example when you let anybody make an organisation. It also turns on deleting events after 90 days. See [Settings](settings.md). When you run each product on its own, set it for every product.

Without it, one limit is left: an organisation has at most 500 workspaces.
