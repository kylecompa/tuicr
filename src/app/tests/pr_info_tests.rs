use std::path::PathBuf;

use crate::app::{App, DiffSource, InputMode, PullRequestDiffSource};
use crate::forge::traits::{
    ForgeRepository, PrSessionKey, PullRequestCheckStatus, PullRequestDetails, PullRequestInfo,
    PullRequestIssueComment, PullRequestReviewStatus,
};
use crate::model::{DiffFile, FileStatus, ReviewSession, SessionDiffSource};
use crate::theme::Theme;
use crate::vcs::traits::VcsType;
use crate::vcs::{PrNoopVcs, VcsInfo};

fn sample_pr_info() -> PullRequestInfo {
    PullRequestInfo {
        details: PullRequestDetails {
            repository: ForgeRepository::github("github.com", "owner", "repo"),
            number: 42,
            title: "Add panel".to_string(),
            url: "https://github.com/owner/repo/pull/42".to_string(),
            state: "OPEN".to_string(),
            is_draft: false,
            author: Some("alice".to_string()),
            head_ref_name: "feature".to_string(),
            base_ref_name: "main".to_string(),
            head_sha: "abc1234567890".to_string(),
            base_sha: "def0987654321".to_string(),
            body: "Ship it".to_string(),
            updated_at: None,
            closed: false,
            merged_at: None,
            diff_start_sha: None,
        },
        review_decision: Some("REVIEW_REQUIRED".to_string()),
        mergeable: Some("MERGEABLE".to_string()),
        merge_state: Some("BLOCKED".to_string()),
        requested_reviewers: vec!["bob".to_string()],
        latest_reviews: vec![PullRequestReviewStatus {
            author: Some("carol".to_string()),
            state: "APPROVED".to_string(),
            submitted_at: None,
        }],
        checks: vec![PullRequestCheckStatus {
            name: "build".to_string(),
            status: Some("COMPLETED".to_string()),
            conclusion: Some("SUCCESS".to_string()),
            url: Some("https://github.com/owner/repo/actions/runs/1".to_string()),
        }],
        issue_comments: vec![PullRequestIssueComment {
            author: Some("dave".to_string()),
            body: "Looks good".to_string(),
            url: Some("https://github.com/owner/repo/pull/42#issuecomment-1".to_string()),
            created_at: None,
        }],
    }
}

