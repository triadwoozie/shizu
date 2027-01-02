//! Brave Origin-inspired horizontal top tab strip + navigation toolbar (`TabLayout::HorizontalTopBar`).

use std::collections::HashMap;
use std::time::Instant;

use adblock_engine::{extract_host, AdblockEngine};
use core::{BrowserState, TabId, TabLifecycle};
use egui::{
    pos2, Align, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Rect, ScrollArea, Sense,
    Stroke, Ui, Vec2,
};

use crate::autocomplete::OmniboxState;
use crate::config::{TabLayout, UiConfig, WindowControlsPosition};
use crate::favicons::FaviconCache;
use crate::storage::{Bookmark, DownloadEntry, DownloadState, HistoryEntry};
use crate::theme::{lerp_color, Palette, SIDEBAR_PADDING};
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::parse_internal_url;
use crate::ui::sidebar::{
    internal_tab_icon, morphing_menu_button, nav_icon_button, nav_icon_button_colored,
    reload_icon_button, render_window_controls, show_browser_menu, show_tab_context_menu,
};
use crate::ui::url_bar::{show_bookmarks_bar, show_url_bar};
use crate::ui::{ClosingTabAnim, SidebarAnimState, TabContextMenu, UiAction};

/// Renders the horizontal top tab strip, navigation toolbar, and optional Bookmarks Bar.
#[allow(clippy::too_many_arguments)]
pub fn show_topbar(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    downloads: &[DownloadEntry],
    url_draft: &mut String,
    focus_url: &mut bool,
    omnibox: &mut OmniboxState,
    menu_open: &mut bool,
    zoom_percent: i32,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let p = Palette::for_ctx(ui.ctx(), config);
    let metrics = crate::theme::LayoutMetrics::for_density(config.ui_density);
    let pad = if config.compact_mode {
        6
    } else {
        SIDEBAR_PADDING as i8
    };
    let show_horiz_strip = config.tab_layout == TabLayout::HorizontalTopBar;
    let strip_h = metrics.tab_strip_height;
    let custom_h_id = Id::unique("topbar_custom_nav_h");
    let custom_nav_h = ui.ctx().data(|d| d.get_temp::<f32>(custom_h_id));
    let nav_h = custom_nav_h
        .unwrap_or(metrics.nav_toolbar_height)
        .clamp(32.0, 68.0);
    let url_h = if custom_nav_h.is_some() {
        (nav_h * 0.74).clamp(24.0, 50.0)
    } else {
        metrics.url_pill_height
    };
    let top_pad = if show_horiz_strip {
        0
    } else if custom_nav_h.is_some() {
        ((nav_h - url_h) * 0.5).clamp(2.0, 10.0).round() as i8
    } else {
        8
    };
    let bar_bg = if show_horiz_strip {
        p.sidebar_bg
    } else if ui.ctx().data(|d| {
        d.get_temp::<std::sync::Arc<crate::fx_theme::FxTheme>>(Id::unique("active_fx_theme"))
            .is_some()
    }) {
        p.sidebar_bg
    } else {
        p.sidebar_bg
    };

    let frame = Frame::new()
        .fill(bar_bg)
        .inner_margin(Margin {
            left: if show_horiz_strip { 0 } else { pad },
            right: if show_horiz_strip { 0 } else { pad },
            top: top_pad,
            bottom: 0,
        })
        .outer_margin(Margin::ZERO)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::ZERO);

    let panel_resp = egui::Panel::top(Id::unique("horizontal_topbar"))
        .resizable(false)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            // Paint Firefox Color / packed custom theme header overlay image (top-right anchored)
            // + subtle scanlines behind toolbar controls.
            if let Some(fx) = ui.ctx().data(|d| {
                d.get_temp::<std::sync::Arc<crate::fx_theme::FxTheme>>(Id::unique(
                    "active_fx_theme",
                ))
            }) {
                let top_r = ui.max_rect();
                if let Some(tex) = fx.header_texture(ui.ctx()) {
                    let [tw, th] = tex.resolution();
                    if tw > 0 && th > 0 {
                        // Scale cleanly to the topbar height, aligned to the right edge with soft alpha
                        // so toolbar icons and window controls stay crisp over any theme/gradient.
                        let scale = top_r.height().max(46.0) / th as f32;
                        let draw_w = (tw as f32 * scale).min(top_r.width());
                        let img_rect = Rect::from_min_max(
                            pos2(top_r.right() - draw_w, top_r.top()),
                            pos2(top_r.right(), top_r.bottom()),
                        );
                        ui.painter().with_clip_rect(top_r).image(
                            tex.id(),
                            img_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 175),
                        );
                    }
                }
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let is_fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
            let toolbar_bg = if p.is_dark {
                Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 16)
            } else {
                p.surface_elevated
            };

            // 1. In HorizontalTopBar mode, the tab strip sits at the very top with window controls.
            if show_horiz_strip {
                show_horizontal_tab_strip(
                    ui,
                    state,
                    config,
                    &p,
                    strip_h,
                    toolbar_bg,
                    is_fullscreen,
                    favicons,
                    favicon_urls,
                    anim,
                    actions,
                );
            }

            let is_new_tab = state
                .active_tab_id()
                .and_then(|id| state.tab(id))
                .is_some_and(|t| t.url.is_empty());
            let show_bm_bar =
                config.is_bookmarks_bar_visible(is_new_tab) && (!config.compact_mode || is_new_tab);

            // 2. Grounded navigation toolbar (active tab blends cleanly into this bar).
            let (nav_outer_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), nav_h), Sense::hover());
            if show_horiz_strip {
                ui.painter()
                    .rect_filled(nav_outer_rect, CornerRadius::ZERO, toolbar_bg);
                if !show_bm_bar {
                    ui.painter().line_segment(
                        [
                            pos2(nav_outer_rect.left(), nav_outer_rect.bottom() - 0.5),
                            pos2(nav_outer_rect.right(), nav_outer_rect.bottom() - 0.5),
                        ],
                        Stroke::new(1.0, p.border),
                    );
                }
            }
            let nav_inner_rect = nav_outer_rect.shrink2(Vec2::new(pad as f32, 0.0));
            let mut nav_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(nav_inner_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            {
                let ui = &mut nav_ui;
                ui.spacing_mut().item_spacing.x = 4.0;
                let row_rect = nav_inner_rect;

                if !show_horiz_strip
                    && !is_fullscreen
                    && config.window_controls_position == WindowControlsPosition::Left
                    && config.window_controls_style != crate::config::WindowControlsStyle::None
                {
                    render_window_controls(
                        ui,
                        &p,
                        config.window_controls_style,
                        config.window_controls_position,
                        false,
                        actions,
                    );
                    ui.add_space(4.0);
                }

                // Sidebar toggle button (flat transparent idle state, matching Back/Forward/Reload)
                if config.show_sidebar_button {
                    let sb_tip = if config.tab_layout == TabLayout::TopbarWithVerticalTabs {
                        "Collapse / expand vertical tabs"
                    } else {
                        "Switch to vertical sidebar"
                    };
                    if nav_icon_button(ui, &p, "top_sb_toggle", sb_tip, IconKind::SidebarLeft)
                        .clicked()
                    {
                        if config.tab_layout == TabLayout::TopbarWithVerticalTabs {
                            actions.push(UiAction::ToggleSidebar);
                        } else {
                            actions.push(UiAction::ToggleTabLayout);
                        }
                    }
                }

                if nav_icon_button(ui, &p, "top_back", "Back (Alt+Left)", IconKind::ArrowLeft)
                    .clicked()
                {
                    actions.push(UiAction::Back);
                }
                if nav_icon_button(
                    ui,
                    &p,
                    "top_fwd",
                    "Forward (Alt+Right)",
                    IconKind::ArrowRight,
                )
                .clicked()
                {
                    actions.push(UiAction::Forward);
                }
                let active_loading = state
                    .active_tab_id()
                    .and_then(|id| state.tab(id))
                    .is_some_and(|t| t.protection.is_loading);
                if reload_icon_button(ui, &p, "top_reload", active_loading).clicked() {
                    actions.push(UiAction::Reload);
                }
                if config.show_home_button
                    && nav_icon_button(ui, &p, "top_home", "Home", IconKind::House).clicked()
                {
                    actions.push(UiAction::GoHome);
                }

                // Compute right-side toolbar icons width accurately so the URL pill sits cleanly between left nav and right icons.
                let active_dl = downloads
                    .iter()
                    .any(|d| d.state == DownloadState::InProgress);
                let pinned_exts: Vec<&str> = config
                    .pinned_extensions
                    .iter()
                    .filter(|ep| {
                        config.unpacked_extensions.contains(*ep)
                            && !config.disabled_extensions.contains(*ep)
                    })
                    .map(String::as_str)
                    .collect();
                let ext_reserve = (pinned_exts.len() as f32) * 28.0;
                // 3 buttons (Extensions, Downloads, Menu) at 28px + 4px spacing = 92px + optional right window controls
                let win_ctrl_right_w = if !show_horiz_strip
                    && !is_fullscreen
                    && config.window_controls_position == WindowControlsPosition::Right
                    && config.window_controls_style != crate::config::WindowControlsStyle::None
                {
                    config.window_controls_style.reserved_width() + 6.0
                } else {
                    0.0
                };
                let right_reserve = 92.0 + ext_reserve + win_ctrl_right_w;
                let left_end = ui.cursor().left();
                let right_start = (row_rect.right() - right_reserve).max(left_end + 8.0);
                let max_url_w = (right_start - left_end - 20.0).max(160.0);

                let (lead_gap, url_w) = if config.wide_address_bar {
                    (10.0, max_url_w)
                } else {
                    let uw = max_url_w.min(660.0);
                    let mid_x = row_rect.center().x;
                    let desired_left = (mid_x - uw * 0.5).round();
                    let clamped_left = desired_left
                        .max(left_end + 10.0)
                        .min((right_start - uw - 10.0).max(left_end + 10.0));
                    ((clamped_left - left_end).max(0.0), uw)
                };

                if lead_gap > 0.0 {
                    if !config.wide_address_bar && lead_gap > 4.0 {
                        let drag_rect = Rect::from_min_size(
                            pos2(left_end, row_rect.top()),
                            Vec2::new(lead_gap, row_rect.height()),
                        );
                        let drag_resp = ui.interact(
                            drag_rect,
                            Id::unique("topbar_nav_drag_l"),
                            Sense::click_and_drag(),
                        );
                        if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                            actions.push(UiAction::DragWindow);
                        }
                        if drag_resp.double_clicked() {
                            actions.push(UiAction::ToggleMaximizeWindow);
                        }
                    }
                    ui.add_space(lead_gap);
                }

                ui.allocate_ui(Vec2::new(url_w, url_h), |ui| {
                    show_url_bar(
                        ui, state, config, adblock, bookmarks, history, &p, url_draft, focus_url,
                        omnibox, anim, actions,
                    );
                });

                // Trailing drag gap between URL pill and right controls (in non-horizontal modes)
                if !show_horiz_strip {
                    let trail_left = ui.cursor().left();
                    let trail_right = (row_rect.right() - right_reserve).max(trail_left);
                    if trail_right > trail_left + 4.0 {
                        let drag_rect = Rect::from_min_max(
                            pos2(trail_left, row_rect.top()),
                            pos2(trail_right, row_rect.bottom()),
                        );
                        let drag_resp = ui.interact(
                            drag_rect,
                            Id::unique("topbar_nav_drag_r"),
                            Sense::click_and_drag(),
                        );
                        if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                            actions.push(UiAction::DragWindow);
                        }
                        if drag_resp.double_clicked() {
                            actions.push(UiAction::ToggleMaximizeWindow);
                        }
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if !show_horiz_strip
                        && !is_fullscreen
                        && config.window_controls_position == WindowControlsPosition::Right
                        && config.window_controls_style != crate::config::WindowControlsStyle::None
                    {
                        render_window_controls(
                            ui,
                            &p,
                            config.window_controls_style,
                            config.window_controls_position,
                            true,
                            actions,
                        );
                        ui.add_space(4.0);
                    }
                    let menu_btn = morphing_menu_button(ui, &p, "top_browser_menu", *menu_open);
                    anim.menu_anchor = Some(menu_btn.rect);
                    if menu_btn.clicked() {
                        *menu_open = !*menu_open;
                        if *menu_open {
                            anim.menu_opened_at = Some(Instant::now());
                        }
                    }
                    let dl_btn = nav_icon_button_colored(
                        ui,
                        &p,
                        "top_dl_active",
                        if active_dl {
                            "Downloads (in progress)"
                        } else {
                            "Downloads (Ctrl+J for full view)"
                        },
                        IconKind::Download,
                        active_dl || anim.downloads_popover_open || anim.downloads_unseen_done,
                    );
                    if active_dl {
                        let (mut rec, mut tot) = (0i64, 0i64);
                        for d in downloads {
                            if d.state == crate::storage::DownloadState::InProgress {
                                rec = rec.saturating_add(d.received_bytes.max(0));
                                tot = tot.saturating_add(d.total_bytes.max(0));
                            }
                        }
                        let frac = if tot > 0 {
                            (rec as f32 / tot as f32).clamp(0.08, 1.0)
                        } else {
                            0.45
                        };
                        let bar_w = (dl_btn.rect.width() - 8.0).max(8.0);
                        let bar_bg = egui::Rect::from_min_size(
                            egui::pos2(dl_btn.rect.left() + 4.0, dl_btn.rect.bottom() - 3.5),
                            egui::Vec2::new(bar_w, 2.0),
                        );
                        ui.painter().rect_filled(
                            bar_bg,
                            egui::CornerRadius::same(1),
                            p.border_contrast,
                        );
                        let bar_fg = egui::Rect::from_min_size(
                            bar_bg.min,
                            egui::Vec2::new(bar_w * frac, 2.0),
                        );
                        ui.painter()
                            .rect_filled(bar_fg, egui::CornerRadius::same(1), p.accent);
                    } else if anim.downloads_unseen_done {
                        ui.painter().circle_filled(
                            egui::pos2(dl_btn.rect.right() - 5.0, dl_btn.rect.top() + 5.0),
                            3.0,
                            p.accent,
                        );
                    }
                    if dl_btn.clicked() {
                        anim.downloads_popover_open = !anim.downloads_popover_open;
                        if anim.downloads_popover_open {
                            anim.downloads_unseen_done = false;
                            anim.extensions_popover_open = false;
                            anim.extensions_menu_for = None;
                            *menu_open = false;
                        }
                    }
                    anim.downloads_popover_anchor = Some(dl_btn.rect);
                    let ext_btn = nav_icon_button_colored(
                        ui,
                        &p,
                        "top_extensions_btn",
                        "Extensions",
                        IconKind::PuzzlePiece,
                        anim.extensions_popover_open,
                    );
                    if ext_btn.clicked() {
                        anim.extensions_popover_open = !anim.extensions_popover_open;
                        anim.extensions_menu_for = None;
                        if anim.extensions_popover_open {
                            *menu_open = false;
                        }
                    }
                    anim.extensions_popover_anchor = Some(ext_btn.rect);
                    let lock_tip = if config.layout_locked {
                        "Unlock layout resize"
                    } else {
                        "Lock layout resize"
                    };
                    if nav_icon_button_colored(
                        ui,
                        &p,
                        "top_layout_lock_btn",
                        lock_tip,
                        IconKind::Lock,
                        config.layout_locked,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::ToggleLayoutLock);
                    }
                    // Render pinned enabled extension badges
                    for ext_path in pinned_exts.iter().rev() {
                        let info = crate::config::read_extension_manifest(ext_path);
                        let badge_col = extension_badge_color(&info.name);
                        let is_pop_open = anim.extension_popup_path.as_deref() == Some(*ext_path);
                        let (br, bresp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                        if bresp.hovered() || is_pop_open {
                            ui.painter().rect_filled(
                                br,
                                CornerRadius::same(6),
                                if is_pop_open {
                                    p.surface_active
                                } else {
                                    p.surface_hover
                                },
                            );
                        }
                        let dot = Rect::from_center_size(br.center(), Vec2::splat(18.0));
                        paint_extension_icon(
                            ui,
                            dot,
                            &info,
                            badge_col,
                            CornerRadius::same(4),
                            10.0,
                        );
                        let bresp = bresp.on_hover_text(&info.name);
                        if bresp.secondary_clicked() {
                            if crate::config::resolve_extension_click_action(
                                info.default_popup.is_some(),
                                true,
                            ) == crate::config::ExtensionClickAction::OpenContextMenu
                            {
                                let pos = bresp
                                    .interact_pointer_pos()
                                    .unwrap_or_else(|| pos2(br.right(), br.bottom() + 4.0));
                                anim.extension_context_menu = Some(((*ext_path).to_owned(), pos));
                                anim.extension_confirm_remove = None;
                                anim.extension_popup_path = None;
                                anim.extensions_popover_open = false;
                                anim.downloads_popover_open = false;
                                *menu_open = false;
                            }
                        } else if bresp.clicked() {
                            match crate::config::resolve_extension_click_action(
                                info.default_popup.is_some(),
                                false,
                            ) {
                                crate::config::ExtensionClickAction::OpenPopup => {
                                    if let Some(popup_url) = info.popup_url() {
                                        anim.extension_popup_path = None;
                                        anim.extension_context_menu = None;
                                        anim.extensions_popover_open = false;
                                        anim.extensions_menu_for = None;
                                        anim.downloads_popover_open = false;
                                        *menu_open = false;
                                        let anchor_pos = (
                                            (br.right() - 360.0).max(0.0).round() as i32,
                                            (br.bottom() + 6.0).round() as i32,
                                        );
                                        actions.push(UiAction::OpenExtensionPopup {
                                            popup_url,
                                            anchor_pos,
                                        });
                                    } else if is_pop_open {
                                        anim.extension_popup_path = None;
                                    } else {
                                        anim.extension_popup_path = Some((*ext_path).to_owned());
                                        anim.extension_popup_anchor = Some(br);
                                        anim.extension_context_menu = None;
                                        anim.extensions_popover_open = false;
                                        anim.extensions_menu_for = None;
                                        anim.downloads_popover_open = false;
                                        *menu_open = false;
                                    }
                                }
                                crate::config::ExtensionClickAction::TriggerAction => {
                                    anim.extension_popup_path = None;
                                    anim.extension_context_menu = None;
                                    actions.push(UiAction::TriggerExtensionAction(
                                        (*ext_path).to_owned(),
                                    ));
                                }
                                crate::config::ExtensionClickAction::OpenContextMenu => {}
                            }
                        }
                    }
                });
            }

            let ext_fade = ui.ctx().animate_bool_with_time(
                Id::unique("ext_pop_fade"),
                anim.extensions_popover_open,
                0.13,
            );
            if anim.extensions_popover_open || ext_fade > 0.01 {
                show_extensions_popover(ui, state, config, &p, anim, ext_fade, actions);
            }
            if anim.extension_popup_path.is_some() {
                show_extension_action_popup(ui, &p, anim, actions);
            }
            if anim.extension_context_menu.is_some() {
                show_extension_context_menu(ui, config, &p, anim, actions);
            }
            let dl_fade = ui.ctx().animate_bool_with_time(
                Id::unique("dl_pop_fade"),
                anim.downloads_popover_open,
                0.13,
            );
            if anim.downloads_popover_open || dl_fade > 0.01 {
                show_downloads_popover(ui, downloads, &p, anim, dl_fade, actions);
            }

            // 3. Optional Bookmarks Bar (auto-hidden in Compact Mode unless on New Tab)
            if show_bm_bar {
                let bm_h = metrics.bookmarks_bar_height;
                let (bm_outer, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), bm_h), Sense::hover());
                if show_horiz_strip {
                    ui.painter()
                        .rect_filled(bm_outer, CornerRadius::ZERO, toolbar_bg);
                    ui.painter().line_segment(
                        [
                            pos2(bm_outer.left(), bm_outer.bottom() - 0.5),
                            pos2(bm_outer.right(), bm_outer.bottom() - 0.5),
                        ],
                        Stroke::new(1.0, p.border),
                    );
                }
                let bm_inner = bm_outer.shrink2(Vec2::new(pad as f32, 0.0));
                let mut bm_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(bm_inner)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                show_bookmarks_bar(&mut bm_ui, bookmarks, favicons, &p, anim, actions);
            }
        });

    let r = panel_resp.response.rect;
    // Bottom-edge drag-to-resize handle for proportional topbar scaling (hidden when locked).
    if !config.layout_locked {
        let resize_r = Rect::from_min_max(
            pos2(r.left() + 8.0, r.bottom() - 3.0),
            pos2(r.right() - 8.0, r.bottom() + 4.0),
        );
        let rh_resp = ui.interact(resize_r, Id::unique("topbar_resize_handle"), Sense::drag());
        if rh_resp.hovered() || rh_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            ui.ctx()
                .layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    Id::unique("topbar_resize_line"),
                ))
                .line_segment(
                    [
                        pos2(r.left() + 12.0, r.bottom().round()),
                        pos2(r.right() - 12.0, r.bottom().round()),
                    ],
                    Stroke::new(2.0, p.accent),
                );
        }
        if rh_resp.dragged() {
            let next_h = (nav_h + rh_resp.drag_delta().y).clamp(32.0, 68.0);
            ui.ctx().data_mut(|d| d.insert_temp(custom_h_id, next_h));
        }
    }
    let anchor = Rect::from_min_max(
        pos2((r.right() - 236.0).max(r.left() + 8.0), r.top() + 4.0),
        pos2(r.right(), r.top() + 4.0),
    );
    show_browser_menu(
        ui.ctx(),
        anchor,
        config.tab_layout,
        &p,
        menu_open,
        zoom_percent,
        anim,
        actions,
    );

    if let Some(ctx_menu) = anim.tab_context_menu.clone() {
        show_tab_context_menu(ui.ctx(), state, &p, &ctx_menu, anim, actions);
    }
    crate::ui::sidebar::show_tab_group_overlays(ui.ctx(), &p, anim);
}

