//! How the edges table and the kinds of edges look.

use crate::{
    edges,
    edges::Pick,
    model::Model,
    ui,
    ui::EdgeKind,
    ui::EdgeRow,
    ui::NodeInfo,
    ui::Offer,
    view::{Inside, List, NewLink, Table, Titles, info, kind},
};
use cipo_core::{Hue, Link, Look, Node, Pattern, Way, label, layout};

pub(crate) fn kinds(model: &Model) -> Vec<EdgeKind> {
    let kinds = model.kinds();
    let looks = model.project.looks(kinds.iter().copied());
    kinds
        .iter()
        .map(|kind| edge_kind(kind, looks.of(kind)))
        .collect()
}

pub(crate) fn edge_kind(name: &str, look: Look) -> EdgeKind {
    EdgeKind {
        name: name.into(),
        label: label(name).into(),
        pattern: pattern(look.line),
        hue: hue(look.color),
    }
}

pub(crate) fn pattern(pattern: Pattern) -> ui::Pattern {
    match pattern {
        Pattern::Solid => ui::Pattern::Solid,
        Pattern::Dashes => ui::Pattern::Dashes,
        Pattern::DashDot => ui::Pattern::DashDot,
        Pattern::ShortDashes => ui::Pattern::ShortDashes,
        Pattern::LongDashes => ui::Pattern::LongDashes,
        Pattern::DenseDots => ui::Pattern::DenseDots,
        Pattern::DashTwoDots => ui::Pattern::DashTwoDots,
        Pattern::Dots => ui::Pattern::Dots,
    }
}

pub(crate) fn hue(hue: Hue) -> ui::Hue {
    match hue {
        Hue::Rose => ui::Hue::Rose,
        Hue::Lavender => ui::Hue::Lavender,
        Hue::Orange => ui::Hue::Orange,
        Hue::Green => ui::Hue::Green,
        Hue::Yellow => ui::Hue::Yellow,
        Hue::Pink => ui::Hue::Pink,
        Hue::Blue => ui::Hue::Blue,
    }
}

pub(crate) fn table(model: &Model, inside: &Inside, map: &layout::Map) -> Option<Table> {
    let node = model.selected().filter(|_| model.table.open)?;
    let looks = model.project.looks([]);
    let rows = edges::rows(model);
    let rows = rows.iter().filter_map(|link| {
        let kind = edge_kind(&link.kind, looks.of(&link.kind));
        edge_row(model, inside, map, node, link, kind)
    });
    Some(Table {
        rows: rows.collect(),
        link: new_link(model),
    })
}

pub(crate) fn edge_row(
    model: &Model,
    inside: &Inside,
    map: &layout::Map,
    node: &Node,
    link: &Link,
    kind: EdgeKind,
) -> Option<EdgeRow> {
    let from = model.project.node(&link.from)?;
    let to = model.project.node(&link.to);
    let out = from.id == node.id;
    let end = if out { to } else { Some(from) };
    // A card that a collapsed node hides has no line.
    let line = layout::line_of(&model.project, &model.followed, map, link, &node.id);
    let line = line.unwrap_or_default();
    Some(EdgeRow {
        key: edges::key_of(link).into(),
        out,
        tip: format!("{} → {}", from.title, to.map_or(&link.to, |to| &to.title)).into(),
        missing: end.is_none(),
        other: end.map_or_else(
            || NodeInfo {
                title: format!("Missing: {}", link.to).into(),
                ..Default::default()
            },
            |end| info(model, inside, end),
        ),
        line: line.lines.into(),
        arrows: line.arrows.into(),
        kind,
    })
}

pub(crate) fn new_link(model: &Model) -> NewLink {
    let link = &model.table.link;
    let (is_new, look) = edges::look(model);
    let kind = link.picked.as_deref().unwrap_or(&link.kind);
    NewLink {
        out: link.way == Way::Out,
        kind: link.kind.clone(),
        node: link.node.clone(),
        look: edge_kind(kind, look),
        // Text that was only typed can still become any kind.
        is_new: is_new && link.picked.is_some(),
        list: link.list.as_ref().map(|list| {
            let picks = edges::picks(model);
            List {
                field: list.field,
                offers: offers(model, &picks),
                marked: picks
                    .iter()
                    .position(|pick| Some(pick) == list.marked.as_ref()),
                nothing: edges::nothing(model),
            }
        }),
    }
}

pub(crate) fn offers(model: &Model, picks: &[Pick]) -> Vec<Offer> {
    let looks = model.project.looks(model.kinds());
    let titles = Titles::new(model);
    let offer = |pick: &Pick| {
        let offer = Offer {
            key: pick.key().into(),
            ..Default::default()
        };
        match pick {
            Pick::Kind(name) => Offer {
                label: label(name).into(),
                look: edge_kind(name, looks.of(name)),
                has_look: true,
                ..offer
            },
            Pick::Node(id) => {
                let node = model.project.get(id);
                Offer {
                    label: node
                        .map(|node| node.title.as_str().into())
                        .unwrap_or_default(),
                    more: node
                        .map(|node| titles.more(model, node).into())
                        .unwrap_or_default(),
                    node: node.map(|node| kind(node.kind)).unwrap_or_default(),
                    has_node: true,
                    ..offer
                }
            }
            Pick::NewKind(name) => Offer {
                label: format!("Create \"{}\"", label(name)).into(),
                ..offer
            },
            Pick::NewNote(title) => Offer {
                label: format!("Create note \"{title}\"").into(),
                ..offer
            },
        }
    };
    picks.iter().map(offer).collect()
}