fn build_pr_app() -> App {
    let pr = PullRequestDiffSource {
        key: PrSessionKey::new(
            ForgeRepository::github("github.com", "owner", "repo"),
            42,
            "abc1234567890",
        ),
        base_sha: "def0987654321".to_string(),
        title: "Add panel".to_string(),
        url: "https://github.com/owner/repo/pull/42".to_string(),
        head_ref_name: "feature".to_string(),
        base_ref_name: "main".to_string(),
        state: "OPEN".to_string(),
        closed: false,
        merged: false,
    };
    let vcs_info = VcsInfo {
        root_path: PathBuf::from("forge:github.com/owner/repo"),
        head_commit: pr.key.head_sha.clone(),
        branch_name: Some(pr.head_ref_name.clone()),
        vcs_type: VcsType::File,
    };
    let mut session = ReviewSession::new(
        vcs_info.root_path.clone(),
        pr.key.head_sha.clone(),
        Some(pr.head_ref_name.clone()),
        SessionDiffSource::PullRequest,
    );
    session.pr_session_key = Some(pr.key.clone());
    let mut app = App::build(
        Box::new(PrNoopVcs::new(vcs_info.clone())),
        vcs_info,
        Theme::dark(),
        None,
        false,
        vec![DiffFile {
            old_path: None,
            new_path: Some("src/lib.rs".into()),
            status: FileStatus::Modified,
            hunks: vec![],
            is_binary: false,
            is_too_large: false,
            is_commit_message: false,
            content_hash: 0,
        }],
        session,
        DiffSource::PullRequest(Box::new(pr)),
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build pr app");
    app.pr_info = Some(sample_pr_info());
    // Opening the overview must not start a real `gh` worker in unit tests.
    app.image_protocol = crate::app::ImageProtocolSetting::None;
    app.rebuild_annotations();
    app
}

#[test]
fn should_not_add_pr_info_to_file_tree() {
    let app = build_pr_app();
    assert!(
        app.line_annotations
            .iter()
            .any(|line| matches!(line, crate::app::AnnotatedLine::PrInfoLine { .. }))
    );
    let items = app.build_visible_items();
    assert_eq!(
        items.len(),
        2,
        "tree should only contain src/ and src/lib.rs"
    );
    assert!(matches!(
        &items[0],
        crate::app::FileTreeItem::Directory { path, .. } if path == "src"
    ));
    assert!(matches!(
        &items[1],
        crate::app::FileTreeItem::File { file_idx: 0, .. }
    ));
    assert_eq!(app.diff_files.len(), 1);
    assert_eq!(
        app.diff_files[0].display_path(),
        std::path::Path::new("src/lib.rs")
    );
}

#[test]
fn should_order_overview_sections_before_file_diffs() {
    let mut app = build_pr_app();
    // The review-comments header only renders once the section has content.
    app.session.review_comments.push(crate::model::Comment::new(
        "review-level".to_string(),
        crate::model::CommentType::from_id("note"),
        None,
    ));
    app.rebuild_annotations();
    assert!(matches!(
        app.line_annotations.first(),
        Some(crate::app::AnnotatedLine::PrInfoLine { line_idx: 0 })
    ));

    let review_header_idx = app
        .line_annotations
        .iter()
        .position(|line| matches!(line, crate::app::AnnotatedLine::ReviewCommentsHeader));
    let issue_header_idx = app
        .line_annotations
        .iter()
        .position(|line| matches!(line, crate::app::AnnotatedLine::IssueCommentsHeader));
    let first_file_idx = app
        .line_annotations
        .iter()
        .position(|line| matches!(line, crate::app::AnnotatedLine::FileHeader { .. }));

    assert!(review_header_idx.is_some());
    assert!(issue_header_idx.is_some());
    assert!(first_file_idx.is_some());
    assert!(review_header_idx.unwrap() < issue_header_idx.unwrap());
    assert!(issue_header_idx.unwrap() < first_file_idx.unwrap());
}

#[test]
fn should_start_overview_at_top_of_main_view() {
    let mut app = build_pr_app();
    app.jump_to_file(0);
    assert!(app.diff_state.cursor_line > 0);

    app.diff_state.cursor_line = 0;
    app.ensure_cursor_visible();
    assert!(crate::ui::pr_info_panel::is_cursor_in_pr_info(&app));
}

#[test]
fn should_keep_overview_at_top_when_hiding_reviewed_files_at_startup() {
    // `show_reviewed = false` used to jump past the PR description to the
    // first file, at a row offset measured before the first frame knew the
    // real width, so a PR review opened scrolled to the bottom.
    for stale_width in [0, 8, 120] {
        let mut app = build_pr_app();
        app.diff_state.viewport_width = stale_width;
        app.rebuild_annotations();

        app.init_show_reviewed(false);

        assert_eq!(app.diff_state.cursor_line, 0, "stale width {stale_width}");
        assert_eq!(app.diff_state.scroll_offset, 0, "stale width {stale_width}");
        assert!(crate::ui::pr_info_panel::is_cursor_in_pr_info(&app));
    }
}

#[test]
fn should_select_first_visible_file_when_hiding_reviewed_files_at_startup() {
    let mut app = build_pr_app();
    app.diff_files.push(DiffFile {
        old_path: None,
        new_path: Some("src/main.rs".into()),
        status: FileStatus::Modified,
        hunks: vec![],
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash: 0,
    });
    let files = app.diff_files.clone();
    App::register_diff_files(&mut app.session, &files, false);
    app.session
        .files
        .get_mut(&PathBuf::from("src/lib.rs"))
        .expect("registered file")
        .reviewed = true;
    app.rebuild_annotations();

    app.init_show_reviewed(false);

    assert_eq!(app.diff_state.cursor_line, 0);
    assert_eq!(app.diff_state.current_file_idx, 1);
}

#[test]
fn should_walk_from_overview_to_first_file_with_next_file() {
    let mut app = build_pr_app();
    app.diff_state.cursor_line = 0;
    app.next_file();
    assert_eq!(app.diff_state.current_file_idx, 0);
    assert!(!crate::ui::pr_info_panel::is_cursor_in_pr_info(&app));
}

#[test]
fn should_build_pr_info_panel_lines() {
    let lines =
        crate::ui::pr_info_panel::build_pr_info_lines(&sample_pr_info(), 80, &Theme::dark(), true);
    let rendered: String = lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rendered.contains("Add panel"), "missing title:\n{rendered}");
    assert!(rendered.contains("alice"), "missing author:\n{rendered}");
    assert!(
        rendered.contains("feature") && rendered.contains("main"),
        "missing branch refs:\n{rendered}"
    );
    assert!(rendered.contains("OPEN"), "missing state:\n{rendered}");
    assert!(rendered.contains("Ship it"), "missing body:\n{rendered}");
}

