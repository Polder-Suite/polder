//! Ids for things that have no readable key, such as `alr_01K7...`.

/// The id sorts by creation time, to the millisecond.
pub fn new(prefix: &str) -> String {
    format!("{prefix}_{}", ulid::Ulid::new())
}
