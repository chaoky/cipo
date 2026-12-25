//! Comments in TOML that belong to no value, and so would go with the next thing that's removed.

use toml_edit::{Decor, DocumentMut, Item, RawString, Table};

/// What's above a table: comments that an empty line keeps apart from it, and the rest.
pub(crate) fn split_off_loose(decor: &Decor) -> (String, String) {
    let above = decor
        .prefix()
        .and_then(RawString::as_str)
        .unwrap_or_default();
    let end = above.rfind("\n\n").map_or(0, |at| at + 2);
    let (loose, own) = above.split_at(end);
    if loose.contains('#') {
        (loose.into(), own.into())
    } else {
        (String::new(), above.into())
    }
}

/// Puts comments above the first table after this place, or at the end.
pub(crate) fn give_to_next(file: &mut DocumentMut, place: Option<isize>, comments: &str) {
    if comments.is_empty() {
        return;
    }
    let place = place.unwrap_or(isize::MAX);
    let next = positions(file.as_table())
        .into_iter()
        .filter(|at| *at > place)
        .min();
    if let Some(next) = next.and_then(|next| find(file.as_table_mut(), next)) {
        let decor = next.decor_mut();
        let above = decor
            .prefix()
            .and_then(RawString::as_str)
            .unwrap_or_default();
        let above = format!("{comments}{}", above.trim_start_matches('\n'));
        decor.set_prefix(above);
    } else {
        let end = file.trailing().as_str().unwrap_or_default();
        let end = format!("{}{end}", comments.trim_end_matches('\n').to_owned() + "\n");
        file.set_trailing(end);
    }
}

fn positions(table: &Table) -> Vec<isize> {
    let inside = table.iter().flat_map(|(_, item)| match item {
        Item::Table(table) => positions(table),
        Item::ArrayOfTables(tables) => tables.iter().flat_map(positions).collect(),
        _ => vec![],
    });
    // Without a line of its own, nothing can be above it.
    let own = table.position().filter(|_| !table.is_implicit());
    own.into_iter().chain(inside).collect()
}

fn find(table: &mut Table, place: isize) -> Option<&mut Table> {
    if table.position() == Some(place) && !table.is_implicit() {
        return Some(table);
    }
    table.iter_mut().find_map(|(_, item)| match item {
        Item::Table(table) => find(table, place),
        Item::ArrayOfTables(tables) => tables.iter_mut().find_map(|table| find(table, place)),
        _ => None,
    })
}