#[test]
fn should_keep_pr_info_annotations_in_sync_with_rendered_lines_at_wrap_boundary() {
    // A description line exactly `width` columns wide fits on one line at
    // `width` but wraps at `width - 1`. The counter (line_annotations) and
    // the renderer must agree on the wrap width, or every row below the
    // panel maps to the wrong annotation. Regression guard for the desync.
    let width = 60usize;
    let mut info = sample_pr_info();
    info.details.body = format!("{} {}", "X".repeat(30), "Y".repeat(29)); // 30 + 1 + 29 = 60

    let mut app = build_pr_app();
    app.pr_info = Some(info);
    app.diff_state.viewport_width = width;
    app.rebuild_annotations();

    let annotated = app
        .line_annotations
        .iter()
        .filter(|line| matches!(line, crate::app::AnnotatedLine::PrInfoLine { .. }))
        .count();

    let mut lines = Vec::new();
    let mut line_idx = 0usize;
    crate::ui::pr_info_panel::append_pr_info_section(&app, &mut lines, &mut line_idx, usize::MAX);

    assert!(annotated > 0, "expected PR-info annotations");
    assert_eq!(
        annotated,
        lines.len(),
        "PrInfoLine annotation count must equal the rendered PR-info line count"
    );
}

#[test]
fn minimal_ui_lands_on_the_first_file_after_the_first_render_of_a_pr_with_a_description() {
    use ratatui::{Terminal, backend::TestBackend};

    let mut app = build_pr_app();
    let info = app.pr_info.as_mut().expect("pr info");
    info.details.body = (1..=12)
        .map(|n| format!("Paragraph {n} of the description, long enough to wrap."))
        .collect::<Vec<_>>()
        .join("\n\n");
    app.rebuild_annotations();

    // `tuicr pr <n>` and the PR selector both reach this before any render,
    // with the viewport unmeasured (the selector path resets `DiffState`).
    assert_eq!(app.diff_state.viewport_width, 0);
    app.minimal_ui = true;
    app.apply_minimal_ui_start();

    // Positioning now would wrap the description at one column and push the
    // cursor past the end of the document, so the landing waits.
    assert!(app.pending_minimal_ui_start);
    assert!(app.diff_state.cursor_line <= app.max_cursor_line());

    let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
    terminal
        .draw(|frame| crate::ui::render(frame, &mut app))
        .expect("draw frame");
    assert!(app.diff_state.viewport_width > 0);
    assert!(app.apply_pending_minimal_ui_start());
    assert!(!app.pending_minimal_ui_start);
    assert!(!app.apply_pending_minimal_ui_start());

    assert!(app.diff_state.cursor_line <= app.max_cursor_line());
    assert_eq!(
        app.diff_state.cursor_line,
        app.review_comments_render_height()
    );
    assert_eq!(app.diff_state.scroll_offset, app.diff_state.cursor_line);
    assert!(matches!(
        app.line_annotations.get(app.diff_state.cursor_line),
        Some(crate::app::AnnotatedLine::FileHeader { file_idx: 0 })
    ));

    let buffer = terminal
        .draw(|frame| crate::ui::render(frame, &mut app))
        .expect("draw frame")
        .buffer
        .clone();
    let text: String = (0..buffer.area.height)
        .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
        .map(|(x, y)| buffer[(x, y)].symbol().to_string())
        .collect();
    assert!(text.contains("src/lib.rs"), "{text}");
}

