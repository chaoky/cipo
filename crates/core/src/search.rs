//! Which nodes a search finds. The window and Claude's `search_nodes` share it.

use crate::Node;

/// Words to find, in any case. All of them have to be there, in any order. Accents count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let text = text.to_lowercase();
        Self {
            words: text.split_whitespace().map(Into::into).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Without words, every node matches.
    pub fn matches(&self, text: &SearchText) -> bool {
        self.words.iter().all(|word| text.0.contains(word))
    }
}

/// Where a query looks: a node's title and its text, which is the summary of an agent. Making it takes longer
/// than looking, so keep it for the next query.
pub struct SearchText(String);

impl SearchText {
    pub fn of(node: &Node) -> Self {
        Self(format!("{}\n{}", node.title, node.body).to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn finds(query: &str) -> bool {
        Query::new(query).matches(&SearchText::of(&Node {
            id: "a".into(),
            kind: Kind::Note,
            title: "Café École".into(),
            dir: None,
            version: 1,
            outdated: false,
            edges: vec![],
            body: "Opens at nine.\nClosed on Sundays".into(),
        }))
    }

    #[test]
    fn finds_every_word_in_any_case_and_order() {
        for query in [
            "café",
            "CAFÉ",
            "école",
            "sundays cafÉ",
            "clos nin",
            " nine ",
        ] {
            assert!(finds(query), "{query}");
        }
        for query in ["cafe", "café monday", "school", "École Opens-at"] {
            assert!(!finds(query), "{query}");
        }
    }

    #[test]
    fn without_words_everything_matches() {
        assert!(finds("") && finds(" \t "));
        assert!(Query::new(" \t ").is_empty());
    }
}
