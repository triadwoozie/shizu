//! Native `egui` internal pages (`browser://*` and `chrome://*`).

use adblock_engine::AdblockEngine;
use core::{BrowserState, TabId, TabLifecycle};
use egui::{
    pos2, Align, Align2, Button, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use crate::config::UiConfig;
use crate::retro_audio::RetroAudio;
use crate::storage::{
    format_date_header, format_history_date_header, format_time_12h, Bookmark, DownloadEntry,
    DownloadState, HistoryEntry,
};
use crate::theme::{lerp_color, Palette, CHROME_RADIUS, MODAL_RADIUS, SPACING_ITEM, SPACING_SECTION};
use crate::ui::icons::{self, IconKind};
use crate::ui::invaders::InvadersGame;
use crate::ui::settings_page::{show_settings_page, SettingsCategory};
use crate::ui::{BookmarkContextMenu, BookmarkEditState, SidebarAnimState, UiAction};

/// Supported `browser://*` / `chrome://*` internal pages.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InternalPage {
    Settings,
    Bookmarks,
    History,
    Downloads,
    Discards,
    Gpu,
    About,
    Updates,
    Extensions,
    Invaders,
    Welcome,
}

/// Parses a `browser://...` or `chrome://...` URL into an [`InternalPage`].
#[must_use]
pub fn parse_internal_url(url: &str) -> Option<InternalPage> {
    let rest = url
        .strip_prefix("browser://")
        .or_else(|| url.strip_prefix("chrome://"))?;
    let slug = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    match slug.as_str() {
        "settings" => Some(InternalPage::Settings),
        "extensions" => Some(InternalPage::Extensions),
        "bookmarks" => Some(InternalPage::Bookmarks),
        "history" => Some(InternalPage::History),
        "downloads" => Some(InternalPage::Downloads),
        "discards" => Some(InternalPage::Discards),
        "gpu" => Some(InternalPage::Gpu),
        "about" | "chrome-urls" | "urls" => Some(InternalPage::About),
        "updates" => Some(InternalPage::Updates),
        "invaders" | "dino" => Some(InternalPage::Invaders),
        "welcome" | "onboarding" => Some(InternalPage::Welcome),
        _ => None,
    }
}

/// Status filter for `browser://downloads`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DownloadStatusFilter {
    #[default]
    All,
    Completed,
    InProgress,
    Canceled,
    Deleted,
}

impl DownloadStatusFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Completed,
        Self::InProgress,
        Self::Canceled,
        Self::Deleted,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Completed => "Completed",
            Self::InProgress => "In progress",
            Self::Canceled => "Canceled",
            Self::Deleted => "Deleted",
        }
    }
}

/// File-type filter for `browser://downloads`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DownloadTypeFilter {
    #[default]
    All,
    Archives,
    Media,
    Documents,
    Code,
}

impl DownloadTypeFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Archives,
        Self::Media,
        Self::Documents,
        Self::Code,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "Any type",
            Self::Archives => "Archives",
            Self::Media => "Media",
            Self::Documents => "Docs",
            Self::Code => "Code",
        }
    }

    pub fn matches_filename(self, name: &str) -> bool {
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match self {
            Self::All => true,
            Self::Archives => matches!(ext.as_str(), "zip" | "tar" | "gz" | "xz" | "7z" | "rar" | "bz2" | "zst" | "iso" | "dmg" | "appimage" | "deb" | "rpm"),
            Self::Media => matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "mp4" | "mkv" | "webm" | "mov" | "avi" | "mp3" | "wav" | "flac" | "ogg" | "m4a"),
            Self::Documents => matches!(ext.as_str(), "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "csv" | "xlsx" | "pptx" | "epub"),
            Self::Code => matches!(ext.as_str(), "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "json" | "toml" | "yaml" | "yml" | "sh" | "html" | "css" | "c" | "cpp" | "h" | "go" | "java" | "sql" | "xml"),
        }
    }
}

/// Persistent UI buffers for internal page search/input fields.
pub struct InternalPageState {
    pub bookmark_filter: String,
    pub new_bookmark_title: String,
    pub new_bookmark_url: String,
    pub history_filter: String,
    pub history_selected: std::collections::HashSet<usize>,
    pub history_menu_for: Option<usize>,
    pub downloads_filter: String,
    pub downloads_status_filter: DownloadStatusFilter,
    pub downloads_type_filter: DownloadTypeFilter,
    pub new_allowlist_host: String,
    pub settings_category: SettingsCategory,
    pub settings_search: String,
    pub startup_url_draft: String,
    pub custom_search_draft: String,
    pub download_dir_draft: String,
    pub extension_path_draft: String,
    pub extension_status: String,
    pub language_draft: String,
    pub new_profile_name: String,
    pub new_profile_color_idx: usize,
    pub profile_rename_id: Option<String>,
    pub profile_rename_draft: String,
    pub profile_status: String,
    pub clear_history: bool,
    pub clear_bookmarks: bool,
    pub clear_downloads: bool,
    pub clear_favicons: bool,
    pub clear_cef_cache: bool,
    pub clear_time_range: crate::storage::ClearDataTimeRange,
    pub new_custom_adblock_rule: String,
    pub vault_password_draft: String,
    pub vault_status: String,
    pub vault_encrypted: bool,
    pub vault_locked: bool,
    pub reset_confirm: bool,
}

impl Default for InternalPageState {
    fn default() -> Self {
        Self {
            bookmark_filter: String::new(),
            new_bookmark_title: String::new(),
            new_bookmark_url: String::new(),
            history_filter: String::new(),
            history_selected: std::collections::HashSet::new(),
            history_menu_for: None,
            downloads_filter: String::new(),
            downloads_status_filter: DownloadStatusFilter::All,
            downloads_type_filter: DownloadTypeFilter::All,
            new_allowlist_host: String::new(),
            settings_category: SettingsCategory::GetStarted,
            settings_search: String::new(),
            startup_url_draft: String::new(),
            custom_search_draft: String::new(),
            download_dir_draft: String::new(),
            extension_path_draft: String::new(),
            extension_status: String::new(),
            language_draft: String::new(),
            new_profile_name: String::new(),
            new_profile_color_idx: 0,
            profile_rename_id: None,
            profile_rename_draft: String::new(),
            profile_status: String::new(),
            clear_history: true,
            clear_bookmarks: false,
            clear_downloads: true,
            clear_favicons: false,
            clear_cef_cache: false,
            clear_time_range: crate::storage::ClearDataTimeRange::AllTime,
            new_custom_adblock_rule: String::new(),
            vault_password_draft: String::new(),
            vault_status: String::new(),
            vault_encrypted: false,
            vault_locked: false,
            reset_confirm: false,
        }
    }
}

/// Renders the requested internal page natively inside the viewport.
#[allow(clippy::too_many_arguments)]
pub fn show_internal_page(
    ui: &mut Ui,
    page: InternalPage,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    downloads: &[DownloadEntry],
    credentials: &[crate::storage::SavedCredential],
    page_state: &mut InternalPageState,
    anim: &mut SidebarAnimState,
    invaders: &mut InvadersGame,
    audio: &mut RetroAudio,
    actions: &mut Vec<UiAction>,
) {
    if page == InternalPage::Invaders {
        invaders.show(ui, p, audio);
        return;
    }
    if page == InternalPage::Settings {
        show_settings_page(ui, config, adblock, p, credentials, page_state, actions);
        return;
    }
    if page == InternalPage::Downloads {
        show_downloads_page(ui, p, downloads, page_state, actions);
        return;
    }
    if page == InternalPage::History {
        show_history_page(ui, p, history, page_state, actions);
        return;
    }
    if page == InternalPage::Welcome {
        show_welcome_page(ui, config, p, actions);
        return;
    }

    ScrollArea::vertical()
        .id_salt(Id::unique(("internal_page", page as u8)))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(28, 24))
                .show(ui, |ui| {
                    ui.set_max_width(680.0);
                    match page {
                        InternalPage::Settings
                        | InternalPage::Downloads
                        | InternalPage::History
                        | InternalPage::Welcome => {}
                        InternalPage::Bookmarks => {
                            show_bookmarks(ui, p, bookmarks, page_state, anim, actions);
                        }
                        InternalPage::Discards => {
                            show_discards(ui, state, p, actions);
                        }
                        InternalPage::Gpu => {
                            show_gpu(ui, config, p);
                        }
                        InternalPage::About => {
                            show_about(ui, p, actions);
                        }
                        InternalPage::Updates => {
                            show_updates_page(ui, p, actions);
                        }
                        InternalPage::Extensions => {
                            show_extensions_page(ui, config, p, page_state, actions);
                        }
                        InternalPage::Invaders => {}
                    }
                });
        });
}

fn page_header(ui: &mut Ui, p: &Palette, subtitle: &str, title: &str) {
    ui.label(
        RichText::new(title)
            .size(20.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(4.0);
    ui.label(RichText::new(subtitle).size(12.5).color(p.text_secondary));
    ui.add_space(SPACING_SECTION * 1.5);
}

fn section_card(ui: &mut Ui, p: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(p.surface_elevated)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(MODAL_RADIUS))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(SPACING_SECTION);
}

fn pill_btn(ui: &mut Ui, p: &Palette, label: &str, selected: bool) -> egui::Response {
    let btn = Button::new(RichText::new(label).size(12.0).color(if selected {
        p.accent
    } else {
        p.text_primary
    }))
    .fill(if selected {
        p.surface_active
    } else {
        p.sidebar_bg
    })
    .stroke(Stroke::new(
        1.0,
        if selected { p.accent } else { p.border },
    ))
    .corner_radius(CornerRadius::same(CHROME_RADIUS))
    .min_size(Vec2::new(0.0, 26.0));
    ui.add(btn)
}

fn show_gpu(ui: &mut Ui, config: &UiConfig, p: &Palette) {
    page_header(ui, p, "Graphics diagnostics and feature flags", "GPU & WebGPU Status");
    section_card(ui, p, |ui| {
        for (k, v) in [
            ("CEF Version", "158.0.7 (Alloy OSR)".to_owned()),
            (
                "Hardware Acceleration",
                if config.hardware_accel { "Enabled" } else { "Disabled" }.to_owned(),
            ),
            (
                "Experimental WebGPU",
                if config.experimental_webgpu {
                    "Enabled (--enable-unsafe-webgpu, --use-angle=vulkan / --enable-features=Vulkan)"
                } else {
                    "Disabled"
                }
                .to_owned(),
            ),
            ("OSR Frame Path", "Direct BGRA wgpu::Texture + dirty_rects".to_owned()),
            ("UI Renderer", "winit + egui-wgpu 0.38.1 (Reactive)".to_owned()),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{k}:")).size(12.0).monospace().color(p.text_secondary));
                ui.label(RichText::new(v).size(12.0).color(p.text_primary));
            });
            ui.add_space(4.0);
        }
    });
}

