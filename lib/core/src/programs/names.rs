//! An agent's title and its Claude Code session name are one name, whichever side changes it. Each side
//! is compared with the last name both agreed on, to tell which one changed.

/// What has to happen so both sides have the same name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Names {
    Same,
    /// Claude Code gets the node's title.
    ToClaude(String),
    /// The node gets the name that was set in Claude Code, as with `/rename`.
    ToCipo(String),
}

/// `claude` is what the hook was told, if anything. If both sides have changed, the node's title wins.
pub fn agree(title: &str, claude: Option<&str>, agreed: Option<&str>) -> Names {
    let claude = claude.map(str::trim).filter(|name| !name.is_empty());
    match claude {
        Some(name) if name == title => Names::Same,
        Some(name) if agreed == Some(title) => Names::ToCipo(name.into()),
        _ if agreed == Some(title) && claude.is_none() => Names::Same,
        _ => Names::ToClaude(title.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whichever_side_changed_the_name_gives_it_to_the_other() {
        let to_claude = |name: &str| Names::ToClaude(name.into());
        assert_eq!(agree("Pay", Some("Pay"), Some("Old")), Names::Same);
        assert_eq!(
            agree("Pay", Some("Payments"), Some("Pay")),
            Names::ToCipo("Payments".into())
        );
        assert_eq!(
            agree("Pay", Some("Old"), Some("Old")),
            to_claude("Pay"),
            "renamed in Cipó"
        );
        assert_eq!(
            agree("Pay", Some("Both"), Some("Old")),
            to_claude("Pay"),
            "both: Cipó wins"
        );
        assert_eq!(
            agree("Pay", None, None),
            to_claude("Pay"),
            "never agreed yet"
        );
        assert_eq!(agree("Pay", None, Some("Pay")), Names::Same);
        assert_eq!(agree("Pay", Some(" "), Some("Pay")), Names::Same);
    }
}
