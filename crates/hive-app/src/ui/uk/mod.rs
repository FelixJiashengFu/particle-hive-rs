//! Ukrainian Studio messages. English source strings are shared with the existing
//! bilingual views. User-provided names and scientific notation pass through unchanged.

mod part1;
mod part2;

use std::collections::HashMap;
use std::sync::OnceLock;

fn table() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        part1::ENTRIES
            .iter()
            .chain(part2::ENTRIES.iter())
            .copied()
            .collect()
    })
}

pub(super) fn text(source: &str) -> &str {
    table().get(source).copied().unwrap_or(source)
}
