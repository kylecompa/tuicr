//! Inline images in the PR overview.
//!
//! Nothing here runs until the overview opens. Then two things happen, in
//! this order:
//! - The terminal query (`ratatui_image::picker::Picker::from_query_stdio`)
//!   for the graphics protocol and font size. It writes to stdout and reads
//!   stdin, so it cannot run inside a key handler that the event loop is
//!   reading for; `open_pr_overview` sets `probe_pending` and the main loop
//!   calls `probe_image_picker` between events.
//! - Only if that query found a way to draw images, a worker thread that
//!   asks the forge for fetchable image URLs
//!   (`ForgeBackend::get_pull_request_image_urls`), pairs them in order with
//!   the markdown images, downloads and decodes each one, and sends the
//!   results to `poll_overview_image_events`.
//!
//! Signed URLs expire within minutes, so they are used at once and never
//! stored. Decoded images are kept in memory for the session only, keyed by
//! the markdown URL, and re-encoded for the terminal per drawn size.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use image::DynamicImage;
use ratatui::layout::Size;
use ratatui_image::Resize;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;

use super::*;
use crate::forge::traits::PrSessionKey;
use crate::ui::markdown::{MediaKind, extract_media};

/// Largest image download accepted.
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Per-request time limit for an image download.
const IMAGE_TIMEOUT: Duration = Duration::from_secs(15);

/// Config `image_protocol`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageProtocolSetting {
    /// Query the terminal; without a graphics protocol, keep placeholders.
    #[default]
    Auto,
    Kitty,
    Iterm2,
    Sixel,
    /// Unicode half blocks: works everywhere, coarse.
    Halfblocks,
    /// Never fetch or draw images.
    None,
}

impl ImageProtocolSetting {
    pub fn from_config(value: Option<&str>) -> Self {
        match value {
            Some("kitty") => Self::Kitty,
            Some("iterm2") => Self::Iterm2,
            Some("sixel") => Self::Sixel,
            Some("halfblocks") => Self::Halfblocks,
            Some("none") => Self::None,
            _ => Self::Auto,
        }
    }
}

/// Image state of the PR overview.
#[derive(Default)]
pub(crate) struct OverviewImages {
    /// The main loop must run `probe_image_picker` before the next event.
    pub(crate) probe_pending: bool,
    probed: bool,
    picker: Option<Picker>,
    /// PR whose images were requested; a new head requests again.
    requested: Option<PrSessionKey>,
    rx: Option<Receiver<ImageEvent>>,
    /// Decoded images by markdown URL.
    loaded: HashMap<String, DynamicImage>,
    /// Terminal-encoded images by markdown URL and cell size.
    protocols: HashMap<(String, u16, u16), Protocol>,
}

enum ImageEvent {
    Loaded {
        key: PrSessionKey,
        media_url: String,
        image: DynamicImage,
    },
    Failed {
        key: PrSessionKey,
        error: String,
    },
}

impl App {
    /// Start the terminal query and the image downloads for the open PR,
    /// once per PR head. A no-op when images are off or output goes to
    /// stdout (the query would write into the piped output).
    pub(crate) fn request_overview_images(&mut self) {
        if self.image_protocol == ImageProtocolSetting::None || self.output_to_stdout {
            return;
        }
        // Fetch only once the terminal query says images can be drawn;
        // `probe_image_picker` calls back here.
        if !self.overview_images.probed {
            self.overview_images.probe_pending = true;
            return;
        }
        if self.overview_images.picker.is_none() {
            return;
        }
        let DiffSource::PullRequest(pr) = &self.diff_source else {
            return;
        };
        let key = pr.key.clone();
        if self.overview_images.requested.as_ref() == Some(&key) {
            return;
        }
        let Some(info) = self.pr_info.as_ref() else {
            return;
        };
        let description = image_urls(&info.details.body);
        let comments: Vec<Vec<String>> = info
            .issue_comments
            .iter()
            .map(|c| image_urls(&c.body))
            .collect();
        self.overview_images.requested = Some(key.clone());
        if description.is_empty() && comments.iter().all(Vec::is_empty) {
            return;
        }

        let local_checkout = self
            .forge_backend
            .as_deref()
            .and_then(|backend| backend.local_checkout_path());
        let show_pr_checks = self.show_pr_checks;
        let show_pr_comments = self.show_pr_comments;
        let (tx, rx) = channel();
        self.overview_images.rx = Some(rx);
        std::thread::spawn(move || {
            let backend = create_forge_backend(
                &key.repository,
                local_checkout,
                show_pr_checks,
                show_pr_comments,
            );
            let urls = match backend.get_pull_request_image_urls(&key.repository, key.number) {
                Ok(urls) => urls,
                Err(e) => {
                    let _ = tx.send(ImageEvent::Failed {
                        key,
                        error: e.to_string(),
                    });
                    return;
                }
            };
            let mut pairs: Vec<(String, String)> =
                description.into_iter().zip(urls.description).collect();
            for (media, fetch) in comments.into_iter().zip(urls.comments) {
                pairs.extend(media.into_iter().zip(fetch));
            }
            for (media_url, fetch_url) in pairs {
                let event = match download_image(&fetch_url) {
                    Ok(image) => ImageEvent::Loaded {
                        key: key.clone(),
                        media_url,
                        image,
                    },
                    Err(error) => ImageEvent::Failed {
                        key: key.clone(),
                        error,
                    },
                };
                if tx.send(event).is_err() {
                    return;
                }
            }
        });
    }