fn show_bookmarks(
    ui: &mut Ui,
    p: &Palette,
    bookmarks: &[Bookmark],
    page_state: &mut InternalPageState,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    page_header(ui, p, "Saved pages and bookmarks bar items", "Bookmarks");

    section_card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut page_state.bookmark_filter)
                    .hint_text("Filter bookmarks...")
                    .desired_width(200.0),
            );
            ui.add(
                TextEdit::singleline(&mut page_state.new_bookmark_title)
                    .hint_text("Title")
                    .desired_width(140.0),
            );
            ui.add(
                TextEdit::singleline(&mut page_state.new_bookmark_url)
                    .hint_text("https://...")
                    .desired_width(200.0),
            );
            if pill_btn(ui, p, "+ Add", false).clicked() {
                let url = page_state.new_bookmark_url.trim().to_owned();
                if !url.is_empty() {
                    let title = if page_state.new_bookmark_title.trim().is_empty() {
                        url.clone()
                    } else {
                        page_state.new_bookmark_title.trim().to_owned()
                    };
                    actions.push(UiAction::AddBookmark { title, url });
                    page_state.new_bookmark_title.clear();
                    page_state.new_bookmark_url.clear();
                }
            }
        });
    });

    let q = page_state.bookmark_filter.to_ascii_lowercase();
    section_card(ui, p, |ui| {
        if bookmarks.is_empty() {
            ui.label(
                RichText::new("No bookmarks saved yet (press Ctrl+D on any page).")
                    .size(12.5)
                    .color(p.text_secondary),
            );
            return;
        }
        for bm in bookmarks {
            if !q.is_empty()
                && !bm.title.to_ascii_lowercase().contains(&q)
                && !bm.url.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            let row_resp = ui.horizontal(|ui| {
                let open_btn = pill_btn(ui, p, &bm.title, false).on_hover_text(&bm.url);
                if open_btn.clicked() {
                    actions.push(UiAction::NavigateUrl(bm.url.clone()));
                }
                if open_btn.secondary_clicked() {
                    if let Some(pos) = ui.ctx().pointer_latest_pos() {
                        anim.bookmark_context_menu = Some(BookmarkContextMenu {
                            url: bm.url.clone(),
                            screen_pos: pos,
                        });
                    }
                }
                ui.label(RichText::new(&bm.url).size(11.5).color(p.text_secondary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill_btn(ui, p, "Delete", false).clicked() {
                        actions.push(UiAction::RemoveBookmark(bm.url.clone()));
                    }
                    if pill_btn(ui, p, "Edit", false).clicked() {
                        anim.bookmark_edit = Some(BookmarkEditState {
                            original_url: bm.url.clone(),
                            title: bm.title.clone(),
                            url: bm.url.clone(),
                            pinned_to_bar: bm.pinned_to_bar,
                            screen_pos: ui.ctx().pointer_latest_pos(),
                        });
                    }
                    if pill_btn(
                        ui,
                        p,
                        if bm.pinned_to_bar { "Pinned" } else { "Pin to bar" },
                        bm.pinned_to_bar,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::ToggleBookmarkPinned(bm.url.clone()));
                    }
                });
            });
            if row_resp.response.secondary_clicked() {
                if let Some(pos) = ui.ctx().pointer_latest_pos() {
                    anim.bookmark_context_menu = Some(BookmarkContextMenu {
                        url: bm.url.clone(),
                        screen_pos: pos,
                    });
                }
            }
            ui.add_space(SPACING_ITEM);
        }
    });
}

fn show_history_page(
    ui: &mut Ui,
    p: &Palette,
    history: &[HistoryEntry],
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    // Prune stale selected indices
    page_state.history_selected.retain(|&i| i < history.len());

    // 1. Full-width top header bar: "History" | centered search | contextual Delete/Cancel
    Frame::new()
        .inner_margin(Margin::symmetric(24, 16))
        .show(ui, |ui| {
            let full_w = ui.available_width();
            let search_w = (full_w - 420.0).clamp(200.0, 520.0);
            let row_h = 36.0;
            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, row_h), Sense::hover());

            ui.painter().text(
                pos2(row_rect.left(), row_rect.center().y),
                Align2::LEFT_CENTER,
                "History",
                FontId::proportional(17.5),
                p.text_primary,
            );

            // Centered search pill
            let search_rect = Rect::from_center_size(
                pos2(row_rect.center().x, row_rect.center().y),
                Vec2::new(search_w, 34.0),
            );
            let search_id = Id::unique("history_search_input");
            let is_focused = ui.ctx().memory(|m| m.has_focus(search_id));
            let border_col = if is_focused {
                p.accent
            } else {
                p.border_contrast
            };
            ui.painter().rect(
                search_rect,
                CornerRadius::same(8),
                p.surface_elevated,
                Stroke::new(if is_focused { 1.5 } else { 1.0 }, border_col),
                StrokeKind::Inside,
            );
            icons::paint_sized(
                ui.painter(),
                pos2(search_rect.left() + 16.0, search_rect.center().y),
                IconKind::Search,
                14.5,
                if is_focused {
                    p.accent
                } else {
                    p.text_secondary
                },
            );
            let edit_rect = Rect::from_min_max(
                pos2(search_rect.left() + 32.0, search_rect.top()),
                pos2(search_rect.right() - 12.0, search_rect.bottom()),
            );
            let mut edit_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::left_to_right(Align::Center)),
            );
            let resp = edit_ui.add(
                TextEdit::singleline(&mut page_state.history_filter)
                    .id(search_id)
                    .frame(Frame::NONE)
                    .font(FontId::proportional(13.0))
                    .align(Align2::LEFT_CENTER)
                    .hint_text("Search history")
                    .desired_width(f32::INFINITY),
            );
            if resp.hovered() || resp.has_focus() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }

            // Contextual Delete/Cancel buttons when items are checked
            if !page_state.history_selected.is_empty() {
                let count = page_state.history_selected.len();
                let right_rect = Rect::from_min_max(
                    pos2(search_rect.right() + 12.0, row_rect.top()),
                    row_rect.max,
                );
                let mut r_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(egui::Layout::right_to_left(Align::Center)),
                );
                r_ui.spacing_mut().item_spacing.x = 6.0;
                if pill_btn(&mut r_ui, p, "Cancel", false).clicked() {
                    page_state.history_selected.clear();
                }
                if pill_btn(&mut r_ui, p, &format!("Delete ({count})"), true).clicked() {
                    let indices: Vec<usize> = page_state.history_selected.drain().collect();
                    actions.push(UiAction::RemoveHistoryEntries(indices));
                }
            }
        });

    // Subtle hairline separator under header
    let sep_w = ui.available_width();
    let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(sep_w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(sep_rect.left(), sep_rect.center().y),
            pos2(sep_rect.right(), sep_rect.center().y),
        ],
        Stroke::new(1.0, p.border),
    );

    // 2. Two-column body: 220px left rail + scrollable date-grouped cards
    let body_rect = ui.available_rect_before_wrap();
    let rail_w = 220.0;
    ui.allocate_ui_with_layout(
        body_rect.size(),
        egui::Layout::left_to_right(Align::Min),
        |ui| {
            // Left rail
            ui.allocate_ui_with_layout(
                Vec2::new(rail_w, body_rect.height()),
                egui::Layout::top_down(Align::Min),
                |ui| {
                    Frame::new()
                        .inner_margin(Margin::symmetric(14, 16))
                        .show(ui, |ui| {
                            ui.set_width(rail_w - 28.0);

                            // Active "History" row
                            let (hr, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 34.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(hr, CornerRadius::same(8), p.surface_active);
                            icons::paint_sized(
                                ui.painter(),
                                pos2(hr.left() + 18.0, hr.center().y),
                                IconKind::Clock,
                                15.0,
                                p.accent,
                            );
                            ui.painter().text(
                                pos2(hr.left() + 36.0, hr.center().y),
                                Align2::LEFT_CENTER,
                                "History",
                                FontId::proportional(13.0),
                                p.text_primary,
                            );
                            ui.add_space(4.0);

                            // "Delete browsing data" row
                            let (dr, dresp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 34.0),
                                Sense::click(),
                            );
                            if dresp.hovered() {
                                ui.painter()
                                    .rect_filled(dr, CornerRadius::same(8), p.surface_hover);
                            }
                            let dfg = if dresp.hovered() {
                                p.text_primary
                            } else {
                                p.text_secondary
                            };
                            icons::paint_sized(
                                ui.painter(),
                                pos2(dr.left() + 18.0, dr.center().y),
                                IconKind::Trash,
                                15.0,
                                dfg,
                            );
                            ui.painter().text(
                                pos2(dr.left() + 36.0, dr.center().y),
                                Align2::LEFT_CENTER,
                                "Delete browsing data",
                                FontId::proportional(12.5),
                                dfg,
                            );
                            icons::paint_sized(
                                ui.painter(),
                                pos2(dr.right() - 14.0, dr.center().y),
                                IconKind::ExternalLink,
                                13.0,
                                p.text_discarded,
                            );
                            if dresp
                                .on_hover_text("Clear browsing history")
                                .clicked()
                            {
                                page_state.history_selected.clear();
                                page_state.history_menu_for = None;
                                actions.push(UiAction::ClearHistory);
                            }
                        });
                },
            );

            // Vertical divider between rail and cards
            let div_x = body_rect.left() + rail_w;
            ui.painter().line_segment(
                [pos2(div_x, body_rect.top()), pos2(div_x, body_rect.bottom())],
                Stroke::new(1.0, p.border),
            );

            // Main scrollable history cards
            ScrollArea::vertical()
                .id_salt(Id::unique("internal_history_scroll"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin::symmetric(28, 20))
                        .show(ui, |ui| {
                            let avail = ui.available_width();
                            let col_w = avail.min(780.0);
                            let side_pad = ((avail - col_w) * 0.5).max(0.0);

                            ui.horizontal(|ui| {
                                if side_pad > 0.0 {
                                    ui.add_space(side_pad);
                                }
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);

                                    let q = page_state.history_filter.trim().to_ascii_lowercase();
                                    let mut groups: Vec<(String, Vec<(usize, &HistoryEntry)>)> =
                                        Vec::new();
                                    for (orig_idx, entry) in history.iter().enumerate().rev() {
                                        if !q.is_empty()
                                            && !entry.title.to_ascii_lowercase().contains(&q)
                                            && !entry.url.to_ascii_lowercase().contains(&q)
                                        {
                                            continue;
                                        }
                                        let header =
                                            format_history_date_header(entry.timestamp_unix);
                                        if let Some((_, list)) =
                                            groups.iter_mut().find(|(h, _)| h == &header)
                                        {
                                            list.push((orig_idx, entry));
                                        } else {
                                            groups.push((header, vec![(orig_idx, entry)]));
                                        }
                                    }

                                    if groups.is_empty() {
                                        Frame::new()
                                            .fill(p.surface_elevated)
                                            .stroke(Stroke::new(1.0, p.border))
                                            .corner_radius(CornerRadius::same(10))
                                            .inner_margin(Margin::symmetric(20, 28))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.vertical_centered(|ui| {
                                                    let (ir, _) = ui.allocate_exact_size(
                                                        Vec2::splat(30.0),
                                                        Sense::hover(),
                                                    );
                                                    icons::paint_sized(
                                                        ui.painter(),
                                                        ir.center(),
                                                        IconKind::Clock,
                                                        22.0,
                                                        p.text_discarded,
                                                    );
                                                    ui.add_space(6.0);
                                                    let msg = if history.is_empty() {
                                                        "Your browsing history is empty."
                                                    } else {
                                                        "No history entries match your search."
                                                    };
                                                    ui.label(
                                                        RichText::new(msg)
                                                            .size(13.0)
                                                            .color(p.text_secondary),
                                                    );
                                                });
                                            });
                                        return;
                                    }

                                    for (date_header, entries) in groups {
                                        Frame::new()
                                            .fill(p.surface_elevated)
                                            .stroke(Stroke::new(1.0, p.border))
                                            .corner_radius(CornerRadius::same(10))
                                            .inner_margin(Margin::ZERO)
                                            .show(ui, |ui| {
                                                ui.set_width(col_w);

                                                // Card date header
                                                Frame::new()
                                                    .inner_margin(Margin::symmetric(18, 12))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(&date_header)
                                                                .size(14.0)
                                                                .strong()
                                                                .color(p.text_primary),
                                                        );
                                                    });

                                                let (div_r, _) = ui.allocate_exact_size(
                                                    Vec2::new(col_w, 1.0),
                                                    Sense::hover(),
                                                );
                                                ui.painter().line_segment(
                                                    [
                                                        pos2(div_r.left(), div_r.center().y),
                                                        pos2(div_r.right(), div_r.center().y),
                                                    ],
                                                    Stroke::new(1.0, p.border),
                                                );

                                                // Entry rows
                                                for (orig_idx, entry) in entries {
                                                    show_history_entry_row(
                                                        ui,
                                                        p,
                                                        orig_idx,
                                                        entry,
                                                        page_state,
                                                        actions,
                                                    );
                                                }
                                            });
                                        ui.add_space(16.0);
                                    }
                                });
                            });
                        });
                });
        },
    );
}

