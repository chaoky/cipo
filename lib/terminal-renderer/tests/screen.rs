//! Feeds the screen what Rex would, made with `ghostty-vt`'s own encoder.

use ghostty_vt::{Terminal, TerminalOptions, snapshot};
use std::{
    sync::mpsc::{Receiver, channel},
    time::Duration,
};
use terminal_renderer::{Event, Frame, TerminalThread};

const NONCE: u64 = 42;

fn snapshot(text: &str) -> Vec<u8> {
    let mut terminal = Terminal::new(TerminalOptions {
        cols: 20,
        rows: 4,
        max_scrollback: 1_000_000,
    })
    .unwrap();
    terminal.vt_write(text.as_bytes());
    snapshot::encode(&terminal).unwrap().to_vec()
}

fn screen() -> (TerminalThread, Receiver<Event>) {
    let (send, receive) = channel();
    let screen = TerminalThread::new("monospace".into(), 16., move |event| {
        let _ = send.send(event);
    });
    assert!(matches!(next(&receive), Event::Cell { .. }));
    (screen, receive)
}

fn next(events: &Receiver<Event>) -> Event {
    events
        .recv_timeout(Duration::from_secs(5))
        .expect("the screen went quiet")
}

/// The first frame that passes the test.
fn frame(events: &Receiver<Event>, test: impl Fn(&Frame) -> bool) -> Frame {
    loop {
        if let Event::Frame(frame) = next(events)
            && test(&frame)
        {
            return frame;
        }
    }
}

fn copied(events: &Receiver<Event>) -> String {
    loop {
        if let Event::Copied(text) = next(events) {
            return text;
        }
    }
}

#[test]
fn shows_a_snapshot_and_then_only_what_changes() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    // In small pieces, as a socket may deliver it.
    for piece in snapshot("one\r\ntwo").chunks(7) {
        screen.data(piece.to_vec());
    }
    let first = frame(&events, |f| f.changed.len() == 4);
    assert_eq!((first.cols, first.rows), (20, 4));
    assert_eq!(
        first.changed[0].1.len() as u32,
        first.width * first.height * 4
    );
    // The second full frame follows the history.
    frame(&events, |f| f.changed.len() == 4);

    screen.data(b"!".to_vec());
    let update = frame(&events, |_| true);
    assert_eq!(
        update.changed.iter().map(|(y, _)| *y).collect::<Vec<_>>(),
        [1]
    );
}

#[test]
fn a_new_stream_replaces_the_old_one() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    let whole = snapshot("old");
    // The connection drops halfway through.
    screen.data(whole[..whole.len() / 2].to_vec());
    screen.start(2, NONCE + 1);
    screen.data(snapshot("new"));
    screen.press(1., 1.);
    screen.press(1., 1.);
    screen.copy();
    assert_eq!(copied(&events), "new");
}

#[test]
fn a_stream_that_cannot_be_read_ends_alone() {
    let (screen, events) = screen();
    let unreadable = || loop {
        if let Event::Unreadable { view, .. } = next(&events) {
            return view;
        }
    };
    screen.start(1, NONCE);
    screen.data(b"this isn't a snapshot, and never will be".repeat(9));
    assert_eq!(unreadable(), 1);

    screen.start(2, NONCE);
    let mut bytes = snapshot("x");
    bytes.extend(format!("\x1b_rex1;{NONCE};nonsense\x1b\\").bytes());
    screen.data(bytes);
    assert_eq!(unreadable(), 2);

    // What still arrives of the old stream says nothing more.
    screen.data(b"late".to_vec());
    screen.start(3, NONCE);
    screen.data(snapshot("new"));
    assert_eq!(frame(&events, |_| true).view, 3);
}

#[test]
fn markers_resize_the_screen() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    let mut bytes = snapshot("x");
    bytes.extend(
        format!("\x1b_rex1;{NONCE};{{\"type\":\"resize\",\"cols\":33,\"rows\":5}}\x1b\\").bytes(),
    );
    screen.data(bytes);
    let resized = frame(&events, |f| f.cols == 33);
    assert_eq!(resized.rows, 5);
}

#[test]
fn scrolls_back_and_down_again() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    let lines: String = (0..50).map(|n| format!("line {n}\r\n")).collect();
    screen.data(snapshot(&lines));
    screen.scroll(-10);
    assert_eq!(frame(&events, |f| f.scrolled > 0).scrolled, 10);
    screen.scroll_to_bottom();
    frame(&events, |f| f.scrolled == 0);
}

