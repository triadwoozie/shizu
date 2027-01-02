//! Brave Origin-inspired `browser://settings` page with 220px rail, 680px centered cards,
//! animated 34x18 pill toggles, ComboBox dropdowns, and live search filtering.

use adblock_engine::AdblockEngine;
use egui::{
    pos2, Align, Button, Color32, ComboBox, CornerRadius, Frame, Id, Layout, Margin, Rect,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};

use crate::config::{
    AccentPreset, BookmarksBarMode, GradientTheme, OzonePlatform, SearchEngine, StartupBehavior,
    TabLayout, ThemeMode, UiConfig,
};
use crate::storage::{
    active_profile_id, downloads_dir, load_profiles, parse_hex_color, PROFILE_COLOR_SWATCHES,
};
use crate::theme::{lerp_color, Palette};
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::InternalPageState;
use crate::ui::UiAction;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SettingsCategory {
    #[default]
    GetStarted,
    Profiles,
    Appearance,
    Shields,
    Privacy,
    SearchEngine,
    Extensions,
    Downloads,
    Languages,
    Performance,
    System,
    Updates,
    About,
}

impl SettingsCategory {
    pub const ALL: &[Self] = &[
        Self::GetStarted,
        Self::Profiles,
        Self::Appearance,
        Self::Shields,
        Self::Privacy,
        Self::SearchEngine,
        Self::Extensions,
        Self::Downloads,
        Self::Languages,
        Self::Performance,
        Self::System,
        Self::Updates,
        Self::About,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::GetStarted => "Get started",
            Self::Profiles => "Profiles",
            Self::Appearance => "Appearance",
            Self::Shields => "Shields",
            Self::Privacy => "Privacy & security",
            Self::SearchEngine => "Search engine",
            Self::Extensions => "Extensions",
            Self::Downloads => "Downloads",
            Self::Languages => "Languages",
            Self::Performance => "Performance",
            Self::System => "System",
            Self::Updates => "Updates",
            Self::About => "About",
        }
    }

    const fn icon(self) -> IconKind {
        match self {
            Self::GetStarted => IconKind::Globe,
            Self::Profiles => IconKind::Users,
            Self::Appearance => IconKind::Sliders,
            Self::Shields => IconKind::Shield,
            Self::Privacy => IconKind::Lock,
            Self::SearchEngine => IconKind::Search,
            Self::Extensions => IconKind::Folder,
            Self::Downloads => IconKind::Download,
            Self::Languages => IconKind::Globe,
            Self::Performance => IconKind::Cpu,
            Self::System => IconKind::Gear,
            Self::Updates => IconKind::Reload,
            Self::About => IconKind::Info,
        }
    }
}

/// Renders the full-viewport `browser://settings` shell (220px left rail + 680px centered column).
pub fn show_settings_page(
    ui: &mut Ui,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    credentials: &[crate::storage::SavedCredential],
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    if page_state.startup_url_draft.is_empty() && !config.startup_url.is_empty() {
        page_state.startup_url_draft = config.startup_url.clone();
    }
    if page_state.custom_search_draft.is_empty() && !config.custom_search_url.is_empty() {
        page_state.custom_search_draft = config.custom_search_url.clone();
    }
    if page_state.download_dir_draft.is_empty() && !config.custom_download_dir.is_empty() {
        page_state.download_dir_draft = config.custom_download_dir.clone();
    }
    if page_state.language_draft.is_empty() && !config.preferred_language.is_empty() {
        page_state.language_draft = config.preferred_language.clone();
    }

    let q = page_state.settings_search.trim().to_ascii_lowercase();
    let searching = !q.is_empty();
    let total_rect = ui.available_rect_before_wrap();
    let rail_width = 220.0;

    ui.allocate_ui_with_layout(total_rect.size(), Layout::left_to_right(Align::Min), |ui| {
        // Left navigation rail (220px wide, 16px horizontal padding, version pinned at bottom)
        ui.allocate_ui_with_layout(
            Vec2::new(rail_width, total_rect.height()),
            Layout::top_down(Align::Min),
            |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(16, 24))
                    .show(ui, |ui| {
                        ui.set_width(rail_width - 32.0);
                        ui.label(
                            RichText::new("Settings")
                                .size(18.0)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.add_space(16.0);

                        for &cat in SettingsCategory::ALL {
                            let selected = !searching && page_state.settings_category == cat;
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(rail_width - 32.0, 32.0),
                                Sense::click(),
                            );
                            let hover_t = ui.ctx().animate_bool_with_time(
                                Id::unique(("set_rail", cat as u8)),
                                resp.hovered() && !selected,
                                0.12,
                            );
                            let bg = if selected {
                                p.surface_active
                            } else {
                                lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t)
                            };
                            if bg != Color32::TRANSPARENT {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                            }
                            if selected {
                                // Clean highlight fill + icon tint without a vertical side pill.
                            }

                            let fg = if selected {
                                p.text_primary
                            } else if resp.hovered() {
                                p.text_primary
                            } else {
                                p.text_secondary
                            };
                            icons::paint(
                                ui,
                                pos2(rect.left() + 18.0, rect.center().y),
                                cat.icon(),
                                if selected { p.accent } else { fg },
                            );
                            ui.painter().text(
                                pos2(rect.left() + 36.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                cat.label(),
                                egui::FontId::proportional(13.0),
                                fg,
                            );
                            if resp.clicked() {
                                page_state.settings_category = cat;
                                page_state.settings_search.clear();
                            }
                            ui.add_space(2.0);
                        }

                        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                            ui.add_space(4.0);
                        });
                    });
            },
        );

        // Subtle vertical rail divider
        let x = total_rect.left() + rail_width;
        ui.painter().line_segment(
            [pos2(x, total_rect.top()), pos2(x, total_rect.bottom())],
            Stroke::new(1.0, p.border),
        );

        // Main content pane
        ScrollArea::vertical()
            .id_salt(Id::unique("settings_main_scroll"))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(32, 24))
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let col_w = avail.min(680.0);
                        let side_pad = ((avail - col_w) * 0.5).max(0.0);
                        ui.horizontal(|ui| {
                            if side_pad > 0.0 {
                                ui.add_space(side_pad);
                            }
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
                                show_search_bar(ui, p, page_state);
                                ui.add_space(20.0);

                                if searching {
                                    show_search_results(
                                        ui, &q, config, adblock, p, page_state, actions,
                                    );
                                } else {
                                    show_selected_category(
                                        ui,
                                        page_state.settings_category,
                                        config,
                                        adblock,
                                        p,
                                        credentials,
                                        page_state,
                                        actions,
                                    );
                                }
                            });
                        });
                    });
            });
    });
}

fn show_search_bar(ui: &mut Ui, p: &Palette, page_state: &mut InternalPageState) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        p.surface_elevated,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui,
        pos2(rect.left() + 16.0, rect.center().y),
        IconKind::Search,
        p.text_secondary,
    );
    let edit_rect = Rect::from_min_max(
        pos2(rect.left() + 32.0, rect.top()),
        pos2(rect.right() - 12.0, rect.bottom()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(edit_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let resp = child.add(
        TextEdit::singleline(&mut page_state.settings_search)
            .frame(Frame::NONE)
            .font(egui::FontId::proportional(13.5))
            .align(egui::Align2::LEFT_CENTER)
            .hint_text("Search settings")
            .desired_width(f32::INFINITY),
    );
    if resp.hovered() || resp.has_focus() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
}

fn show_search_results(
    ui: &mut Ui,
    q: &str,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    let mut matched = 0usize;
    for &cat in SettingsCategory::ALL {
        let hay = match cat {
            SettingsCategory::GetStarted => "get started startup restore session home url import browser helium zen firefox chrome chromium brave vivaldi cookies tabs bookmarks history passwords logins",
            SettingsCategory::Profiles => "profiles account switch create rename delete separate cookies data",
            SettingsCategory::Appearance => "appearance layout sidebar topbar theme firefox color theme.zip overlay gradient adaptive custom dark light accent bookmarks home autocomplete history tabs zoom compact full url wide address bar",
            SettingsCategory::Shields => "shields adblock tracker cosmetic allowlist filter lists cache",
            SettingsCategory::Privacy => "privacy security https do not track clear browsing data history cookies",
            SettingsCategory::SearchEngine => "search engine duckduckgo brave startpage google custom suggestions",
            SettingsCategory::Extensions => "extensions unpacked load requestcontext chrome web store",
            SettingsCategory::Downloads => "downloads folder save directory auto rename",
            SettingsCategory::Languages => "languages accept language preferred locale",
            SettingsCategory::Performance => "performance memory saver lru live tabs discard idle",
            SettingsCategory::System => "system hardware acceleration webgpu vulkan ozone x11 wayland throttling reset defaults",
            SettingsCategory::Updates => "updates update all shizu cef runtime version check release",
            SettingsCategory::About => "about version cef adblock gpu diagnostics",
        };
        if hay.contains(q) || cat.label().to_ascii_lowercase().contains(q) {
            matched += 1;
            show_selected_category(ui, cat, config, adblock, p, &[], page_state, actions);
            ui.add_space(20.0);
        }
    }
    if matched == 0 {
        settings_card(ui, p, |ui| {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("No settings match your search.")
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ui.add_space(16.0);
        });
    }
}

fn show_selected_category(
    ui: &mut Ui,
    cat: SettingsCategory,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    credentials: &[crate::storage::SavedCredential],
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    // Animate category switch with smooth fade + subtle vertical slide, and give dropdowns a crisp box.
    let anim_cat_id = Id::unique("settings_last_cat");
    let anim_time_id = Id::unique("settings_cat_changed_at");
    let now = ui.ctx().input(|i| i.time);
    let last_cat = ui
        .ctx()
        .data(|d| d.get_temp::<u8>(anim_cat_id).unwrap_or(cat as u8));
    let mut changed_at = ui
        .ctx()
        .data(|d| d.get_temp::<f64>(anim_time_id).unwrap_or(now - 1.0));
    if last_cat != cat as u8 {
        changed_at = now;
        ui.ctx().data_mut(|d| {
            d.insert_temp(anim_cat_id, cat as u8);
            d.insert_temp(anim_time_id, changed_at);
        });
    }
    let t = ((now - changed_at) / 0.18).clamp(0.0, 1.0) as f32;
    let ease = 1.0 - (1.0 - t).powi(3);
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    ui.set_opacity(0.25 + 0.75 * ease);
    ui.add_space((1.0 - ease) * 8.0);

    {
        let w = &mut ui.style_mut().visuals.widgets;
        w.inactive.bg_fill = p.surface_elevated;
        w.inactive.weak_bg_fill = p.surface_elevated;
        w.inactive.bg_stroke = Stroke::new(1.0, p.border_contrast);
        w.inactive.corner_radius = CornerRadius::same(crate::theme::CHROME_RADIUS);
        w.hovered.bg_fill = p.surface_hover;
        w.hovered.weak_bg_fill = p.surface_hover;
        w.hovered.bg_stroke = Stroke::new(1.0, p.border_contrast);
        w.hovered.corner_radius = CornerRadius::same(crate::theme::CHROME_RADIUS);
    }

    ui.label(
        RichText::new(cat.label())
            .size(16.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(10.0);

    match cat {
        SettingsCategory::GetStarted => show_cat_get_started(ui, config, p, page_state, actions),
        SettingsCategory::Profiles => show_cat_profiles(ui, p, page_state, actions),
        SettingsCategory::Appearance => show_cat_appearance(ui, config, p, actions),
        SettingsCategory::Shields => show_cat_shields(ui, config, adblock, p, page_state, actions),
        SettingsCategory::Privacy => {
            show_cat_privacy(ui, config, p, credentials, page_state, actions)
        }
        SettingsCategory::SearchEngine => show_cat_search(ui, config, p, page_state, actions),
        SettingsCategory::Extensions => show_cat_extensions(ui, config, p, page_state, actions),
        SettingsCategory::Downloads => show_cat_downloads(ui, config, p, page_state, actions),
        SettingsCategory::Languages => show_cat_languages(ui, config, p, page_state, actions),
        SettingsCategory::Performance => show_cat_performance(ui, config, p, actions),
        SettingsCategory::System => show_cat_system(ui, config, p, page_state, actions),
        SettingsCategory::Updates => show_cat_updates(ui, config, p, actions),
        SettingsCategory::About => show_cat_about(ui, adblock, p, actions),
    }
}

fn settings_card(ui: &mut Ui, p: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(p.surface_elevated)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn row_divider(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.center().y),
            pos2(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0, p.border),
    );
}

fn settings_row(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    subtitle: Option<&str>,
    control: impl FnOnce(&mut Ui),
) {
    settings_row_reserved(ui, p, title, subtitle, 230.0, control);
}

fn settings_row_reserved(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    subtitle: Option<&str>,
    reserve_w: f32,
    control: impl FnOnce(&mut Ui),
) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_min_height(28.0);
            let avail_w = ui.available_width();
            let left_w = (avail_w - reserve_w - 24.0).max(140.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_max_width(left_w);
                    ui.label(RichText::new(title).size(13.5).color(p.text_primary));
                    if let Some(sub) = subtitle {
                        ui.add(
                            egui::Label::new(RichText::new(sub).size(12.0).color(p.text_secondary))
                                .wrap(),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().slider_width = 160.0;
                    control(ui);
                });
            });
        });
}

