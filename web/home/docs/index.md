# Polder Suite documentation

Polder Suite is a free, open source set of tools for teams that build and run software. You can host it yourself.

> This is a free beta, an early version. On-call decides who must be paged and shows it on screen, but it does not send messages or make calls yet. Do not rely on it for real alerts.

## The products

| Product | What it does |
| --- | --- |
| [Polder Hub](hub.md) | Holds the logins, people and workspaces of the whole installation |
| [On-call](on-call.md) | Receives alerts, knows who is on call, escalates, and guides the team through an incident |
| [Catalog](catalog.md) | Knows your services, servers, databases and more, who owns them and what depends on them |
| [Work](work.md) | Tasks, bugs and sprints |
| [Docs](docs.md) | Pages and runbooks |

Each product works without the others. Every product needs Polder Hub for signing in.

## Where to start

- To use the version we host, read its [limits](limits.md) and then [First steps](first-steps.md).
- To run it yourself, read [Self-hosting](self-hosting.md) and choose [Railway](railway.md), [Docker Compose](docker-compose.md) or [Helm](helm.md).
- When it runs, [First steps](first-steps.md) takes you from an empty installation to a team that can work.
- To connect your own scripts, read [API and tokens](api.md). For AI agents, read [MCP](mcp.md).
