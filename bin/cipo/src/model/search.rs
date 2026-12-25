//! The search in the tree and on the map: which nodes match, and which collapsed ones are open to show them.
//! Nothing here touches the window or the files.

use crate::{
    model::Model,
    model::update::{Effect, select, show_selected},
};
use cipo_core::{Collapsed, Graph, Node, Project, Query, SearchText};
use std::{collections::HashSet, mem};

/// Something is typed in the search field.
#[derive(Default)]
pub(crate) struct Search {
    pub text: String,
    query: Query,
    /// The nodes to look in, archived or not.
    texts: Vec<Text>,
    /// The IDs of the nodes with every word that belong to the open tree. Empty while only spaces are typed.
    matches: HashSet<String>,
    /// How many others the archive has.
    in_archive: usize,
    /// These were collapsed, and are again after the search.
    opened: Collapsed,
    /// The user has collapsed these again. What they type next can still open them.
    kept_closed: Collapsed,
    /// The match that was brought into view, but not selected yet. Enter goes there, even if Claude has added
    /// another one before it.
    shown: Option<String>,
    /// The user has made these since they typed the text, so they shouldn't lose sight of them.
    added: HashSet<String>,
    /// The user has selected something since they began, so they stay there.
    has_gone: bool,
    /// Whether that one has to stay in sight. Not once the user collapses what it's in.
    keeps_selected: bool,
}

struct Text {
    node: String,
    is_archived: bool,
    text: SearchText,
}

pub(crate) fn typed(model: &mut Model, text: String) -> Vec<Effect> {
    if text.is_empty() {
        return clear(model);
    }
    let query = Query::new(&text);
    let search = model
        .search
        .get_or_insert_with(|| Search::new(&model.project));
    search.text = text;
    if search.query == query {
        return vec![];
    }
    search.query = query;
    search.kept_closed.clear();
    search.added.clear();
    again(model);
    show_first(model)
}

/// The tree and the map show another kind of edge. The selected node comes into sight there, and stays.
pub(crate) fn follow(model: &mut Model) {
    let has_selected = model.selected.is_some();
    if let Some(search) = &mut model.search {
        search.kept_closed.clear();
        search.has_gone |= has_selected;
        search.keeps_selected = has_selected;
    }
    again(model);
}

/// The tree shows the archive now, or the other nodes again.
pub(crate) fn swapped(model: &mut Model) -> Vec<Effect> {
    let Some(search) = &mut model.search else {
        return vec![];
    };
    // Where the tree was before the search is in the other one.
    search.has_gone = true;
    search.kept_closed.clear();
    again(model);
    show_first(model)
}

/// The nodes have changed.
pub(crate) fn reload(model: &mut Model) {
    if let Some(search) = &mut model.search {
        search.texts = texts(&model.project);
    }
    again(model);
}

/// Works out what matches and what's open.
fn again(model: &mut Model) {
    let Some(mut search) = model.search.take() else {
        return;
    };
    search.find(model.archive);
    let closed = mem::take(&mut model.collapsed).into_iter();
    let closed = closed.chain(mem::take(&mut search.opened));
    let graph = model.tree();
    let (opened, collapsed) = closed.partition(|id| {
        let node = model.project.node(id);
        node.is_some_and(|node| search.opens(model, &graph, node))
    });
    search.opened = opened;
    model.collapsed = collapsed;
    model.search = Some(search);
}

fn texts(project: &Project) -> Vec<Text> {
    let text = |node: &Node| Text {
        node: node.id.clone(),
        is_archived: project.archived(&node.id).is_some(),
        text: SearchText::of(node),
    };
    project.all().map(text).collect()
}

/// Like Enter would, but without selecting it.
fn show_first(model: &mut Model) -> Vec<Effect> {
    let first = next(model, &model.tree(), false, |node| is_match(model, node));
    if let Some(search) = &mut model.search {
        search.shown = first.clone();
    }
    first.map(Effect::ShowMatch).into_iter().collect()
}