/// Crisp fixed-width desktop slider with rounded background track, accent fill, thumb,
/// and non-overlapping formatted value label right beside it.
fn appearance_slider(
    ui: &mut Ui,
    p: &Palette,
    id_salt: &str,
    value: i32,
    min: i32,
    max: i32,
    suffix: &str,
) -> Option<i32> {
    let mut updated = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let track_w = 160.0;
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(track_w, 22.0), Sense::click_and_drag());
        let cy = rect.center().y;
        let pad_x = 7.0;
        let usable_w = (track_w - pad_x * 2.0).max(1.0);
        let span = (max - min).max(1) as f32;
        let mut frac = ((value - min) as f32 / span).clamp(0.0, 1.0);

        if resp.clicked() || resp.dragged() {
            if let Some(pt) = resp.interact_pointer_pos() {
                frac = ((pt.x - (rect.left() + pad_x)) / usable_w).clamp(0.0, 1.0);
                let next = (min as f32 + frac * span).round() as i32;
                let clamped = next.clamp(min, max);
                if clamped != value {
                    updated = Some(clamped);
                }
            }
        }

        let track_r = Rect::from_min_max(
            pos2(rect.left() + pad_x, cy - 2.0),
            pos2(rect.right() - pad_x, cy + 2.0),
        );
        ui.painter()
            .rect_filled(track_r, CornerRadius::same(2), p.surface_active);

        let thumb_x = track_r.left() + usable_w * frac;
        let fill_r = Rect::from_min_max(track_r.min, pos2(thumb_x, track_r.bottom()));
        ui.painter()
            .rect_filled(fill_r, CornerRadius::same(2), p.accent);

        let hov_t = ui.ctx().animate_bool_with_time(
            Id::unique(("app_slider_hov", id_salt)),
            resp.hovered() || resp.dragged(),
            0.075,
        );
        let thumb_r = 6.0 + hov_t * 1.2;
        ui.painter()
            .circle_filled(pos2(thumb_x, cy), thumb_r, p.accent);
        ui.painter()
            .circle_stroke(pos2(thumb_x, cy), thumb_r, Stroke::new(1.5, Color32::WHITE));

        let shown = updated.unwrap_or(value);
        ui.allocate_ui(Vec2::new(44.0, 20.0), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{shown}{suffix}"))
                        .size(12.0)
                        .monospace()
                        .color(p.text_primary),
                );
            });
        });
    });
    updated
}

fn pill_toggle(
    ui: &mut Ui,
    p: &Palette,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    on: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::unique(id_salt), on, 0.095);
    let track_col = lerp_color(p.surface_active, p.accent, t);
    let border_col = lerp_color(p.border_contrast, p.accent, t);
    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        track_col,
        Stroke::new(1.0, border_col),
        egui::StrokeKind::Inside,
    );
    let knob_x = rect.left() + 9.0 + t * 16.0;
    let knob_col = if on { Color32::WHITE } else { p.text_secondary };
    ui.painter()
        .circle_filled(pos2(knob_x, rect.center().y), 6.5, knob_col);
    resp
}

fn action_button(ui: &mut Ui, p: &Palette, label: &str, danger: bool) -> egui::Response {
    let fg = if danger { p.danger } else { p.text_primary };
    let border = if danger { p.danger } else { p.border_contrast };
    ui.add(
        Button::new(RichText::new(label).size(12.5).color(fg))
            .fill(p.surface_active)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 28.0)),
    )
}

fn nested_checkbox(ui: &mut Ui, p: &Palette, checked: &mut bool, label: &str) -> bool {
    let mut changed = false;
    Frame::new()
        .inner_margin(Margin {
            left: 36,
            right: 16,
            top: 4,
            bottom: 6,
        })
        .show(ui, |ui| {
            let row_w = ui.available_width().max(120.0);
            let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 22.0), Sense::click());
            let box_rect = Rect::from_center_size(
                pos2((row_rect.left() + 8.0).round(), row_rect.center().y.round()),
                Vec2::splat(16.0),
            );
            let is_checked = *checked;
            let fill = if is_checked {
                p.accent
            } else if resp.hovered() {
                p.surface_hover
            } else {
                p.surface_elevated
            };
            let stroke_col = if is_checked {
                p.accent
            } else if resp.hovered() {
                p.text_secondary
            } else {
                p.border_contrast
            };
            ui.painter().rect(
                box_rect,
                CornerRadius::same(4),
                fill,
                Stroke::new(1.0, stroke_col),
                egui::StrokeKind::Inside,
            );
            if is_checked {
                let c = box_rect.center();
                let check_stroke = Stroke::new(1.8, Color32::WHITE);
                ui.painter().line_segment(
                    [pos2(c.x - 3.6, c.y + 0.1), pos2(c.x - 1.0, c.y + 2.8)],
                    check_stroke,
                );
                ui.painter().line_segment(
                    [pos2(c.x - 1.0, c.y + 2.8), pos2(c.x + 3.8, c.y - 2.6)],
                    check_stroke,
                );
            }
            let text_col = if is_checked || resp.hovered() {
                p.text_primary
            } else {
                p.text_secondary
            };
            ui.painter().text(
                pos2(box_rect.right() + 10.0, row_rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.5),
                text_col,
            );
            if resp.clicked() {
                *checked = !*checked;
                changed = true;
            }
        });
    changed
}

fn show_cat_profiles(
    ui: &mut Ui,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    let cache_id = Id::unique("settings_profiles_cache");
    let now = ui.ctx().input(|i| i.time);
    let reg = ui
        .ctx()
        .data(|d| d.get_temp::<(f64, crate::storage::ProfileRegistry)>(cache_id))
        .filter(|(ts, _)| (now - *ts) < 2.0)
        .map(|(_, r)| r)
        .unwrap_or_else(|| {
            let loaded = load_profiles();
            ui.ctx()
                .data_mut(|d| d.insert_temp(cache_id, (now, loaded.clone())));
            loaded
        });
    let running_id = active_profile_id();
    let running_prof = reg.profiles.iter().find(|pr| pr.id == running_id);
    let pending_restart = reg.active_profile_id != running_id;

    // Active profile summary card
    settings_card(ui, p, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let color = running_prof
                        .map(|pr| parse_hex_color(&pr.color_hex))
                        .unwrap_or(p.accent);
                    let initial = running_prof
                        .and_then(|pr| pr.name.chars().next())
                        .unwrap_or('D')
                        .to_ascii_uppercase()
                        .to_string();
                    let (avatar_r, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                    ui.painter().circle_filled(avatar_r.center(), 19.0, color);
                    ui.painter().text(
                        avatar_r.center(),
                        egui::Align2::CENTER_CENTER,
                        initial,
                        egui::FontId::proportional(16.0),
                        Color32::WHITE,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        let name = running_prof.map(|pr| pr.name.as_str()).unwrap_or("Default");
                        ui.label(
                            RichText::new(name)
                                .size(15.0)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("Active profile · id: {running_id}"))
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    });
                });
                if pending_restart {
                    ui.add_space(10.0);
                    let target_name = reg
                        .profiles
                        .iter()
                        .find(|pr| pr.id == reg.active_profile_id)
                        .map(|pr| pr.name.as_str())
                        .unwrap_or(reg.active_profile_id.as_str());
                    ui.label(
                        RichText::new(format!("Restart Shizu to switch to \"{target_name}\"."))
                            .size(12.0)
                            .color(p.accent),
                    );
                }
            });
    });

    ui.add_space(16.0);
    ui.label(
        RichText::new("All profiles")
            .size(13.5)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(8.0);

    // List all profiles
    settings_card(ui, p, |ui| {
        let total = reg.profiles.len();
        for (idx, prof) in reg.profiles.iter().enumerate() {
            if idx > 0 {
                row_divider(ui, p);
            }
            let is_running = prof.id == running_id;
            let is_next = prof.id == reg.active_profile_id;
            let color = parse_hex_color(&prof.color_hex);
            let is_renaming = page_state.profile_rename_id.as_deref() == Some(prof.id.as_str());

            Frame::new()
                .inner_margin(Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let initial = prof
                            .name
                            .chars()
                            .next()
                            .unwrap_or('P')
                            .to_ascii_uppercase()
                            .to_string();
                        let (av_r, _) =
                            ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                        ui.painter().circle_filled(av_r.center(), 14.0, color);
                        ui.painter().text(
                            av_r.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(12.5),
                            Color32::WHITE,
                        );
                        ui.add_space(10.0);

                        if is_renaming {
                            ui.add(
                                TextEdit::singleline(&mut page_state.profile_rename_draft)
                                    .desired_width(180.0),
                            );
                        } else {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&prof.name)
                                            .size(13.5)
                                            .color(p.text_primary),
                                    );
                                    if is_running {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Active")
                                                .size(11.0)
                                                .color(p.accent),
                                        );
                                    } else if is_next {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new("Next launch")
                                                .size(11.0)
                                                .color(p.accent),
                                        );
                                    }
                                });
                                ui.label(
                                    RichText::new(if prof.id == "default" {
                                        "Isolated cookies, history, bookmarks & settings (default path)"
                                    } else {
                                        "Isolated cookies, history, bookmarks & settings"
                                    })
                                    .size(11.5)
                                    .color(p.text_secondary),
                                );
                            });
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if is_renaming {
                                if action_button(ui, p, "Cancel", false).clicked() {
                                    page_state.profile_rename_id = None;
                                    page_state.profile_rename_draft.clear();
                                }
                                if action_button(ui, p, "Save", false).clicked() {
                                    let trimmed = page_state.profile_rename_draft.trim().to_owned();
                                    if !trimmed.is_empty() {
                                        actions.push(UiAction::RenameProfile {
                                            id: prof.id.clone(),
                                            name: trimmed,
                                        });
                                    }
                                    page_state.profile_rename_id = None;
                                    page_state.profile_rename_draft.clear();
                                }
                            } else {
                                if prof.id != "default" && total > 1 && !is_running {
                                    if action_button(ui, p, "Delete", true).clicked() {
                                        actions.push(UiAction::DeleteProfile(prof.id.clone()));
                                    }
                                }
                                if action_button(ui, p, "Rename", false).clicked() {
                                    page_state.profile_rename_id = Some(prof.id.clone());
                                    page_state.profile_rename_draft = prof.name.clone();
                                }
                                if !is_next && action_button(ui, p, "Switch", false).clicked() {
                                    actions.push(UiAction::SwitchProfile(prof.id.clone()));
                                    page_state.profile_status = format!(
                                        "Switched active profile to \"{}\". Restart Shizu to load it.",
                                        prof.name
                                    );
                                }
                            }
                        });
                    });
                });
        }
    });

    ui.add_space(16.0);
    ui.label(
        RichText::new("Create profile")
            .size(13.5)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(8.0);

    // Create profile card
    settings_card(ui, p, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        TextEdit::singleline(&mut page_state.new_profile_name)
                            .hint_text("Profile name (e.g. Work, Personal)")
                            .desired_width(220.0),
                    );
                    if resp.hovered() || resp.has_focus() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                    }
                    ui.add_space(10.0);
                    for (i, hex) in PROFILE_COLOR_SWATCHES.iter().enumerate() {
                        let col = parse_hex_color(hex);
                        let selected = page_state.new_profile_color_idx == i;
                        let (sw_r, sw_resp) =
                            ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        ui.painter().circle_filled(sw_r.center(), 8.5, col);
                        if selected {
                            ui.painter().circle_stroke(
                                sw_r.center(),
                                10.5,
                                Stroke::new(1.5, p.text_primary),
                            );
                        } else if sw_resp.hovered() {
                            ui.painter().circle_stroke(
                                sw_r.center(),
                                10.0,
                                Stroke::new(1.0, p.text_secondary),
                            );
                        }
                        if sw_resp.clicked() {
                            page_state.new_profile_color_idx = i;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can_create = !page_state.new_profile_name.trim().is_empty();
                        if action_button(ui, p, "Create", false).clicked() && can_create {
                            let name = page_state.new_profile_name.trim().to_owned();
                            let color_hex = PROFILE_COLOR_SWATCHES
                                .get(page_state.new_profile_color_idx)
                                .copied()
                                .unwrap_or("#5E9BFF")
                                .to_owned();
                            actions.push(UiAction::CreateProfile { name, color_hex });
                            page_state.new_profile_name.clear();
                            page_state.profile_status =
                                "Profile created. Click Switch to use it on next launch."
                                    .to_owned();
                        }
                    });
                });
                if !page_state.profile_status.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(&page_state.profile_status)
                            .size(12.0)
                            .color(p.accent),
                    );
                }
            });
    });
}

