//! The TCP ports that the programs of a terminal listen on, such as a dev server's, as Rex sees them.
//!
//! Rex answers the terminal method `ports` and sends the terminal event `ports_changed` with the same
//! payload: a `status`, the `ports`, each with the `pid` of its program, and those `processes`. What a program
//! names itself is its own text, so it's cut short and kept to what prints.

use serde_json::Value;
use std::net::IpAddr;

/// The most ports kept for one terminal. A program that opens more is no dev server.
const MOST_PORTS_KEPT_FOR_ONE_TERMINAL: usize = 64;
/// In characters.
const LONGEST_PROGRAM_NAME_KEPT: usize = 40;

/// A port that a program in the terminal listens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListeningPort {
    pub number: u16,
    pub bound_to: ListeningAddress,
    /// Such as `vite` or `node`, when Rex knows the program.
    pub program_name: Option<String>,
}

/// Where a port takes connections from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ListeningAddress {
    /// Only this computer, as `127.0.0.1` or `::1`.
    ThisComputerOnly,
    /// Every address this computer has, as `0.0.0.0` or `::`.
    EveryAddress,
    /// One address of this computer's.
    OneAddress(IpAddr),
    /// One that can't be reached by its address alone, such as a link-local one with its `%zone`.
    Unusable,
}

/// From an answer to `ports`, or the payload of `ports_changed`. Sorted by number, with each number once.
pub(crate) fn read_listening_ports(payload: &Value) -> Vec<ListeningPort> {
    if payload["status"] == "unsupported" {
        return Vec::new();
    }
    let mut ports: Vec<ListeningPort> = items(&payload["ports"])
        .filter_map(|port| read_listening_port(port, &payload["processes"]))
        .collect();
    ports.sort_by(|a, b| (a.number, &a.bound_to).cmp(&(b.number, &b.bound_to)));
    // On two addresses, such as `0.0.0.0` and `::`, it's one port, at the easiest one to reach.
    ports.dedup_by_key(|port| port.number);
    ports.truncate(MOST_PORTS_KEPT_FOR_ONE_TERMINAL);
    ports
}

fn read_listening_port(port: &Value, processes: &Value) -> Option<ListeningPort> {
    if port["protocol"] != "tcp" {
        return None;
    }
    let number = u16::try_from(port["port"].as_u64()?).ok()?;
    if number == 0 {
        return None;
    }
    let bound_to = port["address"]
        .as_str()
        .map_or(ListeningAddress::Unusable, ListeningAddress::read);
    let program_name = port["pid"]
        .as_u64()
        .and_then(|pid| program_name_of_process(processes, pid));
    Some(ListeningPort {
        number,
        bound_to,
        program_name,
    })
}

impl ListeningAddress {
    fn read(address: &str) -> Self {
        // A zone, as in `fe80::1%eth0`, only means something on this computer's own network.
        if address.contains('%') {
            return Self::Unusable;
        }
        let Ok(address) = address.parse::<IpAddr>() else {
            return Self::Unusable;
        };
        let address = address.to_canonical();
        if address.is_loopback() {
            Self::ThisComputerOnly
        } else if address.is_unspecified() {
            Self::EveryAddress
        } else {
            Self::OneAddress(address)
        }
    }
}

/// The last part of the script it runs, or of the program's own path or name, as `vite` for
/// `node_modules/.bin/vite`.
fn program_name_of_process(processes: &Value, pid: u64) -> Option<String> {
    let process = items(processes).find(|process| process["pid"].as_u64() == Some(pid))?;
    let named = ["script", "argv0", "name"]
        .into_iter()
        .filter_map(|field| process[field].as_str())
        .find(|name| !name.trim().is_empty())?;
    let last_part = named
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?;
    let printable: String = last_part
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_PROGRAM_NAME_KEPT)
        .collect();
    (!printable.is_empty()).then_some(printable)
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn port(number: u64, address: &str) -> Value {
        json!({ "port": number, "address": address, "protocol": "tcp", "pid": 41,
            "first_seen_at": "2026-12-21T00:29:43Z" })
    }

    #[test]
    fn a_port_on_two_addresses_is_one_port_at_the_easiest_to_reach() {
        let payload = json!({ "status": "ok", "ports": [
            port(5173, "::"), port(3000, "192.168.1.9"), port(5173, "127.0.0.1"),
        ], "processes": [{ "pid": 41, "argv0": "node", "script": "/app/node_modules/.bin/vite" }] });
        let ports = read_listening_ports(&payload);
        let numbers: Vec<_> = ports.iter().map(|port| port.number).collect();
        assert_eq!(numbers, [3000, 5173]);
        assert_eq!(
            ports[0].bound_to,
            ListeningAddress::OneAddress("192.168.1.9".parse().unwrap())
        );
        assert_eq!(ports[1].bound_to, ListeningAddress::ThisComputerOnly);
        assert_eq!(ports[1].program_name.as_deref(), Some("vite"));
    }

    #[test]
    fn what_is_not_a_tcp_port_of_a_terminal_that_can_tell_is_left_out() {
        let payload = json!({ "status": "partial", "ports": [
            { "port": 5353, "address": "0.0.0.0", "protocol": "udp" },
            { "port": 70000, "address": "0.0.0.0", "protocol": "tcp" },
            { "port": 0, "address": "0.0.0.0", "protocol": "tcp" },
        ]});
        assert_eq!(read_listening_ports(&payload), []);
        let unsupported = json!({ "status": "unsupported", "ports": [port(8000, "::")] });
        assert_eq!(read_listening_ports(&unsupported), []);
    }

    #[test]
    fn addresses_are_read_by_how_they_can_be_reached() {
        let read = ListeningAddress::read;
        assert_eq!(read("::1"), ListeningAddress::ThisComputerOnly);
        assert_eq!(read("::ffff:127.0.0.1"), ListeningAddress::ThisComputerOnly);
        assert_eq!(read("0.0.0.0"), ListeningAddress::EveryAddress);
        assert_eq!(read("fe80::1%eth0"), ListeningAddress::Unusable);
        assert_eq!(read("localhost"), ListeningAddress::Unusable);
    }

    #[test]
    fn a_program_name_is_cut_short_and_kept_to_what_prints() {
        let processes = json!([{ "pid": 7, "name": "evil\u{1b}[31m", "argv0": " " }]);
        assert_eq!(
            program_name_of_process(&processes, 7).as_deref(),
            Some("evil[31m")
        );
        assert_eq!(program_name_of_process(&processes, 8), None);
    }
}
