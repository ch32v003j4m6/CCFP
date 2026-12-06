//! The file chooser of the desktop portal (`org.freedesktop.portal.FileChooser`)
//! for one file or folder to open, started in a given folder: GPUI's
//! `prompt_for_paths` has no start folder (`current_folder`).

use std::path::{Path, PathBuf};

use ashpd::WindowIdentifier;
use ashpd::desktop::file_chooser::{FileFilter, OpenFileRequest};
use gpui::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

/// The window the dialog belongs to (it is shown modal over it).
#[derive(Clone, Copy)]
pub struct Parent {
    window: RawWindowHandle,
    display: Option<RawDisplayHandle>,
}

impl Parent {
    pub fn of(window: &Window) -> Option<Self> {
        Some(Parent {
            // `Window::window_handle` (GPUI's own) hides the trait method.
            window: HasWindowHandle::window_handle(window).ok()?.as_raw(),
            display: HasDisplayHandle::display_handle(window)
                .ok()
                .map(|d| d.as_raw()),
        })
    }
}

/// What the portal answered: the chosen path, `None` when cancelled.
pub type Answer = Result<Option<PathBuf>, String>;

/// Opens the dialog; `folder` is where it starts (when it exists).
pub async fn pick(
    parent: Option<Parent>,
    title: &str,
    accept: &str,
    directory: bool,
    folder: Option<&Path>,
) -> Answer {
    let identifier = match parent {
        Some(p) => WindowIdentifier::from_raw_handle(&p.window, p.display.as_ref()).await,
        None => None,
    };
    // Hex files, and all files.
    let hex = FileFilter::new(crate::i18n::t("Hex files (*.hex)"))
        .glob("*.hex")
        .glob("*.HEX");
    let all = FileFilter::new(crate::i18n::t("All files (*.*)")).glob("*");
    let mut request = OpenFileRequest::default()
        .identifier(identifier)
        .modal(true)
        .title(title)
        .accept_label(accept)
        .multiple(false)
        .directory(directory);
    if !directory {
        request = request.filters([hex.clone(), all]).current_filter(hex);
    }
    if let Some(dir) = folder.filter(|d| d.is_dir()) {
        request = request.current_folder(dir).map_err(|e| e.to_string())?;
    }
    let request = request.send().await.map_err(|e| match e {
        ashpd::Error::PortalNotFound(_) => {
            "xdg-desktop-portal with a file chooser backend is not running".to_string()
        }
        e => e.to_string(),
    })?;
    match request.response() {
        Ok(files) => Ok(files
            .uris()
            .iter()
            .filter_map(|uri| url::Url::parse(uri.as_str()).ok())
            .find_map(|url| url.to_file_path().ok())),
        // Cancelled.
        Err(ashpd::Error::Response(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