fn show_cat_get_started(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "On startup",
            Some("Choose what opens when the browser starts"),
            |ui| {
                let mut current = config.startup_behavior;
                ComboBox::from_id_salt(Id::unique("combo_startup"))
                    .selected_text(current.label())
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            StartupBehavior::NewTab,
                            StartupBehavior::RestoreSession,
                            StartupBehavior::SpecificUrl,
                        ] {
                            if ui
                                .selectable_value(&mut current, opt, opt.label())
                                .clicked()
                            {
                                actions.push(UiAction::SetStartupBehavior(opt));
                            }
                        }
                    });
            },
        );
        if config.startup_behavior == StartupBehavior::SpecificUrl {
            row_divider(ui, p);
            settings_row(ui, p, "Home / startup URL", None, |ui| {
                if action_button(ui, p, "Save", false).clicked() {
                    actions.push(UiAction::SetStartupUrl(
                        page_state.startup_url_draft.trim().to_owned(),
                    ));
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.startup_url_draft)
                        .hint_text("https://example.com")
                        .desired_width(200.0),
                );
            });
        }
    });

    ui.add_space(16.0);
    if !page_state.detected_profiles_loaded {
        page_state.detected_profiles = crate::importer::detect_browser_profiles();
        page_state.detected_profiles_loaded = true;
        if page_state.import_selected_idx >= page_state.detected_profiles.len() {
            page_state.import_selected_idx = 0;
        }
    }

    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Import from another browser",
            Some("Directly import bookmarks, history, open tabs, cookies, and logins from Firefox, Zen, Helium, or Chromium browsers."),
            |ui| {
                if action_button(ui, p, "Rescan", false).clicked() {
                    actions.push(UiAction::RefreshBrowserProfiles);
                }
            },
        );
        row_divider(ui, p);

        if page_state.detected_profiles.is_empty() {
            settings_row(
                ui,
                p,
                "No browser profiles detected",
                Some("Looked in ~/.config/{net.imput.helium,zen,google-chrome,chromium,BraveSoftware,vivaldi} and ~/.mozilla/firefox."),
                |_ui| {},
            );
        } else {
            let sel = page_state
                .import_selected_idx
                .min(page_state.detected_profiles.len() - 1);
            page_state.import_selected_idx = sel;
            let selected_label = page_state.detected_profiles[sel].display_label();

            settings_row(ui, p, "Source profile", None, |ui| {
                ComboBox::from_id_salt(Id::unique("combo_import_profile"))
                    .selected_text(selected_label)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        for (idx, prof) in page_state.detected_profiles.iter().enumerate() {
                            ui.selectable_value(
                                &mut page_state.import_selected_idx,
                                idx,
                                prof.display_label(),
                            );
                        }
                    });
            });
            row_divider(ui, p);

            ui.horizontal_wrapped(|ui| {
                ui.add_space(16.0);
                ui.checkbox(&mut page_state.import_bookmarks, "Bookmarks");
                ui.checkbox(&mut page_state.import_history, "History");
                ui.checkbox(&mut page_state.import_tabs, "Open tabs");
                ui.checkbox(&mut page_state.import_cookies, "Cookies");
                ui.checkbox(&mut page_state.import_passwords, "Logins");
            });
            ui.add_space(10.0);

            settings_row(ui, p, "", None, |ui| {
                let any = page_state.import_bookmarks
                    || page_state.import_history
                    || page_state.import_tabs
                    || page_state.import_cookies
                    || page_state.import_passwords;
                if ui
                    .add_enabled_ui(any, |ui| action_button(ui, p, "Import now", true))
                    .inner
                    .clicked()
                {
                    actions.push(UiAction::ImportFromBrowser {
                        profile_idx: page_state.import_selected_idx,
                        bookmarks: page_state.import_bookmarks,
                        history: page_state.import_history,
                        tabs: page_state.import_tabs,
                        cookies: page_state.import_cookies,
                        passwords: page_state.import_passwords,
                    });
                }
            });
        }

        if !page_state.import_status.is_empty() {
            row_divider(ui, p);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(16.0);
                ui.label(
                    egui::RichText::new(&page_state.import_status)
                        .size(12.0)
                        .color(p.text_secondary),
                );
            });
            ui.add_space(8.0);
        }
    });
}

