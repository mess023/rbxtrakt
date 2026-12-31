//! The Queue's own window.
//!
//! The Queue panel can be detached from the main window into this one. It
//! loads the same bundle at `index.html#queue`, as the Log window does. The
//! queue itself stays with the main window: the two pages talk through what
//! they share as one origin, and this module only opens, closes and pins the
//! window, and tells the main one when the user closes it. Its place and size
//! are kept as the main window's are (`window_geometry` in `lib.rs`).

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_window_state::AppHandleExt;

use crate::error::{AppError, AppResult, ErrorKind};

pub const WINDOW: &str = "queue";

/// Sent to the main window when this one closes, which takes the Queue back.
const CLOSED: &str = "queue-window:closed";

/// Wide enough for a list with a good number of the track list's columns.
const WIDTH: f64 = 1000.0;
const HEIGHT: f64 = 600.0;

/// Opens the window, or brings the open one to the front.
#[tauri::command]
// `async` for the same reason `open_preferences` is: on Windows a
// synchronous command blocks the thread WebView2 needs to finish the window.
#[allow(clippy::needless_pass_by_value)]
pub async fn open_queue_window(app: AppHandle) -> AppResult<()> {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    // The hash from an initialization script rather than the URL, for the
    // reason `sync_window.rs` gives; top frame only (see `report.rs`).
    let builder = WebviewWindowBuilder::new(&app, WINDOW, WebviewUrl::App("index.html".into()))
        .initialization_script("if (window === window.top && !location.hash) location.hash = '#queue';")
        // Tauri's own drop handler swallows the page's drags on Windows, and
        // tracks are dragged into, within and out of this window.
        .disable_drag_drop_handler()
        .title("Queue");
    // The main window's store, or the two pages do not share their storage.
    #[cfg(target_os = "macos")]
    let builder = match crate::test_port::data_store() {
        Some(store) => builder.data_store_identifier(store),
        None => builder,
    };
    let builder = match crate::browser_args() {
        Some(args) => builder.additional_browser_args(&args),
        None => builder,
    };
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    let window = builder
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(360.0, 240.0)
        .visible(false)
        .resizable(true)
        .accept_first_mouse(true)
        .build()
        .map_err(|e| AppError::new(ErrorKind::Internal, format!("the Queue window could not open: {e}")))?;
    let _ = window.hide_menu();
    // A close request is the user's, or `close_queue_window`'s: a quitting
    // app takes the window down without one (`close_with_app`).
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::CloseRequested { .. }) {
            let _ = app.emit_to(crate::MAIN_WINDOW, CLOSED, ());
        }
    });
    Ok(())
}

/// Closes the window, which the main one hears of as of any other close.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub async fn close_queue_window<R: Runtime>(app: AppHandle<R>) -> AppResult<()> {
    app.get_webview_window(WINDOW).map_or(Ok(()), |window| window.close()).map_err(refused)
}

/// Keeps the window above every other one, or no longer.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub async fn pin_queue_window<R: Runtime>(app: AppHandle<R>, on: bool) -> AppResult<()> {
    app.get_webview_window(WINDOW).map_or(Ok(()), |window| window.set_always_on_top(on)).map_err(refused)
}

/// Brings the main window to the front: it asks something this one started.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub async fn focus_main_window<R: Runtime>(app: AppHandle<R>) -> AppResult<()> {
    let main = app.get_webview_window(crate::MAIN_WINDOW)
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "The main window is closed."))?;
    main.unminimize().and_then(|()| main.set_focus()).map_err(refused)
}

#[allow(clippy::needless_pass_by_value, reason = "handed to map_err")]
fn refused(error: tauri::Error) -> AppError {
    AppError::internal(error.to_string())
}

/// Takes the window down with the main one, which quits the app. Not a close:
/// that would put the Queue back in the main window for the next start.
pub fn close_with_app<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(WINDOW) else { return };
    // The window-state plugin notes whether a window is maximized on a close
    // request or a save, and this window gets no close request.
    if let Err(e) = app.save_window_state(crate::WINDOW_STATE) {
        tracing::warn!(error = %e, "could not save the Queue window's geometry");
    }
    let _ = window.destroy();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use tauri::async_runtime::block_on;

    use super::*;

    /// A window no capability names cannot listen, close or be dragged.
    #[test]
    fn the_capability_covers_the_window() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert!(capability["windows"].as_array().unwrap().iter().any(|label| label == WINDOW));
    }

    #[test]
    fn closing_and_pinning_a_window_that_is_gone_does_nothing() {
        let app = tauri::test::mock_app();
        block_on(close_queue_window(app.handle().clone())).unwrap();
        block_on(pin_queue_window(app.handle().clone(), true)).unwrap();
        close_with_app(app.handle());
    }

    #[test]
    fn the_main_window_is_brought_to_the_front_only_while_there_is_one() {
        let app = tauri::test::mock_app();
        let refused = block_on(focus_main_window(app.handle().clone())).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::NotFound);
        WebviewWindowBuilder::new(&app, crate::MAIN_WINDOW, WebviewUrl::App("index.html".into())).build().unwrap();
        block_on(focus_main_window(app.handle().clone())).unwrap();
    }
}