    /// Run the pending terminal query. Called by the main loop between
    /// events, never from a key handler.
    pub fn probe_image_picker(&mut self) {
        self.overview_images.probe_pending = false;
        self.overview_images.probed = true;
        let query = || Picker::from_query_stdio().ok();
        let forced = |protocol: ProtocolType| {
            let mut picker = query().unwrap_or_else(Picker::halfblocks);
            picker.set_protocol_type(protocol);
            Some(picker)
        };
        self.overview_images.picker = match self.image_protocol {
            ImageProtocolSetting::None => None,
            ImageProtocolSetting::Halfblocks => Some(Picker::halfblocks()),
            ImageProtocolSetting::Kitty => forced(ProtocolType::Kitty),
            ImageProtocolSetting::Iterm2 => forced(ProtocolType::Iterm2),
            ImageProtocolSetting::Sixel => forced(ProtocolType::Sixel),
            // Without a real graphics protocol, placeholders read better
            // than half-block pixel art.
            ImageProtocolSetting::Auto => {
                query().filter(|p| p.protocol_type() != ProtocolType::Halfblocks)
            }
        };
        // The query wrote to the terminal behind ratatui's back.
        self.request_full_redraw();
        if self.input_mode == InputMode::PrOverview {
            self.request_overview_images();
        }
    }

    /// Whether the main loop owes a terminal query.
    pub fn take_pending_image_probe(&mut self) -> bool {
        std::mem::take(&mut self.overview_images.probe_pending)
    }

    /// Drain finished downloads. Returns `true` when something changed.
    pub fn poll_overview_image_events(&mut self) -> bool {
        let Some(rx) = self.overview_images.rx.as_ref() else {
            return false;
        };
        let mut events = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(event) => events.push(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.overview_images.rx = None;
                    break;
                }
            }
        }
        let current = match &self.diff_source {
            DiffSource::PullRequest(pr) => Some(pr.key.clone()),
            _ => None,
        };
        let mut changed = false;
        for event in events {
            match event {
                ImageEvent::Loaded {
                    key,
                    media_url,
                    image,
                } if current.as_ref() == Some(&key) => {
                    self.overview_images.loaded.insert(media_url, image);
                    changed = true;
                }
                ImageEvent::Failed { key, error }
                    if current.as_ref() == Some(&key)
                        && self.input_mode == InputMode::PrOverview =>
                {
                    self.set_warning(format!("Could not load a PR image: {error}"));
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    /// Cell size an image takes when it may use at most `max` cells, or
    /// `None` when the image is not loaded or no protocol can draw it.
    pub(crate) fn overview_image_size(&self, media_url: &str, max: Size) -> Option<Size> {
        let picker = self.overview_images.picker.as_ref()?;
        let image = self.overview_images.loaded.get(media_url)?;
        let size = Resize::Fit(None).size_for(image, picker.font_size(), max);
        (size.width > 0 && size.height > 0).then_some(size)
    }

    /// The image encoded for the terminal at `size` cells, encoded once per
    /// size and cached.
    pub(crate) fn overview_image_protocol(
        &mut self,
        media_url: &str,
        size: Size,
    ) -> Option<&Protocol> {
        let key = (media_url.to_string(), size.width, size.height);
        if !self.overview_images.protocols.contains_key(&key) {
            let picker = self.overview_images.picker.as_ref()?;
            let image = self.overview_images.loaded.get(media_url)?.clone();
            let protocol = picker.new_protocol(image, size, Resize::Fit(None)).ok()?;
            self.overview_images.protocols.insert(key.clone(), protocol);
        }
        self.overview_images.protocols.get(&key)
    }

    /// Whether the overview can draw `media_url` as an image.
    pub(crate) fn overview_image_loaded(&self, media_url: &str) -> bool {
        self.overview_images.picker.is_some() && self.overview_images.loaded.contains_key(media_url)
    }
}

#[cfg(test)]
impl App {
    /// Make `media_url` drawable as `image` with half blocks, as if the
    /// download and the terminal query had finished.
    pub(crate) fn set_overview_image_for_test(&mut self, media_url: &str, image: DynamicImage) {
        self.overview_images.probed = true;
        self.overview_images.picker = Some(Picker::halfblocks());
        self.overview_images
            .loaded
            .insert(media_url.to_string(), image);
    }
}

/// Markdown URLs of the images in `body`, in order.
fn image_urls(body: &str) -> Vec<String> {
    extract_media(body)
        .into_iter()
        .filter(|m| m.kind == MediaKind::Image)
        .map(|m| m.url)
        .collect()
}

/// Download and decode one image. Only `http(s)`, at most
/// `MAX_IMAGE_BYTES`, and no credentials: the URLs come from rendered HTML
/// that already carries any signature they need.
fn download_image(url: &str) -> std::result::Result<DynamicImage, String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(format!("not an http(s) image URL: {url}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(IMAGE_TIMEOUT))
        .tls_config(crate::forge::platform_tls_config())
        .build()
        .into();
    let bytes = agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .with_config()
        .limit(MAX_IMAGE_BYTES)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    image::load_from_memory(&bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_image_protocol_setting() {
        assert_eq!(
            ImageProtocolSetting::from_config(None),
            ImageProtocolSetting::Auto
        );
        assert_eq!(
            ImageProtocolSetting::from_config(Some("none")),
            ImageProtocolSetting::None
        );
        assert_eq!(
            ImageProtocolSetting::from_config(Some("halfblocks")),
            ImageProtocolSetting::Halfblocks
        );
    }

    #[test]
    fn should_list_only_markdown_images() {
        assert_eq!(
            image_urls("![a](https://x/a.png)\n\nhttps://x/v.mp4\n\n<img src=\"https://x/b.png\">"),
            vec!["https://x/a.png", "https://x/b.png"]
        );
    }

    #[test]
    fn should_refuse_non_http_image_urls() {
        assert!(download_image("file:///etc/passwd").is_err());
    }
}