fn show_cat_appearance(ui: &mut Ui, config: &UiConfig, p: &Palette, actions: &mut Vec<UiAction>) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Tab layout",
            Some("Sidebar or classic horizontal strip"),
            |ui| {
                let mut cur = config.tab_layout;
                ComboBox::from_id_salt(Id::unique("combo_layout"))
                    .selected_text(cur.label())
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            TabLayout::TopbarWithVerticalTabs,
                            TabLayout::VerticalSidebar,
                            TabLayout::HorizontalTopBar,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetTabLayout(opt));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Window controls position",
            Some("Place window buttons on the left or right"),
            |ui| {
                let mut cur = config.window_controls_position;
                ComboBox::from_id_salt(Id::unique("combo_win_ctrl_pos"))
                    .selected_text(cur.label())
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            crate::config::WindowControlsPosition::Left,
                            crate::config::WindowControlsPosition::Right,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetWindowControlsPosition(opt));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Window controls style",
            Some("Standard, macOS traffic lights, close-only, or hidden for tiling WMs"),
            |ui| {
                let mut cur = config.window_controls_style;
                ComboBox::from_id_salt(Id::unique("combo_win_ctrl_style"))
                    .selected_text(cur.label())
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            crate::config::WindowControlsStyle::Standard,
                            crate::config::WindowControlsStyle::TrafficLights,
                            crate::config::WindowControlsStyle::CloseOnly,
                            crate::config::WindowControlsStyle::None,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetWindowControlsStyle(opt));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Theme",
            Some("Translucent chrome color scheme"),
            |ui| {
                let mut cur = config.theme;
                ComboBox::from_id_salt(Id::unique("combo_theme"))
                    .selected_text(cur.label())
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        for opt in [ThemeMode::PureBlack, ThemeMode::Dark, ThemeMode::Light] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetTheme(opt));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        // Unified Theme style dropdown (keeps Appearance clean instead of showing all engines at once)
        let style_id = Id::unique("settings_theme_style_choice");
        let default_style: u8 = if !config.custom_theme_path.is_empty() {
            2
        } else if config.custom_gradient.enabled {
            1
        } else {
            0
        };
        let mut style_choice = ui
            .ctx()
            .data(|d| d.get_temp::<u8>(style_id).unwrap_or(default_style));
        let style_label = match style_choice {
            1 => "Custom gradient",
            2 => "Firefox Color (.zip)",
            _ => "Gradient presets",
        };
        settings_row(
            ui,
            p,
            "Theme style",
            Some("Choose how your browser chrome gradient is styled"),
            |ui| {
                ComboBox::from_id_salt(Id::unique("combo_theme_style"))
                    .selected_text(style_label)
                    .width(176.0)
                    .show_ui(ui, |ui| {
                        for (idx, lbl) in [
                            (0u8, "Gradient presets"),
                            (1u8, "Custom gradient"),
                            (2u8, "Firefox Color (.zip)"),
                        ] {
                            if ui.selectable_label(style_choice == idx, lbl).clicked() {
                                style_choice = idx;
                                ui.ctx().data_mut(|d| d.insert_temp(style_id, idx));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        match style_choice {
            1 => {
                Frame::new()
                    .inner_margin(Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        show_custom_gradient_maker(ui, config, p, actions);
                    });
                row_divider(ui, p);
            }
            2 => {
                settings_row(
                    ui,
                    p,
                    "Theme file",
                    Some(if config.custom_theme_path.is_empty() {
                        "Load a Firefox Color theme.zip or manifest.json"
                    } else {
                        config.custom_theme_path.as_str()
                    }),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if action_button(ui, p, "Load theme.zip", false).clicked() {
                                actions.push(UiAction::LoadFirefoxTheme("theme.zip".to_owned()));
                            }
                            if !config.custom_theme_path.is_empty()
                                && action_button(ui, p, "Clear", false).clicked()
                            {
                                actions.push(UiAction::ClearFirefoxTheme);
                            }
                        });
                    },
                );
                row_divider(ui, p);
            }
            _ => {
                settings_row(
                    ui,
                    p,
                    "Gradient presets",
                    Some("Zen-style multi-stop background wash (zero blur cost)"),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            for &g in GradientTheme::ALL {
                                let selected =
                                    !config.custom_gradient.enabled && config.gradient_theme == g;
                                let [c0, c1, c2] = g.swatch();
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(28.0, 20.0), Sense::click());
                                paint_rounded_gradient_swatch(ui.painter(), rect, 6.0, c0, c1, c2);
                                let stroke_col = if selected {
                                    p.accent
                                } else if resp.hovered() {
                                    p.text_secondary
                                } else {
                                    p.border_contrast
                                };
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(6),
                                    Stroke::new(if selected { 2.0 } else { 1.0 }, stroke_col),
                                    egui::StrokeKind::Inside,
                                );
                                if resp.on_hover_text(g.label()).clicked() {
                                    actions.push(UiAction::SetGradientTheme(g));
                                }
                            }
                        });
                    },
                );
                row_divider(ui, p);
            }
        }

        // Standalone Adaptive gradient toggle
        settings_row(
            ui,
            p,
            "Adaptive gradient",
            Some("Smoothly match the chrome gradient to the active webpage's colors"),
            |ui| {
                if pill_toggle(ui, p, "tog_adaptive_grad", config.adaptive_gradient).clicked() {
                    actions.push(UiAction::ToggleAdaptiveGradient);
                }
            },
        );
        row_divider(ui, p);

        // Chrome-only Stickers overlay manager (never enters the webpage area)
        let editing_stickers = crate::ui::stickers::is_editing(ui.ctx());
        settings_row(
            ui,
            p,
            "Stickers",
            Some("Place movable, resizable images on browser chrome (never covers webpages)"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if action_button(ui, p, "Add sticker", false).clicked() {
                        actions.push(UiAction::AddSticker);
                    }
                    if !config.stickers.is_empty()
                        && action_button(
                            ui,
                            p,
                            if editing_stickers {
                                "Done"
                            } else {
                                "Edit mode"
                            },
                            editing_stickers,
                        )
                        .clicked()
                    {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(crate::ui::stickers::edit_mode_id(), !editing_stickers)
                        });
                    }
                });
            },
        );
        for (idx, sticker) in config.stickers.iter().enumerate() {
            let fname = std::path::Path::new(&sticker.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&sticker.path)
                .to_owned();
            row_divider(ui, p);
            settings_row(ui, p, &fname, None, |ui| {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if action_button(ui, p, "Remove", false).clicked() {
                        actions.push(UiAction::RemoveSticker(idx));
                    }
                    let mut op = sticker.opacity_pct as i32;
                    if ui
                        .add(
                            egui::Slider::new(&mut op, 10..=100)
                                .suffix("%")
                                .show_value(true),
                        )
                        .changed()
                    {
                        let mut next = sticker.clone();
                        next.opacity_pct = op.clamp(10, 100) as u8;
                        actions.push(UiAction::UpdateSticker {
                            index: idx,
                            sticker: next,
                            persist: true,
                        });
                    }
                });
            });
        }
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Accent color",
            Some("Swatches or custom #RRGGBB highlight color"),
            |ui| {
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for &preset in AccentPreset::ALL_SWATCHES {
                            let [r, g, b] = preset.rgb(p.is_dark, &config.custom_accent_hex);
                            let col = Color32::from_rgb(r, g, b);
                            let selected = config.accent == preset;
                            let (sr, sresp) =
                                ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            ui.painter().circle_filled(sr.center(), 9.0, col);
                            if selected {
                                ui.painter().circle_stroke(
                                    sr.center(),
                                    10.5,
                                    Stroke::new(1.8, p.text_primary),
                                );
                            } else if sresp.hovered() {
                                ui.painter().circle_stroke(
                                    sr.center(),
                                    10.5,
                                    Stroke::new(1.2, p.border_contrast),
                                );
                            }
                            if sresp.on_hover_text(preset.label()).clicked() {
                                actions.push(UiAction::SetAccent(preset));
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 28.0),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let hex_id = Id::unique("custom_accent_hex_draft");
                            let mut draft = ui.ctx().data(|d| {
                                d.get_temp::<String>(hex_id)
                                    .unwrap_or_else(|| config.custom_accent_hex.clone())
                            });
                            let resp = ui.add(
                                TextEdit::singleline(&mut draft)
                                    .hint_text("#5E9BFF")
                                    .desired_width(88.0),
                            );
                            ui.ctx().data_mut(|d| d.insert_temp(hex_id, draft.clone()));
                            if let Some([r, g, b]) = crate::config::parse_accent_hex(&draft) {
                                let (pr, _) =
                                    ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                ui.painter().circle_filled(
                                    pr.center(),
                                    8.0,
                                    Color32::from_rgb(r, g, b),
                                );
                                if (resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || action_button(
                                        ui,
                                        p,
                                        "Apply",
                                        config.accent == AccentPreset::Custom,
                                    )
                                    .clicked()
                                {
                                    let normalized = format!(
                                        "#{}",
                                        draft.trim().trim_start_matches('#').to_ascii_uppercase()
                                    );
                                    actions.push(UiAction::SetCustomAccentHex(normalized));
                                }
                            } else {
                                ui.label(RichText::new("Invalid hex").size(11.0).color(p.danger));
                            }
                        },
                    );
                });
            },
        );
        row_divider(ui, p);

        settings_row(ui, p, "Bookmarks bar", Some("Ctrl+Shift+B"), |ui| {
            let mut cur = config.bookmarks_bar_mode;
            ComboBox::from_id_salt(Id::unique("combo_bm_bar"))
                .selected_text(cur.label())
                .width(160.0)
                .show_ui(ui, |ui| {
                    for opt in [
                        BookmarksBarMode::Always,
                        BookmarksBarMode::NewTabOnly,
                        BookmarksBarMode::Never,
                    ] {
                        if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                            actions.push(UiAction::SetBookmarksBarMode(opt));
                        }
                    }
                });
        });
        row_divider(ui, p);

        settings_row(ui, p, "Show home button", None, |ui| {
            if pill_toggle(ui, p, "tog_home_btn", config.show_home_button).clicked() {
                actions.push(UiAction::ToggleHomeButton);
            }
        });
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Show sidebar button",
            Some("Toggle sidebar button in horizontal toolbar (Ctrl+B still works)"),
            |ui| {
                if pill_toggle(ui, p, "tog_sb_btn", config.show_sidebar_button).clicked() {
                    actions.push(UiAction::ToggleShowSidebarButton);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Show autocomplete suggestions",
            Some("Display local and search suggestions in the address bar"),
            |ui| {
                if pill_toggle(ui, p, "tog_ac_all", config.autocomplete_enabled).clicked() {
                    actions.push(UiAction::ToggleAutocompleteEnabled);
                }
            },
        );
        if config.autocomplete_enabled {
            let mut h = config.autocomplete_history;
            if nested_checkbox(ui, p, &mut h, "Browsing history") {
                actions.push(UiAction::ToggleAutocompleteHistory);
            }
            let mut b = config.autocomplete_bookmarks;
            if nested_checkbox(ui, p, &mut b, "Bookmarks") {
                actions.push(UiAction::ToggleAutocompleteBookmarks);
            }
            let mut o = config.autocomplete_open_tabs;
            if nested_checkbox(ui, p, &mut o, "Open tabs") {
                actions.push(UiAction::ToggleAutocompleteOpenTabs);
            }
            let mut s = config.search_suggestions;
            if nested_checkbox(ui, p, &mut s, "Search suggestions") {
                actions.push(UiAction::ToggleSearchSuggestions);
            }
        }
        row_divider(ui, p);

        settings_row(ui, p, "Always show full URLs", None, |ui| {
            if pill_toggle(ui, p, "tog_full_urls", config.always_show_full_urls).clicked() {
                actions.push(UiAction::ToggleAlwaysShowFullUrls);
            }
        });
        row_divider(ui, p);

        settings_row(ui, p, "Use wide address bar", None, |ui| {
            if pill_toggle(ui, p, "tog_wide_url", config.wide_address_bar).clicked() {
                actions.push(UiAction::ToggleWideAddressBar);
            }
        });
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Window transparency & blur",
            Some("Translucent chrome for compositor blur; turn off for solid opaque background"),
            |ui| {
                if pill_toggle(ui, p, "tog_window_blur", config.window_blur).clicked() {
                    actions.push(UiAction::ToggleWindowBlur);
                }
            },
        );
        row_divider(ui, p);

        settings_row_reserved(
            ui,
            p,
            "Rounding scale",
            Some("Corner radius from Sharp (0px) to Pill (16px)"),
            230.0,
            |ui| {
                if let Some(v) = appearance_slider(
                    ui,
                    p,
                    "rounding",
                    config.rounding_scale_px as i32,
                    0,
                    16,
                    "px",
                ) {
                    actions.push(UiAction::SetRoundingScale(v as u8));
                }
            },
        );
        row_divider(ui, p);

        settings_row_reserved(
            ui,
            p,
            "Chrome opacity",
            Some("Background translucency (text & icons stay crisp)"),
            230.0,
            |ui| {
                if let Some(v) = appearance_slider(
                    ui,
                    p,
                    "opacity",
                    config.chrome_opacity_pct as i32,
                    50,
                    100,
                    "%",
                ) {
                    actions.push(UiAction::SetChromeOpacity(v as u8));
                }
            },
        );
        row_divider(ui, p);

        let font_warn = ui
            .ctx()
            .data(|d| d.get_temp::<Option<String>>(Id::unique("ui_font_warning")))
            .flatten();
        settings_row(ui, p, "UI font family", font_warn.as_deref(), |ui| {
            let mut cur = config.ui_font_family;
            ComboBox::from_id_salt(Id::unique("combo_ui_font_family"))
                .selected_text(cur.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    for opt in [
                        crate::config::UiFontFamily::SystemDefault,
                        crate::config::UiFontFamily::DepartureMono,
                        crate::config::UiFontFamily::Monospace,
                        crate::config::UiFontFamily::SansSerif,
                    ] {
                        if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                            actions.push(UiAction::SetUiFontFamily(opt));
                        }
                    }
                });
        });
        row_divider(ui, p);

        settings_row_reserved(ui, p, "UI font size", Some("11px – 16px"), 230.0, |ui| {
            if let Some(v) = appearance_slider(
                ui,
                p,
                "font_size",
                config.ui_font_size_px as i32,
                11,
                16,
                "px",
            ) {
                actions.push(UiAction::SetUiFontSize(v as u8));
            }
        });
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "UI scale",
            Some("Scales browser chrome globally (web-page zoom remains independent)"),
            |ui| {
                let mut scale = crate::config::clamp_ui_scale(config.ui_scale);
                let slider_resp = ui.add(
                    egui::Slider::new(&mut scale, 0.75..=2.0)
                        .step_by(0.05)
                        .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32)),
                );
                if slider_resp.changed() {
                    actions.push(UiAction::SetUiScale(crate::config::clamp_ui_scale(scale)));
                }
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.add_space(16.0);
            for preset in [1.0_f32, 1.1, 1.25, 1.5, 1.75, 2.0] {
                let pct = (preset * 100.0).round() as i32;
                let active = (config.ui_scale - preset).abs() < 0.01;
                if action_button(ui, p, &format!("{pct}%"), active).clicked() {
                    actions.push(UiAction::SetUiScale(preset));
                }
            }
        });
        ui.add_space(6.0);
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Density",
            Some("Single chrome spacing scale (Comfortable / Default / Compact)"),
            |ui| {
                let mut cur = config.ui_density;
                ComboBox::from_id_salt(Id::unique("combo_ui_density"))
                    .selected_text(cur.label())
                    .width(132.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            crate::config::UiDensity::Relaxed,
                            crate::config::UiDensity::Normal,
                            crate::config::UiDensity::Tight,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetUiDensity(opt));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        settings_row_reserved(
            ui,
            p,
            "Reset appearance",
            Some("Restore default rounding, opacity, font, density, and accent color"),
            220.0,
            |ui| {
                if action_button(ui, p, "Reset Appearance Defaults", false).clicked() {
                    actions.push(UiAction::ResetAppearanceDefaults);
                }
            },
        );
        row_divider(ui, p);

        settings_row(ui, p, "Default page zoom", None, |ui| {
            let mut cur = config.default_zoom_percent;
            ComboBox::from_id_salt(Id::unique("combo_zoom"))
                .selected_text(format!("{cur}%"))
                .width(100.0)
                .show_ui(ui, |ui| {
                    for pct in [50, 75, 90, 100, 110, 125, 150, 175, 200] {
                        if ui
                            .selectable_value(&mut cur, pct, format!("{pct}%"))
                            .clicked()
                        {
                            actions.push(UiAction::SetDefaultZoom(pct));
                        }
                    }
                });
        });
    });
}

