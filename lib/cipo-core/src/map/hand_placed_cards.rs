//! Cards that the user has dragged somewhere on the map themselves. A card that's let go near another one lines
//! up with it, as on Obsidian's Canvas, and no card ever comes to rest over another one. Holding Shift while
//! letting go keeps it out of line, but still off the other cards. Ctrl stays for adding, as on rows of the tree.
//! While a card is dragged, it follows the pointer and lines up as it goes; only where it would land on another
//! card does the map show the free spot beside it where it will come to rest.

use super::layout::{CARD, Card};

/// Kept free around a card, the same as between the rows and columns of the layout.
const SPACE_KEPT_FREE_AROUND_A_CARD: f32 = 20.;
/// How close a card has to be let go to another card's line for it to snap onto that line.
const DISTANCE_THAT_SNAPS_INTO_LINE: f32 = 16.;
/// A card further than this from another one, sideways or up and down, doesn't pull it into line.
const DISTANCE_WITHIN_WHICH_CARDS_PULL_INTO_LINE: f32 = 400.;
/// Places are saved in whole pixels, so a card can end up this much closer than it was put.
const ROUNDING_ALLOWED_IN_SAVED_PLACES: f32 = 1.;

/// How a card that's let go finds its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HowADroppedCardIsPlaced {
    /// It lines up with a card nearby, or sits exactly one row or one column from it.
    LinedUpWithNearbyCards,
    /// Exactly where it was let go. Shift was held.
    ExactlyWhereLetGo,
}

/// The top left corner of a card, in the map's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopLeftCorner {
    pub x: f32,
    pub y: f32,
}

/// Where a card that was let go at `wanted` comes to rest among `other_cards`: lined up with one of them if it's
/// close, and moved to the nearest place where it covers none of them.
pub fn resting_place_of_dropped_card(
    wanted: TopLeftCorner,
    other_cards: &[Card],
    how: HowADroppedCardIsPlaced,
) -> TopLeftCorner {
    let drawn_at = place_of_card_while_it_is_dragged(wanted, other_cards, how);
    nearest_place_covering_no_card(drawn_at, other_cards)
}

/// Where a card is drawn while it's still held: under the pointer, lined up with a card nearby unless Shift is held,
/// and never above or left of the map. Unlike where it comes to rest, it may cover another card for a moment.
pub fn place_of_card_while_it_is_dragged(
    wanted: TopLeftCorner,
    other_cards: &[Card],
    how: HowADroppedCardIsPlaced,
) -> TopLeftCorner {
    let wanted = inside_the_map(wanted);
    match how {
        HowADroppedCardIsPlaced::LinedUpWithNearbyCards => {
            lined_up_with_nearby_cards(wanted, other_cards)
        }
        HowADroppedCardIsPlaced::ExactlyWhereLetGo => wanted,
    }
}

/// The cards that the user has put somewhere themselves, as in `places`, are moved off the laid out cards and off
/// each other, for when the layout has grown under them since. Their saved places stay as they are, so they go
/// back there once there's room again.
pub(crate) fn hand_placed_cards_moved_off_other_cards(
    cards: &mut [Card],
    is_hand_placed: impl Fn(&Card) -> bool,
) {
    let (hand_placed, laid_out): (Vec<usize>, Vec<usize>) =
        (0..cards.len()).partition(|&index| is_hand_placed(&cards[index]));
    let mut settled: Vec<Card> = laid_out.iter().map(|&index| cards[index].clone()).collect();
    for index in hand_placed {
        let card = &mut cards[index];
        let wanted = TopLeftCorner {
            x: card.x,
            y: card.y,
        };
        let rest = nearest_place_covering_no_card(wanted, &settled);
        (card.x, card.y) = (rest.x, rest.y);
        settled.push(card.clone());
    }
}

fn inside_the_map(corner: TopLeftCorner) -> TopLeftCorner {
    TopLeftCorner {
        x: corner.x.max(0.),
        y: corner.y.max(0.),
    }
}

/// Each way on its own: its left side onto the left side of a card above or below, or one column beside it, and
/// its top onto the top of a card beside it, or one row above or below it.
fn lined_up_with_nearby_cards(wanted: TopLeftCorner, other_cards: &[Card]) -> TopLeftCorner {
    let column_step = CARD.width + SPACE_KEPT_FREE_AROUND_A_CARD;
    let row_step = CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD;
    let near_up_or_down = other_cards
        .iter()
        .filter(|card| (card.y - wanted.y).abs() <= DISTANCE_WITHIN_WHICH_CARDS_PULL_INTO_LINE);
    let lines_across =
        near_up_or_down.flat_map(|card| [card.x, card.x - column_step, card.x + column_step]);
    let near_sideways = other_cards
        .iter()
        .filter(|card| (card.x - wanted.x).abs() <= DISTANCE_WITHIN_WHICH_CARDS_PULL_INTO_LINE);
    let lines_down = near_sideways.flat_map(|card| [card.y, card.y - row_step, card.y + row_step]);
    inside_the_map(TopLeftCorner {
        x: nearest_line_that_snaps(wanted.x, lines_across).unwrap_or(wanted.x),
        y: nearest_line_that_snaps(wanted.y, lines_down).unwrap_or(wanted.y),
    })
}

