# Docs

Docs holds the pages and runbooks of your team.

## Collections and pages

A workspace has **collections**, and every page is in one of them. Pages can be under other pages. Choose a collection in the menu to see its pages, and use **Manage collections** to make or rename one. The plus next to a page in the menu makes a page under it. Drag a page in the menu to change its order, or onto another page to put it under that one. Without a mouse, use **Move** in the menu of the page.

A page is edited as it is shown, and is stored as Markdown. Every change is kept: the history of a page shows who changed what, and you can restore an earlier version. Pages are archived, not deleted.

## Runbooks

A runbook is a page of the kind runbook that names one or more services. That is how people and agents find what to do when a service breaks.

## Suggestions

Instead of changing a page, someone can suggest a change. Another person accepts or rejects it on the **Suggestions** page. Agents suggest changes this way. An admin can let agents edit directly in a workspace, under Settings, Agent settings.

## Search

Search finds the section of a page that has all your words. Use `"quotes"` for an exact phrase, `OR` for either word and `-word` to leave one out. Word forms are only recognised for English.

## From a script

```
curl "https://polder.acme.example/docs/v1/search?q=card+payments" \
  -H "Authorization: Bearer TOKEN"
```