fn show_cat_shields(
    ui: &mut Ui,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Block trackers & ads",
            Some("Aggressive in-process adblock-rust filtering (EasyList + EasyPrivacy)"),
            |ui| {
                if pill_toggle(ui, p, "tog_adblock", config.adblock_enabled).clicked() {
                    actions.push(UiAction::ToggleAdblockDefault);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Cosmetic CSS filtering",
            Some("Hide empty ad containers on page load"),
            |ui| {
                if pill_toggle(ui, p, "tog_cosmetic", config.cosmetic_filtering).clicked() {
                    actions.push(UiAction::ToggleCosmeticFiltering);
                }
            },
        );
        row_divider(ui, p);

        let cache_meta_id = Id::unique("settings_adblock_cache_meta");
        let now = ui.ctx().input(|i| i.time);
        let cache_info = ui
            .ctx()
            .data(|d| d.get_temp::<(f64, String)>(cache_meta_id))
            .filter(|(ts, _)| (now - *ts) < 2.0)
            .map(|(_, s)| s)
            .unwrap_or_else(|| {
                let cache_file = crate::storage::profile_data_dir().join("adblock_cache.dat");
                let info = std::fs::metadata(&cache_file)
                    .map(|m| format!("FlatBuffers cache: {} KB", m.len() / 1024))
                    .unwrap_or_else(|_| "FlatBuffers cache: in-memory / pending".to_owned());
                ui.ctx()
                    .data_mut(|d| d.insert_temp(cache_meta_id, (now, info.clone())));
                info
            });
        settings_row(ui, p, "Filter lists", Some(&cache_info), |ui| {
            if action_button(ui, p, "Update filter lists now", false).clicked() {
                actions.push(UiAction::UpdateFilterListsNow);
            }
        });
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Site allowlist",
            Some("Hosts where Shields are paused"),
            |ui| {
                if action_button(ui, p, "Add host", false).clicked() {
                    let host = page_state.new_allowlist_host.trim().to_ascii_lowercase();
                    if !host.is_empty() {
                        adblock.set_allowlisted(&host, true);
                        page_state.new_allowlist_host.clear();
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.new_allowlist_host)
                        .hint_text("example.com")
                        .desired_width(160.0),
                );
            },
        );

        let hosts = adblock.allowlisted_hosts();
        for host in hosts {
            row_divider(ui, p);
            settings_row(ui, p, &host, None, |ui| {
                if action_button(ui, p, "Remove", false).clicked() {
                    adblock.set_allowlisted(&host, false);
                }
            });
        }
    });

    ui.add_space(12.0);
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Custom filter rules",
            Some("Supports ||domain^, @@||domain^, or URL substrings"),
            |ui| {
                if action_button(ui, p, "Add", false).clicked() {
                    let rule = page_state.new_custom_adblock_rule.trim().to_owned();
                    if !rule.is_empty() {
                        actions.push(UiAction::AddCustomAdblockRule(rule));
                        page_state.new_custom_adblock_rule.clear();
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.new_custom_adblock_rule)
                        .hint_text("||ads.example.com^")
                        .desired_width(180.0),
                );
            },
        );
        for (idx, rule) in config.custom_adblock_rules.iter().enumerate() {
            row_divider(ui, p);
            settings_row(ui, p, rule, None, |ui| {
                if action_button(ui, p, "Remove", false).clicked() {
                    actions.push(UiAction::RemoveCustomAdblockRule(idx));
                }
            });
        }
    });

    ui.add_space(12.0);
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Extra filter-list subscriptions",
            Some("HTTPS-only Adblock Plus / uBO list URLs (saved for updates)"),
            |ui| {
                if action_button(ui, p, "Add", false).clicked() {
                    let url = page_state.new_adblock_extra_list.trim().to_owned();
                    if url.starts_with("https://") {
                        actions.push(UiAction::AddAdblockExtraList(url));
                        page_state.new_adblock_extra_list.clear();
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.new_adblock_extra_list)
                        .hint_text("https://easylist.to/...")
                        .desired_width(210.0),
                );
            },
        );
        for (idx, list_url) in config.adblock_extra_lists.iter().enumerate() {
            row_divider(ui, p);
            settings_row(ui, p, list_url, None, |ui| {
                if action_button(ui, p, "Remove", false).clicked() {
                    actions.push(UiAction::RemoveAdblockExtraList(idx));
                }
            });
        }
        row_divider(ui, p);
        let result_label = match page_state.adblock_test_result {
            Some(true) => Some("Result: BLOCKED"),
            Some(false) => Some("Result: ALLOWED"),
            None => Some("Test any URL against active lists + custom rules"),
        };
        settings_row(ui, p, "Rule tester", result_label, |ui| {
            if action_button(ui, p, "Test", false).clicked() {
                let u = page_state.adblock_test_url.trim();
                if !u.is_empty() {
                    page_state.adblock_test_result =
                        Some(adblock.should_block_bool(u, u, "script", "GET"));
                }
            }
            ui.add_space(6.0);
            ui.add(
                TextEdit::singleline(&mut page_state.adblock_test_url)
                    .hint_text("https://ads.example.com/a.js")
                    .desired_width(210.0),
            );
        });
    });
}

