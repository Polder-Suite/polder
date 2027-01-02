//! What an organisation can have in Catalog when limits are on.

use polder_core::limits::Limit;

pub(crate) const LIMITS: &[Limit] = &[
    Limit::new("items", 2_000, "items", "items"),
    Limit::new(
        "item_sources",
        10_000,
        "items found by sources, counted for each source",
        "item_sources",
    ),
    Limit::new("relations", 10_000, "relations", "relations"),
    Limit::new("teams", 100, "teams", "teams"),
    Limit::new(
        "change_records",
        50_000,
        "recorded changes of items",
        "changes",
    ),
];
