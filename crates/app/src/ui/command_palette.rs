//! Keyboard-first command palette (`Ctrl+K` / `Cmd+K`).
//!
//! Strictly reactive: repaints only on input or open/close state changes (zero idle CPU).

use core::BrowserState;
use egui::{Align, CornerRadius, Frame, Id, Key, Layout, Margin, RichText, Stroke, TextEdit};

use crate::platform::PRIMARY_MODIFIER_NAME;
use crate::theme::{Palette, CHROME_RADIUS, MODAL_RADIUS};
use crate::ui::UiAction;

/// State for the `Ctrl+K` / `Cmd+K` command palette overlay.
#[derive(Clone, Debug, Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub focus_requested: bool,
}

impl CommandPaletteState {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.query.clear();
            self.selected = 0;
            self.focus_requested = true;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.focus_requested = false;
    }
}

struct PaletteEntry {
    kind: &'static str,
    label: String,
    detail: String,
    action: UiAction,
}

fn contains_ascii_icase(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len())
        .any(|w| w.iter().zip(nb).all(|(a, b)| a.to_ascii_lowercase() == *b))
}

fn truncate_ellipsis(s: &str, max_chars: usize) -> std::borrow::Cow<'_, str> {
    if s.chars().count() <= max_chars {
        return std::borrow::Cow::Borrowed(s);
    }
    let cut = s
        .char_indices()
        .nth(max_chars.saturating_sub(1))
        .map_or(s.len(), |(i, _)| i);
    std::borrow::Cow::Owned(format!("{}…", &s[..cut]))
}

fn build_entries(state: &BrowserState, query: &str) -> Vec<PaletteEntry> {
    const MAX_ENTRIES: usize = 12;
    let q = query.trim().to_ascii_lowercase();
    let matches = |label: &str, detail: &str| {
        q.is_empty() || contains_ascii_icase(label, &q) || contains_ascii_icase(detail, &q)
    };

    let mut entries = Vec::with_capacity(MAX_ENTRIES);

    // Open tabs (filter before allocating; stop at MAX_ENTRIES).
    for tab in state.tabs() {
        if entries.len() >= MAX_ENTRIES {
            return entries;
        }
        let label_ref = if tab.title.is_empty() {
            tab.url.as_str()
        } else {
            tab.title.as_str()
        };
        if matches(label_ref, tab.url.as_str()) {
            entries.push(PaletteEntry {
                kind: "TAB",
                label: label_ref.to_owned(),
                detail: tab.url.clone(),
                action: UiAction::ActivateTab(tab.id),
            });
        }
    }

    // Workspaces
    for ws in state.workspaces() {
        if entries.len() >= MAX_ENTRIES {
            return entries;
        }
        let (live, total) = state.workspace_tab_counts(ws.id);
        let exempt = if ws.exempt_from_discard { " · kept" } else { "" };
        if q.is_empty() || contains_ascii_icase(&ws.name, &q) {
            entries.push(PaletteEntry {
                kind: "WS",
                label: format!("Switch to workspace: {}", ws.name),
                detail: format!("{live}/{total} live{exempt}"),
                action: UiAction::SwitchWorkspace(ws.id),
            });
        }
    }

    // Built-in actions
    let active_ws = state.active_workspace_id();
    let active_ws_exempt = state
        .workspace(active_ws)
        .is_some_and(|w| w.exempt_from_discard);

    let static_actions: Vec<(&'static str, String, String, UiAction)> = vec![
        ("ACT", "New Tab".to_owned(), format!("{PRIMARY_MODIFIER_NAME}+T"), UiAction::NewTab),
        (
            "ACT",
            "Reopen Closed Tab".to_owned(),
            format!("{PRIMARY_MODIFIER_NAME}+Shift+T"),
            UiAction::ReopenClosedTab,
        ),
        (
            "ACT",
            "Toggle Sidebar".to_owned(),
            format!("{PRIMARY_MODIFIER_NAME}+B"),
            UiAction::ToggleSidebar,
        ),
        (
            "ACT",
            "Find in Page".to_owned(),
            format!("{PRIMARY_MODIFIER_NAME}+F"),
            UiAction::OpenFind,
        ),
        (
            "ACT",
            "Toggle Adblock for Current Site".to_owned(),
            "Shields".to_owned(),
            UiAction::ToggleSiteBlocking,
        ),
        (
            "ACT",
            if active_ws_exempt {
                "Allow Auto-Discard in Current Workspace".to_owned()
            } else {
                "Exempt Current Workspace from Auto-Discard".to_owned()
            },
            "LRU Discarder".to_owned(),
            UiAction::ToggleWorkspaceDiscardExempt(active_ws),
        ),
        (
            "ACT",
            "Export Session JSON...".to_owned(),
            "Portable backup".to_owned(),
            UiAction::ExportSession,
        ),
        (
            "ACT",
            "Import Session JSON...".to_owned(),
            "Restore backup".to_owned(),
            UiAction::ImportSession,
        ),
        (
            "GO",
            "Settings".to_owned(),
            "browser://settings".to_owned(),
            UiAction::OpenInternal {
                url: "browser://settings",
                title: "Settings",
            },
        ),
        (
            "GO",
            "Bookmarks".to_owned(),
            "browser://bookmarks".to_owned(),
            UiAction::OpenInternal {
                url: "browser://bookmarks",
                title: "Bookmarks",
            },
        ),
        (
            "GO",
            "History".to_owned(),
            "browser://history".to_owned(),
            UiAction::OpenInternal {
                url: "browser://history",
                title: "History",
            },
        ),
        (
            "GO",
            "Downloads".to_owned(),
            "browser://downloads".to_owned(),
            UiAction::OpenInternal {
                url: "browser://downloads",
                title: "Downloads",
            },
        ),
        (
            "GO",
            "Tab Discards".to_owned(),
            "browser://discards".to_owned(),
            UiAction::OpenInternal {
                url: "browser://discards",
                title: "Tab Discards",
            },
        ),
        (
            "ACT",
            "Toggle Fullscreen".to_owned(),
            "F11".to_owned(),
            UiAction::ToggleFullscreen,
        ),
        (
            "ACT",
            "Print Page".to_owned(),
            "Ctrl+P".to_owned(),
            UiAction::PrintPage,
        ),
        (
            "ACT",
            "Save Page as PDF".to_owned(),
            "Export PDF".to_owned(),
            UiAction::SaveAsPdf,
        ),
        (
            "ACT",
            "Open Video in mpv".to_owned(),
            "Hardware decode fallback".to_owned(),
            UiAction::OpenCurrentInMpv,
        ),
        (
            "ACT",
            "Import Bookmarks (HTML)".to_owned(),
            "Chrome / Firefox / Edge".to_owned(),
            UiAction::ImportBookmarksHtml,
        ),
        (
            "ACT",
            "Export Bookmarks (HTML)".to_owned(),
            "Netscape bookmark file".to_owned(),
            UiAction::ExportBookmarksHtml,
        ),
        (
            "ACT",
            "Import Passwords (CSV)".to_owned(),
            "Local vault (0600)".to_owned(),
            UiAction::ImportPasswordsCsv,
        ),
    ];

    for (kind, label, detail, action) in static_actions {
        if matches(&label, &detail) {
            entries.push(PaletteEntry {
                kind,
                label,
                detail,
                action,
            });
        }
    }

    entries.truncate(12);
    entries
}

