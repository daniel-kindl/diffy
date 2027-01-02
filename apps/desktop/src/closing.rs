//! The close of the window. The page says when it holds a finding that is not saved.
//! Then the first close asks the page, which shows the finding and asks the person.

use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// The event that asks the page. It answers with `answer_close`.
const ASKED: &str = "diffy-close-asked";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    /// The page holds a text that a close loses.
    unsaved: bool,
    /// The page was asked and did not answer yet.
    waits: bool,
}

#[derive(Default)]
pub struct Closing(Mutex<Held>);

impl Closing {
    /// Must this close wait for the answer of the page? A page that does not answer, such as
    /// one that hangs, cannot keep the window: the next close goes on.
    fn must_ask(&self) -> bool {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.waits = held.unsaved && !held.waits;
        held.waits
    }

    fn hold(&self, unsaved: bool) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unsaved = unsaved;
    }

    fn answered(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).waits = false;
    }
}

/// The person closes the window.
pub fn requested<R: Runtime>(app: &AppHandle<R>, api: &tauri::CloseRequestApi) {
    // Without the event nobody can answer, so the window closes.
    if app.state::<Closing>().must_ask() && app.emit(ASKED, ()).is_ok() {
        api.prevent_close();
    }
}

/// The page holds a finding that is not saved, or it does not any more.
#[tauri::command]
pub fn hold_close(closing: State<'_, Closing>, unsaved: bool) {
    closing.hold(unsaved);
}

/// The answer of the page to a close.
#[tauri::command]
pub fn answer_close(
    window: tauri::WebviewWindow,
    closing: State<'_, Closing>,
    close: bool,
) -> Result<(), String> {
    closing.answered();
    if close {
        window.destroy().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_without_an_unsaved_finding_closes_at_once() {
        let closing = Closing::default();
        assert!(!closing.must_ask());
        closing.hold(true);
        closing.hold(false);
        assert!(!closing.must_ask());
    }

    #[test]
    fn each_close_asks_while_the_page_answers() {
        let closing = Closing::default();
        closing.hold(true);
        for _ in 0..3 {
            assert!(closing.must_ask());
            closing.answered();
        }
    }

    #[test]
    fn a_page_that_does_not_answer_cannot_keep_the_window() {
        let closing = Closing::default();
        closing.hold(true);
        assert!(closing.must_ask());
        assert!(!closing.must_ask());
    }
}