fn show_cat_privacy(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    credentials: &[crate::storage::SavedCredential],
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "HTTPS-first upgrade",
            Some("Automatically upgrade http:// URLs entered in the address bar"),
            |ui| {
                if pill_toggle(ui, p, "tog_https", config.https_first).clicked() {
                    actions.push(UiAction::ToggleHttpsFirst);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Send \"Do Not Track\" request",
            Some("Attach DNT: 1 header to outgoing HTTP requests"),
            |ui| {
                if pill_toggle(ui, p, "tog_dnt", config.do_not_track).clicked() {
                    actions.push(UiAction::ToggleDoNotTrack);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Strict site isolation (restart required)",
            Some("Keep each origin in its own renderer process (--site-per-process). Stronger isolation, higher RAM."),
            |ui| {
                if pill_toggle(ui, p, "tog_site_iso", config.strict_site_isolation).clicked() {
                    actions.push(UiAction::ToggleStrictSiteIsolation);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Network / Proxy (restart required)",
            Some("Route traffic through System, Custom HTTP/SOCKS5, or local Tor SOCKS5"),
            |ui| {
                let mut cur = config.proxy_mode;
                ComboBox::from_id_salt(Id::unique("combo_proxy_mode"))
                    .selected_text(cur.label())
                    .width(176.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            crate::config::ProxyMode::System,
                            crate::config::ProxyMode::Custom,
                            crate::config::ProxyMode::Tor,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetProxyMode(opt));
                            }
                        }
                    });
            },
        );
        if config.proxy_mode == crate::config::ProxyMode::Custom {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                let mut addr = config.proxy_address.clone();
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut addr)
                        .hint_text("socks5://127.0.0.1:1080 or http://host:port")
                        .desired_width(280.0),
                );
                if resp.changed() {
                    actions.push(UiAction::SetProxyAddress(addr));
                }
            });
            ui.add_space(6.0);
        } else if config.proxy_mode == crate::config::ProxyMode::Tor {
            let listening = crate::config::is_tor_daemon_listening();
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                let (msg, color) = if listening {
                    (
                        "Tor daemon detected on 127.0.0.1:9050",
                        Color32::from_rgb(0x80, 0xE5, 0xC3),
                    )
                } else {
                    (
                        "Local Tor daemon not detected on 127.0.0.1:9050",
                        Color32::from_rgb(0xFF, 0xB8, 0x6C),
                    )
                };
                ui.label(RichText::new(msg).size(11.5).color(color));
            });
            ui.add_space(6.0);
        }
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Clear browsing data",
            Some("Select items and time range to remove"),
            |ui| {
                egui::ComboBox::from_id_salt("clear_data_time_range")
                    .selected_text(page_state.clear_time_range.label())
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for range in crate::storage::ClearDataTimeRange::ALL {
                            ui.selectable_value(
                                &mut page_state.clear_time_range,
                                range,
                                range.label(),
                            );
                        }
                    });
                if action_button(ui, p, "Clear selected", true).clicked() {
                    actions.push(UiAction::ClearBrowsingDataSelective {
                        history: page_state.clear_history,
                        bookmarks: page_state.clear_bookmarks,
                        downloads: page_state.clear_downloads,
                        favicons: page_state.clear_favicons,
                        cef_cache: page_state.clear_cef_cache,
                        time_range: page_state.clear_time_range,
                    });
                }
            },
        );
        nested_checkbox(ui, p, &mut page_state.clear_history, "Browsing history");
        nested_checkbox(ui, p, &mut page_state.clear_downloads, "Download history");
        nested_checkbox(ui, p, &mut page_state.clear_favicons, "Favicon cache");
        nested_checkbox(
            ui,
            p,
            &mut page_state.clear_cef_cache,
            "Cookies & CEF cache",
        );
        nested_checkbox(ui, p, &mut page_state.clear_bookmarks, "Bookmarks");
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Bookmarks import / export",
            Some("Standard Netscape HTML format (Chrome, Firefox, Edge, Brave)"),
            |ui| {
                if action_button(ui, p, "Import HTML", false).clicked() {
                    actions.push(UiAction::ImportBookmarksHtml);
                }
                if action_button(ui, p, "Export HTML", false).clicked() {
                    actions.push(UiAction::ExportBookmarksHtml);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Passwords (local vault)",
            Some(if page_state.vault_encrypted {
                if page_state.vault_locked {
                    "Encrypted (PBKDF2-HMAC-SHA256 + AES-256-GCM) — locked"
                } else {
                    "Encrypted (PBKDF2-HMAC-SHA256 + AES-256-GCM) — unlocked"
                }
            } else {
                "Import CSV (Chrome/Firefox). Set a master password below to encrypt credentials.json."
            }),
            |ui| {
                if action_button(ui, p, "Import CSV", false).clicked() {
                    actions.push(UiAction::ImportPasswordsCsv);
                }
            },
        );
        row_divider(ui, p);
        let status_opt =
            (!page_state.vault_status.is_empty()).then_some(page_state.vault_status.as_str());
        if page_state.vault_encrypted && !page_state.vault_locked {
            settings_row(ui, p, "Vault unlocked", status_opt, |ui| {
                if action_button(ui, p, "Lock vault", false).clicked() {
                    actions.push(UiAction::LockVault);
                }
            });
        } else {
            let label = if page_state.vault_locked {
                "Unlock vault"
            } else {
                "Encrypt vault"
            };
            settings_row(ui, p, label, status_opt, |ui| {
                let btn_label = if page_state.vault_locked {
                    "Unlock"
                } else {
                    "Encrypt"
                };
                if action_button(ui, p, btn_label, false).clicked() {
                    let pw = std::mem::take(&mut page_state.vault_password_draft);
                    if !pw.is_empty() {
                        if page_state.vault_locked {
                            actions.push(UiAction::UnlockVault(pw));
                        } else {
                            actions.push(UiAction::EncryptVault(pw));
                        }
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.vault_password_draft)
                        .password(true)
                        .hint_text("Master password")
                        .desired_width(150.0),
                );
            });
        }
        for (idx, cred) in credentials.iter().enumerate() {
            row_divider(ui, p);
            let title = if cred.origin.is_empty() {
                cred.username.as_str()
            } else {
                cred.origin.as_str()
            };
            let sub = format!("{}  •  ••••••••", cred.username);
            settings_row(ui, p, title, Some(&sub), |ui| {
                if action_button(ui, p, "User", false).clicked() {
                    actions.push(UiAction::CopySavedCredentialUsername(idx));
                }
                if action_button(ui, p, "Pass", false).clicked() {
                    actions.push(UiAction::CopySavedCredentialPassword(idx));
                }
                if action_button(ui, p, "Delete", true).clicked() {
                    actions.push(UiAction::DeleteSavedCredential(idx));
                }
            });
        }
        row_divider(ui, p);

        let cur_lock_label = match config.vault_auto_lock_minutes {
            0 => "Off",
            5 => "5 min",
            15 => "15 min",
            60 => "60 min",
            _ => "15 min",
        };
        settings_row(
            ui,
            p,
            "Vault auto-lock",
            Some(
                "Automatically lock encrypted vault and wipe in-memory passwords after inactivity",
            ),
            |ui| {
                let mut selected = config.vault_auto_lock_minutes;
                egui::ComboBox::from_id_salt("vault_auto_lock_combo")
                    .selected_text(cur_lock_label)
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [(0, "Off"), (5, "5 min"), (15, "15 min"), (60, "60 min")]
                        {
                            if ui.selectable_value(&mut selected, val, lbl).clicked() {
                                actions.push(UiAction::SetVaultAutoLockMinutes(val));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        let backup_sub = if page_state.backup_status.is_empty() {
            "Single encrypted .shizu-backup (settings + bookmarks + session + credentials)"
                .to_owned()
        } else {
            page_state.backup_status.clone()
        };
        settings_row(ui, p, "Encrypted backup bundle", Some(&backup_sub), |ui| {
            if action_button(ui, p, "Import", false).clicked() {
                let pw = std::mem::take(&mut page_state.backup_password_draft);
                if !pw.is_empty() {
                    actions.push(UiAction::ImportEncryptedBackup(pw));
                } else {
                    page_state.backup_status = "Enter backup password first".to_owned();
                }
            }
            if action_button(ui, p, "Export", false).clicked() {
                let pw = std::mem::take(&mut page_state.backup_password_draft);
                if !pw.is_empty() {
                    actions.push(UiAction::ExportEncryptedBackup(pw));
                } else {
                    page_state.backup_status = "Enter backup password first".to_owned();
                }
            }
            ui.add_space(6.0);
            ui.add(
                TextEdit::singleline(&mut page_state.backup_password_draft)
                    .password(true)
                    .hint_text("Backup password")
                    .desired_width(140.0),
            );
        });
        row_divider(ui, p);

        if !config.site_zoom.is_empty() {
            let mut hosts: Vec<(&String, &i32)> = config.site_zoom.iter().collect();
            hosts.sort_by_key(|(h, _)| h.as_str());
            for (host, pct) in hosts {
                settings_row(ui, p, host, Some(&format!("Zoom override: {pct}%")), |ui| {
                    if action_button(ui, p, "Reset zoom", false).clicked() {
                        actions.push(UiAction::ResetSiteZoom(host.clone()));
                    }
                });
                row_divider(ui, p);
            }
        }

        settings_row(
            ui,
            p,
            "Site permissions",
            Some("Camera, microphone, location, notifications, and clipboard decisions"),
            |ui| {
                if !config.site_permissions.is_empty()
                    && action_button(ui, p, "Reset all", true).clicked()
                {
                    actions.push(UiAction::ClearAllSitePermissions);
                }
            },
        );
        for (origin, perms) in &config.site_permissions {
            for (key, decision) in perms {
                row_divider(ui, p);
                let dec_str = match decision {
                    crate::config::PermissionDecision::Allow => "Allowed",
                    crate::config::PermissionDecision::Block => "Blocked",
                };
                settings_row(ui, p, &format!("{origin} — {key}"), Some(dec_str), |ui| {
                    if action_button(ui, p, "Revoke", false).clicked() {
                        actions.push(UiAction::RevokeSitePermission {
                            origin: origin.clone(),
                            key: key.clone(),
                        });
                    }
                });
            }
        }
    });
}

fn show_cat_search(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Search engine",
            Some("Used for non-URL queries in the address bar"),
            |ui| {
                let mut cur = config.search_engine;
                ComboBox::from_id_salt(Id::unique("combo_search"))
                    .selected_text(cur.label())
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            SearchEngine::DuckDuckGo,
                            SearchEngine::BraveSearch,
                            SearchEngine::Startpage,
                            SearchEngine::Google,
                            SearchEngine::Custom,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetSearchEngine(opt));
                            }
                        }
                    });
            },
        );
        if config.search_engine == SearchEngine::Custom {
            row_divider(ui, p);
            settings_row(
                ui,
                p,
                "Custom search URL",
                Some("Use {q} as the query placeholder"),
                |ui| {
                    if action_button(ui, p, "Save", false).clicked() {
                        actions.push(UiAction::SetCustomSearchUrl(
                            page_state.custom_search_draft.trim().to_owned(),
                        ));
                    }
                    ui.add_space(6.0);
                    ui.add(
                        TextEdit::singleline(&mut page_state.custom_search_draft)
                            .hint_text("https://example.com/?q={q}")
                            .desired_width(200.0),
                    );
                },
            );
        }
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Live search suggestions",
            Some("Fetch debounced query completions from the search provider"),
            |ui| {
                if pill_toggle(ui, p, "tog_search_sugg", config.search_suggestions).clicked() {
                    actions.push(UiAction::ToggleSearchSuggestions);
                }
            },
        );
    });
}

fn show_cat_extensions(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Unpacked extensions (CEF Alloy OSR)",
            Some("Passed via --load-extension on startup (restart required). Manage pins & permissions from the toolbar puzzle icon."),
            |ui| {
                if action_button(ui, p, "Load unpacked", false).clicked() {
                    let path = page_state.extension_path_draft.trim().to_owned();
                    if !path.is_empty() {
                        if std::path::Path::new(&path).join("manifest.json").is_file() {
                            page_state.extension_status = format!("Requested load: {path}");
                            actions.push(UiAction::LoadUnpackedExtension(path));
                            page_state.extension_path_draft.clear();
                        } else {
                            page_state.extension_status =
                                "Directory must contain a manifest.json file".to_owned();
                        }
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.extension_path_draft)
                        .hint_text("/path/to/unpacked-extension")
                        .desired_width(200.0),
                );
            },
        );
        if !page_state.extension_status.is_empty() {
            row_divider(ui, p);
            settings_row(ui, p, "Status", Some(&page_state.extension_status), |_| {});
        }
        for ext_path in &config.unpacked_extensions {
            row_divider(ui, p);
            let info = crate::config::read_extension_manifest(ext_path);
            let is_disabled = config.disabled_extensions.contains(ext_path);
            let is_pinned = config.pinned_extensions.contains(ext_path);
            let subtitle = if !info.description.is_empty() {
                format!(
                    "v{} · MV{} · {}",
                    info.version, info.manifest_version, info.description
                )
            } else {
                format!(
                    "v{} · MV{} · {}",
                    info.version, info.manifest_version, ext_path
                )
            };
            settings_row(ui, p, &info.name, Some(&subtitle), |ui| {
                if action_button(ui, p, "Remove", true).clicked() {
                    actions.push(UiAction::RemoveUnpackedExtension(ext_path.clone()));
                }
                ui.add_space(6.0);
                if action_button(ui, p, if is_pinned { "Unpin" } else { "Pin" }, false).clicked() {
                    actions.push(UiAction::TogglePinExtension(ext_path.clone()));
                }
                ui.add_space(6.0);
                if pill_toggle(ui, p, ("ext_en_tog", ext_path.as_str()), !is_disabled).clicked() {
                    actions.push(UiAction::ToggleEnableExtension(ext_path.clone()));
                }
            });
        }
    });
    ui.add_space(12.0);
    if action_button(
        ui,
        p,
        "Open full extensions page (browser://extensions)",
        false,
    )
    .clicked()
    {
        actions.push(UiAction::OpenInternal {
            url: "browser://extensions",
            title: "Extensions",
        });
    }
}

fn show_cat_downloads(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    let default_dir = downloads_dir();
    let effective = if config.custom_download_dir.trim().is_empty() {
        default_dir.clone()
    } else {
        std::path::PathBuf::from(config.custom_download_dir.trim())
    };
    let effective_str = effective.to_string_lossy().into_owned();

    settings_card(ui, p, |ui| {
        settings_row(ui, p, "Download location", Some(&effective_str), |ui| {
            if action_button(ui, p, "Open folder", false).clicked() {
                actions.push(UiAction::OpenDownloadFolder(effective));
            }
        });
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Custom download path",
            Some("Leave empty to use system Downloads"),
            |ui| {
                if action_button(ui, p, "Save", false).clicked() {
                    actions.push(UiAction::SetDownloadDir(
                        page_state.download_dir_draft.trim().to_owned(),
                    ));
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.download_dir_draft)
                        .hint_text(&*default_dir.to_string_lossy())
                        .desired_width(200.0),
                );
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Ask where to save each file",
            Some("Prompt with a native file picker instead of saving automatically"),
            |ui| {
                if pill_toggle(ui, p, "tog_ask_save", config.ask_where_to_save).clicked() {
                    actions.push(UiAction::ToggleAskWhereToSave);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Parallel byte-range downloads",
            Some("Split files >= 4 MB across 4-8 concurrent chunks (falls back automatically)"),
            |ui| {
                if pill_toggle(ui, p, "tog_parallel_dl", config.parallel_downloads).clicked() {
                    actions.push(UiAction::ToggleParallelDownloads);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "File naming",
            Some("Auto-renames duplicate files (e.g. file (1).zip) without prompting"),
            |_| {},
        );
    });
}

fn show_cat_languages(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Preferred Accept-Language",
            Some(&config.preferred_language),
            |ui| {
                if action_button(ui, p, "Apply", false).clicked() {
                    let v = page_state.language_draft.trim().to_owned();
                    if !v.is_empty() {
                        actions.push(UiAction::SetPreferredLanguage(v));
                    }
                }
                ui.add_space(6.0);
                ui.add(
                    TextEdit::singleline(&mut page_state.language_draft)
                        .hint_text("en-US,en;q=0.9")
                        .desired_width(180.0),
                );
            },
        );
    });
}