fn pr_info_annotation_count(app: &App) -> usize {
    app.line_annotations
        .iter()
        .filter(|line| matches!(line, crate::app::AnnotatedLine::PrInfoLine { .. }))
        .count()
}

#[test]
fn should_collapse_pr_description_to_one_row_when_marked_reviewed() {
    let mut app = build_pr_app();
    let expanded_rows = pr_info_annotation_count(&app);
    assert!(expanded_rows > 1);
    let file_header_line = app.calculate_file_scroll_offset(0);
    app.diff_state.cursor_line = 2;

    app.toggle_reviewed();

    assert!(app.session.pr_description_reviewed);
    assert!(app.dirty);
    assert_eq!(pr_info_annotation_count(&app), 1);
    assert_eq!(app.diff_state.cursor_line, 0);
    assert_eq!(
        app.calculate_file_scroll_offset(0),
        file_header_line + 1 - expanded_rows,
        "rows below the panel shift up by the collapsed rows"
    );
    // The file under the panel is untouched.
    assert!(!app.session.is_file_reviewed(&PathBuf::from("src/lib.rs")));

    let mut lines = Vec::new();
    let mut line_idx = 0usize;
    crate::ui::pr_info_panel::append_pr_info_section(&app, &mut lines, &mut line_idx, usize::MAX);
    assert_eq!(lines.len(), 1);
    let text: String = lines[0]
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains("✓ PR #42 Add panel"), "collapsed row: {text}");
}

#[test]
fn should_expand_reviewed_pr_description_when_toggled_again() {
    let mut app = build_pr_app();
    let expanded_rows = pr_info_annotation_count(&app);
    app.diff_state.cursor_line = 0;

    app.toggle_reviewed();
    app.toggle_reviewed();

    assert!(!app.session.pr_description_reviewed);
    assert_eq!(pr_info_annotation_count(&app), expanded_rows);
    assert_eq!(app.diff_state.cursor_line, 0);
}

#[test]
fn should_toggle_file_not_description_when_cursor_is_on_a_file() {
    let mut app = build_pr_app();
    app.jump_to_file(0);

    app.toggle_reviewed();

    assert!(!app.session.pr_description_reviewed);
    assert!(app.session.is_file_reviewed(&PathBuf::from("src/lib.rs")));
}

#[test]
fn should_carry_pr_description_reviewed_to_new_head_session() {
    let mut previous = build_pr_app().session.clone();
    previous.pr_description_reviewed = true;
    let next = ReviewSession::new(
        previous.repo_path.clone(),
        "fedcba9876543210".to_string(),
        previous.branch_name.clone(),
        SessionDiffSource::PullRequest,
    );

    let carried = App::reviewed_state_carried_forward(&previous, next, &[], &[]);

    assert!(carried.pr_description_reviewed);
}

#[test]
fn should_unreview_pr_description_on_clear_without_counting_it_as_a_file() {
    let mut app = build_pr_app();
    app.diff_state.cursor_line = 0;
    app.toggle_reviewed();
    assert!(app.session.pr_description_reviewed);

    app.clear_comments(crate::model::ClearScope::CommentsAndReviewed);

    assert!(!app.session.pr_description_reviewed);
    assert!(
        pr_info_annotation_count(&app) > 1,
        "description expands again"
    );
    let message = app.message.as_ref().map(|m| m.content.clone());
    assert_eq!(message.as_deref(), Some("Unreviewed the PR description"));
}