fn nearest_line_that_snaps(wanted: f32, lines: impl Iterator<Item = f32>) -> Option<f32> {
    let close = lines.filter(|line| (line - wanted).abs() <= DISTANCE_THAT_SNAPS_INTO_LINE);
    close.min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
}

/// `wanted` if it's free. Otherwise the nearest of the places just beside the cards it would cover, or near them,
/// that's free. Below every card there's always room.
fn nearest_place_covering_no_card(wanted: TopLeftCorner, other_cards: &[Card]) -> TopLeftCorner {
    if is_free(wanted, other_cards) {
        return wanted;
    }
    let neighbours = other_cards.iter().filter(|card| is_near(wanted, card));
    let beside_neighbours = neighbours.flat_map(|card| places_just_beside(wanted, card));
    let free = beside_neighbours
        .map(inside_the_map)
        .filter(|place| is_free(*place, other_cards));
    let nearest = free.min_by(|a, b| distance(wanted, *a).total_cmp(&distance(wanted, *b)));
    nearest.unwrap_or_else(|| below_every_card(wanted, other_cards))
}

fn is_free(place: TopLeftCorner, other_cards: &[Card]) -> bool {
    !other_cards.iter().any(|card| covers(place, card))
}

/// Closer than the free space kept around a card, both ways.
fn covers(place: TopLeftCorner, card: &Card) -> bool {
    let apart_sideways = (place.x - card.x).abs()
        > CARD.width + SPACE_KEPT_FREE_AROUND_A_CARD - ROUNDING_ALLOWED_IN_SAVED_PLACES;
    let apart_up_or_down = (place.y - card.y).abs()
        > CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD - ROUNDING_ALLOWED_IN_SAVED_PLACES;
    !(apart_sideways || apart_up_or_down)
}

/// Close enough that the room beside it is worth trying: within a few cards.
fn is_near(place: TopLeftCorner, card: &Card) -> bool {
    let cards_away = 3.;
    (place.x - card.x).abs() <= cards_away * (CARD.width + SPACE_KEPT_FREE_AROUND_A_CARD)
        && (place.y - card.y).abs() <= cards_away * (CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD)
}

/// Left of the card, right of it, above it and below it, each time keeping the other way as it was wanted.
fn places_just_beside(wanted: TopLeftCorner, card: &Card) -> [TopLeftCorner; 4] {
    let column_step = CARD.width + SPACE_KEPT_FREE_AROUND_A_CARD;
    let row_step = CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD;
    let at = |x, y| TopLeftCorner { x, y };
    [
        at(card.x - column_step, wanted.y),
        at(card.x + column_step, wanted.y),
        at(wanted.x, card.y - row_step),
        at(wanted.x, card.y + row_step),
    ]
}

fn below_every_card(wanted: TopLeftCorner, other_cards: &[Card]) -> TopLeftCorner {
    let row_step = CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD;
    let lowest_top = other_cards
        .iter()
        .map(|card| card.y)
        .fold(wanted.y, f32::max);
    TopLeftCorner {
        x: wanted.x,
        y: lowest_top + row_step,
    }
}