fn ellipsize_text(
    ui: &Ui,
    text: &str,
    font: &FontId,
    color: Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_w {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    let mut best = ui
        .painter()
        .layout_no_wrap("…".to_owned(), font.clone(), color);
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let mut s: String = chars[..mid].iter().collect();
        s.push('…');
        let g = ui.painter().layout_no_wrap(s, font.clone(), color);
        if g.size().x <= max_w {
            best = g;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn show_horizontal_tab_strip(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    p: &Palette,
    tab_strip_h: f32,
    _toolbar_bg: Color32,
    is_fullscreen: bool,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let ws = state.active_workspace();
    let active_tab = ws.active_tab;
    let count = ws.tab_ids.len().max(1) as f32;
    let (strip_outer_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), tab_strip_h), Sense::hover());
    let strip_rect = strip_outer_rect.shrink2(Vec2::new(8.0, 0.0));
    let show_ctrls =
        !is_fullscreen && config.window_controls_style != crate::config::WindowControlsStyle::None;
    let win_ctrl_w = if show_ctrls {
        config.window_controls_style.reserved_width() + 8.0
    } else {
        0.0
    };
    let new_btn_w = 28.0;
    let gap = 2.0;
    let max_tabs_area = (strip_rect.width() - win_ctrl_w - new_btn_w - 12.0).max(100.0);
    let tab_w = ((max_tabs_area - gap * (count - 1.0)) / count).clamp(76.0, 210.0);
    let total_tabs_w = count * tab_w + (count - 1.0) * gap;
    let scroll_w = total_tabs_w.min(max_tabs_area);

    let mut strip_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(strip_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    {
        let ui = &mut strip_ui;
        ui.spacing_mut().item_spacing.x = 2.0;

        if show_ctrls && config.window_controls_position == WindowControlsPosition::Left {
            render_window_controls(
                ui,
                p,
                config.window_controls_style,
                config.window_controls_position,
                false,
                actions,
            );
            ui.add_space(6.0);
        }

        let tabs_rect = Rect::from_min_size(
            pos2(ui.cursor().left(), strip_rect.top()),
            Vec2::new(scroll_w, tab_strip_h),
        );
        let _ = ui.allocate_exact_size(tabs_rect.size(), Sense::hover());
        let mut tabs_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tabs_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        tabs_ui.set_clip_rect(tabs_rect);
        ScrollArea::horizontal()
            .id_salt(Id::unique("horiz_tab_scroll"))
            .max_width(scroll_w)
            .max_height(tab_strip_h)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut tabs_ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let pointer_x = ui.input(|i| i.pointer.interact_pos().map(|pt| pt.x));
                    let mut drop_target: Option<(usize, f32, f32, f32)> = None;
                    let mut drag_from_idx: Option<usize> = None;

                    anim.tab_groups.retain_mut(|g| {
                        g.tab_ids.retain(|id| ws.tab_ids.contains(id));
                        !g.tab_ids.is_empty()
                    });
                    let mut drawn_group_pills = std::collections::HashSet::<u64>::new();
                    let mut toggle_group_id: Option<u64> = None;

                    for (idx, &tab_id) in ws.tab_ids.iter().enumerate() {
                        let tab_group_info = anim
                            .tab_groups
                            .iter()
                            .find(|g| g.tab_ids.contains(&tab_id))
                            .map(|g| (g.id, g.name.clone(), g.color, g.collapsed, g.tab_ids.len()));
                        let is_active = active_tab == Some(tab_id);
                        if let Some((gid, ref gname, gcolor, gcollapsed, gcount)) = tab_group_info {
                            if drawn_group_pills.insert(gid) {
                                let gc = Color32::from_rgb(gcolor[0], gcolor[1], gcolor[2]);
                                let pill_label = format!("{gname} ({gcount})");
                                let pill_w =
                                    (pill_label.len() as f32 * 6.8 + 18.0).clamp(52.0, 148.0);
                                let (p_slot, p_resp) = ui.allocate_exact_size(
                                    Vec2::new(pill_w, tab_strip_h),
                                    Sense::click(),
                                );
                                let p_rect = Rect::from_center_size(
                                    p_slot.center(),
                                    Vec2::new(pill_w, 22.0),
                                );
                                ui.painter().rect_filled(p_rect, CornerRadius::same(11), gc);
                                ui.painter().text(
                                    p_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    &pill_label,
                                    FontId::proportional(11.0),
                                    Color32::from_rgb(0x18, 0x16, 0x1C),
                                );
                                let p_resp = p_resp.on_hover_text(
                                    "Click to collapse/expand · Right-click for group options",
                                );
                                if p_resp.clicked() {
                                    toggle_group_id = Some(gid);
                                } else if p_resp.secondary_clicked() {
                                    let pos = ui
                                        .input(|i| i.pointer.interact_pos())
                                        .unwrap_or(p_rect.left_bottom());
                                    anim.group_context_menu = Some((gid, pos));
                                }
                            }
                            if gcollapsed && !is_active {
                                continue;
                            }
                        }

                        if anim.dragging_tab == Some(tab_id) {
                            drag_from_idx = Some(idx);
                        }
                        let Some(tab) = state.tab(tab_id) else {
                            continue;
                        };
                        let next_is_active = ws
                            .tab_ids
                            .get(idx + 1)
                            .is_some_and(|&nid| active_tab == Some(nid));

                        let open_anim_id = Id::unique(("htab_open_anim", tab.id.0));
                        let now_tab_t = ui.ctx().input(|i| i.time);
                        let (prev_open_t, prev_open_time) = ui.ctx().data(|d| {
                            d.get_temp::<(f32, f64)>(open_anim_id)
                                .unwrap_or((0.25, now_tab_t))
                        });
                        let dt_tab = (now_tab_t - prev_open_time).clamp(0.0, 0.05) as f32;
                        let (open_t, open_still_anim) =
                            crate::ui::step_anim_progress(prev_open_t, 1.0, dt_tab, 0.14);
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(open_anim_id, (open_t, now_tab_t)));
                        if open_still_anim {
                            ui.ctx().request_repaint();
                        }
                        let anim_tab_w = (tab_w * crate::ui::ease_out_cubic(open_t)).max(24.0);

                        let (slot_rect, row_resp) = ui.allocate_exact_size(
                            Vec2::new(anim_tab_w, tab_strip_h),
                            Sense::click_and_drag(),
                        );
                        // Floating rounded tab silhouette anchored strictly to `strip_rect`
                        // with uniform vertical inset inside the tab strip.
                        let v_inset = if config.compact_mode { 3.0 } else { 4.0 };
                        let rect = Rect::from_min_max(
                            pos2(slot_rect.left(), strip_rect.top() + v_inset),
                            pos2(slot_rect.right(), strip_rect.bottom() - v_inset),
                        );
                        let visual_center_y = strip_rect.center().y;
                        if row_resp.drag_started_by(egui::PointerButton::Primary) {
                            anim.dragging_tab = Some(tab.id);
                        }

                        let show_close = is_active || row_resp.hovered() || tab_w >= 110.0;
                        let close_rect = Rect::from_center_size(
                            pos2((rect.right() - 14.0).round(), visual_center_y.round()),
                            Vec2::splat(16.0),
                        );
                        let close_resp = if show_close {
                            ui.interact(
                                close_rect,
                                Id::unique(("htab_close", tab.id.0)),
                                Sense::click(),
                            )
                        } else {
                            row_resp.clone()
                        };

                        let hovered = row_resp.hovered() || (show_close && close_resp.hovered());
                        let hover_t = ui.ctx().animate_bool_with_time(
                            Id::unique(("htab_hover", tab.id.0)),
                            hovered && !is_active,
                            0.08,
                        );
                        let active_t = ui.ctx().animate_bool_with_time(
                            Id::unique(("htab_active_pill", tab.id.0)),
                            is_active,
                            0.11,
                        );
                        let tab_radius = if config.compact_mode {
                            crate::theme::scaled_radius(config.rounding_scale_px, 0.75)
                        } else {
                            crate::theme::scaled_radius(config.rounding_scale_px, 1.0)
                        };

                        if is_active || anim.split_secondary_tab == Some(tab_id) {
                            let is_sec = anim.split_secondary_tab == Some(tab_id);
                            let fill = lerp_color(
                                p.surface_hover,
                                p.surface_active,
                                active_t.max(if is_sec { 1.0 } else { 0.0 }),
                            );
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(tab_radius),
                                fill,
                                Stroke::new(1.0, if is_sec { p.accent } else { p.border }),
                                egui::StrokeKind::Inside,
                            );
                        } else if hover_t > 0.01 {
                            ui.painter().rect_filled(
                                rect.shrink2(Vec2::new(1.0, 0.0)),
                                CornerRadius::same(tab_radius),
                                lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
                            );
                        }
                        if let Some((_gid, _, gcolor, _, _)) = tab_group_info {
                            let gc = Color32::from_rgb(gcolor[0], gcolor[1], gcolor[2]);
                            ui.painter().line_segment(
                                [
                                    pos2(rect.left() + 6.0, rect.bottom() - 1.5),
                                    pos2(rect.right() - 6.0, rect.bottom() - 1.5),
                                ],
                                Stroke::new(2.0, gc),
                            );
                        }

                        let prev_hovered_tab = ui.ctx().data(|d| {
                            d.get_temp::<Option<TabId>>(Id::unique("htab_hovered_id"))
                                .flatten()
                        });
                        let next_is_hovered = ws
                            .tab_ids
                            .get(idx + 1)
                            .is_some_and(|&nid| prev_hovered_tab == Some(nid));
                        if hovered {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(Id::unique("htab_hovered_id"), Some(tab.id));
                            });
                        } else if prev_hovered_tab == Some(tab.id) {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(Id::unique("htab_hovered_id"), None::<TabId>);
                            });
                        }

                        if !is_active
                            && !next_is_active
                            && !hovered
                            && !next_is_hovered
                            && idx + 1 < ws.tab_ids.len()
                        {
                            let sx = (rect.right() + gap * 0.5).round();
                            let half_h = 7.5;
                            let cy = rect.center().y;
                            ui.painter().line_segment(
                                [
                                    pos2(sx, (cy - half_h).round()),
                                    pos2(sx, (cy + half_h).round()),
                                ],
                                Stroke::new(1.0, p.border),
                            );
                        }

                        let icon_center =
                            pos2((rect.left() + 14.0).round(), visual_center_y.round());
                        let mute_hit_rect = Rect::from_center_size(icon_center, Vec2::splat(18.0));
                        let can_toggle_mute =
                            tab.protection.playing_audio || tab.protection.is_muted;
                        let mute_resp = if can_toggle_mute {
                            Some(ui.interact(
                                mute_hit_rect,
                                Id::unique(("htab_mute_btn", tab.id.0)),
                                Sense::click(),
                            ))
                        } else {
                            None
                        };
                        let is_discarded = tab.lifecycle == TabLifecycle::Discarded;
                        let fallback_icon = internal_tab_icon(&tab.url);
                        if is_discarded {
                            icons::paint_sized(
                                ui.painter(),
                                icon_center,
                                fallback_icon,
                                14.0,
                                p.text_discarded,
                            );
                        } else if tab.protection.is_muted {
                            icons::paint(ui, icon_center, IconKind::VolumeOff, p.text_secondary);
                        } else if tab.protection.playing_audio {
                            icons::paint(ui, icon_center, IconKind::Volume2, p.accent);
                        } else if tab.protection.is_loading {
                            icons::paint_spinner(ui, icon_center, 6.2, p.accent);
                        } else if tab.url.is_empty() {
                            if let Some(tex) = crate::ui::viewport::shizu_logo_texture(ui.ctx()) {
                                ui.painter().image(
                                    tex.id(),
                                    Rect::from_center_size(icon_center, Vec2::splat(16.0)),
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                icons::paint_sized(
                                    ui.painter(),
                                    icon_center,
                                    fallback_icon,
                                    14.0,
                                    p.text_secondary,
                                );
                            }
                        } else if parse_internal_url(&tab.url).is_none() {
                            let host = extract_host(&tab.url).unwrap_or_default();
                            if let Some(tex) = favicons.get_or_fetch(
                                ui.ctx(),
                                &host,
                                favicon_urls.get(&tab.id).map(String::as_str),
                            ) {
                                ui.painter().image(
                                    tex.id(),
                                    Rect::from_center_size(icon_center, Vec2::splat(16.0)),
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                icons::paint(ui, icon_center, fallback_icon, p.text_secondary);
                            }
                        } else {
                            icons::paint_sized(
                                ui.painter(),
                                icon_center,
                                fallback_icon,
                                14.0,
                                p.text_secondary,
                            );
                        }

                        let title_color = if is_discarded {
                            p.text_discarded
                        } else if is_active {
                            p.text_primary
                        } else {
                            lerp_color(p.text_secondary, p.text_primary, hover_t * 0.6)
                        };
                        let right_reserve = if is_active || hovered { 26.0 } else { 8.0 };
                        let title_left = rect.left() + 28.0;
                        let max_title_w = (rect.right() - right_reserve - title_left).max(12.0);
                        let font = FontId::proportional(12.5);
                        let galley =
                            ellipsize_text(ui, &tab.title, &font, title_color, max_title_w);
                        let title_pos = pos2(
                            title_left.round(),
                            (visual_center_y - galley.size().y * 0.5).round(),
                        );
                        ui.painter().galley(title_pos, galley, title_color);

                        if hovered || is_active {
                            let x_hov = show_close && close_resp.hovered();
                            let x_hov_t = ui.ctx().animate_bool_with_time(
                                Id::unique(("htab_x_hov", tab.id.0)),
                                x_hov,
                                0.07,
                            );
                            if x_hov_t > 0.01 {
                                ui.painter().circle_filled(
                                    close_rect.center(),
                                    8.0,
                                    Color32::from_rgba_unmultiplied(
                                        p.danger.r(),
                                        p.danger.g(),
                                        p.danger.b(),
                                        (x_hov_t * 36.0).round() as u8,
                                    ),
                                );
                            }
                            let x_col = lerp_color(p.text_secondary, p.danger, x_hov_t);
                            icons::paint_sized(
                                ui.painter(),
                                close_rect.center(),
                                IconKind::Close,
                                11.5,
                                x_col,
                            );
                        }

                        if show_close && close_resp.clicked() {
                            anim.closing_tabs.push(ClosingTabAnim {
                                title: tab.title.clone(),
                                started_at: Instant::now(),
                            });
                            actions.push(UiAction::CloseTab(tab.id));
                        } else if mute_resp.as_ref().is_some_and(egui::Response::clicked) {
                            actions.push(UiAction::ToggleMuteTab(tab.id));
                        } else if row_resp.middle_clicked() {
                            anim.closing_tabs.push(ClosingTabAnim {
                                title: tab.title.clone(),
                                started_at: Instant::now(),
                            });
                            actions.push(UiAction::CloseTab(tab.id));
                        } else if row_resp.clicked() && !is_active {
                            actions.push(UiAction::ActivateTab(tab.id));
                        } else if row_resp.secondary_clicked() {
                            anim.tab_context_menu = Some(TabContextMenu {
                                tab_id: tab.id,
                                screen_pos: row_resp
                                    .interact_pointer_pos()
                                    .unwrap_or_else(|| rect.center_bottom()),
                            });
                        }

                        if anim.dragging_tab.is_some() {
                            if let Some(px) = pointer_x {
                                if px >= rect.left() - gap && px <= rect.right() + gap {
                                    let (tidx, lx) = if px < rect.center().x {
                                        (idx, rect.left() - 1.0)
                                    } else {
                                        (idx + 1, rect.right() + 1.0)
                                    };
                                    drop_target = Some((
                                        tidx,
                                        lx,
                                        slot_rect.top() + 6.0,
                                        slot_rect.bottom() - 6.0,
                                    ));
                                }
                            }
                        }
                    }

                    if let Some(drag_id) = anim.dragging_tab {
                        if let Some((target_idx, lx, top, bottom)) = drop_target {
                            ui.painter().line_segment(
                                [pos2(lx.round(), top), pos2(lx.round(), bottom)],
                                Stroke::new(1.5, p.accent),
                            );
                            if ui.input(|i| i.pointer.primary_released()) {
                                let adjusted = match drag_from_idx {
                                    Some(from) if target_idx > from => target_idx - 1,
                                    _ => target_idx,
                                };
                                actions.push(UiAction::ReorderTab {
                                    tab_id: drag_id,
                                    target_index: adjusted,
                                });
                                anim.dragging_tab = None;
                            }
                        } else if ui.input(|i| i.pointer.primary_released()) {
                            // Keep dragging_tab alive until viewport.rs checks Split View drop zones.
                        }
                    }
                    if let Some(gid) = toggle_group_id {
                        crate::session::toggle_group_collapsed(&mut anim.tab_groups, gid);
                    }
                });
            });

        // '+' button tucked right after the last tab, vertically centered with the tab row
        let (plus_r, plus_resp) =
            ui.allocate_exact_size(Vec2::new(28.0, tab_strip_h), Sense::click());
        let plus_center = pos2(plus_r.center().x.round(), strip_rect.center().y.round());
        let plus_hov_t =
            ui.ctx()
                .animate_bool_with_time(Id::unique("htab_plus_hov"), plus_resp.hovered(), 0.08);
        let is_text_drop_plus = anim.dragging_text.is_some()
            && ui
                .ctx()
                .pointer_latest_pos()
                .is_some_and(|pt| plus_r.contains(pt));
        if plus_hov_t > 0.01 || is_text_drop_plus {
            ui.painter().circle_filled(
                plus_center,
                12.0,
                if is_text_drop_plus {
                    Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 64)
                } else {
                    lerp_color(Color32::TRANSPARENT, p.surface_hover, plus_hov_t)
                },
            );
            if is_text_drop_plus {
                ui.painter()
                    .circle_stroke(plus_center, 12.0, Stroke::new(1.5, p.accent));
            }
        }
        if is_text_drop_plus && ui.input(|i| i.pointer.primary_released()) {
            if let Some(txt) = anim.dragging_text.take() {
                if let Some(url) =
                    crate::session::classify_dropped_text_url(&txt, config.search_engine)
                {
                    actions.push(UiAction::OpenBookmarkBackground(url));
                }
            }
        }
        icons::paint_sized(
            ui.painter(),
            plus_center,
            IconKind::Plus,
            14.0,
            if is_text_drop_plus {
                p.accent
            } else {
                lerp_color(p.text_secondary, p.text_primary, plus_hov_t)
            },
        );
        if plus_resp.on_hover_text("New Tab (Ctrl+T)").clicked() {
            actions.push(UiAction::NewTab);
        }

        // Draggable empty space up to right-aligned window controls
        let right_ctrl_reserve =
            if show_ctrls && config.window_controls_position == WindowControlsPosition::Right {
                config.window_controls_style.reserved_width() + 4.0
            } else {
                0.0
            };
        let drag_w = (ui.available_width() - right_ctrl_reserve).max(0.0);
        if drag_w > 4.0 {
            let (_drag_rect, drag_resp) =
                ui.allocate_exact_size(Vec2::new(drag_w, tab_strip_h), Sense::click_and_drag());
            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                actions.push(UiAction::DragWindow);
            }
            if drag_resp.double_clicked() {
                actions.push(UiAction::ToggleMaximizeWindow);
            }
        }

        if show_ctrls && config.window_controls_position == WindowControlsPosition::Right {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_window_controls(
                    ui,
                    p,
                    config.window_controls_style,
                    config.window_controls_position,
                    true,
                    actions,
                );
            });
        }
    }
}