fn draw_full(app: &mut App) -> String {
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal
        .draw(|frame| crate::ui::app_layout::render(frame, app))
        .expect("draw frame");
    let buffer = terminal.backend().buffer().clone();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn should_lay_out_pr_description_at_real_width_on_first_frame() {
    let body = "Ship it with a reasonably long description line";
    for (mode, stale_width) in [
        (crate::app::DiffViewMode::Unified, 0),
        (crate::app::DiffViewMode::Unified, 8),
        (crate::app::DiffViewMode::SideBySide, 0),
        (crate::app::DiffViewMode::SideBySide, 8),
    ] {
        let mut app = build_pr_app();
        let mut info = sample_pr_info();
        info.details.body = body.to_string();
        app.pr_info = Some(info);
        app.diff_view_mode = mode;
        app.diff_state.wrap_lines = true;
        // What the first frame (0) or a pre-resize frame (8) leaves behind.
        app.diff_state.viewport_width = stale_width;
        app.rebuild_annotations();

        let screen = draw_full(&mut app);

        assert!(
            screen.contains(body),
            "{mode:?} stale width {stale_width}: description must not be wrapped at the stale width\n{screen}"
        );
    }
}

#[test]
fn should_reuse_pr_info_rows_until_width_metadata_or_theme_changes() {
    use crate::ui::pr_info_panel::pr_info_display_lines;
    use std::sync::Arc;

    let mut app = build_pr_app();
    app.diff_state.viewport_width = 80;
    let first = pr_info_display_lines(&app);
    assert!(
        Arc::ptr_eq(&first, &pr_info_display_lines(&app)),
        "same width and metadata reuse the built rows"
    );

    app.diff_state.viewport_width = 60;
    let narrower = pr_info_display_lines(&app);
    assert!(!Arc::ptr_eq(&first, &narrower), "width change rebuilds");

    app.pr_info.as_mut().unwrap().details.body = "Changed body".to_string();
    let edited = pr_info_display_lines(&app);
    assert!(!Arc::ptr_eq(&narrower, &edited), "metadata change rebuilds");
    assert!(edited.iter().any(|line| {
        line.spans
            .iter()
            .any(|s| s.content.contains("Changed body"))
    }));

    app.set_theme(Theme::light());
    assert!(
        !Arc::ptr_eq(&edited, &pr_info_display_lines(&app)),
        "theme change rebuilds"
    );

    app.session.pr_description_reviewed = true;
    assert_eq!(pr_info_display_lines(&app).len(), 1, "reviewed collapses");
    app.session.pr_description_reviewed = false;
    assert!(pr_info_display_lines(&app).len() > 1, "expands again");
}

fn markdown_app() -> App {
    let mut app = build_pr_app();
    let mut info = sample_pr_info();
    info.details.body = "## Summary\n\n- first point\n- [x] tested".to_string();
    info.issue_comments[0].body = "### Looks good\n\n* nit: rename `x`".to_string();
    app.pr_info = Some(info);
    app.diff_state.viewport_width = 80;
    app.rebuild_annotations();
    app
}

fn issue_comment_annotation_count(app: &App) -> usize {
    app.line_annotations
        .iter()
        .filter(|line| matches!(line, crate::app::AnnotatedLine::IssueComment { .. }))
        .count()
}

#[test]
fn should_render_description_and_comments_by_default_and_show_raw_when_toggled() {
    let mut app = markdown_app();
    let screen = draw_full(&mut app);
    assert!(screen.contains("• first point"), "{screen}");
    assert!(screen.contains("☑ tested"), "{screen}");
    assert!(screen.contains("• nit: rename x"), "{screen}");
    assert!(!screen.contains("## Summary"), "{screen}");
    assert!(!screen.contains("### Looks good"), "{screen}");

    app.set_markdown_rendered(false);
    let screen = draw_full(&mut app);
    assert!(screen.contains("## Summary"), "{screen}");
    assert!(screen.contains("- [x] tested"), "{screen}");
    assert!(screen.contains("### Looks good"), "{screen}");
    assert!(screen.contains("* nit: rename `x`"), "{screen}");
}

#[test]
fn should_keep_annotations_in_sync_with_rows_in_both_markdown_modes() {
    let mut app = markdown_app();
    for rendered in [true, false, true] {
        app.set_markdown_rendered(rendered);

        let mut lines = Vec::new();
        let mut line_idx = 0usize;
        crate::ui::pr_info_panel::append_pr_info_section(
            &app,
            &mut lines,
            &mut line_idx,
            usize::MAX,
        );
        assert_eq!(
            pr_info_annotation_count(&app),
            lines.len(),
            "rendered={rendered}"
        );

        let width = app.diff_state.viewport_width;
        let mut comment_lines = Vec::new();
        let mut idx = 0usize;
        crate::ui::pr_info_panel::append_issue_comments_section(
            &app,
            &mut comment_lines,
            &mut idx,
            usize::MAX,
            width - 1,
            (0, usize::MAX),
        );
        // The section starts with its header row.
        assert_eq!(
            issue_comment_annotation_count(&app) + 1,
            comment_lines.len(),
            "rendered={rendered}"
        );
        assert_eq!(
            crate::ui::pr_info_panel::issue_comments_render_height(&app),
            comment_lines.len(),
            "rendered={rendered}"
        );
    }
}

#[test]
fn should_rebuild_cached_pr_info_rows_when_markdown_mode_changes() {
    use crate::ui::pr_info_panel::pr_info_display_lines;
    use std::sync::Arc;

    let mut app = markdown_app();
    let rendered = pr_info_display_lines(&app);
    app.set_markdown_rendered(false);
    assert!(!Arc::ptr_eq(&rendered, &pr_info_display_lines(&app)));
}

fn media_app() -> App {
    let mut app = build_pr_app();
    let mut info = sample_pr_info();
    info.details.body = "Intro\n\n![shot](https://x/shot.png)\n\nhttps://x/demo.mp4".to_string();
    info.issue_comments[0].body = "see <img alt=\"after\" src=\"https://x/after.png\">".to_string();
    app.pr_info = Some(info);
    app.diff_state.viewport_width = 80;
    app.rebuild_annotations();
    app
}

fn move_cursor_to_row_with(app: &mut App, needle: &str) {
    let screen_rows = (0..app.line_annotations.len()).find(|&idx| {
        app.diff_state.cursor_line = idx;
        app.media_at_cursor()
            .is_some_and(|m| m.placeholder().contains(needle))
    });
    assert!(screen_rows.is_some(), "no row with media {needle}");
}

#[test]
fn should_find_media_on_the_cursor_row_in_description_and_comments() {
    let mut app = media_app();
    let media: Vec<String> = (0..app.line_annotations.len())
        .filter_map(|idx| {
            app.diff_state.cursor_line = idx;
            app.media_at_cursor().map(|m| m.url)
        })
        .collect();
    assert_eq!(
        media,
        vec![
            "https://x/shot.png",
            "https://x/demo.mp4",
            "https://x/after.png"
        ]
    );

    // The drawn rows carry the placeholders the lookup reports.
    let mut lines = Vec::new();
    let mut idx = 0usize;
    crate::ui::pr_info_panel::append_pr_info_section(&app, &mut lines, &mut idx, usize::MAX);
    move_cursor_to_row_with(&mut app, "shot");
    assert!(
        lines[app.diff_state.cursor_line]
            .to_string()
            .contains("[image: shot]")
    );

    app.set_markdown_rendered(false);
    assert!(
        (0..app.line_annotations.len()).all(|idx| {
            app.diff_state.cursor_line = idx;
            app.media_at_cursor().is_none()
        }),
        "raw markdown has no placeholders"
    );
}

#[test]
fn should_open_overview_with_status_checks_description_and_comments() {
    let mut app = media_app();
    app.open_pr_overview();
    assert_eq!(app.input_mode, InputMode::PrOverview);
    let screen = draw_full(&mut app);
    for text in [
        "PR #42 Overview",
        "PR #42 Add panel",
        "Status:",
        "build",
        "[image: shot]",
        "[video: demo.mp4]",
        "[image: after]",
    ] {
        assert!(screen.contains(text), "missing {text:?}\n{screen}");
    }
    app.close_pr_overview();
    assert_eq!(app.input_mode, InputMode::Normal);
}

#[test]
fn should_cycle_overview_media_selection_and_mark_the_row() {
    let mut app = media_app();
    app.open_pr_overview();
    draw_full(&mut app);
    assert_eq!(app.pr_overview.media.len(), 3);

    app.overview_select_media(true);
    assert_eq!(
        app.overview_selected_media().unwrap().url,
        "https://x/shot.png"
    );
    let screen = draw_full(&mut app);
    assert!(screen.contains("▶ [image: shot]"), "{screen}");

    app.overview_select_media(false);
    app.overview_select_media(false);
    assert_eq!(
        app.overview_selected_media().unwrap().url,
        "https://x/demo.mp4",
        "Shift-Tab from the first item wraps to the last, then steps back"
    );
}

#[test]
fn should_refuse_overview_without_pr_info() {
    let mut app = build_pr_app();
    app.pr_info = None;
    app.open_pr_overview();
    assert_eq!(app.input_mode, InputMode::Normal);
}

/// Red and blue stripes 10 px tall: at the half-block font size (10x20 px)
/// every cell gets a red upper and a blue lower half, so it draws as `▀`. A
/// single colour would draw as coloured spaces.
fn striped_image(width: u32, height: u32) -> image::DynamicImage {
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |_, y| {
        if (y / 10) % 2 == 0 {
            image::Rgb([255, 0, 0])
        } else {
            image::Rgb([0, 0, 255])
        }
    }))
}

