//! The offer of the map above, in a small window, for a start without a terminal such as from a desktop
//! launcher. Otherwise the message would go to a terminal nobody sees, and clicking the icon would seem
//! to do nothing.

use crate::parent_map_offer::{ParentMapOffer, ParentMapOfferAnswer};
use anyhow::Result;
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc};

/// Shows the window and returns once it's answered or closed. Closing it opens nothing.
pub fn ask_parent_map_offer_in_window(offer: &ParentMapOffer) -> Result<ParentMapOfferAnswer> {
    let (window, answer) = parent_map_offer_window(offer)?;
    window.run()?;
    Ok(answer.get())
}

/// The window, and where its answer lands. Separate from running it, for tests.
fn parent_map_offer_window(
    offer: &ParentMapOffer,
) -> Result<(
    cipo_ui::ParentMapOfferWindow,
    Rc<Cell<ParentMapOfferAnswer>>,
)> {
    let window = cipo_ui::ParentMapOfferWindow::new()?;
    window.set_folder_without_map(offer.folder_without_map.display().to_string().into());
    window.set_folder_with_map_above(offer.folder_with_map_above.display().to_string().into());
    let answer = Rc::new(Cell::new(ParentMapOfferAnswer::OpenNothing));
    let answer_with = |chosen: ParentMapOfferAnswer| {
        let (answer, window) = (answer.clone(), window.as_weak());
        move || {
            answer.set(chosen);
            if let Some(window) = window.upgrade() {
                let _ = window.hide();
            }
        }
    };
    window.on_open_map_above(answer_with(ParentMapOfferAnswer::OpenMapAbove));
    window.on_start_new_map_in_folder_without_map(answer_with(
        ParentMapOfferAnswer::StartNewMapInFolderWithoutMap,
    ));
    window.on_open_nothing(answer_with(ParentMapOfferAnswer::OpenNothing));
    Ok((window, answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer() -> ParentMapOffer {
        ParentMapOffer {
            folder_without_map: "/home/leo/shop/api".into(),
            folder_with_map_above: "/home/leo/shop".into(),
        }
    }

    #[test]
    fn each_button_gives_its_answer_and_closing_gives_nothing() {
        i_slint_backend_testing::init_no_event_loop();
        let (window, answer) = parent_map_offer_window(&offer()).unwrap();
        assert_eq!(window.get_folder_with_map_above(), "/home/leo/shop");
        assert_eq!(window.get_folder_without_map(), "/home/leo/shop/api");
        assert_eq!(
            answer.get(),
            ParentMapOfferAnswer::OpenNothing,
            "closed unanswered"
        );

        window.invoke_open_map_above();
        assert_eq!(answer.get(), ParentMapOfferAnswer::OpenMapAbove);
        window.invoke_start_new_map_in_folder_without_map();
        assert_eq!(
            answer.get(),
            ParentMapOfferAnswer::StartNewMapInFolderWithoutMap
        );
        window.invoke_open_nothing();
        assert_eq!(answer.get(), ParentMapOfferAnswer::OpenNothing);
    }
}