pub(crate) fn extension_badge_color(name: &str) -> Color32 {
    const PALETTE: &[Color32] = &[
        Color32::from_rgb(0xC9, 0x3B, 0x3B),
        Color32::from_rgb(0x3B, 0x82, 0xF6),
        Color32::from_rgb(0x10, 0xB9, 0x81),
        Color32::from_rgb(0x8B, 0x5C, 0xF6),
        Color32::from_rgb(0xF5, 0x9E, 0x0B),
        Color32::from_rgb(0xEC, 0x48, 0x99),
        Color32::from_rgb(0x64, 0x74, 0x8B),
    ];
    let hash = name.bytes().fold(0usize, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(b as usize)
    });
    PALETTE[hash % PALETTE.len()]
}

/// Decodes and caches an extension's PNG icon as an `egui::TextureHandle`.
fn load_extension_icon_texture(
    ctx: &egui::Context,
    icon_path: &str,
) -> Option<egui::TextureHandle> {
    let key = Id::unique(("ext_icon_tex", icon_path));
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key)) {
        return cached;
    }
    let loaded = std::fs::read(icon_path)
        .ok()
        .and_then(|bytes| image::load_from_memory(&bytes).ok())
        .map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            ctx.load_texture(
                format!("ext_icon:{icon_path}"),
                color_img,
                egui::TextureOptions::LINEAR,
            )
        });
    ctx.data_mut(|d| d.insert_temp(key, loaded.clone()));
    loaded
}