fn show_history_entry_row(
    ui: &mut Ui,
    p: &Palette,
    orig_idx: usize,
    entry: &HistoryEntry,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    let checked = page_state.history_selected.contains(&orig_idx);
    let menu_open = page_state.history_menu_for == Some(orig_idx);

    let (row_r, row_resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
    if row_resp.hovered() || checked {
        ui.painter().rect_filled(
            row_r,
            CornerRadius::ZERO,
            if checked {
                p.surface_active
            } else {
                p.surface_hover
            },
        );
    }

    // Checkbox (16x16 rounded)
    let cb_r = Rect::from_center_size(
        pos2(row_r.left() + 22.0, row_r.center().y),
        Vec2::splat(15.0),
    );
    let cb_resp = ui.interact(cb_r, Id::unique(("hist_cb", orig_idx)), Sense::click());
    ui.painter().rect(
        cb_r,
        CornerRadius::same(3),
        if checked { p.accent } else { Color32::TRANSPARENT },
        Stroke::new(
            1.4,
            if checked {
                p.accent
            } else if cb_resp.hovered() {
                p.text_primary
            } else {
                p.text_secondary
            },
        ),
        StrokeKind::Inside,
    );
    if checked {
        let c = cb_r.center();
        let st = Stroke::new(1.7, Color32::WHITE);
        ui.painter()
            .line_segment([pos2(c.x - 3.2, c.y + 0.1), pos2(c.x - 0.9, c.y + 2.5)], st);
        ui.painter()
            .line_segment([pos2(c.x - 0.9, c.y + 2.5), pos2(c.x + 3.4, c.y - 2.3)], st);
    }
    if cb_resp.clicked() {
        if checked {
            page_state.history_selected.remove(&orig_idx);
        } else {
            page_state.history_selected.insert(orig_idx);
        }
    }

    // Time label ("6:36 PM")
    let time_str = format_time_12h(entry.timestamp_unix);
    ui.painter().text(
        pos2(cb_r.right() + 14.0, row_r.center().y),
        Align2::LEFT_CENTER,
        if time_str.is_empty() { "—" } else { &time_str },
        FontId::proportional(11.5),
        p.text_secondary,
    );

    // Globe icon
    let icon_x = cb_r.right() + 86.0;
    icons::paint_sized(
        ui.painter(),
        pos2(icon_x, row_r.center().y),
        IconKind::Globe,
        14.0,
        p.text_secondary,
    );

    // Right-side overflow menu button
    let more_r = Rect::from_center_size(
        pos2(row_r.right() - 20.0, row_r.center().y),
        Vec2::splat(24.0),
    );
    let more_resp = ui.interact(more_r, Id::unique(("hist_more", orig_idx)), Sense::click());
    if more_resp.hovered() || menu_open {
        ui.painter()
            .rect_filled(more_r, CornerRadius::same(5), p.surface_active);
    }
    icons::paint_sized(
        ui.painter(),
        more_r.center(),
        IconKind::DotsVertical,
        14.0,
        if more_resp.hovered() || menu_open {
            p.text_primary
        } else {
            p.text_secondary
        },
    );
    if more_resp.on_hover_text("More actions").clicked() {
        page_state.history_menu_for = if menu_open { None } else { Some(orig_idx) };
    }

    // Title + muted domain
    let text_left = icon_x + 18.0;
    let text_right = more_r.left() - 10.0;
    let avail_w = (text_right - text_left).max(40.0);
    let domain = entry
        .url
        .split("://")
        .nth(1)
        .unwrap_or(&entry.url)
        .split('/')
        .next()
        .unwrap_or(&entry.url);
    let mut title_disp = if entry.title.trim().is_empty() {
        entry.url.clone()
    } else {
        entry.title.clone()
    };
    let max_title = 44;
    if title_disp.chars().count() > max_title {
        title_disp = format!("{}...", title_disp.chars().take(max_title - 3).collect::<String>());
    }
    let link_r = Rect::from_min_max(
        pos2(text_left, row_r.top()),
        pos2(text_left + avail_w, row_r.bottom()),
    );
    let link_resp = ui
        .interact(link_r, Id::unique(("hist_open", orig_idx)), Sense::click())
        .on_hover_text(&entry.url);
    if link_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let title_galley = ui.painter().layout_no_wrap(
        title_disp,
        FontId::proportional(12.5),
        if link_resp.hovered() {
            p.accent
        } else {
            p.text_primary
        },
    );
    let title_w = title_galley.size().x;
    let t_y = row_r.center().y - title_galley.size().y * 0.5;
    ui.painter()
        .with_clip_rect(link_r)
        .galley(pos2(text_left, t_y), title_galley, p.text_primary);
    if text_left + title_w + 16.0 < text_right {
        ui.painter().with_clip_rect(link_r).text(
            pos2(text_left + title_w + 10.0, row_r.center().y),
            Align2::LEFT_CENTER,
            domain,
            FontId::proportional(11.5),
            p.text_secondary,
        );
    }
    if link_resp.clicked() {
        actions.push(UiAction::NavigateUrl(entry.url.clone()));
    }

    // Inline overflow menu strip
    if menu_open {
        ui.horizontal(|ui| {
            ui.add_space(text_left - row_r.left());
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui.small_button("Open in new tab").clicked() {
                actions.push(UiAction::OpenNewTabWithUrl(entry.url.clone()));
                page_state.history_menu_for = None;
            }
            if ui.small_button("Copy link").clicked() {
                actions.push(UiAction::ContextCopyText(entry.url.clone()));
                page_state.history_menu_for = None;
            }
            if ui
                .small_button(RichText::new("Remove").color(p.danger))
                .clicked()
            {
                page_state.history_selected.remove(&orig_idx);
                page_state.history_menu_for = None;
                actions.push(UiAction::RemoveHistoryEntries(vec![orig_idx]));
            }
        });
        ui.add_space(4.0);
    }
}

fn download_file_icon(filename: &str, p: &Palette) -> (IconKind, Color32) {
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "zip" | "tar" | "gz" | "xz" | "7z" | "rar" | "bz2" | "zst" | "iso" | "dmg" | "appimage"
        | "deb" | "rpm" => (IconKind::FileZip, Color32::from_rgb(0xE8, 0x8B, 0x4A)),
        "mp4" | "mkv" | "webm" | "mov" | "avi" => {
            (IconKind::FileVideo, Color32::from_rgb(0xB0, 0x7C, 0xFF))
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => {
            (IconKind::FileAudio, Color32::from_rgb(0xF0, 0x6A, 0x8A))
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => {
            (IconKind::FileImage, Color32::from_rgb(0x52, 0xC4, 0x8A))
        }
        "sh" | "bash" | "zsh" | "fish" => (IconKind::Terminal, Color32::from_rgb(0x6E, 0xB5, 0xA8)),
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "json" | "toml" | "yaml" | "yml" | "html"
        | "css" | "c" | "cpp" | "h" | "go" | "java" | "sql" | "xml" => {
            (IconKind::FileCode, Color32::from_rgb(0x5E, 0x9B, 0xFF))
        }
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "csv" | "xlsx" | "pptx" | "epub" => {
            (IconKind::FileText, p.accent)
        }
        _ => (IconKind::File, p.text_secondary),
    }
}

fn dl_action_icon_btn(
    ui: &mut Ui,
    p: &Palette,
    _id: impl std::hash::Hash + std::fmt::Debug,
    kind: IconKind,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), p.surface_hover);
    }
    let tint = if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    icons::paint_sized(ui.painter(), rect.center(), kind, 15.0, tint);
    resp.on_hover_text(tooltip)
}

