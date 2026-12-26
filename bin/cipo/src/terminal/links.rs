//! Opening a link from the terminal. Only web links open, and a link whose text names another site than
//! the one it goes to is asked about first, because that's how a page or a program can mislead.

use terminal_renderer::Link;

/// What to do with a link that was chosen.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    Open(String),
    /// Its text names this site, and it goes to another one.
    Ask {
        named: String,
        goes: String,
    },
    Refused(String),
}

pub(crate) fn opening(link: &Link) -> Opening {
    let Some(goes) = host(&link.url) else {
        return Opening::Refused("Only http and https links open.".into());
    };
    let named = named_host(&link.text);
    match named {
        Some(named) if !is_same_site(&named, &goes) => Opening::Ask { named, goes },
        _ => Opening::Open(link.url.clone()),
    }
}

/// The site of a web address, in lower case.
fn host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next()?.to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// For the list: where a link goes.
pub(crate) fn site(url: &str) -> String {
    host(url).unwrap_or_else(|| url.split(':').next().unwrap_or_default().to_owned())
}

/// A site that the text names, as an address or as a bare name like `docs.rs`.
fn named_host(text: &str) -> Option<String> {
    let text = text.trim();
    host(text).or_else(|| {
        let word = text.split('/').next()?.to_lowercase();
        let is_name = word.contains('.') && !word.contains(char::is_whitespace);
        let is_name = is_name
            && word
                .rsplit('.')
                .next()
                .is_some_and(|end| end.len() >= 2 && end.chars().all(char::is_alphabetic));
        is_name.then_some(word)
    })
}

/// `www.` and subdomains of the same name don't count as another site.
fn is_same_site(named: &str, goes: &str) -> bool {
    let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_owned();
    let (named, goes) = (bare(named), bare(goes));
    goes == named || goes.ends_with(&format!(".{named}"))
}

/// Hands it to the desktop. Nothing waits for it.
pub(crate) fn open(url: &str) -> std::io::Result<()> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str, text: &str) -> Link {
        Link {
            url: url.into(),
            text: text.into(),
        }
    }

    #[test]
    fn a_link_opens_unless_its_text_names_another_site() {
        let open = |url: &str| Opening::Open(url.into());
        assert_eq!(
            opening(&link("https://x.org/a", "https://x.org/a")),
            open("https://x.org/a")
        );
        assert_eq!(
            opening(&link("https://docs.rs/x", "the docs")),
            open("https://docs.rs/x")
        );
        assert_eq!(
            opening(&link("https://www.docs.rs/x", "docs.rs")),
            open("https://www.docs.rs/x")
        );
        assert_eq!(
            opening(&link("https://evil.example/x", "docs.rs")),
            Opening::Ask {
                named: "docs.rs".into(),
                goes: "evil.example".into()
            }
        );
        let sneaky = link("https://docs.rs@evil.example/", "https://docs.rs");
        assert!(matches!(opening(&sneaky), Opening::Ask { .. }));
        assert!(matches!(
            opening(&link("file:///etc/passwd", "notes")),
            Opening::Refused(_)
        ));
    }
}