/// Paints an extension's real decoded PNG icon if available, otherwise falls back
/// to a rounded monogram badge.
pub(crate) fn paint_extension_icon(
    ui: &Ui,
    rect: Rect,
    info: &crate::config::ExtensionManifestInfo,
    fallback_col: Color32,
    radius: CornerRadius,
    font_size: f32,
) {
    if let Some(path) = info.icon_path.as_deref() {
        if let Some(tex) = load_extension_icon_texture(ui.ctx(), path) {
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            return;
        }
    }
    ui.painter().rect_filled(rect, radius, fallback_col);
    let initial = info
        .name
        .chars()
        .next()
        .unwrap_or('E')
        .to_ascii_uppercase()
        .to_string();
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        FontId::proportional(font_size),
        Color32::WHITE,
    );
}

fn show_extensions_popover(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    p: &Palette,
    anim: &mut SidebarAnimState,
    fade: f32,
    actions: &mut Vec<UiAction>,
) {
    let anchor = anim.extensions_popover_anchor.unwrap_or_else(|| {
        Rect::from_min_size(
            pos2(ui.ctx().content_rect().right() - 180.0, 40.0),
            Vec2::splat(24.0),
        )
    });
    let pop_w = 296.0;
    let pop_x = (anchor.right() - pop_w)
        .max(12.0)
        .min((ui.ctx().content_rect().right() - pop_w - 12.0).max(12.0));
    let pop_y = anchor.bottom() + 6.0 + (1.0 - fade) * -6.0;

    let active_url = state
        .active_tab_id()
        .and_then(|id| state.tab(id))
        .map(|t| t.url.as_str())
        .unwrap_or("");

    let area_resp = egui::Area::new(Id::unique("extensions_toolbar_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(pop_x.round(), pop_y.round()))
        .show(ui.ctx(), |ui| {
            ui.set_opacity(fade);
            Frame::new()
                .fill(p.surface_elevated)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::ZERO)
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(pop_w);

                    // Header: "Extensions" + X close button
                    Frame::new()
                        .inner_margin(egui::Margin {
                            left: 16,
                            right: 12,
                            top: 12,
                            bottom: 8,
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Extensions")
                                        .size(16.0)
                                        .color(p.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (xr, xresp) =
                                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                                    if xresp.hovered() {
                                        ui.painter().rect_filled(
                                            xr,
                                            CornerRadius::same(6),
                                            p.surface_hover,
                                        );
                                    }
                                    crate::ui::icons::paint_sized(
                                        ui.painter(),
                                        xr.center(),
                                        IconKind::Close,
                                        14.0,
                                        if xresp.hovered() {
                                            p.text_primary
                                        } else {
                                            p.text_secondary
                                        },
                                    );
                                    if xresp.clicked() {
                                        anim.extensions_popover_open = false;
                                        anim.extensions_menu_for = None;
                                    }
                                });
                            });
                        });

                    // Extension access summary + list
                    let mut with_access = Vec::new();
                    let mut no_access = Vec::new();
                    for path in &config.unpacked_extensions {
                        let info = crate::config::read_extension_manifest(path);
                        if info.accesses_url(active_url) {
                            with_access.push((path.clone(), info));
                        } else {
                            no_access.push((path.clone(), info));
                        }
                    }

                    Frame::new()
                        .inner_margin(egui::Margin {
                            left: 16,
                            right: 12,
                            top: 2,
                            bottom: 10,
                        })
                        .show(ui, |ui| {
                            if config.unpacked_extensions.is_empty() {
                                ui.label(
                                    egui::RichText::new("No extensions installed")
                                        .size(13.0)
                                        .color(p.text_primary),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Load unpacked Chromium extensions from Manage extensions.",
                                    )
                                    .size(12.0)
                                    .color(p.text_secondary),
                                );
                            } else {
                                if !with_access.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Full access")
                                            .size(12.5)
                                            .color(p.text_primary),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "These extensions can see and change information on this site.",
                                        )
                                        .size(11.5)
                                        .color(p.text_secondary),
                                    );
                                    ui.add_space(6.0);
                                    for (path, info) in &with_access {
                                        show_extension_popover_row(ui, config, p, anim, path, info, actions);
                                    }
                                    if !no_access.is_empty() {
                                        ui.add_space(8.0);
                                    }
                                }
                                if !no_access.is_empty() {
                                    ui.label(
                                        egui::RichText::new("No access needed")
                                            .size(12.5)
                                            .color(p.text_primary),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "These extensions don't need to see and change information on this site.",
                                        )
                                        .size(11.5)
                                        .color(p.text_secondary),
                                    );
                                    ui.add_space(6.0);
                                    for (path, info) in &no_access {
                                        show_extension_popover_row(ui, config, p, anim, path, info, actions);
                                    }
                                }
                            }
                        });

                    // Hairline divider
                    let (sep, _) =
                        ui.allocate_exact_size(Vec2::new(pop_w, 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [pos2(sep.left(), sep.center().y), pos2(sep.right(), sep.center().y)],
                        Stroke::new(1.0, p.border),
                    );

                    // Footer: "Manage extensions"
                    let (row_r, row_resp) =
                        ui.allocate_exact_size(Vec2::new(pop_w, 40.0), Sense::click());
                    if row_resp.hovered() {
                        ui.painter().rect_filled(
                            row_r,
                            CornerRadius {
                                nw: 0,
                                ne: 0,
                                sw: 12,
                                se: 12,
                            },
                            p.surface_hover,
                        );
                    }
                    crate::ui::icons::paint_sized(
                        ui.painter(),
                        pos2(row_r.left() + 24.0, row_r.center().y),
                        IconKind::Gear,
                        15.0,
                        p.text_secondary,
                    );
                    ui.painter().text(
                        pos2(row_r.left() + 44.0, row_r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Manage extensions",
                        egui::FontId::proportional(13.0),
                        p.text_primary,
                    );
                    if row_resp.clicked() {
                        anim.extensions_popover_open = false;
                        anim.extensions_menu_for = None;
                        actions.push(UiAction::OpenInternal {
                            url: "browser://extensions",
                            title: "Extensions",
                        });
                    }
                });
        });

    // Dismiss on outside click or Escape (deferred until frame after opening)
    let guard_id = Id::unique("guard_extensions_toolbar_popover");
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let outside_click = crate::ui::should_dismiss_outside_click(
        ui.ctx(),
        guard_id,
        anim.extensions_popover_open,
        area_resp.response.rect,
        Some(anchor),
    );
    if esc || outside_click {
        crate::ui::clear_popover_guard(ui.ctx(), guard_id);
        anim.extensions_popover_open = false;
        anim.extensions_menu_for = None;
    }
}