fn show_downloads_page(
    ui: &mut Ui,
    p: &Palette,
    downloads: &[DownloadEntry],
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    // Full-width top header bar: "Download history" | centered search | "Clear all"
    Frame::new()
        .inner_margin(Margin::symmetric(24, 16))
        .show(ui, |ui| {
            let full_w = ui.available_width();
            let search_w = (full_w - 300.0).clamp(200.0, 520.0);
            let row_h = 36.0;
            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, row_h), Sense::hover());

            // Left title
            ui.painter().text(
                pos2(row_rect.left(), row_rect.center().y),
                Align2::LEFT_CENTER,
                "Download history",
                FontId::proportional(17.5),
                p.text_primary,
            );

            // Centered search pill
            let search_rect = Rect::from_center_size(
                pos2(row_rect.center().x, row_rect.center().y),
                Vec2::new(search_w, 34.0),
            );
            let search_id = Id::unique("downloads_search_input");
            let is_focused = ui.ctx().memory(|m| m.has_focus(search_id));
            let border_col = if is_focused { p.accent } else { p.border_contrast };
            ui.painter().rect(
                search_rect,
                CornerRadius::same(8),
                p.surface_elevated,
                Stroke::new(if is_focused { 1.5 } else { 1.0 }, border_col),
                StrokeKind::Inside,
            );
            icons::paint_sized(
                ui.painter(),
                pos2(search_rect.left() + 16.0, search_rect.center().y),
                IconKind::Search,
                14.5,
                if is_focused { p.accent } else { p.text_secondary },
            );
            let edit_rect = Rect::from_min_max(
                pos2(search_rect.left() + 32.0, search_rect.top()),
                pos2(search_rect.right() - 12.0, search_rect.bottom()),
            );
            let mut edit_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::left_to_right(Align::Center)),
            );
            let resp = edit_ui.add(
                TextEdit::singleline(&mut page_state.downloads_filter)
                    .id(search_id)
                    .frame(Frame::NONE)
                    .font(FontId::proportional(13.0))
                    .align(Align2::LEFT_CENTER)
                    .hint_text("Search download history")
                    .desired_width(f32::INFINITY),
            );
            if resp.hovered() || resp.has_focus() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }

            // Right "Clear all" outlined button
            let clear_w = 82.0;
            let clear_rect = Rect::from_center_size(
                pos2(row_rect.right() - clear_w * 0.5, row_rect.center().y),
                Vec2::new(clear_w, 32.0),
            );
            let clear_resp =
                ui.interact(clear_rect, Id::unique("dl_clear_all_btn"), Sense::click());
            let clear_bg = if clear_resp.hovered() {
                p.surface_hover
            } else {
                p.surface_elevated
            };
            ui.painter().rect(
                clear_rect,
                CornerRadius::same(7),
                clear_bg,
                Stroke::new(
                    1.0,
                    if clear_resp.hovered() {
                        p.danger
                    } else {
                        p.border_contrast
                    },
                ),
                StrokeKind::Inside,
            );
            ui.painter().text(
                clear_rect.center(),
                Align2::CENTER_CENTER,
                "Clear all",
                FontId::proportional(12.5),
                if clear_resp.hovered() {
                    p.danger
                } else {
                    p.text_primary
                },
            );
            if clear_resp.clicked() && !downloads.is_empty() {
                actions.push(UiAction::ClearDownloads);
            }
        });

    // Subtle hairline separator under header
    let sep_w = ui.available_width();
    let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(sep_w, 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(sep_rect.left(), sep_rect.center().y),
            pos2(sep_rect.right(), sep_rect.center().y),
        ],
        Stroke::new(1.0, p.border),
    );

    ScrollArea::vertical()
        .id_salt(Id::unique("internal_downloads_scroll"))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    let avail = ui.available_width();
                    let col_w = avail.min(720.0);
                    let side_pad = ((avail - col_w) * 0.5).max(0.0);

                    ui.horizontal(|ui| {
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        ui.vertical(|ui| {
                            ui.set_width(col_w);

                            // Filter pills row (status + file type)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                for &sf in DownloadStatusFilter::ALL {
                                    let sel = page_state.downloads_status_filter == sf;
                                    if pill_btn(ui, p, sf.label(), sel).clicked() {
                                        page_state.downloads_status_filter = sf;
                                    }
                                }
                                ui.add_space(6.0);
                                let (dv, _) = ui.allocate_exact_size(Vec2::new(1.0, 18.0), Sense::hover());
                                ui.painter().line_segment(
                                    [pos2(dv.center().x, dv.top()), pos2(dv.center().x, dv.bottom())],
                                    Stroke::new(1.0, p.border_contrast),
                                );
                                ui.add_space(6.0);
                                for &tf in DownloadTypeFilter::ALL {
                                    let sel = page_state.downloads_type_filter == tf;
                                    if pill_btn(ui, p, tf.label(), sel).clicked() {
                                        page_state.downloads_type_filter = tf;
                                    }
                                }
                            });
                            ui.add_space(18.0);

                            let q = page_state.downloads_filter.trim().to_ascii_lowercase();
                            let filtered: Vec<&DownloadEntry> = downloads
                                .iter()
                                .filter(|dl| {
                                    let matches_q = q.is_empty()
                                        || dl.filename.to_ascii_lowercase().contains(&q)
                                        || dl.url.to_ascii_lowercase().contains(&q);
                                    if !matches_q {
                                        return false;
                                    }
                                    let is_del = dl.is_deleted();
                                    let matches_status = match page_state.downloads_status_filter {
                                        DownloadStatusFilter::All => true,
                                        DownloadStatusFilter::Completed => {
                                            dl.state == DownloadState::Completed && !is_del
                                        }
                                        DownloadStatusFilter::InProgress => {
                                            dl.state == DownloadState::InProgress
                                        }
                                        DownloadStatusFilter::Canceled => {
                                            dl.state == DownloadState::Canceled
                                        }
                                        DownloadStatusFilter::Deleted => is_del,
                                    };
                                    matches_status
                                        && page_state
                                            .downloads_type_filter
                                            .matches_filename(&dl.filename)
                                })
                                .collect();

                            if filtered.is_empty() {
                                Frame::new()
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(20, 28))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.vertical_centered(|ui| {
                                            let (icon_r, _) = ui.allocate_exact_size(
                                                Vec2::splat(32.0),
                                                Sense::hover(),
                                            );
                                            icons::paint_sized(
                                                ui.painter(),
                                                icon_r.center(),
                                                IconKind::Download,
                                                24.0,
                                                p.text_discarded,
                                            );
                                            ui.add_space(6.0);
                                            let msg = if downloads.is_empty() {
                                                "No downloads yet."
                                            } else {
                                                "No downloads match your current filter."
                                            };
                                            ui.label(
                                                RichText::new(msg)
                                                    .size(13.0)
                                                    .color(p.text_secondary),
                                            );
                                        });
                                    });
                                return;
                            }

                            // Group downloads by formatted date header while preserving order
                            let mut groups: Vec<(String, Vec<&DownloadEntry>)> = Vec::new();
                            for dl in filtered {
                                let header = format_date_header(dl.timestamp_unix);
                                if let Some((_, items)) =
                                    groups.iter_mut().find(|(h, _)| h == &header)
                                {
                                    items.push(dl);
                                } else {
                                    groups.push((header, vec![dl]));
                                }
                            }

                            for (date_header, items) in groups {
                                ui.label(
                                    RichText::new(date_header)
                                        .size(12.5)
                                        .color(p.text_secondary),
                                );
                                ui.add_space(8.0);

                                for dl in items {
                                    show_download_card(ui, p, dl, actions);
                                    ui.add_space(8.0);
                                }
                                ui.add_space(12.0);
                            }
                        });
                    });
                });
        });
}

fn show_download_card(
    ui: &mut Ui,
    p: &Palette,
    dl: &DownloadEntry,
    actions: &mut Vec<UiAction>,
) {
    let is_deleted = dl.is_deleted();
    let is_canceled = dl.state == DownloadState::Canceled;
    let is_active = dl.state == DownloadState::InProgress;
    let file_exists = dl.state == DownloadState::Completed && !is_deleted;

    let card_h = if is_active { 66.0 } else { 56.0 };
    let card_w = ui.available_width();
    let (card_rect, card_resp) =
        ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());

    let hover_t = ui.ctx().animate_bool_with_time(
        Id::unique(("dl_card_hov", dl.id)),
        card_resp.hovered(),
        0.12,
    );
    let bg = lerp_color(p.surface_elevated, p.surface_hover, hover_t * 0.6);
    ui.painter().rect(
        card_rect,
        CornerRadius::same(10),
        bg,
        Stroke::new(1.0, p.border),
        StrokeKind::Inside,
    );

    // Left file-type icon badge
    let (icon_kind, raw_tint) = download_file_icon(&dl.filename, p);
    let icon_tint = if is_deleted || is_canceled {
        p.text_discarded
    } else {
        raw_tint
    };
    let badge_rect = Rect::from_center_size(
        pos2(card_rect.left() + 30.0, card_rect.center().y),
        Vec2::splat(30.0),
    );
    let badge_bg = Color32::from_rgba_unmultiplied(icon_tint.r(), icon_tint.g(), icon_tint.b(), 28);
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(7), badge_bg);
    icons::paint_sized(ui.painter(), badge_rect.center(), icon_kind, 17.0, icon_tint);

    // Right-side action buttons area
    let action_area_w = if is_active { 132.0 } else if file_exists { 104.0 } else { 72.0 };
    let actions_rect = Rect::from_min_max(
        pos2(card_rect.right() - action_area_w - 10.0, card_rect.top()),
        pos2(card_rect.right() - 10.0, card_rect.bottom()),
    );
    let mut act_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(actions_rect)
            .layout(egui::Layout::right_to_left(Align::Center)),
    );
    act_ui.spacing_mut().item_spacing.x = 4.0;
    if dl_action_icon_btn(&mut act_ui, p, ("dl_rm", dl.id), IconKind::Close, "Remove from history")
        .clicked()
    {
        actions.push(UiAction::RemoveDownload(dl.id));
    }
    if is_active {
        if dl.is_paused {
            if dl_action_icon_btn(&mut act_ui, p, ("dl_res", dl.id), IconKind::Play, "Resume")
                .clicked()
            {
                actions.push(UiAction::DownloadResume(dl.id));
            }
        } else if dl_action_icon_btn(&mut act_ui, p, ("dl_pau", dl.id), IconKind::Pause, "Pause")
            .clicked()
        {
            actions.push(UiAction::DownloadPause(dl.id));
        }
        if dl_action_icon_btn(&mut act_ui, p, ("dl_can", dl.id), IconKind::Close, "Cancel download")
            .clicked()
        {
            actions.push(UiAction::DownloadCancel(dl.id));
        }
    } else if file_exists
        && dl_action_icon_btn(
            &mut act_ui,
            p,
            ("dl_dir", dl.id),
            IconKind::Folder,
            "Show in folder",
        )
        .clicked()
    {
        actions.push(UiAction::OpenDownloadFolder(dl.path.clone()));
    }
    if !dl.url.is_empty()
        && dl_action_icon_btn(
            &mut act_ui,
            p,
            ("dl_lnk", dl.id),
            IconKind::Link,
            "Copy download link",
        )
        .clicked()
    {
        actions.push(UiAction::ContextCopyText(dl.url.clone()));
    }

    // Center filename + status + optional progress bar
    let text_rect = Rect::from_min_max(
        pos2(badge_rect.right() + 14.0, card_rect.top() + 8.0),
        pos2(actions_rect.left() - 10.0, card_rect.bottom() - 8.0),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::left_to_right(Align::Center)),
    );
    text_ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let max_name_chars = 54;
            let short_name = if dl.filename.chars().count() > max_name_chars {
                format!(
                    "{}...",
                    dl.filename.chars().take(max_name_chars - 3).collect::<String>()
                )
            } else {
                dl.filename.clone()
            };
            if file_exists {
                let mut rt = RichText::new(&short_name)
                    .size(13.0)
                    .underline()
                    .color(p.accent);
                if dl.filename.is_empty() {
                    rt = RichText::new("download").size(13.0).color(p.text_primary);
                }
                let link_resp = ui
                    .add(Button::new(rt).frame(false))
                    .on_hover_text(dl.path.to_string_lossy().as_ref());
                if link_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if link_resp.clicked() {
                    actions.push(UiAction::OpenDownloadFile(dl.path.clone()));
                }
            } else if is_deleted {
                ui.label(
                    RichText::new(&short_name)
                        .size(13.0)
                        .strikethrough()
                        .color(p.text_discarded),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Deleted").size(12.0).color(p.text_secondary));
            } else if is_canceled {
                ui.label(
                    RichText::new(&short_name)
                        .size(13.0)
                        .color(p.text_secondary),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Canceled").size(12.0).color(p.text_discarded));
            } else {
                ui.label(RichText::new(&short_name).size(13.0).color(p.text_primary));
                if dl.is_paused {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Paused").size(11.5).color(p.text_secondary));
                }
            }
        });

        if is_active {
            ui.add_space(4.0);
            let bar_w = ui.available_width().max(80.0);
            let (bar_r, _) = ui.allocate_exact_size(Vec2::new(bar_w, 4.0), Sense::hover());
            paint_download_progress_bar(ui, bar_r, dl, p);
            ui.add_space(2.0);
            let meta = format_download_meta(dl);
            ui.label(RichText::new(meta).size(11.0).color(p.text_secondary));
        }
    });
}

