//! The ports that a node's terminal listens on, such as a dev server's `:5173`. Its card and the bar show them,
//! and a click on one, or `node.open_listening_port` on its card, opens it in the browser.
//!
//! Rex tells which ports are open, with `ObservedActivity::listening_ports`. Nothing here checks that a port
//! speaks HTTP: the browser finds that out.

use crate::{model::Model, programs::ProgramActivity, ui, update::Effect};
use cipo_core::Node;
use rex_client::{ListeningAddress, ListeningPort};
use slint::SharedString;
use std::net::IpAddr;

/// What a card and the bar show: two ports, and how many more the tip lists.
pub(crate) struct ListeningPortsShown {
    pub first: ui::ListeningPortChip,
    pub second: ui::ListeningPortChip,
    pub more: usize,
}

/// The ports of the node's program, as last told. None without Rex, for a program that ended, or in the archive.
pub(crate) fn listening_ports_of<'a>(model: &'a Model, node: &Node) -> &'a [ListeningPort] {
    let shown = model
        .doing(node)
        .is_some_and(|doing| *doing != ProgramActivity::Ended);
    let seen = model.programs.get(&node.id).filter(|_| shown);
    seen.map_or(&[], |seen| &seen.listening_ports)
}

pub(crate) fn listening_ports_shown(ports: &[ListeningPort]) -> ListeningPortsShown {
    let chip = |at: usize| ports.get(at).map(chip).unwrap_or_default();
    ListeningPortsShown {
        first: chip(0),
        second: chip(1),
        more: ports.len().saturating_sub(2),
    }
}

/// For the node's tip: `Listening on :5173 and :24678`.
pub(crate) fn listening_ports_line(ports: &[ListeningPort]) -> String {
    let labels: Vec<_> = ports.iter().map(|port| label(port.number)).collect();
    match labels.as_slice() {
        [] => String::new(),
        [one] => format!("Listening on {one}"),
        [all_but_last @ .., last] => format!("Listening on {} and {last}", all_but_last.join(", ")),
    }
}

/// Opens the port with this number, or without one the first that the browser can reach.
pub(crate) fn open_listening_port(model: &Model, node: &str, number: Option<u16>) -> Vec<Effect> {
    let Some(node) = model.project.get(node) else {
        return vec![];
    };
    let ports = listening_ports_of(model, node);
    let wanted = |port: &&ListeningPort| number.is_none_or(|number| port.number == number);
    let address = ports.iter().filter(wanted).find_map(browser_address);
    address.map(Effect::OpenInBrowser).into_iter().collect()
}

/// Where the browser finds it. A port that listens on every address, or only on this computer's own, is at
/// `localhost`, as a dev server prints it.
pub(crate) fn browser_address(port: &ListeningPort) -> Option<String> {
    let host = match &port.bound_to {
        ListeningAddress::ThisComputerOnly | ListeningAddress::EveryAddress => "localhost".into(),
        ListeningAddress::OneAddress(IpAddr::V4(address)) => address.to_string(),
        ListeningAddress::OneAddress(IpAddr::V6(address)) => format!("[{address}]"),
        ListeningAddress::Unusable => return None,
    };
    Some(format!("http://{host}:{}/", port.number))
}

fn chip(port: &ListeningPort) -> ui::ListeningPortChip {
    let address = browser_address(port);
    ui::ListeningPortChip {
        number: i32::from(port.number),
        label: label(port.number).into(),
        about: about(port, address.as_deref()),
        can_open: address.is_some(),
    }
}

fn label(number: u16) -> String {
    format!(":{number}")
}

/// The chip's tip: which program listens, for whom, and what a click does.
fn about(port: &ListeningPort, address: Option<&str>) -> SharedString {
    let program = port.program_name.as_deref().unwrap_or("A program");
    let reach = match &port.bound_to {
        ListeningAddress::ThisComputerOnly => "from this computer only".into(),
        ListeningAddress::EveryAddress => "from any computer that can reach this one".into(),
        ListeningAddress::OneAddress(address) => format!("at {address}"),
        ListeningAddress::Unusable => "at an address that the browser can't open".into(),
    };
    let first = format!("{program} takes connections {reach}.");
    match address {
        Some(address) => format!("{first}\nClick to open {address} in the browser.").into(),
        None => first.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(number: u16, bound_to: ListeningAddress) -> ListeningPort {
        ListeningPort {
            number,
            bound_to,
            program_name: Some("vite".into()),
        }
    }

    #[test]
    fn the_browser_goes_to_localhost_unless_the_port_is_on_one_address() {
        let on = |bound_to| browser_address(&port(5173, bound_to));
        let local = Some("http://localhost:5173/".to_owned());
        assert_eq!(on(ListeningAddress::ThisComputerOnly), local);
        assert_eq!(on(ListeningAddress::EveryAddress), local);
        let lan = ListeningAddress::OneAddress("192.168.1.9".parse().unwrap());
        assert_eq!(on(lan).as_deref(), Some("http://192.168.1.9:5173/"));
        let v6 = ListeningAddress::OneAddress("fd00::9".parse().unwrap());
        assert_eq!(on(v6).as_deref(), Some("http://[fd00::9]:5173/"));
        assert_eq!(on(ListeningAddress::Unusable), None);
    }

    #[test]
    fn two_ports_show_and_the_rest_are_counted() {
        let ports: Vec<_> = [3000, 5173, 8080, 9229]
            .map(|number| port(number, ListeningAddress::EveryAddress))
            .into();
        let shown = listening_ports_shown(&ports);
        assert_eq!((shown.first.number, shown.second.number), (3000, 5173));
        assert_eq!(shown.more, 2);
        assert!(
            shown
                .first
                .about
                .contains("vite takes connections from any computer")
        );
        assert_eq!(listening_ports_shown(&[]).first.number, 0);
        assert_eq!(
            listening_ports_line(&ports),
            "Listening on :3000, :5173, :8080 and :9229"
        );
        assert_eq!(listening_ports_line(&ports[..1]), "Listening on :3000");
    }
}