fn show_extension_action_popup(
    ui: &mut Ui,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let Some(path) = anim.extension_popup_path.clone() else {
        return;
    };
    let info = crate::config::read_extension_manifest(&path);
    let anchor = anim.extension_popup_anchor.unwrap_or_else(|| {
        Rect::from_min_size(
            pos2(ui.ctx().content_rect().right() - 180.0, 40.0),
            Vec2::splat(24.0),
        )
    });
    let pop_w = 300.0;
    let content = ui.ctx().content_rect();
    let clamped = crate::ui::clamp_popup_pos(
        pos2(anchor.right() - pop_w, anchor.bottom() + 6.0),
        Vec2::new(pop_w, 220.0),
        content,
    );
    let guard_id = Id::unique("guard_ext_action_popup");

    let area_resp = egui::Area::new(Id::unique("extension_action_popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(clamped)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(14))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(115),
                })
                .show(ui, |ui| {
                    ui.set_width(pop_w - 28.0);
                    ui.horizontal(|ui| {
                        let (br, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        paint_extension_icon(
                            ui,
                            br,
                            &info,
                            extension_badge_color(&info.name),
                            CornerRadius::same(5),
                            11.0,
                        );
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(
                                egui::RichText::new(&info.name)
                                    .size(13.0)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "v{} · MV{}",
                                    info.version, info.manifest_version
                                ))
                                .size(11.0)
                                .color(p.text_secondary),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    if let Some(rel) = info.default_popup.as_deref() {
                        ui.label(
                            egui::RichText::new(format!(
                                "Popup ({rel}) requires Chrome-runtime windowed mode. CEF 158 windowless OSR is Alloy-only and does not expose ExtensionHandler / runtime load_extension APIs."
                            ))
                            .size(11.5)
                            .color(p.text_secondary),
                        );
                        if let Some(id) = info.extension_id.as_deref() {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(format!("ID: {id} · loaded via --load-extension on startup"))
                                    .size(10.5)
                                    .monospace()
                                    .color(p.text_discarded),
                            );
                        }
                    } else {
                        ui.label(
                            egui::RichText::new("This extension has no popup UI.")
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if let Some(opt_url) = info.options_url() {
                            if ui
                                .small_button(egui::RichText::new("Options").size(11.5))
                                .clicked()
                            {
                                anim.extension_popup_path = None;
                                actions.push(UiAction::OpenNewTabWithUrl(opt_url));
                            }
                        }
                        if ui
                            .small_button(egui::RichText::new("Manage").size(11.5))
                            .clicked()
                        {
                            anim.extension_popup_path = None;
                            actions.push(UiAction::OpenInternal {
                                url: "browser://extensions",
                                title: "Extensions",
                            });
                        }
                    });
                });
        });

    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let outside = crate::ui::should_dismiss_outside_click(
        ui.ctx(),
        guard_id,
        true,
        area_resp.response.rect,
        Some(anchor),
    );
    if esc || outside {
        crate::ui::clear_popover_guard(ui.ctx(), guard_id);
        anim.extension_popup_path = None;
    }
}