fn show_discards(
    ui: &mut Ui,
    state: &BrowserState,
    p: &Palette,
    actions: &mut Vec<UiAction>,
) {
    page_header(ui, p, "TELEMETRY // MEMORY", "Tab Discards & LRU");

    let live_count = state
        .tabs()
        .filter(|t| !t.url.is_empty() && t.lifecycle != TabLifecycle::Discarded)
        .count();
    let discarded_count = state
        .tabs()
        .filter(|t| t.lifecycle == TabLifecycle::Discarded)
        .count();
    let total_blocked: u64 = state.tabs().map(|t| t.blocked_count as u64).sum();

    section_card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("LIVE {live_count:02}"))
                    .size(11.5)
                    .monospace()
                    .strong()
                    .color(p.accent),
            );
            ui.add_space(14.0);
            ui.label(
                RichText::new(format!("DISCARDED {discarded_count:02}"))
                    .size(11.5)
                    .monospace()
                    .color(p.text_secondary),
            );
            ui.add_space(14.0);
            ui.label(
                RichText::new(format!("BLOCKED {total_blocked}"))
                    .size(11.5)
                    .monospace()
                    .color(p.text_discarded),
            );
        });
        ui.add_space(8.0);
        // EVA-UI inspired segmented telemetry bar (pure egui, zero JS/CSS)
        let segs = 20usize;
        let max_ref = (live_count + discarded_count).max(6);
        let filled = ((live_count as f32 / max_ref as f32) * segs as f32).round() as usize;
        let bar_w = ui.available_width().clamp(180.0, 520.0);
        let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 12.0), egui::Sense::hover());
        let gap = 3.0;
        let seg_w = (bar_w - gap * (segs as f32 - 1.0)) / segs as f32;
        for i in 0..segs {
            let x = bar_rect.left() + i as f32 * (seg_w + gap);
            let sr = egui::Rect::from_min_size(egui::pos2(x, bar_rect.top()), Vec2::new(seg_w, 12.0));
            let col = if i < filled {
                p.accent
            } else {
                p.surface_elevated
            };
            ui.painter().rect_filled(sr, CornerRadius::same(2), col);
        }
    });
    ui.add_space(12.0);

    section_card(ui, p, |ui| {
        let mut tabs: Vec<_> = state.tabs().collect();
        tabs.sort_by(|a, b| b.last_accessed_seq.cmp(&a.last_accessed_seq));

        for tab in tabs {
            let status = if tab.url.is_empty() {
                "STANDBY"
            } else if tab.lifecycle == TabLifecycle::Discarded {
                "DISCARDED"
            } else {
                "LIVE"
            };
            let status_col = if status == "DISCARDED" {
                p.text_discarded
            } else {
                p.accent
            };

            ui.horizontal(|ui| {
                ui.label(RichText::new(status).size(11.0).monospace().color(status_col));
                ui.label(RichText::new(&tab.title).size(12.5).color(p.text_primary));
                ui.label(
                    RichText::new(format!("blk:{} seq:{}", tab.blocked_count, tab.last_accessed_seq))
                        .size(11.0)
                        .monospace()
                        .color(p.text_secondary),
                );
                if tab.is_discarded() {
                    if pill_btn(ui, p, "Wake", false).clicked() {
                        actions.push(UiAction::ActivateTab(tab.id));
                    }
                } else if !tab.protection.is_active {
                    if pill_btn(ui, p, "Discard", false).clicked() {
                        actions.push(UiAction::DiscardTab(tab.id));
                    }
                }
                let protected = tab.protection.is_user_protected;
                if pill_btn(
                    ui,
                    p,
                    if protected { "Protected" } else { "Protect" },
                    protected,
                )
                .clicked()
                {
                    actions.push(UiAction::ToggleTabProtect(tab.id));
                }
            });
            ui.add_space(SPACING_ITEM);
        }
    });
}

fn show_extensions_page(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    page_header(
        ui,
        p,
        "Install MV3 extensions from a Chrome Web Store URL / ID or load an unpacked folder (--load-extension; restart Shizu to activate in CEF).",
        "Extensions",
    );

    section_card(ui, p, |ui| {
        ui.horizontal(|ui| {
            let resp = ui.add(
                TextEdit::singleline(&mut page_state.extension_path_draft)
                    .hint_text("Chrome Web Store URL, 32-char extension ID, or /path/to/unpacked-extension")
                    .desired_width(400.0),
            );
            if resp.hovered() || resp.has_focus() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            ui.add_space(6.0);
            let submit = pill_btn(ui, p, "Install / Load", true).clicked()
                || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if submit {
                let raw = page_state.extension_path_draft.trim().to_owned();
                if !raw.is_empty() {
                    if let Some(ext_id) = crate::config::extract_webstore_extension_id(&raw) {
                        page_state.extension_status =
                            format!("Downloading & unpacking Chrome Web Store extension {ext_id}…");
                        actions.push(UiAction::InstallWebstoreExtension(ext_id));
                        page_state.extension_path_draft.clear();
                    } else if std::path::Path::new(&raw).join("manifest.json").is_file() {
                        let info = crate::config::read_extension_manifest(&raw);
                        if info.valid && info.manifest_version < 3 {
                            page_state.extension_status = format!(
                                "Warning: '{}' uses Manifest V{} (MV2). CEF 158 / Chrome 151+ only supports MV3.",
                                info.name, info.manifest_version
                            );
                        } else {
                            page_state.extension_status =
                                format!("Loaded: {raw} (restart Shizu to activate in CEF)");
                        }
                        actions.push(UiAction::LoadUnpackedExtension(raw));
                        page_state.extension_path_draft.clear();
                    } else {
                        page_state.extension_status =
                            "Enter a valid Chrome Web Store URL/ID or a folder containing manifest.json".to_owned();
                    }
                }
            }
            ui.add_space(4.0);
            if pill_btn(ui, p, "Browse folder…", false).clicked() {
                actions.push(UiAction::PickExtensionFolder);
            }
        });
        if !page_state.extension_status.is_empty() {
            ui.add_space(6.0);
            let status_col = if page_state.extension_status.starts_with("Warning:")
                || page_state.extension_status.starts_with("Error:")
            {
                p.danger
            } else {
                p.accent
            };
            ui.label(RichText::new(&page_state.extension_status).size(12.0).color(status_col));
        }
    });

    if config.unpacked_extensions.is_empty() {
        section_card(ui, p, |ui| {
            ui.vertical_centered(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                icons::paint_sized(
                    ui.painter(),
                    ir.center(),
                    IconKind::PuzzlePiece,
                    24.0,
                    p.text_discarded,
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No extensions installed yet.")
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
        });
        return;
    }

    for ext_path in &config.unpacked_extensions {
        let info = crate::config::read_extension_manifest(ext_path);
        let is_disabled = config.disabled_extensions.contains(ext_path);
        let is_pinned = config.pinned_extensions.contains(ext_path);
        let badge_col = if is_disabled {
            p.text_discarded
        } else {
            crate::ui::topbar::extension_badge_color(&info.name)
        };
        section_card(ui, p, |ui| {
            ui.horizontal(|ui| {
                let (br, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                crate::ui::topbar::paint_extension_icon(
                    ui,
                    br,
                    &info,
                    badge_col,
                    CornerRadius::same(8),
                    15.0,
                );
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&info.name)
                                .size(14.0)
                                .strong()
                                .color(if is_disabled { p.text_secondary } else { p.text_primary }),
                        );
                        ui.label(
                            RichText::new(format!("v{} · MV{}", info.version, info.manifest_version))
                                .size(11.5)
                                .color(if info.valid && info.manifest_version < 3 {
                                    p.danger
                                } else {
                                    p.text_secondary
                                }),
                        );
                        if info.valid && info.manifest_version < 3 {
                            ui.label(
                                RichText::new("MV2 unsupported in CEF 158 (MV3 required)")
                                    .size(11.0)
                                    .color(p.danger),
                            );
                        }
                    });
                    if !info.description.is_empty() {
                        ui.label(
                            RichText::new(&info.description)
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    }
                    ui.label(
                        RichText::new(ext_path)
                            .size(11.0)
                            .color(p.text_discarded),
                    );
                });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if pill_btn(
                    ui,
                    p,
                    if is_disabled { "Enable" } else { "Enabled" },
                    !is_disabled,
                )
                .clicked()
                {
                    actions.push(UiAction::ToggleEnableExtension(ext_path.clone()));
                }
                if pill_btn(
                    ui,
                    p,
                    if is_pinned { "Pinned" } else { "Pin to toolbar" },
                    is_pinned,
                )
                .clicked()
                {
                    actions.push(UiAction::TogglePinExtension(ext_path.clone()));
                }
                if pill_btn(ui, p, "Open folder", false).clicked() {
                    actions.push(UiAction::OpenDownloadFolder(std::path::PathBuf::from(ext_path)));
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if pill_btn(ui, p, "Remove", false).clicked() {
                        actions.push(UiAction::RemoveUnpackedExtension(ext_path.clone()));
                    }
                });
            });
        });
    }
}