fn show_cat_performance(ui: &mut Ui, config: &UiConfig, p: &Palette, actions: &mut Vec<UiAction>) {
    // Memory card (Helium-style Memory Saver with 3 radio presets)
    ui.label(
        RichText::new("Memory")
            .size(13.5)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(8.0);
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Memory Saver",
            Some("Shizu frees up memory from inactive tabs. This gives active tabs and other apps more computer resources and keeps Shizu fast. Your inactive tabs automatically become active again when you go back to them."),
            |ui| {
                if pill_toggle(ui, p, "tog_mem_saver", config.memory_saver_enabled).clicked() {
                    actions.push(UiAction::ToggleMemorySaver);
                }
            },
        );

        if config.memory_saver_enabled {
            for mode in [
                crate::config::MemorySaverMode::Moderate,
                crate::config::MemorySaverMode::Balanced,
                crate::config::MemorySaverMode::Maximum,
            ] {
                let selected = config.memory_saver_mode == mode;
                Frame::new()
                    .inner_margin(Margin {
                        left: 18,
                        right: 16,
                        top: 8,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        let (row_r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 34.0),
                            Sense::click(),
                        );
                        let c = pos2(row_r.left() + 10.0, row_r.center().y);
                        ui.painter().circle_stroke(
                            c,
                            8.0,
                            Stroke::new(
                                if selected { 2.0 } else { 1.5 },
                                if selected {
                                    p.accent
                                } else if resp.hovered() {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                },
                            ),
                        );
                        if selected {
                            ui.painter().circle_filled(c, 4.2, p.accent);
                        }
                        ui.painter().text(
                            pos2(row_r.left() + 30.0, row_r.top() + 8.0),
                            egui::Align2::LEFT_CENTER,
                            mode.label(),
                            egui::FontId::proportional(13.0),
                            p.text_primary,
                        );
                        ui.painter().text(
                            pos2(row_r.left() + 30.0, row_r.top() + 24.0),
                            egui::Align2::LEFT_CENTER,
                            mode.description(),
                            egui::FontId::proportional(11.5),
                            p.text_secondary,
                        );
                        if resp.clicked() {
                            actions.push(UiAction::SetMemorySaverMode(mode));
                        }
                    });
            }
            ui.add_space(4.0);
        }

        row_divider(ui, p);
        settings_row(
            ui,
            p,
            "Active tab memory",
            Some("Inspect and discard live tabs"),
            |ui| {
                if action_button(ui, p, "Open browser://discards", false).clicked() {
                    actions.push(UiAction::OpenInternal {
                        url: "browser://discards",
                        title: "Tab Discards",
                    });
                }
            },
        );
    });

    ui.add_space(18.0);
    // Speed card (Helium-style Preload pages + Override CPU performance tier)
    ui.label(
        RichText::new("Speed")
            .size(13.5)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(8.0);
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Preload pages",
            Some("Shizu preloads pages which makes browsing and searching faster."),
            |ui| {
                if pill_toggle(ui, p, "tog_preload_pages", config.preload_pages).clicked() {
                    actions.push(UiAction::TogglePreloadPages);
                }
                ui.add_space(8.0);
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                icons::paint_sized(
                    ui.painter(),
                    ir.center(),
                    IconKind::PuzzlePiece,
                    14.5,
                    p.text_secondary,
                );
            },
        );
        row_divider(ui, p);

        let (cpu_model, cores, nominal_tier) = crate::config::host_cpu_info();
        let cpu_sub = format!(
            "Manually set the CPU performance tier reported to websites\nCPU: {cpu_model} ({cores} cores)\nThe nominal performance tier is: {nominal_tier}"
        );
        settings_row(
            ui,
            p,
            "Override CPU performance tier",
            Some(&cpu_sub),
            |ui| {
                let mut cur = config.cpu_perf_tier_override;
                ComboBox::from_id_salt(Id::unique("combo_cpu_tier"))
                    .selected_text(cur.label())
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        for &opt in crate::config::CpuPerfTierOverride::ALL {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetCpuPerfTierOverride(opt));
                            }
                        }
                    });
            },
        );
    });
}