fn show_extension_context_menu(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let Some((path, raw_pos)) = anim.extension_context_menu.clone() else {
        return;
    };
    let info = crate::config::read_extension_manifest(&path);
    let is_pinned = config.pinned_extensions.iter().any(|ep| ep == &path);
    let confirming = anim.extension_confirm_remove.as_deref() == Some(path.as_str());
    let menu_w = 212.0;
    let menu_h = if confirming { 166.0 } else { 142.0 };
    let pos =
        crate::ui::clamp_popup_pos(raw_pos, Vec2::new(menu_w, menu_h), ui.ctx().content_rect());
    let guard_id = Id::unique("guard_ext_context_menu");

    let area_resp = egui::Area::new(Id::unique("extension_context_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(6))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(115),
                })
                .show(ui, |ui| {
                    ui.set_width(menu_w - 12.0);
                    let row = |ui: &mut Ui, label: &str, color: Color32, enabled: bool| -> bool {
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 28.0),
                            if enabled {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        if enabled && resp.hovered() {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(6), p.surface_hover);
                        }
                        ui.painter().text(
                            pos2(r.left() + 10.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(12.5),
                            if enabled { color } else { p.text_discarded },
                        );
                        enabled && resp.clicked()
                    };

                    let has_options = info.options_page.is_some();
                    if row(ui, "Extension options", p.text_primary, has_options) {
                        if let Some(url) = info.options_url() {
                            actions.push(UiAction::OpenNewTabWithUrl(url));
                        } else {
                            actions.push(UiAction::OpenInternal {
                                url: "browser://extensions",
                                title: "Extensions",
                            });
                        }
                        anim.extension_context_menu = None;
                        anim.extension_confirm_remove = None;
                    }
                    let pin_label = if is_pinned {
                        "Unpin from toolbar"
                    } else {
                        "Pin to toolbar"
                    };
                    if row(ui, pin_label, p.text_primary, true) {
                        actions.push(UiAction::TogglePinExtension(path.clone()));
                        anim.extension_context_menu = None;
                        anim.extension_confirm_remove = None;
                    }
                    if row(ui, "Manage extension", p.text_primary, true) {
                        actions.push(UiAction::OpenInternal {
                            url: "browser://extensions",
                            title: "Extensions",
                        });
                        anim.extension_context_menu = None;
                        anim.extension_confirm_remove = None;
                    }
                    ui.add_space(2.0);
                    let (sep, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            pos2(sep.left(), sep.center().y),
                            pos2(sep.right(), sep.center().y),
                        ],
                        Stroke::new(1.0, p.border),
                    );
                    ui.add_space(2.0);
                    if confirming {
                        if row(ui, "Confirm remove extension", p.danger, true) {
                            actions.push(UiAction::RemoveUnpackedExtension(path.clone()));
                            anim.extension_context_menu = None;
                            anim.extension_confirm_remove = None;
                        }
                        if row(ui, "Cancel", p.text_secondary, true) {
                            anim.extension_confirm_remove = None;
                        }
                    } else if row(ui, "Remove extension…", p.danger, true) {
                        anim.extension_confirm_remove = Some(path.clone());
                    }
                });
        });

    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let outside = crate::ui::should_dismiss_outside_click(
        ui.ctx(),
        guard_id,
        true,
        area_resp.response.rect,
        None,
    );
    if esc || outside {
        crate::ui::clear_popover_guard(ui.ctx(), guard_id);
        anim.extension_context_menu = None;
        anim.extension_confirm_remove = None;
    }
}