/// Selects it on the map, because in Focus each one would start its program.
pub(crate) fn next_match(model: &mut Model, back: bool) -> Vec<Effect> {
    let shown = model.search.as_ref().and_then(Search::shown);
    let shown = shown.filter(|_| !back).map(Into::into);
    let found = shown.or_else(|| next(model, &model.tree(), back, |node| is_match(model, node)));
    let Some(id) = found else { return vec![] };
    model.focus = false;
    let mut effects = select(model, &id);
    // The row that lists what's inside it, whichever one the user selected it with.
    model.selected_row = None;
    effects.push(Effect::ShowMatch(id));
    effects
}

/// Everything is as before the search, unless the user went somewhere.
pub(crate) fn clear(model: &mut Model) -> Vec<Effect> {
    let Some(search) = model.search.take() else {
        return vec![];
    };
    model.collapsed.extend(search.opened);
    if !search.has_gone {
        return vec![Effect::GoBack];
    }
    if search.keeps_selected {
        show_selected(model);
    }
    vec![Effect::StayAt(model.selected.clone())]
}

/// In the order of the tree, from the selected node on and round again.
pub(crate) fn next(
    model: &Model,
    graph: &Graph,
    back: bool,
    test: impl Fn(&Node) -> bool,
) -> Option<String> {
    let mut nodes = graph.in_order();
    if back {
        nodes.reverse();
    }
    let selected = nodes.iter().position(|node| model.is_selected(node));
    let start = selected.map_or(0, |at| at + 1);
    let mut round = nodes.iter().cycle().skip(start).take(nodes.len());
    round.find(|node| test(node)).map(|node| node.id.clone())
}

fn is_match(model: &Model, node: &Node) -> bool {
    let search = model.search.as_ref();
    search.is_some_and(|search| search.matches.contains(&node.id))
}

/// Whether the user looks for something else. The selected node can always be found.
pub(crate) fn is_dim(model: &Model, node: &Node) -> bool {
    let is_on = model.search.as_ref().is_some_and(Search::is_on);
    let is_added = |search: &Search| search.added.contains(&node.id);
    let is_added = model.search.as_ref().is_some_and(is_added);
    is_on && !is_match(model, node) && !model.is_selected(node) && !is_added
}

/// The user has added an edge, and maybe a node with it.
pub(crate) fn added(model: &mut Model, before: &Project) {
    let nodes = model.project.nodes.iter();
    let new = nodes.filter(|node| before.get(&node.id).is_none());
    if let Some(search) = &mut model.search {
        search.added.extend(new.map(|node| node.id.clone()));
    }
}

/// The user has decided about this node, so it stays like that after the search.
pub(crate) fn toggled(model: &mut Model, id: &str) {
    let is_closed = model.collapsed.contains(id);
    let sees_selected = !hides_selected(model);
    if let Some(search) = &mut model.search {
        search.opened.remove(id);
        search.kept_closed.remove(id);
        if is_closed {
            search.kept_closed.insert(id.into());
        }
        search.keeps_selected = search.has_gone && sees_selected;
    }
}

fn hides_selected(model: &Model) -> bool {
    let graph = model.tree();
    let selected = model.selected.as_deref();
    selected.is_some_and(|id| {
        graph.way_to(id, &model.collapsed).is_none()
            && graph.way_to(id, &Collapsed::new()).is_some()
    })
}

impl Search {
    fn new(project: &Project) -> Self {
        Self {
            texts: texts(project),
            ..Default::default()
        }
    }

    fn find(&mut self, in_archive: bool) {
        let texts = self.texts.iter().filter(|_| self.is_on());
        let found = texts.filter(|text| self.query.matches(&text.text));
        let (own, others): (Vec<_>, Vec<_>) =
            found.partition(|text| text.is_archived == in_archive);
        let own = own.into_iter().map(|text| text.node.clone()).collect();
        let others = if in_archive { 0 } else { others.len() };
        (self.matches, self.in_archive) = (own, others);
    }