#[test]
fn dragging_selects_text() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    screen.data(snapshot("hello world"));
    let first = frame(&events, |_| true);
    let cell = first.width as f64 / 20.;
    screen.press(cell * 0.2, 3.);
    screen.drag(cell * 4.8, 3.);
    screen.copy();
    assert_eq!(copied(&events), "hello");
}

#[test]
fn a_search_selects_matches_newest_first_and_copies_like_a_selection() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    screen.data(snapshot(
        "cargo test\r\nok: 3 passed\r\nFAILED: one\r\nok again",
    ));
    let found = || loop {
        if let Event::Found { total, at } = next(&events) {
            return (total, at);
        }
    };
    screen.find(Some("ok".into()));
    assert_eq!(found(), (2, Some(1)), "the newest first");
    screen.copy();
    assert_eq!(copied(&events), "ok");
    screen.find_next(true);
    assert_eq!(found(), (2, Some(2)));
    screen.find_next(true);
    assert_eq!(found(), (2, Some(1)), "round again");
    screen.find(Some("nothing like it".into()));
    assert_eq!(found(), (0, None));
}

fn found(events: &Receiver<Event>) -> (usize, Option<usize>) {
    loop {
        if let Event::Found { total, at } = next(events) {
            return (total, at);
        }
    }
}

/// Whether a row's image has a pixel of this colour, as the renderer paints behind a match.
fn row_shows(frame: &Frame, row: u16, [r, g, b]: [u8; 3]) -> bool {
    frame
        .changed
        .iter()
        .filter(|(y, _)| *y == row)
        .any(|(_, pixels)| pixels.chunks(4).any(|pixel| pixel[..3] == [r, g, b]))
}

const SELECTED_SEARCH_MATCH: [u8; 3] = [0xff, 0xd8, 0x4a];
const SEARCH_MATCH: [u8; 3] = [0x63, 0x45, 0x23];

#[test]
fn a_search_marks_every_match_and_the_selected_one_stands_out() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    screen.data(snapshot("ok one\r\nnothing\r\nok two"));
    frame(&events, |f| f.changed.len() == 4);
    screen.find(Some("ok".into()));
    assert_eq!(found(&events), (2, Some(1)));
    let marked = frame(&events, |f| row_shows(f, 0, SEARCH_MATCH));
    assert!(
        !row_shows(&marked, 0, SELECTED_SEARCH_MATCH),
        "the older match isn't selected"
    );
    assert!(
        row_shows(&marked, 2, SELECTED_SEARCH_MATCH),
        "the newest match is selected"
    );
    assert!(
        !row_shows(&marked, 2, SEARCH_MATCH),
        "and only marked as the selected one"
    );

    screen.find(None);
    let cleared = frame(&events, |f| f.changed.iter().any(|(y, _)| *y == 0));
    assert!(
        !row_shows(&cleared, 0, SEARCH_MATCH),
        "the marks go with the search"
    );
}

#[test]
fn a_search_counts_matches_that_new_output_adds() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    screen.data(snapshot("ok"));
    screen.find(Some("ok".into()));
    assert_eq!(found(&events), (1, Some(1)));
    screen.data(b"\r\nok again".to_vec());
    assert_eq!(found(&events).0, 2);
}

#[test]
fn a_search_goes_on_in_the_next_terminal_shown_without_selecting() {
    let (screen, events) = screen();
    screen.start(1, NONCE);
    screen.data(snapshot("ok"));
    screen.find(Some("ok".into()));
    assert_eq!(found(&events), (1, Some(1)));

    screen.start(2, NONCE);
    screen.data(snapshot("ok, ok and ok"));
    assert_eq!(found(&events), (3, None), "counted, but none selected");
    frame(&events, |f| f.view == 2 && row_shows(f, 0, SEARCH_MATCH));
    screen.find_next(true);
    assert_eq!(found(&events), (3, Some(1)));

    screen.find(None);
    screen.start(3, NONCE);
    screen.data(snapshot("ok"));
    frame(&events, |f| f.view == 3);
    screen.data(b"!".to_vec());
    frame(&events, |f| f.view == 3 && !f.changed.is_empty());
    while let Ok(event) = events.try_recv() {
        assert!(
            !matches!(event, Event::Found { .. }),
            "a stopped search stays stopped"
        );
    }
}
