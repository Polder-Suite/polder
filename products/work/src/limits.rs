//! What an organisation can have in Work when limits are on.

use polder_core::limits::Limit;

pub(crate) const LIMITS: &[Limit] = &[
    Limit::new("projects", 50, "projects", "projects"),
    Limit::new("items", 20_000, "items", "items"),
    Limit::new("comments", 500, "comments on one item", "comments").for_each(&[
        "organisation_id",
        "project",
        "number",
    ]),
    Limit::new("cycles", 200, "cycles in one project", "cycles")
        .for_each(&["organisation_id", "project"]),
];
