# Catalog

Catalog knows what you run and use, who owns it and what depends on it.

## Items

Everything is an **item** with a key such as `checkout-api`. Its kind is service, server, cluster, database, queue, storage, domain, certificate, vendor or other. It can have an owner team, a description, properties such as `environment: production`, and a lifecycle: planned, live or retired.

## Set it up

1. **Add a team** under Settings, Teams.
2. **Add an item** on the Items page, with a name, a kind and an owner.
3. **Say how items are related:** open one and choose Edit relations.

| Relation | Which item is affected when the other breaks |
| --- | --- |
| needs, runs on, stored in | This item, when the other one breaks |
| part of | The other one: when a part breaks, the whole is affected |

The page of an item then shows **what breaks if this breaks**, also through several steps.

## Changes

The Changes page shows releases and other changes, newest first. Record one on the page of an item, or let your pipeline send it with a [token](api.md) that has `changes:write`:

```
curl -X POST https://polder.acme.example/catalog/v1/services/checkout-api/changes \
  -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{ "title": "Release v213", "version": "v213" }'
```

## Fill it from a source

A script or tool can send everything it knows, as often as you like. The name at the end, here `aws`, names the source. It needs `sources:write`.

```
curl -X PUT https://polder.acme.example/catalog/v1/sources/aws/items \
  -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{ "items": [{
        "key": "orders-db", "kind": "database",
        "properties": { "region": "eu" },
        "relations": [{ "type": "runs_on", "item": "cluster-1" }]
      }] }'
```

- What people set by hand wins over what a source says.
- A sync replaces only the part of that source. An item that disappears from it is marked missing, not deleted.
- The answer names what could not be used, such as unknown teams or items.