    fn is_on(&self) -> bool {
        !self.query.is_empty()
    }

    pub(crate) fn finds_nothing(&self) -> bool {
        self.is_on() && self.matches.is_empty() && self.in_archive == 0
    }

    /// How many matches only the archive has, while it isn't open.
    pub(crate) fn in_archive(&self) -> usize {
        self.in_archive
    }

    fn shown(&self) -> Option<&str> {
        let shown = self.shown.as_deref();
        shown.filter(|id| self.matches.contains(*id))
    }

    /// The user has selected something.
    pub(crate) fn go(&mut self) {
        self.shown = None;
        self.has_gone = true;
        self.keeps_selected = true;
    }

    /// Whether a collapsed node has to show what's inside it: a match, or the one that the user went to.
    fn opens(&self, model: &Model, graph: &Graph, node: &Node) -> bool {
        let selected = model.selected.as_deref().filter(|_| self.keeps_selected);
        let is_wanted = |id: &&str| self.matches.contains(*id) || Some(*id) == selected;
        !self.kept_closed.contains(&node.id) && graph.inside(node).iter().any(is_wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::update::{
            Message,
            tests::{loaded, sample},
            update,
        },
        view::view,
    };
    use cipo_core::Kind;

    fn search(model: &mut Model, text: &str) -> Vec<String> {
        shown(update(model, Message::Search(text.into())))
    }

    /// What the effects do with the tree and the map.
    fn shown(effects: Vec<Effect>) -> Vec<String> {
        let shown = effects.into_iter().filter_map(|effect| match effect {
            Effect::ShowMatch(id) => Some(id),
            Effect::GoBack => Some("back".into()),
            Effect::StayAt(id) => Some(format!("stay at {}", id.unwrap_or_default())),
            _ => None,
        });
        shown.collect()
    }

    fn enter(model: &mut Model, back: bool) -> String {
        update(model, Message::NextMatch { back });
        model.selected.clone().unwrap_or_default()
    }

    fn close(model: &mut Model, ids: &[&str]) {
        for id in ids {
            update(model, Message::Toggle(id.to_string()));
        }
    }

    fn closed(model: &Model) -> Vec<&str> {
        let mut closed: Vec<_> = model.collapsed.iter().map(String::as_str).collect();
        closed.sort_unstable();
        closed
    }

    /// The bright rows, by the ID of their node.
    fn bright(model: &Model) -> Vec<String> {
        let shown = view(model);
        let rows = shown.rows.iter().chain(&shown.loose);
        let bright = rows.filter(|row| !row.dim);
        bright.map(|row| row.node.id.to_string()).collect()
    }

    fn change(model: &mut Model, change: impl FnOnce(&mut Vec<Node>)) -> Vec<String> {
        let mut project = sample().project;
        change(&mut project.nodes);
        shown(update(model, Message::Loaded(Ok(loaded(project)))))
    }

    fn call(nodes: &mut [Node], id: &str, title: &str) {
        nodes.iter_mut().find(|n| n.id == id).unwrap().title = title.into();
    }

    #[test]
    fn typing_dims_the_others_and_opens_what_holds_a_match() {
        let mut model = sample();
        close(&mut model, &["pay", "stock"]);
        assert_eq!(search(&mut model, "provider SETUP"), ["card"]);
        assert_eq!(bright(&model), ["card", "mail"], "one says it in its recap");
        assert_eq!(closed(&model), ["stock"]);
        assert_eq!((&model.selected, model.focus), (&None, false));
        let cards = view(&model).map.cards;
        assert_eq!(cards.iter().filter(|card| !card.dim).count(), 2);

        assert_eq!(search(&mut model, "supplier feed"), ["feed"]);
        assert_eq!(closed(&model), ["pay"], "it holds no match any more");
        assert!(search(&mut model, "supplier  feed ").is_empty());
        assert!(!view(&model).no_matches);
        assert!(search(&mut model, "nobody has this").is_empty());
        assert_eq!(closed(&model), ["pay", "stock"]);
        assert!(view(&model).no_matches && bright(&model).is_empty());
        assert_eq!(enter(&mut model, false), "");
    }

    #[test]
    fn spaces_are_no_search() {
        let mut model = sample();
        close(&mut model, &["pay"]);
        assert!(search(&mut model, "  ").is_empty());
        let shown = view(&model);
        assert_eq!((&shown.search[..], shown.no_matches), ("  ", false));
        assert!(shown.rows.iter().all(|row| !row.dim));
        assert_eq!(closed(&model), ["pay"]);
        assert_eq!(enter(&mut model, false), "");
    }

    #[test]
    fn clearing_brings_back_what_was_there() {
        for clear in [Message::ClearSearch, Message::Search(String::new())] {
            let mut model = sample();
            update(&mut model, Message::Select("card".into()));
            close(&mut model, &["pay", "stock"]);
            search(&mut model, "s");
            assert!(closed(&model).is_empty());
            assert_eq!(shown(update(&mut model, clear)), ["back"]);
            assert_eq!(closed(&model), ["pay", "stock"]);
            assert_eq!(model.selected.as_deref(), Some("card"));
            assert!(view(&model).search.is_empty());
        }
    }

    #[test]
    fn what_the_user_went_to_or_toggled_stays() {
        let mut model = sample();
        close(&mut model, &["pay", "stock", "content"]);
        search(&mut model, "s");
        close(&mut model, &["stock"]);
        assert_eq!(closed(&model), ["stock"]);
        change(&mut model, |_| {});
        assert_eq!(closed(&model), ["stock"], "Claude's changes don't open it");
        close(&mut model, &["stock"]);
        search(&mut model, "card provider");
        assert_eq!(enter(&mut model, false), "card");
        search(&mut model, "photo");
        assert!(!model.collapsed.contains("pay"), "it has the selected one");
        let effects = update(&mut model, Message::ClearSearch);
        assert_eq!(shown(effects), ["stay at card"]);
        assert_eq!(closed(&model), ["content"]);
    }

    #[test]
    fn enter_goes_round_and_back() {
        let mut model = sample();
        search(&mut model, "supplier");
        let visit = |model: &mut Model, back| enter(model, back);
        assert_eq!(
            [false, false, false, true, true].map(|back| visit(&mut model, back)),
            ["feed", "codes", "feed", "codes", "feed"]
        );
        update(&mut model, Message::Deselect);
        assert_eq!(enter(&mut model, true), "codes", "the last one");
        search(&mut model, "supplier codes");
        assert_eq!([(); 2].map(|()| enter(&mut model, false)), ["codes"; 2]);
    }

    #[test]
    fn a_node_with_several_rows_is_visited_once() {
        let mut model = sample();
        update(&mut model, Message::Follow("groups".into()));
        search(&mut model, "email receipts");
        assert_eq!(bright(&model), ["mail", "mail"]);
        search(&mut model, "a");
        let count = bright(&model).len() - 1;
        let visited: Vec<_> = (0..count).map(|_| enter(&mut model, false)).collect();
        let once: HashSet<_> = visited.iter().collect();
        assert_eq!(once.len(), count);
        assert_eq!(enter(&mut model, false), visited[0]);
    }

    #[test]
    fn enter_goes_to_the_match_in_view() {
        let mut model = sample();
        update(&mut model, Message::Select("stock".into()));
        // From the selected node on, and not from the top.
        assert_eq!(search(&mut model, "s"), ["feed"]);
        update(&mut model, Message::Select("card".into()));
        assert_eq!(search(&mut model, "supplier"), ["feed"]);
        // Claude gives an earlier one the same word.
        change(&mut model, |nodes| call(nodes, "mail", "Supplier mail"));
        assert_eq!(enter(&mut model, false), "feed");

        // The one in view stops matching.
        assert_eq!(search(&mut model, "supplier co"), ["codes"]);
        change(&mut model, |nodes| {
            call(nodes, "codes", "Codes");
            call(nodes, "voice", "Supplier contact");
        });
        assert_eq!(enter(&mut model, false), "voice");
    }

    #[test]
    fn enter_in_focus_goes_to_the_map() {
        let mut model = sample();
        update(&mut model, Message::Open("mail".into()));
        search(&mut model, "nobody has this");
        enter(&mut model, false);
        assert!(model.focus, "nowhere to go");
        search(&mut model, "dev server");
        assert!(model.focus);
        assert_eq!(enter(&mut model, false), "dev");
        assert!(!model.focus && model.opening.is_none());
    }

    #[test]
    fn changes_by_others_update_the_matches_and_move_nothing() {
        let mut model = sample();
        close(&mut model, &["pay"]);
        search(&mut model, "zebra");
        let moved = change(&mut model, |nodes| call(nodes, "card", "Zebra"));
        assert!(moved.is_empty());
        assert_eq!(bright(&model), ["card"]);
        assert!(closed(&model).is_empty());
        assert_eq!(view(&model).search, "zebra");
        change(&mut model, |nodes| nodes.retain(|node| node.id != "card"));
        assert!(view(&model).no_matches);
        assert_eq!(closed(&model), ["pay"]);
        assert_eq!(enter(&mut model, false), "");
    }

    #[test]
    fn another_kind_opens_its_own_nodes() {
        let mut model = sample();
        close(&mut model, &["pay", "sale"]);
        search(&mut model, "stock sync");
        assert_eq!(closed(&model), ["pay", "sale"]);
        update(&mut model, Message::Follow("groups".into()));
        assert_eq!(closed(&model), ["pay"]);
        update(&mut model, Message::ClearSearch);
        assert_eq!(closed(&model), ["pay", "sale"]);
    }

    #[test]
    fn a_new_node_ends_the_search() {
        let mut model = sample();
        close(&mut model, &["pay"]);
        search(&mut model, "card");
        let (kind, from) = (Kind::Note, None);
        let effects = update(&mut model, Message::Create { kind, from });
        assert!(matches!(effects[..], [Effect::GoBack, Effect::Apply(_)]));
        assert!(model.search.is_none());
        assert_eq!(closed(&model), ["pay"]);
    }

    #[test]
    fn the_selected_node_is_never_dim() {
        let mut model = sample();
        update(&mut model, Message::Select("plan".into()));
        search(&mut model, "supplier codes");
        assert_eq!(bright(&model), ["plan", "codes"]);
    }

    #[test]
    fn collapsing_what_holds_the_selected_node_stays() {
        let mut model = sample();
        close(&mut model, &["pay"]);
        search(&mut model, "card provider");
        assert_eq!(enter(&mut model, false), "card");
        close(&mut model, &["pay"]);
        update(&mut model, Message::ClearSearch);
        assert_eq!(closed(&model), ["pay"]);

        // Also when a later match opens it for a while.
        search(&mut model, "card provider");
        enter(&mut model, false);
        close(&mut model, &["pay"]);
        search(&mut model, "cart totals");
        assert!(closed(&model).is_empty());
        search(&mut model, "supplier");
        assert_eq!(closed(&model), ["pay"]);
        update(&mut model, Message::ClearSearch);
        assert_eq!(closed(&model), ["pay"]);
    }

    #[test]
    fn another_kind_keeps_the_selected_node_in_sight() {
        for text in ["", "email", "nobody has this"] {
            let mut model = sample();
            update(&mut model, Message::Follow("groups".into()));
            close(&mut model, &["sale", "money"]);
            update(&mut model, Message::Follow("branches".into()));
            update(&mut model, Message::Select("mail".into()));
            search(&mut model, text);
            update(&mut model, Message::Follow("groups".into()));
            update(&mut model, Message::ClearSearch);
            let rows = view(&model).rows;
            assert!(rows.iter().any(|row| row.selected), "{text}");
        }
    }
}