fn show_updates_page(ui: &mut Ui, p: &Palette, actions: &mut Vec<UiAction>) {
    let updater = ui.ctx().data(|d| {
        d.get_temp::<crate::updater::UpdaterHandle>(Id::unique("shizu_updater_handle"))
    });
    let app_status = updater.as_ref().map(|u| u.app_status()).unwrap_or_default();
    let cef_status = updater.as_ref().map(|u| u.cef_status()).unwrap_or_default();
    let any_checking = app_status == crate::updater::UpdateStatus::Checking
        || cef_status == crate::updater::UpdateStatus::Checking;
    let available_urls: Vec<String> = [&app_status, &cef_status]
        .into_iter()
        .filter_map(|s| match s {
            crate::updater::UpdateStatus::Available { url, .. } => Some(url.clone()),
            _ => None,
        })
        .collect();

    // Header row with "Updates" title + "Update all" primary button
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Updates")
                    .size(20.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new("Manage browser and Chromium Embedded Framework runtime updates")
                    .size(12.5)
                    .color(p.text_secondary),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let btn_label = if any_checking {
                "Checking..."
            } else if !available_urls.is_empty() {
                "Update all"
            } else {
                "Check & update all"
            };
            if pill_btn(ui, p, btn_label, !available_urls.is_empty()).clicked() && !any_checking {
                if !available_urls.is_empty() {
                    for u in &available_urls {
                        actions.push(UiAction::OpenNewTabWithUrl(u.clone()));
                    }
                } else {
                    actions.push(UiAction::CheckAllUpdates);
                }
            }
        });
    });
    ui.add_space(16.0);

    // 1. Shizu Browser card
    section_card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Shizu Browser")
                        .size(14.5)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "Installed: v{} · {}",
                        crate::updater::CURRENT_APP_VERSION,
                        app_status.summary()
                    ))
                    .size(12.0)
                    .color(p.text_secondary),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let checking = app_status == crate::updater::UpdateStatus::Checking;
                if let crate::updater::UpdateStatus::Available { url, .. } = &app_status {
                    if pill_btn(ui, p, "Update", true).clicked() {
                        actions.push(UiAction::OpenNewTabWithUrl(url.clone()));
                    }
                    ui.add_space(6.0);
                }
                if pill_btn(ui, p, if checking { "Checking..." } else { "Check" }, false).clicked()
                    && !checking
                {
                    actions.push(UiAction::CheckAppUpdate);
                }
            });
        });
        if let crate::updater::UpdateStatus::Available { notes, .. } = &app_status {
            if !notes.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new(notes).size(11.5).color(p.text_secondary));
            }
        }
    });

    // 2. CEF Runtime card
    section_card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("CEF Runtime (Chromium Embedded Framework)")
                        .size(14.5)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "Installed: {} (Alloy OSR) · {}",
                        crate::updater::CURRENT_CEF_VERSION,
                        cef_status.summary()
                    ))
                    .size(12.0)
                    .color(p.text_secondary),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let checking = cef_status == crate::updater::UpdateStatus::Checking;
                if let crate::updater::UpdateStatus::Available { url, .. } = &cef_status {
                    if pill_btn(ui, p, "Update", true).clicked() {
                        actions.push(UiAction::OpenNewTabWithUrl(url.clone()));
                    }
                    ui.add_space(6.0);
                }
                if pill_btn(ui, p, if checking { "Checking..." } else { "Check" }, false).clicked()
                    && !checking
                {
                    actions.push(UiAction::CheckCefUpdate);
                }
            });
        });
    });
}

fn show_about(ui: &mut Ui, p: &Palette, actions: &mut Vec<UiAction>) {
    page_header(ui, p, "INDEX // INTERNAL", "Shizu Internal URLs");
    section_card(ui, p, |ui| {
        for (url, desc) in [
            ("browser://settings", "Appearance, search engine, LRU & adblock settings"),
            ("browser://extensions", "Load, pin, enable/disable unpacked extensions"),
            ("browser://bookmarks", "Persistent bookmarks manager (Ctrl+Shift+O)"),
            ("browser://history", "Session navigation history (Ctrl+H)"),
            ("browser://downloads", "Downloads queue (Ctrl+J)"),
            ("browser://discards", "Live tab memory & LRU discard controls"),
            ("browser://gpu", "GPU & WebGPU diagnostic status"),
            ("browser://about", "This internal URL index (chrome://chrome-urls)"),
            ("browser://updates", "Check & update Shizu and CEF runtime"),
            ("browser://welcome", "First-run welcome and setup guide"),
        ] {
            ui.horizontal(|ui| {
                if pill_btn(ui, p, url, false).clicked() {
                    actions.push(UiAction::NavigateUrl(url.to_owned()));
                }
                ui.label(RichText::new(desc).size(12.0).color(p.text_secondary));
            });
            ui.add_space(SPACING_ITEM);
        }
    });
}

/// Formats a byte count into human-readable units.
pub(crate) fn paint_download_progress_bar(
    ui: &mut Ui,
    bar_r: Rect,
    dl: &DownloadEntry,
    p: &Palette,
) {
    ui.painter()
        .rect_filled(bar_r, CornerRadius::same(2), p.surface_active);
    let fill_col = if dl.is_paused {
        p.text_secondary
    } else {
        p.accent
    };
    if dl.total_bytes > 0 {
        let frac = (dl.percent() / 100.0).clamp(0.0, 1.0);
        if frac > 0.0 {
            let fill_r = Rect::from_min_size(bar_r.min, Vec2::new(bar_r.width() * frac, bar_r.height()));
            ui.painter()
                .rect_filled(fill_r, CornerRadius::same(2), fill_col);
        }
    } else {
        let seg_w = (bar_r.width() * 0.30).max(16.0).min(bar_r.width());
        let x0 = if dl.is_paused {
            bar_r.left()
        } else {
            let t = ui.ctx().input(|i| i.time);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
            let phase = ((t * 0.85) % 1.0) as f32;
            bar_r.left() + phase * (bar_r.width() - seg_w)
        };
        let fill_r = Rect::from_min_size(pos2(x0, bar_r.top()), Vec2::new(seg_w, bar_r.height()));
        ui.painter()
            .rect_filled(fill_r, CornerRadius::same(2), fill_col);
    }
}

pub(crate) fn format_download_meta(dl: &DownloadEntry) -> String {
    let sp = if !dl.is_paused && dl.speed_bps > 0 {
        format!(" · {}/s", format_bytes(dl.speed_bps))
    } else {
        String::new()
    };
    if dl.total_bytes > 0 {
        format!(
            "{} / {} ({:.0}%){sp}",
            format_bytes(dl.received_bytes),
            format_bytes(dl.total_bytes),
            dl.percent()
        )
    } else {
        format!("{} (downloading…){sp}", format_bytes(dl.received_bytes))
    }
}

pub(crate) fn format_bytes(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b < 1024.0 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Bilinearly samples a 3×3 RGB color grid at normalized coordinates `(u, v)` in `0..=1`.
fn sample_grid_3x3(grid: &[[u8; 3]; 9], u: f32, v: f32, alpha: u8) -> Color32 {
    let u = u.clamp(0.0, 1.0) * 2.0;
    let v = v.clamp(0.0, 1.0) * 2.0;
    let c0 = (u.floor() as usize).min(1);
    let r0 = (v.floor() as usize).min(1);
    let fu = u - c0 as f32;
    let fv = v - r0 as f32;
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let sample_ch = |ch: usize| {
        let top = lerp(grid[r0 * 3 + c0][ch] as f32, grid[r0 * 3 + c0 + 1][ch] as f32, fu);
        let bot = lerp(
            grid[(r0 + 1) * 3 + c0][ch] as f32,
            grid[(r0 + 1) * 3 + c0 + 1][ch] as f32,
            fu,
        );
        lerp(top, bot, fv).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(sample_ch(0), sample_ch(1), sample_ch(2), alpha)
}

/// Helper to paint a rounded 3×3 gradient mesh inside an arbitrary `Rect`.
fn paint_mesh_in_rect(ui: &Ui, rect: Rect, grid: &[[u8; 3]; 9], alpha: u8, radius: u8) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let r = (radius as f32).min(rect.width() * 0.5).min(rect.height() * 0.5);
    let mut mesh = egui::Mesh::default();
    let sample_at = |pt: egui::Pos2| {
        let u = (pt.x - rect.left()) / rect.width();
        let v = (pt.y - rect.top()) / rect.height();
        sample_grid_3x3(grid, u, v, alpha)
    };
    // Center fan hub
    let center = rect.center();
    mesh.colored_vertex(center, sample_at(center));

    // Rounded-rect perimeter (top-right, bottom-right, bottom-left, top-left arcs)
    let mut ring: Vec<egui::Pos2> = Vec::with_capacity(40);
    let segs = 6usize;
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -std::f32::consts::FRAC_PI_2, 0.0),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0, std::f32::consts::FRAC_PI_2),
        (pos2(rect.left() + r, rect.bottom() - r), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (pos2(rect.left() + r, rect.top() + r), std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];
    for (c, a0, a1) in corners {
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            ring.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
        }
    }
    let n = ring.len() as u32;
    for &pt in &ring {
        mesh.colored_vertex(pt, sample_at(pt));
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    ui.painter().add(mesh);
}

/// Paints a rounded swatch chip with a 3-stop horizontal gradient.
fn paint_swatch_chip(ui: &Ui, rect: Rect, stops: [[u8; 3]; 3], radius: u8) {
    let grid: [[u8; 3]; 9] = [
        stops[0], stops[1], stops[2],
        stops[0], stops[1], stops[2],
        stops[0], stops[1], stops[2],
    ];
    paint_mesh_in_rect(ui, rect, &grid, 255, radius);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
        StrokeKind::Inside,
    );
}

