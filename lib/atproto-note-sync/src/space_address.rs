//! Which space a project syncs with. A space is named by the account that owns it, its type and a key, and its
//! records by the collection and key after that. Cipó's names are under `io.github.chaoky.cipo`, the reverse of
//! the domain its pages are published at.

use std::fmt;

/// The type of every space that Cipó keeps a project in. Its lexicon is in `lexicons/` at the top of the repo.
pub const NOTES_SPACE_TYPE: &str = "io.github.chaoky.cipo.notes";

/// The collection of the records that are nodes. A record's key is the node's ID.
pub const NODE_RECORD_COLLECTION: &str = "io.github.chaoky.cipo.node";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceAddress {
    /// The DID of the account that owns it: the user's.
    pub authority_did: String,
    pub space_type: String,
    /// One space per project, as the config names it, such as "notes".
    pub space_key: String,
}

impl SpaceAddress {
    pub fn for_project(authority_did: &str, space_key: &str) -> Self {
        Self {
            authority_did: authority_did.into(),
            space_type: NOTES_SPACE_TYPE.into(),
            space_key: space_key.into(),
        }
    }
}

/// As the lexicons' `space-ref` format writes it.
impl fmt::Display for SpaceAddress {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "at:space/{}/{}/{}",
            self.authority_did, self.space_type, self.space_key
        )
    }
}

/// A record key, which a space key is too: 1 to 512 letters, digits and `.-_:~`, but not `.` or `..`.
pub fn is_valid_space_key(key: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || ".-_:~".contains(c);
    (1..=512).contains(&key.len()) && key.chars().all(allowed) && key != "." && key != ".."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_space_is_written_as_the_lexicons_space_ref() {
        let space = SpaceAddress::for_project("did:plc:abc", "notes");
        assert_eq!(
            space.to_string(),
            "at:space/did:plc:abc/io.github.chaoky.cipo.notes/notes"
        );
    }

    #[test]
    fn space_keys_are_record_keys() {
        assert!(is_valid_space_key("bike-shop_2026"));
        assert!(!is_valid_space_key("bike shop"));
        assert!(!is_valid_space_key(".."));
        assert!(!is_valid_space_key(""));
    }
}