/// Renders the centered command palette modal if `palette.open` is `true`.
pub fn show_command_palette(
    ctx: &egui::Context,
    p: &Palette,
    state: &BrowserState,
    palette: &mut CommandPaletteState,
    actions: &mut Vec<UiAction>,
) {
    if !palette.open {
        return;
    }

    let entries = build_entries(state, &palette.query);
    if !entries.is_empty() {
        palette.selected = palette.selected.min(entries.len() - 1);
    } else {
        palette.selected = 0;
    }

    let mut trigger_action: Option<UiAction> = None;
    let mut should_close = false;

    ctx.input(|i| {
        if i.key_pressed(Key::Escape) {
            should_close = true;
        } else if i.key_pressed(Key::ArrowDown) && !entries.is_empty() {
            palette.selected = (palette.selected + 1) % entries.len();
        } else if i.key_pressed(Key::ArrowUp) && !entries.is_empty() {
            palette.selected = (palette.selected + entries.len() - 1) % entries.len();
        } else if i.key_pressed(Key::Enter) {
            if let Some(entry) = entries.get(palette.selected) {
                trigger_action = Some(entry.action.clone());
                should_close = true;
            }
        }
    });

    if should_close {
        if let Some(act) = trigger_action {
            actions.push(act);
        }
        palette.close();
        return;
    }

    egui::Area::new(Id::unique("shizu_command_palette"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 64.0))
        .show(ctx, |ui| {
            let bg = egui::Color32::from_rgba_unmultiplied(
                p.popover_bg.r(),
                p.popover_bg.g(),
                p.popover_bg.b(),
                245,
            );
            Frame::NONE
                .fill(bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(480.0);

                    let input_id = Id::unique("shizu_command_palette_input");
                    let resp = ui.add(
                        TextEdit::singleline(&mut palette.query)
                            .id(input_id)
                            .hint_text("Type a tab, workspace, or command…")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(8, 6)),
                    );
                    if palette.focus_requested {
                        resp.request_focus();
                        palette.focus_requested = false;
                    }
                    if resp.changed() {
                        palette.selected = 0;
                    }

                    ui.add_space(6.0);
                    if entries.is_empty() {
                        ui.label(
                            RichText::new("No matching tabs or commands")
                                .size(11.5)
                                .color(p.text_secondary),
                        );
                    } else {
                        for (idx, entry) in entries.iter().enumerate() {
                            let is_sel = idx == palette.selected;
                            let fill = if is_sel {
                                p.surface_hover
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 28.0),
                                egui::Sense::click(),
                            );
                            if row_resp.hovered() {
                                palette.selected = idx;
                            }
                            if fill != egui::Color32::TRANSPARENT {
                                ui.painter()
                                    .rect_filled(row_rect, CornerRadius::same(CHROME_RADIUS), fill);
                            }
                            let inner = row_rect.shrink2(egui::vec2(8.0, 0.0));
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.label(
                                        RichText::new(entry.kind)
                                            .size(9.5)
                                            .color(p.accent),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(&entry.label)
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            let detail = truncate_ellipsis(&entry.detail, 30);
                                            ui.label(
                                                RichText::new(detail.as_ref())
                                                    .size(10.0)
                                                    .color(p.text_secondary),
                                            );
                                        },
                                    );
                                },
                            );
                            if row_resp.clicked() {
                                actions.push(entry.action.clone());
                                palette.close();
                                return;
                            }
                        }
                    }
                });
        });
}