/// Draws a crisp recognizable vector logo for each search engine badge.
fn paint_search_engine_logo(ui: &Ui, rect: Rect, engine: crate::config::SearchEngine) {
    use crate::config::SearchEngine;
    let p = ui.painter();
    let c = rect.center();
    let s = rect.height().min(rect.width()) * 0.56;
    let r = s * 0.5;

    match engine {
        SearchEngine::Google => {
            // Soft white pill tile with 4-color Google 'G' arcs
            p.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(0xF6, 0xF8, 0xFC));
            let stroke_w = (s * 0.22).max(3.5);
            let arc = |a0: f32, a1: f32, col: Color32| {
                let mut pts = Vec::with_capacity(10);
                for i in 0..=9 {
                    let t = i as f32 / 9.0;
                    let a = a0 + (a1 - a0) * t;
                    pts.push(pos2(c.x + a.cos() * r * 0.78, c.y + a.sin() * r * 0.78));
                }
                p.add(egui::Shape::line(pts, Stroke::new(stroke_w, col)));
            };
            arc(-0.35, 0.85, Color32::from_rgb(0x42, 0x85, 0xF4)); // blue
            arc(0.85, 2.35, Color32::from_rgb(0x34, 0xA8, 0x53)); // green
            arc(2.35, 3.65, Color32::from_rgb(0xFB, 0xBC, 0x05)); // yellow
            arc(3.65, 5.45, Color32::from_rgb(0xEA, 0x43, 0x35)); // red
            // Horizontal bar
            p.line_segment(
                [pos2(c.x - r * 0.05, c.y), pos2(c.x + r * 0.86, c.y)],
                Stroke::new(stroke_w * 0.92, Color32::from_rgb(0x42, 0x85, 0xF4)),
            );
        }
        SearchEngine::DuckDuckGo => {
            // Warm orange circle with clean stylized duck silhouette
            p.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(0xDE, 0x58, 0x33));
            let head = pos2(c.x - r * 0.05, c.y - r * 0.08);
            p.circle_filled(head, r * 0.56, Color32::WHITE);
            p.rect_filled(
                Rect::from_min_max(pos2(c.x - r * 0.42, c.y + r * 0.08), pos2(c.x + r * 0.34, c.y + r * 0.78)),
                CornerRadius::same(4),
                Color32::WHITE,
            );
            // Beak
            p.rect_filled(
                Rect::from_center_size(pos2(c.x + r * 0.42, c.y + r * 0.02), Vec2::new(r * 0.56, r * 0.24)),
                CornerRadius::same(4),
                Color32::from_rgb(0xF6, 0xC3, 0x43),
            );
            // Eye
            p.circle_filled(pos2(c.x + r * 0.14, c.y - r * 0.18), r * 0.10, Color32::from_rgb(0x2B, 0x2B, 0x2B));
            // Green bowtie accent
            p.circle_filled(pos2(c.x - r * 0.12, c.y + r * 0.62), r * 0.16, Color32::from_rgb(0x65, 0xBC, 0x46));
            p.circle_filled(pos2(c.x + r * 0.16, c.y + r * 0.62), r * 0.16, Color32::from_rgb(0x65, 0xBC, 0x46));
        }
        SearchEngine::BraveSearch => {
            // Brave orange tile with crisp geometric white lion shield
            p.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(0xFB, 0x54, 0x2B));
            let shield = vec![
                pos2(c.x, c.y - r * 0.78),
                pos2(c.x + r * 0.58, c.y - r * 0.56),
                pos2(c.x + r * 0.66, c.y + r * 0.02),
                pos2(c.x + r * 0.36, c.y + r * 0.62),
                pos2(c.x, c.y + r * 0.84),
                pos2(c.x - r * 0.36, c.y + r * 0.62),
                pos2(c.x - r * 0.66, c.y + r * 0.02),
                pos2(c.x - r * 0.58, c.y - r * 0.56),
            ];
            p.add(egui::Shape::convex_polygon(shield, Color32::WHITE, Stroke::NONE));
            // Inner geometric brow & nose accents
            let orange = Color32::from_rgb(0xFB, 0x54, 0x2B);
            p.line_segment([pos2(c.x - r * 0.36, c.y - r * 0.28), pos2(c.x - r * 0.12, c.y - r * 0.12)], Stroke::new(2.0, orange));
            p.line_segment([pos2(c.x + r * 0.36, c.y - r * 0.28), pos2(c.x + r * 0.12, c.y - r * 0.12)], Stroke::new(2.0, orange));
            let nose = vec![
                pos2(c.x - r * 0.16, c.y + r * 0.08),
                pos2(c.x + r * 0.16, c.y + r * 0.08),
                pos2(c.x, c.y + r * 0.34),
            ];
            p.add(egui::Shape::convex_polygon(nose, orange, Stroke::NONE));
        }
        SearchEngine::Startpage | SearchEngine::Custom => {
            // Deep indigo tile with Startpage-style magnifying glass + dot accent
            p.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(0x2A, 0x33, 0x6B));
            p.circle_stroke(
                pos2(c.x - r * 0.10, c.y - r * 0.10),
                r * 0.44,
                Stroke::new(2.6, Color32::from_rgb(0x7B, 0x8F, 0xFF)),
            );
            p.line_segment(
                [pos2(c.x + r * 0.22, c.y + r * 0.22), pos2(c.x + r * 0.56, c.y + r * 0.56)],
                Stroke::new(3.0, Color32::from_rgb(0x7B, 0x8F, 0xFF)),
            );
            p.circle_filled(pos2(c.x - r * 0.10, c.y - r * 0.10), r * 0.16, Color32::WHITE);
        }
    }
}

/// Draws a full-width centered CTA button with smooth hover interpolation.
fn welcome_primary_btn(ui: &mut Ui, id_salt: &str, label: &str, height: f32, base: Color32, hover: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let t = ui.ctx().animate_bool_with_time(Id::unique(id_salt), resp.hovered(), 0.14);
    let fill = lerp_color(base, hover, t);
    let lift = -1.0 * t;
    let draw_rect = rect.translate(Vec2::new(0.0, lift));
    ui.painter().rect_filled(draw_rect, CornerRadius::same(10), fill);
    ui.painter().text(
        draw_rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.5),
        Color32::WHITE,
    );
    resp
}