fn show_extension_popover_row(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    anim: &mut SidebarAnimState,
    path: &str,
    info: &crate::config::ExtensionManifestInfo,
    actions: &mut Vec<UiAction>,
) {
    let is_pinned = config.pinned_extensions.iter().any(|ep| ep == path);
    let is_disabled = config.disabled_extensions.iter().any(|ep| ep == path);
    let menu_open = anim.extensions_menu_for.as_deref() == Some(path);

    let (row_r, row_resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    if row_resp.hovered() {
        ui.painter()
            .rect_filled(row_r, CornerRadius::same(7), p.surface_hover);
    }

    // Extension icon (decoded PNG if available, monogram fallback)
    let badge_r = Rect::from_center_size(
        pos2(row_r.left() + 12.0, row_r.center().y),
        Vec2::splat(20.0),
    );
    let badge_col = if is_disabled {
        p.text_discarded
    } else {
        extension_badge_color(&info.name)
    };
    paint_extension_icon(ui, badge_r, info, badge_col, CornerRadius::same(5), 11.0);

    // Name (truncated cleanly)
    let mut display_name = info.name.clone();
    if display_name.chars().count() > 22 {
        display_name = format!("{}...", display_name.chars().take(19).collect::<String>());
    }
    let name_col = if is_disabled {
        p.text_discarded
    } else {
        p.text_primary
    };
    ui.painter().text(
        pos2(badge_r.right() + 10.0, row_r.center().y),
        egui::Align2::LEFT_CENTER,
        display_name,
        egui::FontId::proportional(13.0),
        name_col,
    );

    // Pin button & overflow menu button on right
    let more_r = Rect::from_center_size(
        pos2(row_r.right() - 12.0, row_r.center().y),
        Vec2::splat(24.0),
    );
    let pin_r = Rect::from_center_size(
        pos2(more_r.left() - 16.0, row_r.center().y),
        Vec2::splat(24.0),
    );
    let pin_resp = ui.interact(pin_r, Id::unique(("ext_pin", path)), Sense::click());
    if pin_resp.hovered() {
        ui.painter()
            .rect_filled(pin_r, CornerRadius::same(5), p.surface_active);
    }
    crate::ui::icons::paint_sized(
        ui.painter(),
        pin_r.center(),
        if is_pinned {
            IconKind::PushPinSlash
        } else {
            IconKind::PushPin
        },
        14.0,
        if is_pinned {
            p.accent
        } else if pin_resp.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        },
    );
    let pin_clicked = pin_resp
        .on_hover_text(if is_pinned { "Unpin" } else { "Pin to toolbar" })
        .clicked();
    if pin_clicked {
        actions.push(UiAction::TogglePinExtension(path.to_owned()));
    }

    let more_resp = ui.interact(more_r, Id::unique(("ext_more", path)), Sense::click());
    if more_resp.hovered() || menu_open {
        ui.painter()
            .rect_filled(more_r, CornerRadius::same(5), p.surface_active);
    }
    crate::ui::icons::paint_sized(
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
    let more_clicked = more_resp.on_hover_text("More options").clicked();
    if more_clicked {
        anim.extensions_menu_for = if menu_open {
            None
        } else {
            Some(path.to_owned())
        };
    }

    if row_resp.secondary_clicked() {
        let pos = row_resp
            .interact_pointer_pos()
            .unwrap_or_else(|| pos2(row_r.right() - 12.0, row_r.bottom()));
        anim.extension_context_menu = Some((path.to_owned(), pos));
        anim.extension_confirm_remove = None;
        anim.extensions_popover_open = false;
        anim.extensions_menu_for = None;
    } else if row_resp.clicked() && !pin_clicked && !more_clicked {
        match crate::config::resolve_extension_click_action(info.default_popup.is_some(), false) {
            crate::config::ExtensionClickAction::OpenPopup => {
                if let Some(popup_url) = info.popup_url() {
                    let anchor_pos = anim
                        .extensions_popover_anchor
                        .map(|a| {
                            (
                                (a.right() - 360.0).max(0.0).round() as i32,
                                (a.bottom() + 6.0).round() as i32,
                            )
                        })
                        .unwrap_or((120, 84));
                    anim.extension_popup_path = None;
                    anim.extensions_popover_open = false;
                    anim.extensions_menu_for = None;
                    actions.push(UiAction::OpenExtensionPopup {
                        popup_url,
                        anchor_pos,
                    });
                } else {
                    anim.extension_popup_path = Some(path.to_owned());
                    anim.extension_popup_anchor = anim.extensions_popover_anchor;
                    anim.extensions_popover_open = false;
                    anim.extensions_menu_for = None;
                }
            }
            crate::config::ExtensionClickAction::TriggerAction => {
                anim.extensions_popover_open = false;
                anim.extensions_menu_for = None;
                actions.push(UiAction::TriggerExtensionAction(path.to_owned()));
            }
            crate::config::ExtensionClickAction::OpenContextMenu => {}
        }
    }

    // Inline expanded options strip when overflow menu is open
    if menu_open {
        ui.horizontal(|ui| {
            ui.add_space(30.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            let toggle_label = if is_disabled { "Enable" } else { "Disable" };
            if ui
                .small_button(egui::RichText::new(toggle_label).size(11.5))
                .clicked()
            {
                actions.push(UiAction::ToggleEnableExtension(path.to_owned()));
                anim.extensions_menu_for = None;
            }
            if ui
                .small_button(egui::RichText::new("Folder").size(11.5))
                .clicked()
            {
                actions.push(UiAction::OpenDownloadFolder(std::path::PathBuf::from(path)));
                anim.extensions_menu_for = None;
            }
            if ui
                .small_button(egui::RichText::new("Remove").size(11.5).color(p.danger))
                .clicked()
            {
                actions.push(UiAction::RemoveUnpackedExtension(path.to_owned()));
                anim.extensions_menu_for = None;
            }
        });
        ui.add_space(4.0);
    }
}

fn show_downloads_popover(
    ui: &mut Ui,
    downloads: &[DownloadEntry],
    p: &Palette,
    anim: &mut SidebarAnimState,
    fade: f32,
    actions: &mut Vec<UiAction>,
) {
    let anchor = anim.downloads_popover_anchor.unwrap_or_else(|| {
        Rect::from_min_size(
            pos2(ui.ctx().content_rect().right() - 150.0, 40.0),
            Vec2::splat(24.0),
        )
    });
    let pop_w = 320.0;
    let pop_x = (anchor.right() - pop_w)
        .max(12.0)
        .min((ui.ctx().content_rect().right() - pop_w - 12.0).max(12.0));
    let pop_y = anchor.bottom() + 6.0 + (1.0 - fade) * -6.0;

    let area_resp = egui::Area::new(Id::unique("downloads_toolbar_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(pop_x.round(), pop_y.round()))
        .show(ui.ctx(), |ui| {
            ui.set_opacity(fade);
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::ZERO)
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 22,
                    spread: 0,
                    color: Color32::from_black_alpha(115),
                })
                .show(ui, |ui| {
                    ui.set_width(pop_w);

                    // Recent downloads list (up to 5)
                    Frame::new()
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            if downloads.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.add_space(4.0);
                                    let (ir, _) =
                                        ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                                    crate::ui::icons::paint_sized(
                                        ui.painter(),
                                        ir.center(),
                                        IconKind::Download,
                                        16.0,
                                        p.text_discarded,
                                    );
                                    ui.add_space(8.0);
                                    ui.label(
                                        egui::RichText::new("No recent downloads")
                                            .size(13.0)
                                            .color(p.text_secondary),
                                    );
                                });
                            } else {
                                for (idx, dl) in downloads.iter().take(5).enumerate() {
                                    if idx > 0 {
                                        ui.add_space(6.0);
                                    }
                                    let is_deleted = dl.is_deleted();
                                    let is_active = dl.state == DownloadState::InProgress;
                                    let file_exists =
                                        dl.state == DownloadState::Completed && !is_deleted;
                                    let row_h = if is_active { 58.0 } else { 44.0 };
                                    let (row_r, row_resp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), row_h),
                                        Sense::click(),
                                    );
                                    if row_resp.hovered() && file_exists {
                                        ui.painter().rect_filled(
                                            row_r,
                                            CornerRadius::same(8),
                                            p.surface_hover,
                                        );
                                    }

                                    // Left file icon badge
                                    let badge_r = Rect::from_center_size(
                                        pos2(row_r.left() + 18.0, row_r.center().y),
                                        Vec2::splat(30.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge_r,
                                        CornerRadius::same(7),
                                        p.surface_elevated,
                                    );
                                    crate::ui::icons::paint_sized(
                                        ui.painter(),
                                        badge_r.center(),
                                        IconKind::File,
                                        17.0,
                                        if file_exists || is_active {
                                            p.accent
                                        } else {
                                            p.text_discarded
                                        },
                                    );

                                    // Right action buttons (Pause/Resume + Cancel for active, Folder for completed)
                                    let mut action_clicked = false;
                                    let mut right_edge = row_r.right() - 4.0;
                                    if is_active {
                                        let can_r = Rect::from_center_size(
                                            pos2(right_edge - 12.0, row_r.top() + 20.0),
                                            Vec2::splat(24.0),
                                        );
                                        let can_resp = ui.interact(
                                            can_r,
                                            Id::unique(("dl_pop_can", dl.id)),
                                            Sense::click(),
                                        );
                                        if can_resp.hovered() {
                                            ui.painter().rect_filled(
                                                can_r,
                                                CornerRadius::same(6),
                                                p.surface_active,
                                            );
                                        }
                                        crate::ui::icons::paint_sized(
                                            ui.painter(),
                                            can_r.center(),
                                            IconKind::Close,
                                            13.0,
                                            if can_resp.hovered() {
                                                p.danger
                                            } else {
                                                p.text_secondary
                                            },
                                        );
                                        if can_resp.on_hover_text("Cancel").clicked() {
                                            actions.push(UiAction::DownloadCancel(dl.id));
                                            action_clicked = true;
                                        }
                                        right_edge -= 26.0;

                                        let toggle_r = Rect::from_center_size(
                                            pos2(right_edge - 12.0, row_r.top() + 20.0),
                                            Vec2::splat(24.0),
                                        );
                                        let toggle_resp = ui.interact(
                                            toggle_r,
                                            Id::unique(("dl_pop_tog", dl.id)),
                                            Sense::click(),
                                        );
                                        if toggle_resp.hovered() {
                                            ui.painter().rect_filled(
                                                toggle_r,
                                                CornerRadius::same(6),
                                                p.surface_active,
                                            );
                                        }
                                        crate::ui::icons::paint_sized(
                                            ui.painter(),
                                            toggle_r.center(),
                                            if dl.is_paused {
                                                IconKind::Play
                                            } else {
                                                IconKind::Pause
                                            },
                                            13.0,
                                            if toggle_resp.hovered() {
                                                p.text_primary
                                            } else {
                                                p.text_secondary
                                            },
                                        );
                                        if toggle_resp
                                            .on_hover_text(if dl.is_paused {
                                                "Resume"
                                            } else {
                                                "Pause"
                                            })
                                            .clicked()
                                        {
                                            actions.push(if dl.is_paused {
                                                UiAction::DownloadResume(dl.id)
                                            } else {
                                                UiAction::DownloadPause(dl.id)
                                            });
                                            action_clicked = true;
                                        }
                                        right_edge -= 26.0;
                                    } else if file_exists {
                                        let folder_r = Rect::from_center_size(
                                            pos2(row_r.right() - 16.0, row_r.center().y),
                                            Vec2::splat(26.0),
                                        );
                                        let fresp = ui.interact(
                                            folder_r,
                                            Id::unique(("dl_pop_dir", dl.id)),
                                            Sense::click(),
                                        );
                                        if fresp.hovered() {
                                            ui.painter().rect_filled(
                                                folder_r,
                                                CornerRadius::same(6),
                                                p.surface_active,
                                            );
                                        }
                                        crate::ui::icons::paint_sized(
                                            ui.painter(),
                                            folder_r.center(),
                                            IconKind::Folder,
                                            15.0,
                                            if fresp.hovered() {
                                                p.text_primary
                                            } else {
                                                p.text_secondary
                                            },
                                        );
                                        if fresp.on_hover_text("Show in folder").clicked() {
                                            actions.push(UiAction::OpenDownloadFolder(
                                                dl.path.clone(),
                                            ));
                                            action_clicked = true;
                                            anim.downloads_popover_open = false;
                                        }
                                        right_edge -= 30.0;
                                    }

                                    // Filename + progress bar + status subtitle
                                    let text_left = badge_r.right() + 12.0;
                                    let mut short_name = dl.filename.clone();
                                    let max_chars = if is_active { 24 } else { 28 };
                                    if short_name.chars().count() > max_chars {
                                        short_name = format!(
                                            "{}...",
                                            short_name
                                                .chars()
                                                .take(max_chars - 3)
                                                .collect::<String>()
                                        );
                                    }
                                    ui.painter().text(
                                        pos2(text_left, row_r.top() + 13.0),
                                        egui::Align2::LEFT_CENTER,
                                        short_name,
                                        egui::FontId::proportional(13.0),
                                        if is_deleted || dl.state == DownloadState::Canceled {
                                            p.text_discarded
                                        } else {
                                            p.text_primary
                                        },
                                    );
                                    if is_active {
                                        let bar_w = (right_edge - text_left - 4.0).max(60.0);
                                        let bar_r = Rect::from_min_size(
                                            pos2(text_left, row_r.top() + 25.0),
                                            Vec2::new(bar_w, 4.0),
                                        );
                                        crate::ui::internal_pages::paint_download_progress_bar(
                                            ui, bar_r, dl, p,
                                        );
                                        let meta =
                                            crate::ui::internal_pages::format_download_meta(dl);
                                        ui.painter().text(
                                            pos2(text_left, row_r.top() + 43.0),
                                            egui::Align2::LEFT_CENTER,
                                            meta,
                                            egui::FontId::proportional(11.0),
                                            p.text_secondary,
                                        );
                                    } else {
                                        let size_str = crate::ui::internal_pages::format_bytes(
                                            dl.total_bytes.max(dl.received_bytes),
                                        );
                                        let status = match dl.state {
                                            DownloadState::Completed if is_deleted => {
                                                "Deleted".to_owned()
                                            }
                                            DownloadState::Completed => {
                                                format!("Completed — {size_str}")
                                            }
                                            DownloadState::Canceled => "Canceled".to_owned(),
                                            DownloadState::InProgress => String::new(),
                                        };
                                        ui.painter().text(
                                            pos2(text_left, row_r.top() + 31.0),
                                            egui::Align2::LEFT_CENTER,
                                            status,
                                            egui::FontId::proportional(11.5),
                                            p.text_secondary,
                                        );
                                    }

                                    if row_resp.clicked() && !action_clicked && file_exists {
                                        actions.push(UiAction::OpenDownloadFile(dl.path.clone()));
                                        anim.downloads_popover_open = false;
                                    }
                                }
                            }
                        });

                    // Hairline divider
                    let (sep, _) = ui.allocate_exact_size(Vec2::new(pop_w, 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            pos2(sep.left() + 14.0, sep.center().y),
                            pos2(sep.right() - 14.0, sep.center().y),
                        ],
                        Stroke::new(1.0, p.border),
                    );

                    // Footer: "Show all downloads"
                    let (foot_r, foot_resp) =
                        ui.allocate_exact_size(Vec2::new(pop_w, 42.0), Sense::click());
                    if foot_resp.hovered() {
                        ui.painter().rect_filled(
                            foot_r,
                            CornerRadius {
                                nw: 0,
                                ne: 0,
                                sw: 14,
                                se: 14,
                            },
                            p.surface_hover,
                        );
                    }
                    ui.painter().text(
                        pos2(foot_r.left() + 16.0, foot_r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Show all downloads",
                        egui::FontId::proportional(13.0),
                        p.text_primary,
                    );
                    if foot_resp.clicked() {
                        anim.downloads_popover_open = false;
                        actions.push(UiAction::OpenInternal {
                            url: "browser://downloads",
                            title: "Downloads",
                        });
                    }
                });
        });

    let guard_id = Id::unique("guard_downloads_toolbar_popover");
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let outside_click = crate::ui::should_dismiss_outside_click(
        ui.ctx(),
        guard_id,
        anim.downloads_popover_open,
        area_resp.response.rect,
        Some(anchor),
    );
    if esc || outside_click {
        crate::ui::clear_popover_guard(ui.ctx(), guard_id);
        anim.downloads_popover_open = false;
    }
}