#[test]
fn should_reserve_rows_under_a_loaded_image_and_keep_media_rows_on_placeholders() {
    let mut app = media_app();
    let before = crate::ui::pr_overview::overview_layout(&app, 80, 10);
    assert!(before.images.is_empty(), "nothing loaded yet");

    // 80x80 px at the half-block font size (10x20 px) is 8x4 cells.
    app.set_overview_image_for_test("https://x/shot.png", striped_image(80, 80));
    let layout = crate::ui::pr_overview::overview_layout(&app, 80, 10);
    assert_eq!(layout.images.len(), 1);
    let slot = &layout.images[0];
    assert_eq!((slot.size.width, slot.size.height), (8, 4));
    assert_eq!(
        layout.body.lines.len(),
        before.body.lines.len() + 4,
        "the image takes its own rows"
    );
    let text: Vec<String> = layout.body.lines.iter().map(|l| l.to_string()).collect();
    assert!(text[slot.row - 1].contains("[image: shot]"), "{text:?}");
    for (row, media) in &layout.body.media {
        assert!(text[*row].contains(&media.placeholder()), "{text:?}");
    }

    // The image is capped by the row limit.
    let small = crate::ui::pr_overview::overview_layout(&app, 80, 2);
    assert_eq!(small.images[0].size.height, 2);
}

#[test]
fn should_draw_loaded_images_and_show_them_full_screen_on_enter() {
    let mut app = media_app();
    app.set_overview_image_for_test("https://x/shot.png", striped_image(80, 80));
    app.open_pr_overview();
    let screen = draw_full(&mut app);
    assert!(screen.contains('▀'), "half-block image drawn\n{screen}");

    app.overview_select_media(true);
    app.overview_activate();
    assert!(
        app.pr_overview.fullscreen,
        "a loaded image opens full screen"
    );
    let screen = draw_full(&mut app);
    assert!(screen.contains("[image: shot]"), "{screen}");
    assert!(
        !screen.contains("Status:"),
        "full screen hides the overview\n{screen}"
    );

    app.overview_back();
    assert!(!app.pr_overview.fullscreen);
    assert_eq!(
        app.input_mode,
        InputMode::PrOverview,
        "Esc leaves full screen first"
    );
    app.overview_back();
    assert_eq!(app.input_mode, InputMode::Normal);
}

#[test]
fn should_not_request_images_when_image_protocol_is_none() {
    let mut app = media_app();
    app.open_pr_overview();
    assert!(
        !app.take_pending_image_probe(),
        "no terminal query when images are off"
    );
}
