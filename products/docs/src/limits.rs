//! What an organisation can have in Docs when limits are on.

use polder_core::limits::Limit;

pub(crate) const LIMITS: &[Limit] = &[
    Limit::new("collections", 100, "collections", "collections"),
    Limit::new("pages", 2_000, "pages that are not archived", "pages")
        .only("t.archived_at IS NULL"),
    Limit::new(
        "suggestions",
        50,
        "open suggestions on one page",
        "suggestions",
    )
    .for_each(&["organisation_id", "page"])
    .only("t.state = 'open'"),
    // History is never removed, so this is the only one that also stops changes.
    Limit::new(
        "text",
        500,
        "MB of text, with every older version",
        "revisions",
    )
    .measured_by("(coalesce(sum(t.body_size), 0) / 1000000)"),
    Limit::new(
        "page_changes",
        20_000,
        "changes to pages a day",
        "revisions",
    )
    .only("t.at >= date_trunc('day', now(), 'UTC')")
    .a_day(),
];
