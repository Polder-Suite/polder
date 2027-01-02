# On-call

On-call takes alerts from your monitoring tools, decides who must be paged, and gives the team one timeline when something is serious.

> On-call does not send push messages, texts or calls yet. Pages are queued and shown on screen only. Keep what you use now for real alerts.

## Set it up

1. **Invite the people** who take turns, in Hub. They appear in On-call after their first sign-in.
2. **Make a schedule** under Schedules: who takes turns, how many days a shift lasts, at what time it is handed over and in which time zone. The time of the handoff stays the same when the clock changes.
3. **Make an escalation policy** under Settings, Escalation: who is paged first, who after how many minutes, and for which services. A step can name a person or a schedule. One policy per workspace can be the default for all other services.
4. **Send a test alert** from the Alerts page.

To let someone else take some hours, add an **override** on the page of a schedule.

## Alerts

An alert is `triggered`, then `acknowledged`, then `resolved`. Acknowledging stops the escalation. **Page the next person now** skips the wait. A step that reaches nobody passes on right away. A running alert keeps the policy it started with.

## Connect a monitoring tool

Make a [token](api.md) for a service with the permission `events:write`, and send events to On-call:

```
curl -X POST https://polder.acme.example/on-call/v1/events \
  -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{
    "action": "trigger",
    "service": "checkout-api",
    "dedup_key": "checkout-error-rate",
    "severity": 1,
    "title": "Payment error rate above 5%",
    "details": { "value": "12.4%" },
    "links": ["https://grafana.acme.example/d/checkout"]
  }'
```

| Field | Meaning |
| --- | --- |
| `action` | `trigger` or `resolve` |
| `service` | The key of the service. It picks the escalation policy. |
| `dedup_key` | Events with the same key join one open alert. A `resolve` needs it. |
| `severity` | 1 (most serious) to 4. Without one it is 3. |
| `title`, `details`, `links` | What people see |

The answer is `202` once the alert is stored. If it has a `warning`, no policy covers the service and nobody is paged. A `429` means that a [limit](limits.md) is reached and the alert is not stored: send it again after the seconds in `Retry-After`.

## Incidents

Declare an incident from an alert or from nothing. It has a lead, an investigator and someone for communication, and a status: investigating, fixing, monitoring, resolved. Every change of status comes with a written update. Timeline entries are never changed or removed; a correction is a new entry.

Add **follow-ups** for what to fix later. A **postmortem draft** is made from the timeline.

There is no status page yet, so updates marked public are stored and shown, but not published.

## Who is on call

The menu shows who is on call now. Scripts can ask:

```
curl "https://polder.acme.example/on-call/v1/on-call?service=checkout-api" \
  -H "Authorization: Bearer TOKEN"
```