fn show_cat_system(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Use hardware acceleration when available",
            Some("Requires browser restart to take effect"),
            |ui| {
                if pill_toggle(ui, p, "tog_hw_accel", config.hardware_accel).clicked() {
                    actions.push(UiAction::ToggleHardwareAccel);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Experimental WebGPU & Vulkan",
            Some("Enables --enable-unsafe-webgpu and Vulkan (requires restart)"),
            |ui| {
                if pill_toggle(ui, p, "tog_webgpu", config.experimental_webgpu).clicked() {
                    actions.push(UiAction::ToggleExperimentalWebgpu);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Ozone platform",
            Some("Select X11 for Vulkan WebGPU compatibility on Linux (requires restart)"),
            |ui| {
                let mut cur = config.ozone_platform;
                ComboBox::from_id_salt(Id::unique("combo_ozone"))
                    .selected_text(cur.label())
                    .width(230.0)
                    .show_ui(ui, |ui| {
                        for opt in [
                            OzonePlatform::Auto,
                            OzonePlatform::X11,
                            OzonePlatform::Wayland,
                        ] {
                            if ui.selectable_value(&mut cur, opt, opt.label()).clicked() {
                                actions.push(UiAction::SetOzonePlatform(opt));
                            }
                        }
                    });
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Background tab throttling",
            Some("Throttle hidden background tabs to save CPU and battery"),
            |ui| {
                if pill_toggle(ui, p, "tog_bg_throttle", config.background_throttling).clicked() {
                    actions.push(UiAction::ToggleBackgroundThrottling);
                }
            },
        );
        row_divider(ui, p);

        settings_row(
            ui,
            p,
            "Reset settings to defaults",
            Some("Restore all preferences in settings.json"),
            |ui| {
                if page_state.reset_confirm {
                    if action_button(ui, p, "Cancel", false).clicked() {
                        page_state.reset_confirm = false;
                    }
                    ui.add_space(6.0);
                    if action_button(ui, p, "Confirm reset", true).clicked() {
                        page_state.reset_confirm = false;
                        actions.push(UiAction::ResetAllSettings);
                    }
                } else if action_button(ui, p, "Reset", true).clicked() {
                    page_state.reset_confirm = true;
                }
            },
        );
    });
}

fn show_cat_updates(ui: &mut Ui, config: &UiConfig, p: &Palette, actions: &mut Vec<UiAction>) {
    let updater = ui
        .ctx()
        .data(|d| d.get_temp::<crate::updater::UpdaterHandle>(Id::unique("shizu_updater_handle")));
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

    settings_card(ui, p, |ui| {
        settings_row(
            ui,
            p,
            "Automatic updates",
            Some("Check for Shizu and CEF updates automatically on startup"),
            |ui| {
                if pill_toggle(ui, p, "toggle_auto_update", config.auto_update).clicked() {
                    actions.push(UiAction::ToggleAutoUpdate);
                }
            },
        );
        row_divider(ui, p);
        settings_row(
            ui,
            p,
            "Update all components",
            Some("Check and update Shizu and the CEF runtime together"),
            |ui| {
                let label = if any_checking {
                    "Checking..."
                } else if !available_urls.is_empty() {
                    "Update all"
                } else {
                    "Check & update all"
                };
                if action_button(ui, p, label, false).clicked() && !any_checking {
                    if !available_urls.is_empty() {
                        for u in &available_urls {
                            actions.push(UiAction::OpenNewTabWithUrl(u.clone()));
                        }
                    } else {
                        actions.push(UiAction::CheckAllUpdates);
                    }
                }
            },
        );
        row_divider(ui, p);

        let app_sub = format!(
            "v{} · {}",
            crate::updater::CURRENT_APP_VERSION,
            app_status.summary()
        );
        settings_row(ui, p, "Shizu", Some(&app_sub), |ui| {
            let checking = app_status == crate::updater::UpdateStatus::Checking;
            if let crate::updater::UpdateStatus::Available { url, .. } = &app_status {
                if action_button(ui, p, "Update", false).clicked() {
                    actions.push(UiAction::OpenNewTabWithUrl(url.clone()));
                }
                ui.add_space(6.0);
            }
            if action_button(ui, p, if checking { "Checking..." } else { "Check" }, false).clicked()
                && !checking
            {
                actions.push(UiAction::CheckAppUpdate);
            }
        });
        row_divider(ui, p);

        let cef_sub = format!(
            "CEF {} (Alloy OSR) · {}",
            crate::updater::CURRENT_CEF_VERSION,
            cef_status.summary()
        );
        settings_row(ui, p, "CEF Runtime", Some(&cef_sub), |ui| {
            let checking = cef_status == crate::updater::UpdateStatus::Checking;
            if let crate::updater::UpdateStatus::Available { url, .. } = &cef_status {
                if action_button(ui, p, "Update", false).clicked() {
                    actions.push(UiAction::OpenNewTabWithUrl(url.clone()));
                }
                ui.add_space(6.0);
            }
            if action_button(ui, p, if checking { "Checking..." } else { "Check" }, false).clicked()
                && !checking
            {
                actions.push(UiAction::CheckCefUpdate);
            }
        });
    });
    ui.add_space(12.0);
    if action_button(ui, p, "Open browser://updates", false).clicked() {
        actions.push(UiAction::OpenInternal {
            url: "browser://updates",
            title: "Updates",
        });
    }
}

fn show_cat_about(ui: &mut Ui, adblock: &AdblockEngine, p: &Palette, actions: &mut Vec<UiAction>) {
    let updater = ui
        .ctx()
        .data(|d| d.get_temp::<crate::updater::UpdaterHandle>(Id::unique("shizu_updater_handle")));
    let app_status = updater.as_ref().map(|u| u.app_status()).unwrap_or_default();
    let cef_status = updater.as_ref().map(|u| u.cef_status()).unwrap_or_default();

    // Shizu browser updates card
    settings_card(ui, p, |ui| {
        let app_sub = format!(
            "v{} · {}",
            crate::updater::CURRENT_APP_VERSION,
            app_status.summary()
        );
        settings_row(ui, p, "Shizu Updates", Some(&app_sub), |ui| {
            let checking = app_status == crate::updater::UpdateStatus::Checking;
            let label = if checking {
                "Checking..."
            } else {
                "Check for updates"
            };
            if action_button(ui, p, label, false).clicked() && !checking {
                actions.push(UiAction::CheckAppUpdate);
            }
            if let crate::updater::UpdateStatus::Available { url, .. } = &app_status {
                ui.add_space(6.0);
                if action_button(ui, p, "Open release", false).clicked() {
                    actions.push(UiAction::OpenNewTabWithUrl(url.clone()));
                }
            }
        });
        row_divider(ui, p);

        // CEF runtime updates card row
        let cef_sub = format!(
            "CEF {} (Alloy OSR) · {}",
            crate::updater::CURRENT_CEF_VERSION,
            cef_status.summary()
        );
        settings_row(ui, p, "CEF Runtime Updates", Some(&cef_sub), |ui| {
            let checking = cef_status == crate::updater::UpdateStatus::Checking;
            let label = if checking {
                "Checking..."
            } else {
                "Check CEF updates"
            };
            if action_button(ui, p, label, false).clicked() && !checking {
                actions.push(UiAction::CheckCefUpdate);
            }
            if let crate::updater::UpdateStatus::Available { url, .. } = &cef_status {
                ui.add_space(6.0);
                if action_button(ui, p, "Download build", false).clicked() {
                    actions.push(UiAction::OpenNewTabWithUrl(url.clone()));
                }
            }
        });
        row_divider(ui, p);

        let filter_status = if adblock.is_enabled() {
            "adblock-engine active (EasyList + EasyPrivacy + uBlock)"
        } else {
            "adblock-engine paused"
        };
        settings_row(ui, p, "Ad & Tracker Blocking", Some(filter_status), |_| {});
        row_divider(ui, p);
        settings_row(
            ui,
            p,
            "Graphics diagnostics",
            Some("View GPU & WebGPU flags"),
            |ui| {
                if action_button(ui, p, "Open browser://gpu", false).clicked() {
                    actions.push(UiAction::OpenInternal {
                        url: "browser://gpu",
                        title: "GPU & System",
                    });
                }
            },
        );
    });
}

/// Interactive multi-dot gradient maker inspired by BetterZenGradientPicker.
pub(crate) fn show_custom_gradient_maker(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let mut cg = config.custom_gradient.clone();
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Custom gradient maker")
                    .size(13.5)
                    .color(p.text_primary),
            );
            ui.label(
                RichText::new(
                    "Drag dots to blend colors · wave sets intensity · dial rotates angle",
                )
                .size(11.5)
                .color(p.text_secondary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if pill_toggle(ui, p, "tog_custom_grad", cg.enabled).clicked() {
                cg.enabled = !cg.enabled;
                if cg.enabled && cg.dots.is_empty() {
                    cg.dots = crate::config::CustomGradient::default().dots;
                }
                changed = true;
            }
        });
    });

    ui.add_space(12.0);

    let total_w = ui.available_width();
    let pad_w = (total_w * 0.54).clamp(220.0, 340.0);
    let pad_h = 178.0;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;

        // Left column: 2D dotted color-wheel pad
        let (pad_rect, pad_resp) =
            ui.allocate_exact_size(Vec2::new(pad_w, pad_h), Sense::click_and_drag());

        ui.painter().rect(
            pad_rect,
            CornerRadius::same(12),
            Color32::from_rgba_unmultiplied(18, 20, 26, 220),
            Stroke::new(
                1.0,
                if cg.enabled {
                    p.border_contrast
                } else {
                    p.border
                },
            ),
            egui::StrokeKind::Inside,
        );

        let step = 12.0;
        let dot_col = Color32::from_white_alpha(26);
        let mut gy = pad_rect.top() + 10.0;
        while gy < pad_rect.bottom() - 8.0 {
            let mut gx = pad_rect.left() + 10.0;
            while gx < pad_rect.right() - 8.0 {
                ui.painter().circle_filled(pos2(gx, gy), 0.9, dot_col);
                gx += step;
            }
            gy += step;
        }

        let drag_id = Id::unique("zen_grad_active_dot");
        let mut active_dot: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id));

        if pad_resp.drag_started() {
            if let Some(pos) = pad_resp.interact_pointer_pos() {
                let mut best: Option<(usize, f32)> = None;
                for (i, &[ix, iy]) in cg.dots.iter().enumerate() {
                    let dpos = pos2(
                        pad_rect.left() + (ix as f32 / 1000.0) * pad_rect.width(),
                        pad_rect.top() + (iy as f32 / 1000.0) * pad_rect.height(),
                    );
                    let dist = pos.distance(dpos);
                    if dist < 24.0 && best.is_none_or(|(_, bd)| dist < bd) {
                        best = Some((i, dist));
                    }
                }
                active_dot = best.map(|(i, _)| i);
                ui.ctx().data_mut(|d| {
                    if let Some(idx) = active_dot {
                        d.insert_temp(drag_id, idx);
                    } else {
                        d.remove::<usize>(drag_id);
                    }
                });
            }
        }
        if pad_resp.dragged() {
            if let (Some(idx), Some(pos)) = (active_dot, pad_resp.interact_pointer_pos()) {
                if let Some(slot) = cg.dots.get_mut(idx) {
                    let nu = ((pos.x - pad_rect.left()) / pad_rect.width()).clamp(0.04, 0.96);
                    let nv = ((pos.y - pad_rect.top()) / pad_rect.height()).clamp(0.06, 0.94);
                    *slot = [(nu * 1000.0).round() as u16, (nv * 1000.0).round() as u16];
                    cg.enabled = true;
                    changed = true;
                }
            }
        }
        if pad_resp.drag_stopped() {
            ui.ctx().data_mut(|d| d.remove::<usize>(drag_id));
        }

        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        for (i, &[ix, iy]) in cg.dots.iter().enumerate() {
            let u = (ix as f32 / 1000.0).clamp(0.0, 1.0);
            let v = (iy as f32 / 1000.0).clamp(0.0, 1.0);
            let center = pos2(
                pad_rect.left() + u * pad_rect.width(),
                pad_rect.top() + v * pad_rect.height(),
            );
            let base_r = if i == 0 { 13.0 } else { 9.0 };
            let is_hovered = pointer_pos.is_some_and(|pp| pp.distance(center) <= base_r + 7.0);
            let hov_t = ui.ctx().animate_bool_with_time(
                Id::unique(("grad_dot_hov", i)),
                is_hovered || active_dot == Some(i),
                0.12,
            );
            let radius = base_r + hov_t * 2.5;
            let col = crate::theme::dot_preview_color(u, v);
            ui.painter()
                .circle_filled(center, radius + 2.5, Color32::WHITE);
            ui.painter().circle_filled(center, radius, col);
        }

        // Right column: balanced stacked controls filling the remaining card width
        let ctrl_w = (ui.available_width()).max(160.0);
        ui.vertical(|ui| {
            ui.set_width(ctrl_w);
            ui.add_space(4.0);

            // Dot management buttons row
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if action_button(ui, p, "+ Add dot", false).clicked() && cg.dots.len() < 6 {
                    let n = cg.dots.len() as f32;
                    let angle = n * 1.45;
                    let nu = (0.5 + angle.cos() * 0.32).clamp(0.10, 0.90);
                    let nv = (0.5 + angle.sin() * 0.32).clamp(0.12, 0.88);
                    cg.dots
                        .push([(nu * 1000.0).round() as u16, (nv * 1000.0).round() as u16]);
                    cg.enabled = true;
                    changed = true;
                }
                if action_button(ui, p, "− Remove", false).clicked() && cg.dots.len() > 1 {
                    cg.dots.pop();
                    cg.enabled = true;
                    changed = true;
                }
                if action_button(ui, p, "Reset", false).clicked() {
                    cg = crate::config::CustomGradient::default();
                    cg.enabled = true;
                    changed = true;
                }
            });

            ui.add_space(16.0);

            // Wave intensity slider (full width of right column)
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Intensity")
                        .size(12.0)
                        .color(p.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", cg.intensity_pct))
                            .size(11.5)
                            .monospace()
                            .color(p.text_primary),
                    );
                });
            });
            ui.add_space(4.0);
            let wave_w = ctrl_w;
            let wave_h = 38.0;
            let (wr, wresp) =
                ui.allocate_exact_size(Vec2::new(wave_w, wave_h), Sense::click_and_drag());
            if wresp.clicked() || wresp.dragged() {
                if let Some(pos) = wresp.interact_pointer_pos() {
                    let frac = ((pos.x - wr.left() - 10.0) / (wr.width() - 20.0)).clamp(0.0, 1.0);
                    cg.intensity_pct = (frac * 100.0).round() as u8;
                    cg.enabled = true;
                    changed = true;
                }
            }
            let thumb_x =
                wr.left() + 10.0 + (cg.intensity_pct as f32 / 100.0) * (wr.width() - 20.0);
            let segs = 64usize;
            let cy = wr.center().y;
            let amp = 8.5;
            let mut active_pts = Vec::new();
            let mut rest_pts = Vec::new();
            for i in 0..=segs {
                let t = i as f32 / segs as f32;
                let x = wr.left() + 6.0 + t * (wr.width() - 12.0);
                let y = cy + (t * std::f32::consts::PI * 10.0).sin() * amp;
                let pt = pos2(x, y);
                if x <= thumb_x {
                    active_pts.push(pt);
                } else {
                    rest_pts.push(pt);
                }
            }
            if active_pts.len() >= 2 {
                ui.painter().add(egui::Shape::line(
                    active_pts,
                    Stroke::new(2.4, Color32::from_white_alpha(190)),
                ));
            }
            if rest_pts.len() >= 2 {
                ui.painter().add(egui::Shape::line(
                    rest_pts,
                    Stroke::new(2.2, Color32::from_white_alpha(65)),
                ));
            }
            let thumb_rect = Rect::from_center_size(pos2(thumb_x, cy), Vec2::new(13.0, 30.0));
            ui.painter()
                .rect_filled(thumb_rect, CornerRadius::same(7), Color32::WHITE);

            ui.add_space(12.0);

            // Bottom row: Circular angle dial + concise summary
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let dial_size = 54.0;
                let (dr, dresp) =
                    ui.allocate_exact_size(Vec2::splat(dial_size), Sense::click_and_drag());
                let dc = dr.center();
                let r = 23.0;
                if dresp.clicked() || dresp.dragged() {
                    if let Some(pos) = dresp.interact_pointer_pos() {
                        let deg = (pos.y - dc.y).atan2(pos.x - dc.x).to_degrees();
                        cg.angle_deg = (deg.rem_euclid(360.0)).round() as u16 % 360;
                        cg.enabled = true;
                        changed = true;
                    }
                }
                ui.painter()
                    .circle_stroke(dc, r, Stroke::new(2.5, Color32::from_white_alpha(70)));
                ui.painter().text(
                    dc,
                    egui::Align2::CENTER_CENTER,
                    format!("{}°", cg.angle_deg),
                    egui::FontId::proportional(11.5),
                    p.text_secondary,
                );
                let rad = (cg.angle_deg as f32).to_radians();
                let p_in = pos2(dc.x + (r - 5.0) * rad.cos(), dc.y + (r - 5.0) * rad.sin());
                let p_out = pos2(dc.x + (r + 5.0) * rad.cos(), dc.y + (r + 5.0) * rad.sin());
                ui.painter()
                    .line_segment([p_in, p_out], Stroke::new(3.5, Color32::WHITE));

                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("{} color dots", cg.dots.len()))
                            .size(12.5)
                            .color(p.text_primary),
                    );
                    ui.label(
                        RichText::new("Drag dial to rotate gradient angle")
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                });
            });
        });
    });

    if changed {
        actions.push(UiAction::UpdateCustomGradient(cg));
    }
}

/// Paints a rounded-rectangle gradient swatch as a clipped convex polygon fan `egui::Mesh`
/// so gradient colors stay strictly inside the curved corners.
fn paint_rounded_gradient_swatch(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    c0: [u8; 3],
    c1: [u8; 3],
    c2: [u8; 3],
) {
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let lerp_rgb = |a: [u8; 3], b: [u8; 3], t: f32| -> [u8; 3] {
        [
            (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
            (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
            (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
        ]
    };
    let color_at = |pt: egui::Pos2| -> Color32 {
        let u = ((pt.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pt.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let t = (u + v) * 0.5;
        let rgb = if t < 0.5 {
            lerp_rgb(c0, c1, t * 2.0)
        } else {
            lerp_rgb(c1, c2, (t - 0.5) * 2.0)
        };
        Color32::from_rgb(rgb[0], rgb[1], rgb[2])
    };

    let mut mesh = egui::Mesh::default();
    let center = rect.center();
    mesh.colored_vertex(center, color_at(center));

    let segs = 5usize;
    let corners = [
        (
            pos2(rect.right() - r, rect.top() + r),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        (
            pos2(rect.right() - r, rect.bottom() - r),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            pos2(rect.left() + r, rect.bottom() - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
        (
            pos2(rect.left() + r, rect.top() + r),
            std::f32::consts::PI,
            3.0 * std::f32::consts::FRAC_PI_2,
        ),
    ];

    for (cc, a0, a1) in corners {
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            let pt = pos2(cc.x + r * a.cos(), cc.y + r * a.sin());
            mesh.colored_vertex(pt, color_at(pt));
        }
    }

    let perimeter = (mesh.vertices.len() - 1) as u32;
    for i in 0..perimeter {
        let next = if i + 1 == perimeter { 1 } else { i + 2 };
        mesh.add_triangle(0, i + 1, next);
    }

    painter.add(mesh);
}
