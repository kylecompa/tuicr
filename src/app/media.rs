//! Media (images and videos) in the PR description and PR comments: the PR
//! overview view, and opening media in the browser.

use super::*;
use crate::ui::markdown::MediaRef;

impl App {
    /// Open `media` in the browser and copy its URL to the clipboard, so the
    /// URL reaches the user even where no browser can start (over SSH).
    pub(crate) fn open_media(&mut self, media: &MediaRef) {
        let copied = crate::output::copy_text_to_clipboard_with(
            &media.url,
            self.clipboard_override.as_deref(),
            self.clipboard_command.as_deref(),
        );
        let opened = crate::output::browser::open_in_browser(&media.url);
        let noun = media.noun();
        match (opened, copied) {
            (Ok(()), Ok(_)) => {
                self.set_message(format!(
                    "Opened {noun} in browser · URL copied to clipboard"
                ));
            }
            (Ok(()), Err(e)) => {
                self.set_warning(format!("Opened {noun} in browser · URL not copied: {e}"));
            }
            (Err(e), Ok(_)) => self.set_warning(format!(
                "Could not open a browser ({e}) · {noun} URL copied to clipboard"
            )),
            (Err(e), Err(c)) => self.set_warning(format!(
                "Could not open a browser ({e}) or copy the URL ({c}): {}",
                media.url
            )),
        }
    }

    /// The media placeholder on the diff cursor's row, in the PR description
    /// or a PR comment. Only rendered markdown has placeholders.
    pub(crate) fn media_at_cursor(&self) -> Option<MediaRef> {
        if !self.markdown_rendered {
            return None;
        }
        let info = self.pr_info.as_ref()?;
        let cursor = self.diff_state.cursor_line;
        let viewport = self.diff_state.viewport_width;
        let (row, rendered) = match self.line_annotations.get(cursor)? {
            AnnotatedLine::PrInfoLine { line_idx } => {
                if self.session.pr_description_reviewed {
                    return None;
                }
                let width = crate::ui::pr_info_panel::pr_info_content_width(viewport);
                let body =
                    crate::ui::pr_info_panel::build_pr_info_body(info, width, &self.theme, true);
                (*line_idx, body)
            }
            AnnotatedLine::IssueComment { comment_idx } => {
                let comment = info.issue_comments.get(*comment_idx)?;
                let first = (0..=cursor)
                    .rev()
                    .take_while(|&idx| {
                        matches!(
                            self.line_annotations.get(idx),
                            Some(AnnotatedLine::IssueComment { comment_idx: c }) if c == comment_idx
                        )
                    })
                    .last()?;
                // Row 0 of the box is its top border.
                let row = (cursor - first).checked_sub(1)?;
                let width =
                    crate::ui::comment_panel::comment_body_width(viewport.saturating_sub(1));
                let body =
                    crate::ui::markdown::render_with_media(&self.theme, &comment.body, width);
                (row, body)
            }
            _ => return None,
        };
        rendered
            .media
            .into_iter()
            .find(|(r, _)| *r == row)
            .map(|(_, media)| media)
    }

    /// Open the media under the diff cursor. Returns `false` when there is none.
    pub(crate) fn open_media_at_cursor(&mut self) -> bool {
        match self.media_at_cursor() {
            Some(media) => {
                self.open_media(&media);
                true
            }
            None => false,
        }
    }

    pub(crate) fn open_pr_overview(&mut self) {
        if self.pr_info.is_none() {
            self.set_warning("No PR overview: open a pull request first (:prs)");
            return;
        }
        if self.input_mode != InputMode::PrOverview {
            self.overlay_return_mode = self.input_mode;
        }
        self.input_mode = InputMode::PrOverview;
        self.pr_overview = PrOverviewState::default();
        self.request_overview_images();
    }

    pub(crate) fn close_pr_overview(&mut self) {
        self.input_mode = self.overlay_return_mode;
    }

    fn overview_max_scroll(&self) -> usize {
        self.pr_overview
            .total_lines
            .saturating_sub(self.pr_overview.viewport_height)
    }

    pub(crate) fn overview_scroll_down(&mut self, lines: usize) {
        let max = self.overview_max_scroll();
        self.pr_overview.scroll = (self.pr_overview.scroll + lines).min(max);
    }

    pub(crate) fn overview_scroll_up(&mut self, lines: usize) {
        self.pr_overview.scroll = self.pr_overview.scroll.saturating_sub(lines);
    }

    pub(crate) fn overview_scroll_to(&mut self, top: bool) {
        self.pr_overview.scroll = if top { 0 } else { self.overview_max_scroll() };
    }

    /// Select the next (`forward`) or previous media item, wrapping, and
    /// scroll it into view.
    pub(crate) fn overview_select_media(&mut self, forward: bool) {
        let count = self.pr_overview.media.len();
        if count == 0 {
            self.set_message("No images or videos in this PR");
            return;
        }
        let next = match (self.pr_overview.selected, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(idx), true) => (idx + 1) % count,
            (Some(idx), false) => (idx + count - 1) % count,
        };
        self.pr_overview.selected = Some(next);
        let row = self.pr_overview.media[next].0;
        let height = self.pr_overview.viewport_height.max(1);
        if row < self.pr_overview.scroll || row >= self.pr_overview.scroll + height {
            self.pr_overview.scroll = row.saturating_sub(height / 2);
        }
    }

    /// The selected media item in the overview.
    pub(crate) fn overview_selected_media(&self) -> Option<MediaRef> {
        let idx = self.pr_overview.selected?;
        self.pr_overview.media.get(idx).map(|(_, m)| m.clone())
    }

    /// `Enter` in the overview: show the selected image full screen when it
    /// is loaded, else open the selection in the browser. In full screen,
    /// `Enter` returns to the overview.
    pub(crate) fn overview_activate(&mut self) {
        if self.pr_overview.fullscreen {
            self.pr_overview.fullscreen = false;
            return;
        }
        match self.overview_selected_media() {
            Some(media) if self.overview_image_loaded(&media.url) => {
                self.pr_overview.fullscreen = true;
            }
            _ => self.overview_open_selected(),
        }
    }

    /// `q`/`Esc` in the overview: leave full screen first, then the overview.
    pub(crate) fn overview_back(&mut self) {
        if self.pr_overview.fullscreen {
            self.pr_overview.fullscreen = false;
        } else {
            self.close_pr_overview();
        }
    }

    /// Open the selected overview media in the browser.
    pub(crate) fn overview_open_selected(&mut self) {
        match self.overview_selected_media() {
            Some(media) => self.open_media(&media),
            None => self.set_message("Select an image or video with Tab first"),
        }
    }
}