/// Draws a clean back button with a Phosphor `ArrowLeft` icon (no Unicode tofu).
fn welcome_back_btn(ui: &mut Ui, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(72.0, 26.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(Id::unique("welcome_back_hover"), resp.hovered(), 0.12);
    let fg = lerp_color(p.text_secondary, Color32::WHITE, t);
    icons::paint_sized(
        ui.painter(),
        pos2(rect.left() + 8.0 - t * 2.0, rect.center().y),
        IconKind::ArrowLeft,
        14.0,
        fg,
    );
    ui.painter().text(
        pos2(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Back",
        FontId::proportional(13.0),
        fg,
    );
    resp
}

/// Arc-inspired 3-step first-run onboarding page (`browser://welcome`).
fn show_welcome_page(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    actions: &mut Vec<UiAction>,
) {
    use crate::config::{GradientTheme, SearchEngine};

    let step_id = Id::unique("shizu_welcome_step");
    let prev_step_id = Id::unique("shizu_welcome_prev_step");
    let step_time_id = Id::unique("shizu_welcome_step_time");
    let mut step = ui.ctx().data(|d| d.get_temp::<u8>(step_id).unwrap_or(0));
    let mut prev_step = ui.ctx().data(|d| d.get_temp::<u8>(prev_step_id).unwrap_or(step));
    let now = ui.ctx().input(|i| i.time);
    let mut changed_at = ui.ctx().data(|d| d.get_temp::<f64>(step_time_id).unwrap_or(now - 1.0));

    let anim_t = ((now - changed_at) / 0.28).clamp(0.0, 1.0) as f32;
    let eased = 1.0 - (1.0 - anim_t).powi(3);
    if anim_t < 1.0 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    let slide_dir = if step >= prev_step { 1.0 } else { -1.0 };
    let slide_y = (1.0 - eased) * 14.0 * slide_dir;

    let full_rect = ui.max_rect();
    // Palette sampled directly from the Shizu icon: cerulean sky blue, crisp cloud white-blue,
    // warm peach-apricot cloud highlight, and deep steel-navy cube tones.
    let hero_grid: [[u8; 3]; 9] = [
        [0x5E, 0x97, 0xC4], [0x4B, 0x7A, 0xA8], [0x33, 0x52, 0x74],
        [0x9C, 0xC1, 0xDA], [0x6B, 0x95, 0xB8], [0x46, 0x62, 0x82],
        [0xD8, 0xC0, 0xB4], [0xBA, 0xC6, 0xD2], [0x6E, 0x7B, 0x8F],
    ];
    let swatch = config.gradient_theme.swatch();
    let accent_btn = Color32::from_rgb(0x2E, 0x4E, 0x72);
    let accent_btn_hover = Color32::from_rgb(0x3D, 0x65, 0x91);
    let accent_ring = Color32::from_rgb(0x78, 0xB4, 0xE6);

    // Paint ambient rounded backdrop matching card radius
    paint_mesh_in_rect(ui, full_rect, &hero_grid, if step == 0 { 255 } else { 225 }, 12);

    // Animated step indicator dots at top-center
    let dots_y = full_rect.top() + 28.0;
    for i in 0..3u8 {
        let active = i == step;
        let dot_t = ui.ctx().animate_bool_with_time(Id::unique(("welcome_dot", i)), active, 0.18);
        let dx = (i as f32 - 1.0) * 20.0;
        let w = 7.0 + dot_t * 14.0;
        let dot_rect = Rect::from_center_size(pos2(full_rect.center().x + dx, dots_y), Vec2::new(w, 7.0));
        let c = Color32::from_rgba_unmultiplied(255, 255, 255, (115.0 + dot_t * 130.0) as u8);
        ui.painter().rect_filled(dot_rect, CornerRadius::same(4), c);
    }

    if step == 0 {
        let center = pos2(full_rect.center().x, full_rect.center().y + slide_y);
        let text_alpha = (eased * 255.0).round() as u8;

        // Crisp Shizu logo centered cleanly with NO background circle
        let logo_size = 92.0;
        let logo_rect = Rect::from_center_size(pos2(center.x, center.y - 116.0), Vec2::splat(logo_size));
        if let Some(tex) = crate::ui::viewport::shizu_logo_texture(ui.ctx()) {
            ui.painter().image(
                tex.id(),
                logo_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::from_rgba_unmultiplied(255, 255, 255, text_alpha),
            );
        }

        // Generously spaced headline & slogan (zero overlap with icon)
        let headline_color = Color32::from_rgba_unmultiplied(255, 255, 255, text_alpha);
        ui.painter().text(
            pos2(center.x, center.y - 24.0),
            Align2::CENTER_CENTER,
            "Browse lighter.",
            FontId::proportional(38.0),
            headline_color,
        );
        ui.painter().text(
            pos2(center.x, center.y + 22.0),
            Align2::CENTER_CENTER,
            "Think clearer.",
            FontId::proportional(38.0),
            headline_color,
        );
        ui.painter().text(
            pos2(center.x, center.y + 66.0),
            Align2::CENTER_CENTER,
            "A calm, fast browser crafted around your focus.",
            FontId::proportional(14.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, (eased * 225.0).round() as u8),
        );

        // Compact rounded arrow CTA button with smooth hover lift
        let btn_rect = Rect::from_center_size(pos2(center.x, center.y + 116.0), Vec2::new(66.0, 42.0));
        let resp = ui.allocate_rect(btn_rect, Sense::click());
        let hover_t = ui.ctx().animate_bool_with_time(Id::unique("welcome_go_hover"), resp.hovered(), 0.14);
        let draw_btn = btn_rect.translate(Vec2::new(0.0, -1.5 * hover_t));
        let bg = lerp_color(accent_btn, accent_btn_hover, hover_t);
        ui.painter().rect_filled(draw_btn, CornerRadius::same(11), bg);
        ui.painter().rect_stroke(
            draw_btn,
            CornerRadius::same(11),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, (38.0 + hover_t * 42.0) as u8)),
            StrokeKind::Inside,
        );
        icons::paint_sized(
            ui.painter(),
            pos2(draw_btn.center().x + hover_t * 2.0, draw_btn.center().y),
            IconKind::ArrowRight,
            18.0,
            Color32::WHITE,
        );
        if resp.clicked() {
            prev_step = step;
            step = 1;
            changed_at = now;
        }
    } else {
        // Centered split-pane card for steps 1 & 2 with subtle entrance slide
        let card_w = (full_rect.width() - 96.0).clamp(580.0, 820.0);
        let card_h = (full_rect.height() - 104.0).clamp(390.0, 490.0);
        let card_rect = Rect::from_center_size(
            pos2(full_rect.center().x, full_rect.center().y + 10.0 + slide_y),
            Vec2::new(card_w, card_h),
        );
        ui.painter().rect_filled(
            card_rect,
            CornerRadius::same(18),
            Color32::from_rgba_unmultiplied(0x16, 0x1B, 0x24, 240),
        );
        ui.painter().rect_stroke(
            card_rect,
            CornerRadius::same(18),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            StrokeKind::Inside,
        );

        let left_w = (card_w * 0.41).clamp(245.0, 320.0);
        let left_rect = Rect::from_min_max(card_rect.min, pos2(card_rect.left() + left_w, card_rect.bottom()));
        let right_rect = Rect::from_min_max(pos2(left_rect.right(), card_rect.top()), card_rect.max);

        ui.painter().line_segment(
            [pos2(left_rect.right(), card_rect.top() + 20.0), pos2(left_rect.right(), card_rect.bottom() - 20.0)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
        );
        ui.painter().rect_filled(
            right_rect,
            CornerRadius { nw: 0, ne: 18, sw: 0, se: 18 },
            Color32::from_rgba_unmultiplied(255, 255, 255, 8),
        );

        if step == 1 {
            let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect.shrink(34.0)));
            left_ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                if welcome_back_btn(ui, p).clicked() {
                    prev_step = step;
                    step = 0;
                    changed_at = now;
                }
                ui.add_space(20.0);
                ui.label(
                    RichText::new("Pick your\nsearch engine.")
                        .size(28.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Choose what powers searches from your address bar. Google is selected by default, and you can switch anytime in Settings.")
                        .size(13.0)
                        .color(Color32::from_rgba_unmultiplied(255, 255, 255, 178)),
                );
                ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
                    if welcome_primary_btn(ui, "welcome_next_btn", "Next", 42.0, accent_btn, accent_btn_hover).clicked() {
                        prev_step = step;
                        step = 2;
                        changed_at = now;
                    }
                });
            });

            let engines: &[(SearchEngine, &str, &str)] = &[
                (SearchEngine::Google, "Google", "Default · fast & comprehensive"),
                (SearchEngine::DuckDuckGo, "DuckDuckGo", "Private search without tracking"),
                (SearchEngine::BraveSearch, "Brave Search", "Independent index & privacy"),
                (SearchEngine::Startpage, "Startpage", "Google results, private wrapper"),
            ];
            let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect.shrink(34.0)));
            right_ui.with_layout(egui::Layout::top_down(Align::Center), |ui| {
                ui.add_space(18.0);
                for &(engine, name, desc) in engines {
                    let selected = config.search_engine == engine;
                    let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 64.0), Sense::click());
                    let sel_t = ui.ctx().animate_bool_with_time(Id::unique(("welcome_eng_sel", engine as u8)), selected, 0.16);
                    let hov_t = ui.ctx().animate_bool_with_time(Id::unique(("welcome_eng_hov", engine as u8)), resp.hovered() && !selected, 0.12);
                    let fill = lerp_color(
                        lerp_color(Color32::from_rgba_unmultiplied(255, 255, 255, 10), Color32::from_rgba_unmultiplied(255, 255, 255, 20), hov_t),
                        Color32::from_rgba_unmultiplied(0x2E, 0x4E, 0x72, 92),
                        sel_t,
                    );
                    let stroke_col = lerp_color(
                        Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                        accent_ring,
                        sel_t,
                    );
                    ui.painter().rect(
                        row_rect,
                        CornerRadius::same(12),
                        fill,
                        Stroke::new(1.0 + 0.5 * sel_t, stroke_col),
                        StrokeKind::Inside,
                    );

                    // Animated radio dot
                    let radio_c = pos2(row_rect.left() + 24.0, row_rect.center().y);
                    ui.painter().circle_stroke(
                        radio_c,
                        8.5,
                        Stroke::new(1.5, lerp_color(Color32::from_rgba_unmultiplied(255, 255, 255, 110), accent_ring, sel_t)),
                    );
                    if sel_t > 0.02 {
                        ui.painter().circle_filled(radio_c, 4.8 * sel_t, accent_ring);
                    }

                    ui.painter().text(
                        pos2(row_rect.left() + 46.0, row_rect.center().y - 9.0),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(14.5),
                        Color32::WHITE,
                    );
                    ui.painter().text(
                        pos2(row_rect.left() + 46.0, row_rect.center().y + 10.0),
                        Align2::LEFT_CENTER,
                        desc,
                        FontId::proportional(11.5),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 162),
                    );

                    // Crisp vector brand logo badge on the right
                    let badge_rect = Rect::from_min_max(
                        pos2(row_rect.right() - 56.0, row_rect.center().y - 22.0),
                        pos2(row_rect.right() - 12.0, row_rect.center().y + 22.0),
                    );
                    paint_search_engine_logo(ui, badge_rect, engine);

                    if resp.clicked() {
                        actions.push(UiAction::SetSearchEngine(engine));
                    }
                    ui.add_space(10.0);
                }
            });
        } else {
            let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect.shrink(34.0)));
            left_ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                if welcome_back_btn(ui, p).clicked() {
                    prev_step = step;
                    step = 1;
                    changed_at = now;
                }
                ui.add_space(20.0);
                ui.label(
                    RichText::new("Add some flair\nwith a theme.")
                        .size(28.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Pick a gradient palette for your tabs and chrome, or let Shizu adapt smoothly to the site you're viewing.")
                        .size(13.0)
                        .color(Color32::from_rgba_unmultiplied(255, 255, 255, 178)),
                );
                ui.add_space(20.0);
                let mut adaptive = config.adaptive_gradient;
                if ui.checkbox(&mut adaptive, RichText::new("Adaptive gradient").size(13.0).color(Color32::WHITE)).changed() {
                    actions.push(UiAction::ToggleAdaptiveGradient);
                }
                ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
                    if welcome_primary_btn(ui, "welcome_finish_btn", "Get started", 42.0, accent_btn, accent_btn_hover).clicked() {
                        actions.push(UiAction::CompleteOnboarding);
                    }
                });
            });

            let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect.shrink(34.0)));
            right_ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                let preview_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 74.0));
                ui.advance_cursor_after_rect(preview_rect);
                paint_swatch_chip(ui, preview_rect, swatch, 12);
                let mock_tab = Rect::from_min_size(
                    pos2(preview_rect.left() + 14.0, preview_rect.center().y - 16.0),
                    Vec2::new(150.0, 32.0),
                );
                ui.painter().rect(
                    mock_tab,
                    CornerRadius::same(8),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 68)),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    pos2(mock_tab.left() + 12.0, mock_tab.center().y),
                    Align2::LEFT_CENTER,
                    config.gradient_theme.label(),
                    FontId::proportional(12.5),
                    Color32::WHITE,
                );
                ui.add_space(16.0);

                let avail_w = ui.available_width();
                let gap = 10.0;
                let col_w = (avail_w - gap) * 0.5;
                for pair in GradientTheme::ALL.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &theme in pair {
                            let selected = config.gradient_theme == theme;
                            let (tile_rect, resp) = ui.allocate_exact_size(Vec2::new(col_w, 48.0), Sense::click());
                            let sel_t = ui.ctx().animate_bool_with_time(Id::unique(("welcome_thm_sel", theme as u8)), selected, 0.16);
                            let hov_t = ui.ctx().animate_bool_with_time(Id::unique(("welcome_thm_hov", theme as u8)), resp.hovered() && !selected, 0.12);
                            let fill = lerp_color(
                                lerp_color(Color32::from_rgba_unmultiplied(255, 255, 255, 11), Color32::from_rgba_unmultiplied(255, 255, 255, 22), hov_t),
                                Color32::from_rgba_unmultiplied(0x2E, 0x4E, 0x72, 96),
                                sel_t,
                            );
                            let stroke_col = lerp_color(
                                Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                                accent_ring,
                                sel_t,
                            );
                            ui.painter().rect(
                                tile_rect,
                                CornerRadius::same(10),
                                fill,
                                Stroke::new(1.0 + 0.5 * sel_t, stroke_col),
                                StrokeKind::Inside,
                            );

                            let chip_rect = Rect::from_min_size(
                                pos2(tile_rect.left() + 8.0, tile_rect.center().y - 14.0),
                                Vec2::new(40.0, 28.0),
                            );
                            paint_swatch_chip(ui, chip_rect, theme.swatch(), 6);
                            ui.painter().text(
                                pos2(chip_rect.right() + 10.0, tile_rect.center().y),
                                Align2::LEFT_CENTER,
                                theme.label(),
                                FontId::proportional(12.5),
                                Color32::WHITE,
                            );
                            if resp.clicked() {
                                actions.push(UiAction::SetGradientTheme(theme));
                            }
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        }
    }

    ui.ctx().data_mut(|d| {
        d.insert_temp(step_id, step);
        d.insert_temp(prev_step_id, prev_step);
        d.insert_temp(step_time_id, changed_at);
    });
}

/// Helper to avoid unused `TabId` warning in non-cef builds if needed.
#[allow(dead_code)]
fn _keep_tab_id(_id: TabId) {}
