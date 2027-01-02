# Work

Work keeps tasks, bugs and stories in projects, with a board, a backlog and cycles (sprints).

## Projects

Make a project from the menu with **New project**. Its key is 2 to 10 capitals and digits, such as `PAY`, and never changes. Items count from 1 in each project, such as `PAY-1`.

Each project names its own statuses under **Project settings**. Every status belongs to one of three groups: to do, doing or done. A new project has To do, In progress, In review and Done.

## Items

An item is a task, bug or story with a priority (urgent, high, medium or low), an assignee, a description, comments and a history. It can name services by their key.

## Board and backlog

The **Board** shows the items per status. Drag a card to change its status or its place, and filter by person, type or priority. The **Backlog** lists the items that are not in a cycle.

## Cycles

Plan a cycle with a start and end date and a goal, and start it. A project has at most one active cycle. When you complete it, choose whether unfinished items go to another cycle or back to the backlog. While a cycle is active, the board shows that cycle.

## From a script

```
curl -X POST https://polder.acme.example/work/v1/items \
  -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{ "project": "PAY", "type": "bug", "title": "Currency code is ignored", "priority": "high" }'
```