fn distance(from: TopLeftCorner, to: TopLeftCorner) -> f32 {
    (from.x - to.x).hypot(from.y - to.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card_at(id: &str, x: f32, y: f32) -> Card {
        Card {
            id: id.into(),
            x,
            y,
            leftward: false,
        }
    }

    fn corner(x: f32, y: f32) -> TopLeftCorner {
        TopLeftCorner { x, y }
    }

    fn no_card_covers_another(cards: &[Card]) {
        for (index, first) in cards.iter().enumerate() {
            for second in &cards[index + 1..] {
                let place = corner(first.x, first.y);
                assert!(!covers(place, second), "{} is over {}", first.id, second.id);
            }
        }
    }

    #[test]
    fn a_card_let_go_in_empty_room_stays_exactly_there() {
        let others = [card_at("far", 2000., 2000.)];
        for how in [
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
            HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        ] {
            let rest = resting_place_of_dropped_card(corner(103., 57.), &others, how);
            assert_eq!(rest, corner(103., 57.));
        }
    }

    #[test]
    fn a_card_let_go_close_to_another_ones_line_snaps_onto_it() {
        let others = [card_at("beside", 400., 200.)];
        let near_its_top = corner(100., 210.);
        let rest = resting_place_of_dropped_card(
            near_its_top,
            &others,
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        );
        assert_eq!(rest, corner(100., 200.), "the tops line up");
        let exactly = resting_place_of_dropped_card(
            near_its_top,
            &others,
            HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        );
        assert_eq!(exactly, near_its_top, "Shift keeps it out of line");
    }

    #[test]
    fn a_card_let_go_about_a_row_below_another_sits_exactly_one_row_below_it() {
        let others = [card_at("above", 300., 100.)];
        let row_below = 100. + CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD;
        let rest = resting_place_of_dropped_card(
            corner(308., row_below + 9.),
            &others,
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        );
        assert_eq!(rest, corner(300., row_below));
    }

    #[test]
    fn a_card_far_from_others_is_not_pulled_into_their_line() {
        let others = [card_at("far below", 100., 1500.)];
        let wanted = corner(108., 100.);
        let rest = resting_place_of_dropped_card(
            wanted,
            &others,
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        );
        assert_eq!(rest, wanted);
    }

    #[test]
    fn a_held_card_lines_up_as_it_moves_but_may_cover_another_until_it_is_let_go() {
        let others = [card_at("a", 100., 100.)];
        let close_to_its_line = corner(400., 107.);
        let how = HowADroppedCardIsPlaced::LinedUpWithNearbyCards;
        assert_eq!(
            place_of_card_while_it_is_dragged(close_to_its_line, &others, how),
            corner(400., 100.)
        );
        let over_it = corner(110., 110.);
        let drawn_at = place_of_card_while_it_is_dragged(over_it, &others, how);
        assert_eq!(
            drawn_at,
            corner(100., 100.),
            "lined up onto it, covering it"
        );
        assert_ne!(
            resting_place_of_dropped_card(over_it, &others, how),
            drawn_at
        );
        let exactly = HowADroppedCardIsPlaced::ExactlyWhereLetGo;
        assert_eq!(
            place_of_card_while_it_is_dragged(over_it, &others, exactly),
            over_it
        );
    }

    #[test]
    fn a_card_let_go_over_another_moves_to_the_nearest_free_place() {
        let others = [card_at("under", 300., 300.)];
        for how in [
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
            HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        ] {
            let rest = resting_place_of_dropped_card(corner(330., 290.), &others, how);
            assert!(is_free(rest, &others), "{how:?}: {rest:?}");
            assert_eq!(
                rest.y,
                300. - CARD.height - SPACE_KEPT_FREE_AROUND_A_CARD,
                "{how:?}: up is the shortest way out"
            );
        }
    }

    #[test]
    fn a_card_let_go_in_a_crowd_finds_room_and_covers_nobody() {
        let column_step = CARD.width + SPACE_KEPT_FREE_AROUND_A_CARD;
        let row_step = CARD.height + SPACE_KEPT_FREE_AROUND_A_CARD;
        let crowd: Vec<Card> = (0..5)
            .flat_map(|column| (0..5).map(move |row| (column, row)))
            .map(|(column, row)| {
                let id = format!("{column}-{row}");
                card_at(&id, column as f32 * column_step, row as f32 * row_step)
            })
            .collect();
        let rest = resting_place_of_dropped_card(
            corner(2. * column_step + 10., 2. * row_step + 10.),
            &crowd,
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        );
        assert!(is_free(rest, &crowd), "{rest:?}");
    }

    #[test]
    fn a_card_is_never_put_above_or_left_of_the_map() {
        let others = [card_at("corner", 0., 0.)];
        let rest = resting_place_of_dropped_card(
            corner(-50., -30.),
            &others,
            HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        );
        assert!(rest.x >= 0. && rest.y >= 0., "{rest:?}");
        assert!(is_free(rest, &others), "{rest:?}");
    }

    #[test]
    fn hand_placed_cards_that_the_layout_grew_under_are_moved_off_and_the_layout_stays() {
        let mut cards = vec![
            card_at("laid out", 100., 100.),
            card_at("placed", 110., 105.),
            card_at("also placed", 115., 100.),
        ];
        hand_placed_cards_moved_off_other_cards(&mut cards, |card| card.id.contains("placed"));
        assert_eq!(
            (cards[0].x, cards[0].y),
            (100., 100.),
            "the layout keeps its place"
        );
        no_card_covers_another(&cards);
        let ids: Vec<_> = cards.iter().map(|card| &card.id[..]).collect();
        assert_eq!(
            ids,
            ["laid out", "placed", "also placed"],
            "in the same order"
        );
    }
}
