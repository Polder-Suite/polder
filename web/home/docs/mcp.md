# MCP for agents

On-call, Catalog, Work and Docs each have an MCP server, so that AI agents can help. An agent acts for a person: it never does more than that person may. Within the permissions of its token it can do what that person can, so choose them with care.

## Connect

1. In the product, make a [token](api.md#tokens) for **an agent that acts for me**.
2. Add the server to your MCP client. It uses streamable HTTP, at `/mcp` of the product, with the header `Authorization: Bearer TOKEN`.

For example with Claude Code:

```
claude mcp add --transport http polder-on-call https://polder.acme.example/on-call/mcp \
  --header "Authorization: Bearer TOKEN"
```

## Tools

| Product | Tools |
| --- | --- |
| On-call | `who_is_on_call`, `list_open`, `get_details`, `acknowledge_alert`, `declare_incident`, `post_update`, `add_follow_up` |
| Catalog | `find_service`, `find_item`, `what_breaks_if`, `recent_changes`, `register_service`, `register_item` |
| Work | `find_work`, `get_work`, `what_is_next`, `create_work`, `update_work` |
| Docs | `search_docs`, `read_page`, `find_runbook`, `write_page`, `suggest_edit`, `list_collections` |

Each also has `list_workspaces`.
