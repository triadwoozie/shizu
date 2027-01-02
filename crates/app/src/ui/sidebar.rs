//! Zen-inspired slim vertical-tab left sidebar (`egui` 0.38.1).

use std::collections::HashMap;
use std::time::Instant;

use adblock_engine::{extract_host, AdblockEngine};
use core::{BrowserState, TabId, TabLifecycle, WorkspaceId};
use egui::{
    pos2, Align, Align2, Area, Button, Color32, CornerRadius, FontId, Frame, Id, Key, Layout,
    Margin, Order, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};

use crate::autocomplete::OmniboxState;
use crate::config::{TabLayout, UiConfig};
use crate::favicons::FaviconCache;
use crate::storage::{Bookmark, DownloadEntry, DownloadState, HistoryEntry};
use crate::theme::{
    ease_out_cubic, lerp_color, Palette, CHROME_RADIUS, ESSENTIAL_HEIGHT, FOOTER_HEIGHT,
    NAV_ROW_HEIGHT, SIDEBAR_EXPANDED_WIDTH, SPACING_ITEM, SPACING_SECTION, TAB_ROW_HEIGHT,
};
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::parse_internal_url;
use crate::ui::url_bar::{show_bookmarks_bar, show_url_bar};
use crate::ui::{ClosingTabAnim, EssentialEditState, SidebarAnimState, TabContextMenu, UiAction};

/// Renders the left vertical sidebar and collects any user-triggered `UiAction`.
#[allow(clippy::too_many_arguments)]
pub fn show_sidebar(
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
    let min_exp_w = metrics.sidebar_expanded_min_width.max(216.0);
    let target_width = if config.sidebar_collapsed {
        metrics.sidebar_collapsed_width
    } else if config.compact_mode {
        (config.sidebar_width_px as f32).clamp(min_exp_w, 240.0)
    } else {
        (config.sidebar_width_px as f32).clamp(min_exp_w, 420.0)
    };
    let is_resizing = ui.ctx().data(|d| {
        d.get_temp::<bool>(Id::unique("sidebar_drag_resizing"))
            .unwrap_or(false)
    });
    let width = if is_resizing {
        target_width
    } else {
        ui.ctx()
            .animate_value_with_time(Id::unique("sidebar_width_anim"), target_width, 0.22)
    };
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            Id::unique("sidebar_width_anim_active"),
            (width - target_width).abs() > 0.5,
        );
    });
    let is_collapsed_visual =
        width < (metrics.sidebar_collapsed_width + SIDEBAR_EXPANDED_WIDTH) * 0.5;

    let frame = Frame::new()
        .fill(p.sidebar_bg)
        .inner_margin(Margin {
            left: metrics.sidebar_padding as i8,
            right: metrics.sidebar_padding as i8,
            top: metrics.sidebar_padding as i8,
            bottom: metrics.sidebar_padding as i8,
        })
        .outer_margin(Margin::ZERO)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::ZERO);

    let panel_resp = egui::Panel::left(Id::unique("zen_sidebar"))
        .resizable(false)
        .default_size(width)
        .min_size(width)
        .max_size(width)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            if is_collapsed_visual {
                show_collapsed_sidebar(
                    ui,
                    state,
                    config,
                    favicons,
                    favicon_urls,
                    &p,
                    menu_open,
                    anim,
                    actions,
                );
            } else {
                show_expanded_sidebar(
                    ui,
                    state,
                    config,
                    adblock,
                    favicons,
                    favicon_urls,
                    bookmarks,
                    history,
                    downloads,
                    &p,
                    url_draft,
                    focus_url,
                    omnibox,
                    menu_open,
                    anim,
                    actions,
                );
            }
        });

    show_browser_menu(
        ui.ctx(),
        panel_resp.response.rect,
        config.tab_layout,
        &p,
        menu_open,
        zoom_percent,
        anim,
        actions,
    );

    // Adjustable drag-to-resize handle on right edge of vertical tab rail
    // (drag left past 170px to snap-collapse into icon-only mode; drag right when collapsed to reopen).
    if !config.layout_locked {
        let r = panel_resp.response.rect;
        let handle_rect = Rect::from_min_max(
            pos2(r.right(), r.top() + 8.0),
            pos2(r.right() + 8.0, r.bottom() - 8.0),
        );
        let h_resp = ui.interact(
            handle_rect,
            Id::unique("vrail_resize_handle"),
            Sense::drag(),
        );
        if h_resp.hovered() || h_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            let line_x = (r.right() + 4.0).round();
            ui.ctx()
                .layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::unique("vrail_resize_line"),
                ))
                .line_segment(
                    [
                        pos2(line_x, r.top() + 12.0),
                        pos2(line_x, r.bottom() - 12.0),
                    ],
                    Stroke::new(2.0, p.accent),
                );
        }
        if h_resp.dragged() {
            let delta_x = h_resp.drag_delta().x;
            if config.sidebar_collapsed {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if pos.x > r.right() + 44.0 {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(Id::unique("sidebar_drag_resizing"), false)
                        });
                        actions.push(UiAction::ToggleSidebar);
                    }
                }
            } else {
                let raw_w = target_width + delta_x;
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if pos.x < r.left() + 150.0 {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(Id::unique("sidebar_drag_resizing"), false)
                        });
                        actions.push(UiAction::ToggleSidebar);
                    } else {
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(Id::unique("sidebar_drag_resizing"), true));
                        let next_w = raw_w.clamp(160.0, 420.0).round() as u16;
                        actions.push(UiAction::SetSidebarWidth(next_w));
                    }
                }
            }
        } else if h_resp.drag_stopped() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::unique("sidebar_drag_resizing"), false));
            if !config.sidebar_collapsed {
                actions.push(UiAction::SetSidebarWidth(target_width.round() as u16));
            }
        }
    }

    if let Some(ctx_menu) = anim.tab_context_menu.clone() {
        show_tab_context_menu(ui.ctx(), state, &p, &ctx_menu, anim, actions);
    }

    if anim.essential_edit.is_some() {
        show_essential_edit_popover(ui.ctx(), &p, &mut anim.essential_edit, actions);
    }
}

/// Renders the sleek Bookmarks side panel right after the sidebar (instead of replacing the page).
pub fn show_bookmarks_side_panel(
    ui: &mut Ui,
    config: &UiConfig,
    bookmarks: &[crate::storage::Bookmark],
    favicons: &mut FaviconCache,
    actions: &mut Vec<UiAction>,
) {
    let open_id = Id::unique("bookmarks_side_panel_open");
    let open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let t = ui
        .ctx()
        .animate_bool_with_time(Id::unique("bookmarks_panel_anim"), open, 0.16);
    if t <= 0.01 {
        return;
    }
    let ease = 1.0 - (1.0 - t).powi(3);
    let width = (264.0 * ease).max(1.0);
    let p = Palette::for_ctx(ui.ctx(), config);

    let filter_id = Id::unique("bookmarks_panel_filter");
    let mut filter = ui
        .ctx()
        .data(|d| d.get_temp::<String>(filter_id).unwrap_or_default());

    egui::Panel::left(Id::unique("bookmarks_side_drawer"))
        .resizable(false)
        .default_size(width)
        .min_size(width)
        .max_size(width)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border))
                .inner_margin(Margin::symmetric(10, 10)),
        )
        .show(ui, |ui| {
            ui.set_opacity(ease);
            ui.horizontal(|ui| {
                icons::paint_sized(
                    ui.painter(),
                    pos2(ui.cursor().left() + 8.0, ui.cursor().top() + 10.0),
                    IconKind::Star,
                    15.0,
                    p.accent,
                );
                ui.add_space(22.0);
                ui.label(
                    RichText::new("Bookmarks")
                        .size(13.5)
                        .strong()
                        .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    icons::paint_sized(
                        ui.painter(),
                        xr.center(),
                        IconKind::Close,
                        13.0,
                        if xresp.hovered() {
                            p.text_primary
                        } else {
                            p.text_secondary
                        },
                    );
                    if xresp.clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                    }
                });
            });
            ui.add_space(8.0);
            let search = egui::TextEdit::singleline(&mut filter)
                .hint_text("Search bookmarks...")
                .desired_width(f32::INFINITY);
            ui.add(search);
            ui.ctx()
                .data_mut(|d| d.insert_temp(filter_id, filter.clone()));
            ui.add_space(8.0);

            let q = filter.trim().to_ascii_lowercase();
            ScrollArea::vertical()
                .id_salt(Id::unique("bm_side_scroll"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut count = 0usize;
                    for bm in bookmarks {
                        if !q.is_empty()
                            && !bm.title.to_ascii_lowercase().contains(&q)
                            && !bm.url.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        count += 1;
                        let (row, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 34.0),
                            Sense::click(),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(
                                row,
                                CornerRadius::same(CHROME_RADIUS),
                                p.surface_hover,
                            );
                        }
                        let host = extract_host(&bm.url).unwrap_or_default();
                        let icon_c = pos2(row.left() + 14.0, row.center().y);
                        if let Some(tex) = favicons.get_or_fetch(ui.ctx(), &host, None) {
                            let ir = Rect::from_center_size(icon_c, Vec2::splat(16.0));
                            ui.painter().image(
                                tex.id(),
                                ir,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            icons::paint_sized(
                                ui.painter(),
                                icon_c,
                                IconKind::Globe,
                                14.0,
                                p.text_secondary,
                            );
                        }
                        let label = if bm.title.trim().is_empty() {
                            host.as_str()
                        } else {
                            bm.title.as_str()
                        };
                        let galley = ui.painter().layout_no_wrap(
                            label.to_owned(),
                            FontId::proportional(12.5),
                            p.text_primary,
                        );
                        let clip = Rect::from_min_size(
                            pos2(row.left() + 28.0, row.top()),
                            Vec2::new((row.width() - 52.0).max(20.0), row.height()),
                        );
                        ui.painter().with_clip_rect(clip).galley(
                            pos2(row.left() + 28.0, row.center().y - galley.size().y * 0.5),
                            galley,
                            p.text_primary,
                        );
                        let dr = Rect::from_center_size(
                            pos2(row.right() - 12.0, row.center().y),
                            Vec2::splat(18.0),
                        );
                        let dresp =
                            ui.interact(dr, Id::unique(("bm_side_del", &bm.url)), Sense::click());
                        if resp.hovered() || dresp.hovered() {
                            icons::paint_sized(
                                ui.painter(),
                                dr.center(),
                                IconKind::Close,
                                11.0,
                                if dresp.hovered() {
                                    p.danger
                                } else {
                                    p.text_secondary
                                },
                            );
                        }
                        if dresp.clicked() {
                            actions.push(UiAction::RemoveBookmark(bm.url.clone()));
                        } else if resp.middle_clicked() {
                            actions.push(UiAction::OpenNewTabWithUrl(bm.url.clone()));
                        } else if resp.clicked() {
                            actions.push(UiAction::NavigateUrl(bm.url.clone()));
                        }
                    }
                    if count == 0 {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(if bookmarks.is_empty() {
                                "No bookmarks yet."
                            } else {
                                "No matching bookmarks."
                            })
                            .size(12.0)
                            .color(p.text_secondary),
                        );
                    }
                });
        });
}

/// Renders the slim vertical tab rail directly underneath the topbar (`TabLayout::TopbarWithVerticalTabs`).
#[allow(clippy::too_many_arguments)]
pub fn show_vertical_tab_rail(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    downloads: &[DownloadEntry],
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let p = Palette::for_ctx(ui.ctx(), config);
    let metrics = crate::theme::LayoutMetrics::for_density(config.ui_density);
    let has_fx = ui.ctx().data(|d| {
        d.get_temp::<std::sync::Arc<crate::fx_theme::FxTheme>>(Id::unique("active_fx_theme"))
            .is_some()
    });
    let rail_bg = if has_fx { p.viewport_bg } else { p.sidebar_bg };
    let min_exp_w = metrics.sidebar_expanded_min_width.max(216.0);
    let target_width = if config.sidebar_collapsed {
        metrics.sidebar_collapsed_width
    } else if config.compact_mode {
        (config.sidebar_width_px as f32).clamp(min_exp_w, 240.0)
    } else {
        (config.sidebar_width_px as f32).clamp(min_exp_w, 420.0)
    };
    let is_resizing = ui.ctx().data(|d| {
        d.get_temp::<bool>(Id::unique("sidebar_drag_resizing"))
            .unwrap_or(false)
    });
    let width = if is_resizing {
        target_width
    } else {
        ui.ctx()
            .animate_value_with_time(Id::unique("vrail_width_anim"), target_width, 0.22)
    };
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            Id::unique("sidebar_width_anim_active"),
            (width - target_width).abs() > 0.5,
        );
    });
    let is_collapsed_visual = width < 100.0;

    let frame = Frame::new()
        .fill(rail_bg)
        .inner_margin(Margin {
            left: metrics.viewport_card_inset,
            right: metrics.viewport_card_inset,
            top: if config.compact_mode { 4 } else { 6 },
            bottom: if config.compact_mode { 4 } else { 6 },
        })
        .outer_margin(Margin::ZERO)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::ZERO);

    let panel_resp = egui::Panel::left(Id::unique("vertical_tab_rail"))
        .resizable(false)
        .default_size(width)
        .min_size(width)
        .max_size(width)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            let ws = state.active_workspace();
            let active_tab = ws.active_tab;

            if is_collapsed_visual {
                ui.vertical_centered(|ui| {
                    let scroll_h = (ui.available_height() - FOOTER_HEIGHT - 8.0).max(40.0);
                    ui.allocate_ui(Vec2::new(ui.available_width(), scroll_h), |ui| {
                        ScrollArea::vertical()
                            .id_salt(Id::unique("vrail_collapsed_scroll"))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for &tab_id in &ws.tab_ids {
                                    if let Some(tab) = state.tab(tab_id) {
                                        let is_active = active_tab == Some(tab_id);
                                        let (rect, btn) = compact_tile_button(
                                            ui,
                                            &p,
                                            ("vtab_c", tab_id.0),
                                            is_active,
                                            tab.is_discarded(),
                                        );
                                        paint_tab_icon_at(
                                            ui,
                                            rect.center(),
                                            tab,
                                            favicons,
                                            favicon_urls,
                                            &p,
                                            is_active,
                                        );
                                        if btn.on_hover_text(&tab.title).clicked() {
                                            actions.push(UiAction::ActivateTab(tab_id));
                                        }
                                        ui.add_space(3.0);
                                    }
                                }
                                if nav_icon_button(
                                    ui,
                                    &p,
                                    "vrail_new_c",
                                    "New Tab (Ctrl+T)",
                                    IconKind::Plus,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::NewTab);
                                }
                            });
                    });
                    if nav_icon_button(ui, &p, "vrail_cfg_c", "Settings", IconKind::Gear).clicked()
                    {
                        actions.push(UiAction::OpenInternal {
                            url: "browser://settings",
                            title: "Settings",
                        });
                    }
                });
                return;
            }

            // 1. Boxed Essentials shortcuts grid — shown when shortcuts exist OR while dragging a tab (shows animated '+' drop box).
            let show_drop_slot = anim.dragging_tab.is_some()
                && state.essentials().len() < core::DEFAULT_MAX_ESSENTIALS;
            let drop_fade = ui.ctx().animate_bool_with_time(
                Id::unique("ess_drop_slot_fade"),
                show_drop_slot,
                0.14,
            );
            let mut pin_drop_rect: Option<Rect> = None;
            if !state.essentials().is_empty() || show_drop_slot || drop_fade > 0.01 {
                pin_drop_rect = show_essentials_grid(
                    ui,
                    state,
                    favicons,
                    favicon_urls,
                    &p,
                    anim,
                    show_drop_slot,
                    drop_fade,
                    actions,
                );
                ui.add_space(6.0);
            }
            let dragging_over_pin_zone = anim.dragging_tab.is_some()
                && pin_drop_rect.is_some_and(|dr| {
                    ui.input(|i| {
                        i.pointer
                            .latest_pos()
                            .or_else(|| i.pointer.interact_pos())
                            .is_some_and(|pt| dr.expand(16.0).contains(pt))
                    })
                });

            // 2. Zen-style rounded translucent workspace pill (only shown when >1 workspace exists)
            if state.workspaces().count() > 1 {
                let ws_name = ws.name.as_str();
                let pop_id = Id::unique("vrail_ws_menu_open");
                let mut open = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(pop_id).unwrap_or(false));
                let (h_rect, h_resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                let hov_t = ui.ctx().animate_bool_with_time(
                    Id::unique("vrail_ws_pill_hov"),
                    h_resp.hovered() || open,
                    0.12,
                );
                let pill_bg = lerp_color(p.surface_elevated, p.surface_hover, hov_t);
                ui.painter().rect(
                    h_rect,
                    CornerRadius::same(10),
                    pill_bg,
                    Stroke::new(1.0, Color32::from_white_alpha(if open { 28 } else { 14 })),
                    egui::StrokeKind::Inside,
                );
                icons::paint_sized(
                    ui.painter(),
                    pos2((h_rect.left() + 14.0).round(), h_rect.center().y.round()),
                    IconKind::Folder,
                    14.5,
                    if h_resp.hovered() || open {
                        p.text_primary
                    } else {
                        p.text_secondary
                    },
                );
                ui.painter().text(
                    pos2((h_rect.left() + 30.0).round(), h_rect.center().y.round()),
                    Align2::LEFT_CENTER,
                    ws_name,
                    FontId::proportional(12.5),
                    if h_resp.hovered() || open {
                        p.text_primary
                    } else {
                        p.text_secondary
                    },
                );
                if h_resp
                    .on_hover_text("Switch, create, or close workspace")
                    .clicked()
                {
                    open = !open;
                    ui.ctx().data_mut(|d| d.insert_temp(pop_id, open));
                }
                let ws_fade =
                    ui.ctx()
                        .animate_bool_with_time(Id::unique("vrail_ws_pop_fade"), open, 0.12);
                if open || ws_fade > 0.01 {
                    let active_ws_id = state.active_workspace_id();
                    let ws_list: Vec<(WorkspaceId, String, usize)> = state
                        .workspaces()
                        .map(|w| (w.id, w.name.clone(), w.tab_ids.len()))
                        .collect();
                    let can_close = ws_list.len() > 1;
                    let slide_y = (1.0 - ws_fade) * -5.0;
                    let area_resp = Area::new(Id::unique("vrail_ws_popover"))
                        .order(Order::Foreground)
                        .fixed_pos(pos2(h_rect.left(), h_rect.bottom() + 4.0 + slide_y))
                        .show(ui.ctx(), |ui| {
                            ui.set_opacity(ws_fade);
                            Frame::new()
                                .fill(p.popover_bg)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(8))
                                .shadow(egui::Shadow {
                                    offset: [0, 6],
                                    blur: 18,
                                    spread: 0,
                                    color: Color32::from_black_alpha(105),
                                })
                                .show(ui, |ui| {
                                    ui.set_width(216.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    for (id, name, count) in ws_list {
                                        let is_cur = id == active_ws_id;
                                        let (rr, rresp) = ui.allocate_exact_size(
                                            Vec2::new(216.0, 32.0),
                                            Sense::click(),
                                        );
                                        let xr = Rect::from_center_size(
                                            pos2(rr.right() - 15.0, rr.center().y),
                                            Vec2::splat(22.0),
                                        );
                                        let xresp = if can_close {
                                            Some(ui.interact(
                                                xr,
                                                Id::unique(("ws_close_btn", id.0)),
                                                Sense::click(),
                                            ))
                                        } else {
                                            None
                                        };
                                        let row_hov = rresp.hovered()
                                            || xresp.as_ref().is_some_and(egui::Response::hovered);
                                        if is_cur || row_hov {
                                            ui.painter().rect_filled(
                                                rr,
                                                CornerRadius::same(7),
                                                if is_cur {
                                                    p.surface_active
                                                } else {
                                                    p.surface_hover
                                                },
                                            );
                                        }
                                        // Aligned active dot column
                                        let dot_c = pos2(rr.left() + 12.0, rr.center().y);
                                        if is_cur {
                                            ui.painter().circle_filled(dot_c, 3.5, p.accent);
                                        } else {
                                            ui.painter().circle_filled(
                                                dot_c,
                                                2.5,
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 48),
                                            );
                                        }
                                        // Aligned workspace title
                                        ui.painter().text(
                                            pos2(rr.left() + 24.0, rr.center().y),
                                            Align2::LEFT_CENTER,
                                            &name,
                                            FontId::proportional(12.5),
                                            if is_cur || row_hov {
                                                p.text_primary
                                            } else {
                                                p.text_secondary
                                            },
                                        );
                                        // Evenly spaced count badge to the left of the close button
                                        let count_x = if can_close {
                                            xr.left() - 8.0
                                        } else {
                                            rr.right() - 10.0
                                        };
                                        ui.painter().text(
                                            pos2(count_x, rr.center().y),
                                            Align2::RIGHT_CENTER,
                                            count.to_string(),
                                            FontId::proportional(11.0),
                                            p.text_discarded,
                                        );
                                        if let Some(ref xresp) = xresp {
                                            if xresp.hovered() {
                                                ui.painter().rect_filled(
                                                    xr,
                                                    CornerRadius::same(5),
                                                    p.surface_hover,
                                                );
                                            }
                                            icons::paint_sized(
                                                ui.painter(),
                                                xr.center(),
                                                IconKind::Close,
                                                11.5,
                                                if xresp.hovered() {
                                                    p.danger
                                                } else {
                                                    p.text_discarded
                                                },
                                            );
                                            if xresp
                                                .clone()
                                                .on_hover_text("Close workspace")
                                                .clicked()
                                            {
                                                actions.push(UiAction::CloseWorkspace(id));
                                                ui.ctx().data_mut(|d| d.insert_temp(pop_id, false));
                                                continue;
                                            }
                                        }
                                        if rresp.clicked() {
                                            actions.push(UiAction::SwitchWorkspace(id));
                                            ui.ctx().data_mut(|d| d.insert_temp(pop_id, false));
                                        }
                                    }
                                    ui.add_space(3.0);
                                    draw_hairline(ui, &p);
                                    ui.add_space(3.0);
                                    if menu_row(ui, &p, "+ New Workspace", "").clicked() {
                                        actions.push(UiAction::CreateWorkspace(String::new()));
                                        ui.ctx().data_mut(|d| d.insert_temp(pop_id, false));
                                    }
                                });
                        });
                    let ws_guard_id = Id::unique("guard_vrail_ws_popover");
                    if open {
                        if crate::ui::should_dismiss_outside_click(
                            ui.ctx(),
                            ws_guard_id,
                            true,
                            area_resp.response.rect,
                            Some(h_rect),
                        ) || ui.ctx().input(|i| i.key_pressed(Key::Escape))
                        {
                            crate::ui::clear_popover_guard(ui.ctx(), ws_guard_id);
                            ui.ctx().data_mut(|d| d.insert_temp(pop_id, false));
                        }
                    } else {
                        crate::ui::clear_popover_guard(ui.ctx(), ws_guard_id);
                    }
                }
                ui.add_space(4.0);
            }

            let media_h = media_controller_reserved_height(ui.ctx(), state);
            let scroll_h = (ui.available_height() - FOOTER_HEIGHT - media_h - 6.0).max(40.0);
            ui.allocate_ui(Vec2::new(ui.available_width(), scroll_h), |ui| {
                ScrollArea::vertical()
                    .id_salt(Id::unique("vrail_tabs_scroll"))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let pointer_y = ui.input(|i| i.pointer.interact_pos().map(|pt| pt.y));
                        let mut drop_target: Option<(usize, f32, f32, f32)> = None;
                        let mut drag_from_idx: Option<usize> = None;

                        // Prune closed tabs from groups
                        anim.tab_groups.retain_mut(|g| {
                            g.tab_ids.retain(|id| ws.tab_ids.contains(id));
                            !g.tab_ids.is_empty()
                        });

                        // Render colored collapsible tab groups first
                        let groups_snap = anim.tab_groups.clone();
                        let mut grouped_ids = std::collections::HashSet::new();
                        let mut toggle_group_id: Option<u64> = None;
                        for g in &groups_snap {
                            let gc = Color32::from_rgb(g.color[0], g.color[1], g.color[2]);
                            let pill_label = format!("{} ({})", g.name, g.tab_ids.len());
                            let (h_rect, h_resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 24.0),
                                Sense::click(),
                            );
                            let pill_w =
                                (pill_label.len() as f32 * 7.0 + 20.0).clamp(72.0, h_rect.width());
                            let pill_rect = Rect::from_min_size(
                                pos2(h_rect.left() + 2.0, h_rect.center().y - 10.0),
                                Vec2::new(pill_w, 20.0),
                            );
                            ui.painter()
                                .rect_filled(pill_rect, CornerRadius::same(10), gc);
                            ui.painter().text(
                                pos2(pill_rect.left() + 10.0, pill_rect.center().y),
                                Align2::LEFT_CENTER,
                                &pill_label,
                                FontId::proportional(11.5),
                                Color32::from_rgb(0x18, 0x16, 0x1C),
                            );
                            let h_resp = h_resp.on_hover_text(
                                "Click to collapse/expand · Right-click for group options",
                            );
                            if h_resp.clicked() {
                                toggle_group_id = Some(g.id);
                            } else if h_resp.secondary_clicked() {
                                let menu_pos = ui
                                    .input(|i| i.pointer.interact_pos())
                                    .unwrap_or(pill_rect.left_bottom());
                                anim.group_context_menu = Some((g.id, menu_pos));
                            }
                            ui.add_space(2.0);
                            for &tid in &g.tab_ids {
                                grouped_ids.insert(tid);
                                if g.collapsed && active_tab != Some(tid) {
                                    continue;
                                }
                                if let Some(tab) = state.tab(tid) {
                                    let row_start = ui.cursor().min;
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        let row_rect = show_tab_row(
                                            ui,
                                            &p,
                                            tab,
                                            active_tab == Some(tid)
                                                || anim.split_secondary_tab == Some(tid),
                                            favicons,
                                            favicon_urls.get(&tid).map(String::as_str),
                                            anim,
                                            actions,
                                        );
                                        ui.painter().line_segment(
                                            [
                                                pos2(row_start.x + 4.0, row_rect.top()),
                                                pos2(row_start.x + 4.0, row_rect.bottom()),
                                            ],
                                            Stroke::new(2.0, gc),
                                        );
                                    });
                                    ui.add_space(2.0);
                                }
                            }
                            ui.add_space(4.0);
                        }
                        if let Some(gid) = toggle_group_id {
                            if let Some(g) = anim.tab_groups.iter_mut().find(|g| g.id == gid) {
                                g.collapsed = !g.collapsed;
                            }
                        }
                        show_tab_group_overlays(ui.ctx(), &p, anim);

                        // Thin divider separating shortcuts/workspaces/groups from open tabs
                        if !state.essentials().is_empty()
                            || state.workspaces().count() > 1
                            || !groups_snap.is_empty()
                        {
                            ui.add_space(2.0);
                            draw_hairline(ui, &p);
                            ui.add_space(4.0);
                        }

                        // Ungrouped tabs with smooth animated displacement (tabs slide out of the way!)
                        let prev_drop_idx_id = Id::unique("vrail_prev_drop_idx");
                        let prev_drop_idx: Option<usize> = if anim.dragging_tab.is_some() {
                            ui.ctx().data(|d| d.get_temp(prev_drop_idx_id))
                        } else {
                            None
                        };
                        for (idx, &tab_id) in ws.tab_ids.iter().enumerate() {
                            if anim.dragging_tab == Some(tab_id) {
                                drag_from_idx = Some(idx);
                            }
                            if grouped_ids.contains(&tab_id) {
                                continue;
                            }
                            // Animate a smooth slot gap opening above the target index
                            let want_gap = anim.dragging_tab.is_some()
                                && prev_drop_idx == Some(idx)
                                && drag_from_idx != Some(idx)
                                && !dragging_over_pin_zone;
                            let gap_h = ui.ctx().animate_value_with_time(
                                Id::unique(("tab_drag_gap", tab_id.0)),
                                if want_gap { TAB_ROW_HEIGHT + 2.0 } else { 0.0 },
                                0.13,
                            );
                            if gap_h > 0.5 {
                                ui.add_space(gap_h);
                            }
                            if let Some(tab) = state.tab(tab_id) {
                                let row_rect = show_tab_row(
                                    ui,
                                    &p,
                                    tab,
                                    active_tab == Some(tab_id),
                                    favicons,
                                    favicon_urls.get(&tab.id).map(String::as_str),
                                    anim,
                                    actions,
                                );
                                if anim.dragging_tab.is_some() && !dragging_over_pin_zone {
                                    if let Some(py) = pointer_y {
                                        if py >= row_rect.top() - SPACING_ITEM - 2.0
                                            && py <= row_rect.bottom() + SPACING_ITEM + 2.0
                                        {
                                            let (target_idx, line_y) = if py < row_rect.center().y {
                                                (idx, row_rect.top() - 1.5)
                                            } else {
                                                (idx + 1, row_rect.bottom() + 1.5)
                                            };
                                            drop_target = Some((
                                                target_idx,
                                                line_y,
                                                row_rect.left(),
                                                row_rect.right(),
                                            ));
                                        }
                                    }
                                }
                                ui.add_space(2.0);
                            }
                        }
                        // Animated trailing gap when dropping after the very last tab
                        let want_end_gap = anim.dragging_tab.is_some()
                            && prev_drop_idx == Some(ws.tab_ids.len())
                            && !dragging_over_pin_zone;
                        let end_gap_h = ui.ctx().animate_value_with_time(
                            Id::unique("tab_drag_gap_end"),
                            if want_end_gap {
                                TAB_ROW_HEIGHT + 2.0
                            } else {
                                0.0
                            },
                            0.13,
                        );
                        if end_gap_h > 0.5 {
                            ui.add_space(end_gap_h);
                        }
                        // Remember hovered slot index for smooth displacement on next frame
                        let next_drop_idx = drop_target.map(|(t, _, _, _)| t);
                        ui.ctx().data_mut(|d| {
                            if let (Some(_), Some(ti)) = (anim.dragging_tab, next_drop_idx) {
                                d.insert_temp(prev_drop_idx_id, ti);
                            } else {
                                d.remove::<usize>(prev_drop_idx_id);
                            }
                        });

                        if let Some(drag_id) = anim.dragging_tab {
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(16));
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            let pointer_pos = ui.input(|i| i.pointer.interact_pos());
                            let rail_rect = ui.max_rect();
                            if let Some(pt) = pointer_pos {
                                if let Some(dtab) = state.tab(drag_id) {
                                    let ghost_w = (rail_rect.width()).clamp(150.0, 220.0);
                                    let ghost_rect = Rect::from_center_size(
                                        pos2(pt.x.round(), pt.y.round()),
                                        Vec2::new(ghost_w, TAB_ROW_HEIGHT),
                                    );
                                    let fg = ui.ctx().layer_painter(egui::LayerId::new(
                                        Order::Tooltip,
                                        Id::unique("vrail_drag_ghost"),
                                    ));
                                    // Soft lifted drop shadow under the floating tab card
                                    let shadow_rect = ghost_rect.translate(Vec2::new(0.0, 4.0));
                                    fg.rect_filled(
                                        shadow_rect,
                                        CornerRadius::same(CHROME_RADIUS),
                                        Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                                    );
                                    fg.rect(
                                        ghost_rect,
                                        CornerRadius::same(CHROME_RADIUS),
                                        p.popover_bg,
                                        Stroke::new(1.2, p.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                    let g_icon_c =
                                        pos2(ghost_rect.left() + 14.0, ghost_rect.center().y);
                                    icons::paint_sized(
                                        &fg,
                                        g_icon_c,
                                        internal_tab_icon(&dtab.url),
                                        14.0,
                                        p.text_primary,
                                    );
                                    let title_clip = Rect::from_min_size(
                                        pos2(ghost_rect.left() + 28.0, ghost_rect.top()),
                                        Vec2::new(
                                            (ghost_rect.width() - 36.0).max(20.0),
                                            ghost_rect.height(),
                                        ),
                                    );
                                    let galley = fg.layout_no_wrap(
                                        dtab.title.clone(),
                                        FontId::proportional(13.0),
                                        p.text_primary,
                                    );
                                    let tpos = pos2(
                                        ghost_rect.left() + 28.0,
                                        (ghost_rect.center().y - galley.size().y * 0.5).round(),
                                    );
                                    fg.with_clip_rect(title_clip).galley(
                                        tpos,
                                        galley,
                                        p.text_primary,
                                    );
                                }
                            }
                            let inside_rail = pointer_pos.is_some_and(|pt| {
                                pt.x >= rail_rect.left() - 24.0 && pt.x <= rail_rect.right() + 24.0
                            });
                            if inside_rail && dragging_over_pin_zone {
                                if ui.input(|i| i.pointer.primary_released()) {
                                    actions.push(UiAction::PinEssential(drag_id));
                                    anim.dragging_tab = None;
                                }
                            } else if inside_rail {
                                if let Some((target_idx, _line_y, _left, _right)) = drop_target {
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
                            } else if ui.input(|i| i.pointer.primary_released()) {
                                // Keep dragging_tab alive until viewport.rs checks Split View drop zones.
                            }
                        }

                        // "+ New Tab" button anchored neatly at the bottom of the open tabs list
                        ui.add_space(4.0);
                        if new_tab_button(ui, &p).clicked() {
                            actions.push(UiAction::NewTab);
                        }
                    });
            });

            show_media_controller(ui, state, &p, favicons, favicon_urls, actions);

            // Evenly spaced 4-column bottom utility strip (Bookmarks, History, Settings, Downloads)
            ui.add_space(2.0);
            let footer_w = ui.available_width();
            let footer_h = FOOTER_HEIGHT - 4.0;
            let (footer_rect, _) =
                ui.allocate_exact_size(Vec2::new(footer_w, footer_h), Sense::hover());
            let active_dl = downloads
                .iter()
                .any(|d| d.state == DownloadState::InProgress);
            let items: [(&str, &str, IconKind, bool, UiAction); 4] = [
                (
                    "vrail_bm",
                    "Bookmarks (Ctrl+Shift+O)",
                    IconKind::Star,
                    false,
                    UiAction::ToggleBookmarksPanel,
                ),
                (
                    "vrail_hist",
                    "History (Ctrl+H)",
                    IconKind::Clock,
                    false,
                    UiAction::OpenInternal {
                        url: "browser://history",
                        title: "History",
                    },
                ),
                (
                    "vrail_settings",
                    "Settings",
                    IconKind::Gear,
                    false,
                    UiAction::OpenInternal {
                        url: "browser://settings",
                        title: "Settings",
                    },
                ),
                (
                    "vrail_dl",
                    if active_dl {
                        "Downloads (in progress)"
                    } else {
                        "Downloads (Ctrl+J)"
                    },
                    IconKind::Download,
                    active_dl,
                    UiAction::OpenInternal {
                        url: "browser://downloads",
                        title: "Downloads",
                    },
                ),
            ];
            let cell_w = footer_w / items.len() as f32;
            for (idx, (id, tip, kind, highlight, action)) in items.into_iter().enumerate() {
                let cx = footer_rect.left() + cell_w * (idx as f32 + 0.5);
                let btn_rect = Rect::from_center_size(
                    pos2(cx.round(), footer_rect.center().y.round()),
                    Vec2::splat(28.0),
                );
                let resp = ui.interact(btn_rect, Id::unique(id), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(
                        btn_rect,
                        CornerRadius::same(CHROME_RADIUS),
                        p.surface_hover,
                    );
                }
                let tint = if highlight {
                    p.accent
                } else if resp.hovered() {
                    p.text_primary
                } else {
                    p.text_secondary
                };
                icons::paint(ui, btn_rect.center(), kind, tint);
                if resp.on_hover_text(tip).clicked() {
                    actions.push(action);
                }
            }
        });

    // Adjustable drag-to-resize handle on right edge of vertical tab rail
    // (drag left past 170px to snap-collapse into icon-only mode; drag right when collapsed to reopen).
    if !config.layout_locked {
        let r = panel_resp.response.rect;
        let handle_rect = Rect::from_min_max(
            pos2(r.right(), r.top() + 8.0),
            pos2(r.right() + 8.0, r.bottom() - 8.0),
        );
        let h_resp = ui.interact(
            handle_rect,
            Id::unique("vrail_resize_handle"),
            Sense::drag(),
        );
        if h_resp.hovered() || h_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            let line_x = (r.right() + 4.0).round();
            ui.ctx()
                .layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::unique("vrail_resize_line"),
                ))
                .line_segment(
                    [
                        pos2(line_x, r.top() + 12.0),
                        pos2(line_x, r.bottom() - 12.0),
                    ],
                    Stroke::new(2.0, p.accent),
                );
        }
        if h_resp.dragged() {
            let delta_x = h_resp.drag_delta().x;
            if config.sidebar_collapsed {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if pos.x > r.right() + 44.0 {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(Id::unique("sidebar_drag_resizing"), false)
                        });
                        actions.push(UiAction::ToggleSidebar);
                    }
                }
            } else {
                let raw_w = target_width + delta_x;
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    if pos.x < r.left() + 150.0 {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(Id::unique("sidebar_drag_resizing"), false)
                        });
                        actions.push(UiAction::ToggleSidebar);
                    } else {
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(Id::unique("sidebar_drag_resizing"), true));
                        let next_w = raw_w.clamp(160.0, 420.0).round() as u16;
                        actions.push(UiAction::SetSidebarWidth(next_w));
                    }
                }
            }
        } else if h_resp.drag_stopped() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::unique("sidebar_drag_resizing"), false));
            if !config.sidebar_collapsed {
                actions.push(UiAction::SetSidebarWidth(target_width.round() as u16));
            }
        }
    }

    if let Some(ctx_menu) = anim.tab_context_menu.clone() {
        show_tab_context_menu(ui.ctx(), state, &p, &ctx_menu, anim, actions);
    }
}

#[allow(clippy::too_many_arguments)]
fn show_expanded_sidebar(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    downloads: &[DownloadEntry],
    p: &Palette,
    url_draft: &mut String,
    focus_url: &mut bool,
    omnibox: &mut OmniboxState,
    menu_open: &mut bool,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    // 1. Slim Zen-style top row: muted window-control dots left, nav icons right, drag gap between
    let _is_fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
    let (row_rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), NAV_ROW_HEIGHT),
        Sense::hover(),
    );
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    {
        let ui = &mut row_ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        let compact_row = false;
        let left_end = ui.cursor().left();
        // Window controls float cleanly at the top-right corner on hover in VerticalSidebar mode.
        let nav_w = 96.0;
        let drag_right = (row_rect.right() - nav_w).max(left_end);
        if drag_right > left_end + 4.0 {
            let drag_rect = Rect::from_min_max(
                pos2(left_end, row_rect.top()),
                pos2(drag_right, row_rect.bottom()),
            );
            let drag_resp = ui.interact(
                drag_rect,
                Id::unique("sidebar_window_drag"),
                Sense::click_and_drag(),
            );
            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                actions.push(UiAction::DragWindow);
            }
            if drag_resp.double_clicked() {
                actions.push(UiAction::ToggleMaximizeWindow);
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let _ = compact_row;
            let active_loading = state
                .active_tab_id()
                .and_then(|id| state.tab(id))
                .is_some_and(|t| t.protection.is_loading);
            if reload_icon_button(ui, p, "reload", active_loading).clicked() {
                actions.push(UiAction::Reload);
            }
            if nav_icon_button(ui, p, "fwd", "Forward (Alt+Right)", IconKind::ArrowRight).clicked()
            {
                actions.push(UiAction::Forward);
            }
            if nav_icon_button(ui, p, "back", "Back (Alt+Left)", IconKind::ArrowLeft).clicked() {
                actions.push(UiAction::Back);
            }
            if nav_icon_button(ui, p, "collapse", "Collapse sidebar", IconKind::SidebarLeft)
                .clicked()
            {
                actions.push(UiAction::ToggleSidebar);
            }
        });
    }

    ui.add_space(SPACING_SECTION);

    // 2. Compact omnibox URL pill
    show_url_bar(
        ui, state, config, adblock, bookmarks, history, p, url_draft, focus_url, omnibox, anim,
        actions,
    );

    let is_new_tab = state
        .active_tab_id()
        .and_then(|id| state.tab(id))
        .is_some_and(|t| t.url.is_empty());
    if config.is_bookmarks_bar_visible(is_new_tab) {
        ui.add_space(SPACING_ITEM);
        show_bookmarks_bar(ui, bookmarks, favicons, p, anim, actions);
    }

    ui.add_space(SPACING_SECTION);

    // 3. 3-across Essentials grid
    let _ = show_essentials_grid(
        ui,
        state,
        favicons,
        favicon_urls,
        p,
        anim,
        false,
        0.0,
        actions,
    );

    ui.add_space(SPACING_SECTION);

    // 4. Quiet workspace header (tabs come next, "+ New Tab" right below tabs like Zen)
    show_workspace_switcher(ui, state, p, actions);
    ui.add_space(4.0);

    // 5. Scrollable vertical tab rows + "+ New Tab" below tabs + closing shrink/fade animations
    let media_h = media_controller_reserved_height(ui.ctx(), state);
    let scroll_height = (ui.available_height() - FOOTER_HEIGHT - media_h - 6.0).max(40.0);
    ui.allocate_ui(Vec2::new(ui.available_width(), scroll_height), |ui| {
        ScrollArea::vertical()
            .id_salt(Id::unique("tab_list_scroll"))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let ws = state.active_workspace();
                let active_tab = ws.active_tab;
                let pointer_y = ui.input(|i| i.pointer.interact_pos().map(|pt| pt.y));
                let mut drop_target: Option<(usize, f32, f32, f32)> = None;
                let mut drag_from_idx: Option<usize> = None;

                for (idx, &tab_id) in ws.tab_ids.iter().enumerate() {
                    if anim.dragging_tab == Some(tab_id) {
                        drag_from_idx = Some(idx);
                    }
                    if let Some(tab) = state.tab(tab_id) {
                        let row_rect = show_tab_row(
                            ui,
                            p,
                            tab,
                            active_tab == Some(tab_id),
                            favicons,
                            favicon_urls.get(&tab.id).map(String::as_str),
                            anim,
                            actions,
                        );
                        if anim.dragging_tab.is_some() {
                            if let Some(py) = pointer_y {
                                if py >= row_rect.top() - SPACING_ITEM
                                    && py <= row_rect.bottom() + SPACING_ITEM
                                {
                                    let (target_idx, line_y) = if py < row_rect.center().y {
                                        (idx, row_rect.top() - 2.0)
                                    } else {
                                        (idx + 1, row_rect.bottom() + 2.0)
                                    };
                                    drop_target = Some((
                                        target_idx,
                                        line_y,
                                        row_rect.left(),
                                        row_rect.right(),
                                    ));
                                }
                            }
                        }
                        ui.add_space(2.0);
                    }
                }

                if let Some(drag_id) = anim.dragging_tab {
                    if let Some((target_idx, line_y, left, right)) = drop_target {
                        ui.painter().line_segment(
                            [pos2(left, line_y.round()), pos2(right, line_y.round())],
                            Stroke::new(1.0, p.accent),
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

                for closing in &anim.closing_tabs {
                    show_closing_tab_fade(ui, p, closing);
                    ui.add_space(2.0);
                }

                ui.add_space(2.0);
                if new_tab_button(ui, p).clicked() {
                    actions.push(UiAction::NewTab);
                }
            });
    });

    // 6. Media Controller (when a tab is playing audio) + quiet bottom utility strip
    show_media_controller(ui, state, p, favicons, favicon_urls, actions);
    ui.add_space(2.0);
    show_sidebar_footer(ui, state, downloads, p, menu_open, anim, actions);
}

const MEDIA_CTRL_RESERVE_H: f32 = 100.0;

fn resolve_media_tab(
    ctx: &egui::Context,
    state: &BrowserState,
) -> Option<(TabId, String, String, bool, bool)> {
    let dismissed_id = Id::unique("media_ctrl_dismissed_tab");
    let last_id = Id::unique("media_ctrl_last_tab");
    let dismissed_tab = ctx.data(|d| d.get_temp::<Option<u64>>(dismissed_id).flatten());

    // First look for any tab actively playing audio (or muted while playing).
    let active = state.workspaces().find_map(|ws| {
        ws.tab_ids.iter().find_map(|&tid| {
            let t = state.tab(tid)?;
            if t.protection.playing_audio || t.protection.is_muted {
                Some((
                    tid,
                    t.title.clone(),
                    t.url.clone(),
                    t.protection.is_muted,
                    t.protection.playing_audio,
                ))
            } else {
                None
            }
        })
    });

    if let Some((tid, title, url, is_muted, is_playing)) = active {
        if dismissed_tab == Some(tid.0) {
            return None;
        }
        ctx.data_mut(|d| d.insert_temp(last_id, Some(tid.0)));
        return Some((tid, title, url, is_muted, is_playing));
    }

    // Keep showing the last media tab while it is paused so the user can hit Play again.
    let last_tab = ctx.data(|d| d.get_temp::<Option<u64>>(last_id).flatten())?;
    if dismissed_tab == Some(last_tab) {
        return None;
    }
    let found = state.workspaces().find_map(|ws| {
        ws.tab_ids.iter().find_map(|&tid| {
            if tid.0 != last_tab {
                return None;
            }
            let t = state.tab(tid)?;
            Some((
                tid,
                t.title.clone(),
                t.url.clone(),
                t.protection.is_muted,
                t.protection.playing_audio,
            ))
        })
    });
    if found.is_none() {
        ctx.data_mut(|d| d.insert_temp::<Option<u64>>(last_id, None));
    }
    found
}

fn media_controller_reserved_height(ctx: &egui::Context, state: &BrowserState) -> f32 {
    if resolve_media_tab(ctx, state).is_some() {
        MEDIA_CTRL_RESERVE_H
    } else {
        0.0
    }
}

fn show_media_controller(
    ui: &mut Ui,
    state: &BrowserState,
    p: &Palette,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    actions: &mut Vec<UiAction>,
) {
    let dismissed_id = Id::unique("media_ctrl_dismissed_tab");
    let last_id = Id::unique("media_ctrl_last_tab");
    let Some((mid, mtitle, murl, is_muted, is_playing)) = resolve_media_tab(ui.ctx(), state)
    else {
        return;
    };
    {
        let mhost = extract_host(&murl).unwrap_or_default();
        Frame::new()
            .fill(Color32::from_rgba_unmultiplied(0x10, 0x10, 0x14, 232))
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let title_clip_w = (ui.available_width() - 26.0).max(40.0);
                    let (tr, tresp) =
                        ui.allocate_exact_size(Vec2::new(title_clip_w, 16.0), Sense::click());
                    let g = ui.painter().layout_no_wrap(
                        mtitle.clone(),
                        FontId::proportional(11.5),
                        p.text_primary,
                    );
                    ui.painter().with_clip_rect(tr).galley(
                        pos2(tr.left(), tr.center().y - g.size().y * 0.5),
                        g,
                        p.text_primary,
                    );
                    if tresp.on_hover_text("Focus media tab").clicked() {
                        actions.push(UiAction::ActivateTab(mid));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                        icons::paint_sized(
                            ui.painter(),
                            xr.center(),
                            IconKind::Close,
                            10.5,
                            if xresp.hovered() {
                                p.text_primary
                            } else {
                                p.text_discarded
                            },
                        );
                        if xresp.clicked() {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(dismissed_id, Some(mid.0));
                                d.insert_temp::<Option<u64>>(last_id, None);
                            });
                        }
                    });
                });
                if !mhost.is_empty() {
                    ui.label(RichText::new(&mhost).size(10.0).color(p.text_discarded));
                }
                ui.add_space(5.0);
                // Thin animated status/progress hairline
                let bar_w = ui.available_width();
                let (bar_r, _) = ui.allocate_exact_size(Vec2::new(bar_w, 3.0), Sense::hover());
                ui.painter()
                    .rect_filled(bar_r, CornerRadius::same(2), p.surface_elevated);
                let pulse = if is_playing && !is_muted {
                    let t = ui.ctx().input(|i| i.time) as f32;
                    0.35 + 0.12 * (t * 1.4).sin()
                } else {
                    0.22
                };
                ui.painter().rect_filled(
                    Rect::from_min_size(bar_r.min, Vec2::new(bar_w * pulse, 3.0)),
                    CornerRadius::same(2),
                    if is_playing { p.accent } else { p.text_discarded },
                );
                ui.add_space(5.0);
                // Controls row: favicon left, play/pause + mute toggle right
                ui.horizontal(|ui| {
                    let icon_r = Rect::from_min_size(ui.cursor().min, Vec2::splat(16.0));
                    ui.advance_cursor_after_rect(icon_r);
                    if let Some(tex) = favicons.get_or_fetch(
                        ui.ctx(),
                        &mhost,
                        favicon_urls.get(&mid).map(String::as_str),
                    ) {
                        ui.painter().image(
                            tex.id(),
                            icon_r,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        icons::paint_sized(
                            ui.painter(),
                            icon_r.center(),
                            IconKind::Globe,
                            13.0,
                            p.text_secondary,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (mr, mresp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        icons::paint_sized(
                            ui.painter(),
                            mr.center(),
                            if is_muted {
                                IconKind::VolumeOff
                            } else {
                                IconKind::Volume2
                            },
                            13.5,
                            if mresp.hovered() {
                                p.accent
                            } else {
                                p.text_secondary
                            },
                        );
                        if mresp
                            .on_hover_text(if is_muted { "Unmute tab" } else { "Mute tab" })
                            .clicked()
                        {
                            actions.push(UiAction::ToggleMuteTab(mid));
                        }
                        ui.add_space(4.0);
                        let (pr, presp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        let pp_col = if presp.hovered() {
                            p.accent
                        } else {
                            p.text_primary
                        };
                        let c = pr.center();
                        if is_playing {
                            ui.painter().rect_filled(
                                Rect::from_center_size(pos2(c.x - 3.0, c.y), Vec2::new(2.8, 10.5)),
                                CornerRadius::same(1),
                                pp_col,
                            );
                            ui.painter().rect_filled(
                                Rect::from_center_size(pos2(c.x + 3.0, c.y), Vec2::new(2.8, 10.5)),
                                CornerRadius::same(1),
                                pp_col,
                            );
                        } else {
                            ui.painter().add(egui::Shape::convex_polygon(
                                vec![
                                    pos2(c.x - 4.0, c.y - 5.5),
                                    pos2(c.x + 5.5, c.y),
                                    pos2(c.x - 4.0, c.y + 5.5),
                                ],
                                pp_col,
                                Stroke::NONE,
                            ));
                        }
                        if presp
                            .on_hover_text(if is_playing { "Pause" } else { "Play" })
                            .clicked()
                        {
                            actions.push(UiAction::ToggleMediaPlayPause(mid));
                        }
                    });
                });
            });
        ui.add_space(4.0);
    }
}

fn show_sidebar_footer(
    ui: &mut Ui,
    state: &BrowserState,
    downloads: &[DownloadEntry],
    p: &Palette,
    menu_open: &mut bool,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let active_dl = downloads
        .iter()
        .any(|d| d.state == DownloadState::InProgress);
    let active_ws_id = state.active_workspace_id();
    let ws_ids: Vec<WorkspaceId> = state.workspaces().map(|w| w.id).collect();

    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), FOOTER_HEIGHT - 4.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            let row_rect = ui.max_rect();
            if nav_icon_button(ui, p, "footer_settings", "Settings", IconKind::Gear).clicked() {
                actions.push(UiAction::OpenInternal {
                    url: "browser://settings",
                    title: "Settings",
                });
            }
            let menu_btn = morphing_menu_button(ui, p, "browser_menu", *menu_open);
            anim.menu_anchor = Some(menu_btn.rect);
            if menu_btn.clicked() {
                *menu_open = !*menu_open;
                if *menu_open {
                    anim.menu_opened_at = Some(Instant::now());
                }
            }

            // Center workspace indicator dots
            if !ws_ids.is_empty() {
                let dot_step = 12.0;
                let total_w = (ws_ids.len() as f32 - 1.0) * dot_step;
                let start_x = row_rect.center().x - total_w * 0.5;
                for (i, ws_id) in ws_ids.iter().enumerate() {
                    let is_active = *ws_id == active_ws_id;
                    let c = pos2(
                        (start_x + i as f32 * dot_step).round(),
                        row_rect.center().y.round(),
                    );
                    let dot_rect = Rect::from_center_size(c, Vec2::splat(10.0));
                    let resp = ui.interact(
                        dot_rect,
                        Id::unique(("footer_ws_dot", ws_id.0)),
                        Sense::click(),
                    );
                    let col = if is_active {
                        p.accent
                    } else if resp.hovered() {
                        p.text_secondary
                    } else {
                        p.text_discarded
                    };
                    let r = if is_active { 3.0 } else { 2.2 };
                    ui.painter().circle_filled(c, r, col);
                    if resp.clicked() && !is_active {
                        actions.push(UiAction::SwitchWorkspace(*ws_id));
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let btn = nav_icon_button_colored(
                    ui,
                    p,
                    "footer_downloads",
                    if active_dl {
                        "Downloads (in progress)"
                    } else {
                        "Downloads (Ctrl+J)"
                    },
                    IconKind::Download,
                    active_dl,
                );
                if btn.clicked() {
                    actions.push(UiAction::OpenInternal {
                        url: "browser://downloads",
                        title: "Downloads",
                    });
                }
            });
        },
    );
}

fn show_collapsed_sidebar(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    p: &Palette,
    menu_open: &mut bool,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    ui.vertical_centered(|ui| {
        let drag_resp = ui.allocate_response(
            Vec2::new(ui.available_width(), 12.0),
            Sense::click_and_drag(),
        );
        if drag_resp.drag_started_by(egui::PointerButton::Primary) {
            actions.push(UiAction::DragWindow);
        }
        if drag_resp.double_clicked() {
            actions.push(UiAction::ToggleMaximizeWindow);
        }
        if config.window_controls_style != crate::config::WindowControlsStyle::None {
            if window_control_button(ui, p, "Close", WindowControlKind::Close).clicked() {
                actions.push(UiAction::Quit);
            }
            ui.add_space(SPACING_ITEM);
        }
        if nav_icon_button(ui, p, "expand", "Expand sidebar", IconKind::SidebarLeft).clicked() {
            actions.push(UiAction::ToggleSidebar);
        }
        ui.add_space(SPACING_ITEM);
        let menu_btn = nav_icon_button_colored(
            ui,
            p,
            "browser_menu_c",
            "Menu",
            IconKind::DotsVertical,
            *menu_open,
        );
        anim.menu_anchor = Some(menu_btn.rect);
        if menu_btn.clicked() {
            *menu_open = !*menu_open;
            if *menu_open {
                anim.menu_opened_at = Some(Instant::now());
            }
        }
        ui.add_space(SPACING_ITEM);
        if nav_icon_button(ui, p, "new_tab_c", "New Tab (Ctrl+T)", IconKind::Plus).clicked() {
            actions.push(UiAction::NewTab);
        }
        ui.add_space(SPACING_SECTION);

        for slot in state.essentials() {
            let is_active = slot.tab_id.is_some() && slot.tab_id == state.active_tab_id();
            let is_discarded = slot
                .tab_id
                .and_then(|id| state.tab(id))
                .is_some_and(core::TabState::is_discarded);

            let (rect, btn) =
                compact_tile_button(ui, p, ("ess_c", slot.index), is_active, is_discarded);
            let text_color = if is_discarded {
                p.text_discarded
            } else {
                p.text_primary
            };
            paint_essential_icon_at(
                ui,
                rect.center(),
                slot,
                favicons,
                favicon_urls,
                is_discarded,
                text_color,
            );
            if btn.on_hover_text(&slot.title).clicked() {
                actions.push(UiAction::ActivateEssential(slot.index));
            }
            ui.add_space(SPACING_ITEM);
        }

        ui.add_space(SPACING_ITEM);
        draw_hairline(ui, p);
        ui.add_space(SPACING_SECTION);

        let ws = state.active_workspace();
        let scroll_height = ui.available_height().max(40.0);
        ui.allocate_ui(Vec2::new(ui.available_width(), scroll_height), |ui| {
            ScrollArea::vertical()
                .id_salt(Id::unique("collapsed_tabs_scroll"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for &tab_id in &ws.tab_ids {
                        if let Some(tab) = state.tab(tab_id) {
                            let is_active = ws.active_tab == Some(tab_id);
                            let (rect, btn) = compact_tile_button(
                                ui,
                                p,
                                ("tab_c", tab_id.0),
                                is_active,
                                tab.is_discarded(),
                            );
                            paint_tab_icon_at(
                                ui,
                                rect.center(),
                                tab,
                                favicons,
                                favicon_urls,
                                p,
                                is_active,
                            );
                            if btn.on_hover_text(&tab.title).clicked() {
                                actions.push(UiAction::ActivateTab(tab_id));
                            }
                            ui.add_space(SPACING_ITEM);
                        }
                    }
                });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn show_essentials_grid(
    ui: &mut Ui,
    state: &BrowserState,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    p: &Palette,
    anim: &mut SidebarAnimState,
    show_drop_slot: bool,
    drop_fade: f32,
    actions: &mut Vec<UiAction>,
) -> Option<Rect> {
    let slots = state.essentials();
    let include_drop =
        (show_drop_slot || drop_fade > 0.01) && slots.len() < core::DEFAULT_MAX_ESSENTIALS;
    if slots.is_empty() && !include_drop {
        return None;
    }

    let avail = ui.available_width();
    let gap = 6.0;
    let base_tile_h = ESSENTIAL_HEIGHT.max(40.0);
    let cols = 3usize;
    let total_items = slots.len() + usize::from(include_drop);
    let num_rows = total_items.div_ceil(cols);
    let pointer_pos = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let mut full_grid_rect: Option<Rect> = None;
    let ess_drag_id = Id::unique("ess_dragging_slot_idx");
    let mut dragging_slot = ui
        .ctx()
        .data(|d| d.get_temp::<Option<usize>>(ess_drag_id).flatten());

    for row_idx in 0..num_rows {
        let is_drop_only_row = row_idx * cols == slots.len() && include_drop;
        let row_h = if is_drop_only_row {
            (base_tile_h * drop_fade).max(1.0)
        } else {
            base_tile_h
        };
        if row_idx > 0 {
            let gap_scaled = if is_drop_only_row {
                gap * drop_fade
            } else {
                gap
            };
            ui.add_space(gap_scaled);
        }
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail, row_h), Sense::hover());
        full_grid_rect = Some(match full_grid_rect {
            Some(prev) => prev.union(row_rect),
            None => row_rect,
        });
        let inner_w = row_rect.width() - gap * (cols as f32 - 1.0);
        let tile_w = (inner_w / cols as f32).max(24.0);

        for col_idx in 0..cols {
            let flat_idx = row_idx * cols + col_idx;
            let x0 = (row_rect.left() + col_idx as f32 * (tile_w + gap)).round();
            let x1 = if col_idx + 1 == cols {
                row_rect.right().round()
            } else {
                (x0 + tile_w).round()
            };
            let rect = Rect::from_min_max(pos2(x0, row_rect.top()), pos2(x1, row_rect.bottom()));

            if flat_idx < slots.len() {
                let slot = &slots[flat_idx];
                let resp = ui.interact(
                    rect,
                    Id::unique(("ess_tile", slot.index)),
                    Sense::click_and_drag(),
                );
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    dragging_slot = Some(slot.index);
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(ess_drag_id, Some(slot.index)));
                }
                if dragging_slot == Some(slot.index) {
                    if let Some(pt) = pointer_pos {
                        let fg = ui.ctx().layer_painter(egui::LayerId::new(
                            Order::Tooltip,
                            Id::unique("ess_drag_ghost"),
                        ));
                        let ghost = Rect::from_center_size(pt, rect.size());
                        fg.rect(
                            ghost,
                            CornerRadius::same(10),
                            p.popover_bg,
                            Stroke::new(1.5, p.accent),
                            egui::StrokeKind::Inside,
                        );
                        paint_essential_icon_at(
                            ui,
                            ghost.center(),
                            slot,
                            favicons,
                            favicon_urls,
                            false,
                            p.text_primary,
                        );
                    }
                    if ui.input(|i| i.pointer.primary_released()) {
                        if let (Some(pt), Some(grid_r)) = (pointer_pos, full_grid_rect) {
                            if pt.y > grid_r.bottom() + 10.0 {
                                if let Some(tid) = slot.tab_id {
                                    actions.push(UiAction::UnpinEssential(tid));
                                } else {
                                    actions.push(UiAction::RemoveEssential(slot.index));
                                }
                            }
                        }
                        dragging_slot = None;
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(ess_drag_id, None::<usize>));
                    }
                }

                let is_active = slot.tab_id.is_some() && slot.tab_id == state.active_tab_id();
                let is_discarded = slot
                    .tab_id
                    .and_then(|id| state.tab(id))
                    .is_some_and(core::TabState::is_discarded);

                let appear_t = ui.ctx().animate_bool_with_time(
                    Id::unique(("ess_appear", slot.index)),
                    true,
                    0.16,
                );
                let hover_t = ui.ctx().animate_bool_with_time(
                    Id::unique(("ess_hover", slot.index)),
                    resp.hovered() && !is_active,
                    0.10,
                );
                let active_t = ui.ctx().animate_bool_with_time(
                    Id::unique(("ess_active", slot.index)),
                    is_active,
                    0.12,
                );

                let bg = lerp_color(
                    lerp_color(p.surface_elevated, p.surface_hover, hover_t),
                    p.surface_active,
                    active_t,
                );
                let text_color = if is_discarded {
                    p.text_discarded
                } else {
                    p.text_primary
                };

                let scale_pad = (1.0 - appear_t) * 4.0;
                let draw_rect = rect.shrink(scale_pad);
                ui.painter().rect(
                    draw_rect,
                    CornerRadius::same(10),
                    bg,
                    Stroke::new(
                        1.0,
                        Color32::from_white_alpha(if resp.hovered() || is_active {
                            28
                        } else {
                            12
                        }),
                    ),
                    egui::StrokeKind::Inside,
                );

                let center = pos2(draw_rect.center().x.round(), draw_rect.center().y.round());
                paint_essential_icon_at(
                    ui,
                    center,
                    slot,
                    favicons,
                    favicon_urls,
                    is_discarded,
                    text_color,
                );

                let tip = if slot.url.is_empty() {
                    slot.title.clone()
                } else {
                    format!("{}\n{}", slot.title, slot.url)
                };
                let tip_resp = resp.on_hover_text(tip);
                if tip_resp.clicked() {
                    actions.push(UiAction::ActivateEssential(slot.index));
                } else if tip_resp.secondary_clicked() {
                    anim.essential_edit = Some(EssentialEditState {
                        index: slot.index,
                        title: slot.title.clone(),
                        url: slot.url.clone(),
                        screen_pos: tip_resp
                            .interact_pointer_pos()
                            .unwrap_or_else(|| rect.right_center()),
                    });
                }
            } else if flat_idx == slots.len() && include_drop {
                // Animated '+' drop-slot box showing literally where the dragged tab will land
                let is_hot = pointer_pos.is_some_and(|pt| rect.expand(8.0).contains(pt));
                let hot_t =
                    ui.ctx()
                        .animate_bool_with_time(Id::unique("ess_drop_box_hot"), is_hot, 0.10);
                let base_a = (drop_fade * (28.0 + hot_t * 48.0)).round() as u8;
                let fill = Color32::from_rgba_unmultiplied(
                    lerp_color(p.surface_elevated, p.accent, hot_t * 0.45).r(),
                    lerp_color(p.surface_elevated, p.accent, hot_t * 0.45).g(),
                    lerp_color(p.surface_elevated, p.accent, hot_t * 0.45).b(),
                    base_a.max((drop_fade * 140.0) as u8),
                );
                let border = if is_hot {
                    p.accent
                } else {
                    Color32::from_rgba_unmultiplied(
                        p.accent.r(),
                        p.accent.g(),
                        p.accent.b(),
                        (drop_fade * 160.0).round() as u8,
                    )
                };
                ui.painter().rect(
                    rect,
                    CornerRadius::same(10),
                    fill,
                    Stroke::new(1.5, border),
                    egui::StrokeKind::Inside,
                );
                let plus_col = if is_hot {
                    p.text_primary
                } else {
                    Color32::from_rgba_unmultiplied(
                        p.text_secondary.r(),
                        p.text_secondary.g(),
                        p.text_secondary.b(),
                        (drop_fade * 220.0).round() as u8,
                    )
                };
                icons::paint_sized(
                    ui.painter(),
                    pos2(rect.center().x.round(), rect.center().y.round()),
                    IconKind::Plus,
                    14.0 + hot_t * 3.0,
                    plus_col,
                );
            }
        }
    }
    full_grid_rect
}

fn show_workspace_switcher(
    ui: &mut Ui,
    state: &BrowserState,
    p: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let active_ws_id = state.active_workspace_id();
    let workspaces: Vec<(WorkspaceId, &str)> = state
        .workspaces()
        .map(|w| (w.id, w.name.as_str()))
        .collect();
    if workspaces.is_empty() {
        return;
    }

    let gap = SPACING_ITEM;
    let count = workspaces.len() as f32;
    let pill_w = ((ui.available_width() - gap * (count - 1.0)) / count)
        .floor()
        .max(40.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (ws_id, ws_name) in workspaces {
            let selected = ws_id == active_ws_id;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 28.0), Sense::click());

            let hover_t = ui.ctx().animate_bool_with_time(
                Id::unique(("ws_hover", ws_id.0)),
                resp.hovered() && !selected,
                0.10,
            );
            let active_t =
                ui.ctx()
                    .animate_bool_with_time(Id::unique(("ws_active", ws_id.0)), selected, 0.12);

            let bg = lerp_color(
                lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
                Color32::TRANSPARENT,
                active_t,
            );
            let text_col = lerp_color(p.text_discarded, p.text_secondary, active_t.max(hover_t));
            let dot_col = lerp_color(p.text_discarded, p.accent, active_t);

            ui.painter()
                .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);
            let dot_center = pos2((rect.left() + 12.0).round(), rect.center().y.round());
            ui.painter().circle_filled(dot_center, 3.0, dot_col);
            ui.painter().text(
                pos2((rect.left() + 24.0).round(), rect.center().y.round()),
                Align2::LEFT_CENTER,
                ws_name,
                FontId::proportional(12.0),
                text_col,
            );

            if resp.clicked() && !selected {
                actions.push(UiAction::SwitchWorkspace(ws_id));
            }
        }
    });
}

fn new_tab_button(ui: &mut Ui, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), TAB_ROW_HEIGHT),
        Sense::click(),
    );
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique("new_tab_hover"), resp.hovered(), 0.10);
    let bg = lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t);
    let text_col = lerp_color(p.text_secondary, p.text_primary, hover_t);

    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);

    icons::paint_sized(
        ui.painter(),
        pos2((rect.left() + 12.0).round(), rect.center().y.round()),
        IconKind::Plus,
        14.0,
        text_col,
    );
    ui.painter().text(
        pos2((rect.left() + 28.0).round(), rect.center().y.round()),
        Align2::LEFT_CENTER,
        "New Tab",
        FontId::proportional(12.5),
        text_col,
    );
    resp
}

#[allow(clippy::too_many_arguments)]
fn show_tab_row(
    ui: &mut Ui,
    p: &Palette,
    tab: &core::TabState,
    is_active: bool,
    favicons: &mut FaviconCache,
    favicon_url: Option<&str>,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) -> Rect {
    let row_width = ui.available_width();
    let (rect, row_resp) = ui.allocate_exact_size(
        Vec2::new(row_width, TAB_ROW_HEIGHT),
        Sense::click_and_drag(),
    );

    if row_resp.drag_started_by(egui::PointerButton::Primary) {
        anim.dragging_tab = Some(tab.id);
    }

    let close_size = 20.0;
    let close_rect = Rect::from_center_size(
        pos2((rect.right() - 15.0).round(), rect.center().y.round()),
        Vec2::splat(close_size),
    );
    let close_resp = ui.interact(
        close_rect,
        Id::unique(("tab_close", tab.id.0)),
        Sense::click(),
    );

    let icon_center = pos2((rect.left() + 14.0).round(), rect.center().y.round());
    let mute_icon_rect = Rect::from_center_size(icon_center, Vec2::splat(18.0));
    let can_toggle_mute = tab.protection.playing_audio || tab.protection.is_muted;
    let mute_resp = if can_toggle_mute {
        Some(ui.interact(
            mute_icon_rect,
            Id::unique(("tab_mute_btn", tab.id.0)),
            Sense::click(),
        ))
    } else {
        None
    };

    let hovered = row_resp.hovered()
        || close_resp.hovered()
        || mute_resp.as_ref().is_some_and(egui::Response::hovered);
    let hover_t = ui.ctx().animate_bool_with_time(
        Id::unique(("tab_hover", tab.id.0)),
        hovered && !is_active,
        0.10,
    );
    let active_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("tab_active", tab.id.0)), is_active, 0.12);

    let is_being_dragged = anim.dragging_tab == Some(tab.id);
    let active_pill_fill = if p.is_dark {
        Color32::from_white_alpha(32)
    } else {
        Color32::from_black_alpha(18)
    };
    let hover_pill_fill = if p.is_dark {
        Color32::from_white_alpha(14)
    } else {
        Color32::from_black_alpha(9)
    };
    let bg = if is_being_dragged {
        lerp_color(Color32::TRANSPARENT, p.surface_elevated, 0.35)
    } else {
        lerp_color(
            lerp_color(Color32::TRANSPARENT, hover_pill_fill, hover_t),
            active_pill_fill,
            active_t,
        )
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);
    if active_t > 0.01 && !is_being_dragged {
        let rim = if p.is_dark {
            Color32::from_white_alpha((active_t * 36.0).round() as u8)
        } else {
            Color32::from_black_alpha((active_t * 22.0).round() as u8)
        };
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(CHROME_RADIUS),
            Stroke::new(1.0, rim),
            egui::StrokeKind::Inside,
        );
    }

    let is_discarded = tab.lifecycle == TabLifecycle::Discarded;
    let title_color = if is_discarded {
        p.text_discarded
    } else {
        lerp_color(
            p.text_secondary,
            p.text_primary,
            active_t.max(hover_t * 0.6),
        )
    };

    let fallback_icon = internal_tab_icon(&tab.url);
    let fallback_color = if is_discarded {
        p.text_discarded
    } else {
        lerp_color(p.text_secondary, p.text_primary, active_t)
    };
    if is_discarded {
        icons::paint_sized(
            ui.painter(),
            icon_center,
            fallback_icon,
            14.0,
            fallback_color,
        );
    } else if tab.protection.is_muted {
        icons::paint(ui, icon_center, IconKind::VolumeOff, p.text_secondary);
    } else if tab.protection.playing_audio {
        icons::paint(ui, icon_center, IconKind::Volume2, p.accent);
    } else if tab.protection.is_loading {
        icons::paint_spinner(ui, icon_center, 6.2, p.accent);
    } else if tab.url.is_empty() {
        if let Some(tex) = crate::ui::viewport::shizu_logo_texture(ui.ctx()) {
            let img_rect = Rect::from_center_size(icon_center, Vec2::splat(16.0));
            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            icons::paint_sized(
                ui.painter(),
                icon_center,
                fallback_icon,
                14.0,
                fallback_color,
            );
        }
    } else if parse_internal_url(&tab.url).is_none() {
        let host = extract_host(&tab.url).unwrap_or_default();
        if let Some(tex) = favicons.get_or_fetch(ui.ctx(), &host, favicon_url) {
            let img_rect = Rect::from_center_size(icon_center, Vec2::splat(16.0));
            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            icons::paint(ui, icon_center, fallback_icon, fallback_color);
        }
    } else {
        icons::paint_sized(
            ui.painter(),
            icon_center,
            fallback_icon,
            14.0,
            fallback_color,
        );
    }

    let close_target = hovered || is_active;
    let close_fade = ui.ctx().animate_bool_with_time(
        Id::unique(("tab_close_fade", tab.id.0)),
        close_target,
        0.10,
    );
    let right_pad = 10.0 + close_fade * 20.0;
    let title_left = rect.left() + 28.0;
    let title_right = rect.right() - right_pad;
    let max_title_w = (title_right - title_left).max(20.0);
    let galley =
        ui.painter()
            .layout_no_wrap(tab.title.clone(), FontId::proportional(13.0), title_color);
    let title_pos = pos2(
        title_left.round(),
        (rect.center().y - galley.size().y * 0.5).round(),
    );
    let title_clip = Rect::from_min_size(
        pos2(title_left, rect.top()),
        Vec2::new(max_title_w, rect.height()),
    );
    ui.painter()
        .with_clip_rect(title_clip)
        .galley(title_pos, galley, title_color);

    let show_close_icon = is_active || close_fade > 0.01;
    if show_close_icon {
        let alpha = if is_active { 1.0 } else { close_fade };
        let base_x = if close_resp.hovered() {
            p.danger
        } else {
            p.text_secondary
        };
        let x_color = lerp_color(Color32::TRANSPARENT, base_x, alpha);
        icons::paint_sized(
            ui.painter(),
            close_rect.center(),
            IconKind::Close,
            13.0,
            x_color,
        );
    }

    if mute_resp.is_some_and(|r| r.clicked()) {
        actions.push(UiAction::ToggleMuteTab(tab.id));
    } else if close_resp.clicked() || row_resp.middle_clicked() {
        anim.closing_tabs.push(ClosingTabAnim {
            title: tab.title.clone(),
            started_at: Instant::now(),
        });
        actions.push(UiAction::CloseTab(tab.id));
    } else if row_resp.clicked() {
        actions.push(UiAction::ActivateTab(tab.id));
    } else if row_resp.secondary_clicked() {
        anim.tab_context_menu = Some(TabContextMenu {
            tab_id: tab.id,
            screen_pos: row_resp
                .interact_pointer_pos()
                .unwrap_or_else(|| rect.right_center()),
        });
    }

    rect
}

/// Clean ~140ms vertical shrink + alpha fade on tab close.
fn show_closing_tab_fade(ui: &mut Ui, p: &Palette, closing: &ClosingTabAnim) {
    let raw_t = (closing.started_at.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
    let ease = ease_out_cubic(raw_t);
    let h = (TAB_ROW_HEIGHT * (1.0 - ease)).max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());

    let alpha = 1.0 - ease;
    let fill = lerp_color(Color32::TRANSPARENT, p.surface_hover, alpha);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), fill);

    if h > 12.0 {
        let text_col = lerp_color(Color32::TRANSPARENT, p.text_secondary, alpha);
        ui.painter().text(
            pos2((rect.left() + 30.0).round(), rect.center().y.round()),
            Align2::LEFT_CENTER,
            &closing.title,
            FontId::proportional(13.0),
            text_col,
        );
    }
}

/// Standard three-dots (`⋮`) browser dropdown menu (~220px wide, 4px radius, 1px border).
pub(crate) fn show_browser_menu(
    ctx: &egui::Context,
    sidebar_rect: Rect,
    tab_layout: TabLayout,
    p: &Palette,
    menu_open: &mut bool,
    zoom_percent: i32,
    anim: &SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let menu_guard_id = Id::unique("guard_three_dots_browser_menu");
    if *menu_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
        crate::ui::clear_popover_guard(ctx, menu_guard_id);
        *menu_open = false;
    }

    let open_t = ctx.animate_bool_with_time(Id::unique("browser_menu_open_anim"), *menu_open, 0.13);
    if !*menu_open && open_t <= 0.01 {
        crate::ui::clear_popover_guard(ctx, menu_guard_id);
        return;
    }
    let ease = 1.0 - (1.0 - open_t).powi(3);

    let bounds = ctx.content_rect();
    let trigger_rect = anim.menu_anchor.unwrap_or_else(|| {
        Rect::from_min_size(
            pos2(
                (sidebar_rect.right() - 36.0).round(),
                sidebar_rect.top() + 8.0,
            ),
            Vec2::splat(28.0),
        )
    });
    let open_downward = trigger_rect.center().y < bounds.center().y;
    let menu_w = 276.0;
    let (pivot, anchor_pos) = if open_downward {
        let right_x = trigger_rect
            .right()
            .clamp(bounds.left() + menu_w + 8.0, bounds.right() - 8.0);
        let top_y = trigger_rect.bottom() + 6.0 + (1.0 - ease) * -6.0;
        (Align2::RIGHT_TOP, pos2(right_x.round(), top_y.round()))
    } else {
        let left_x = trigger_rect.left().clamp(
            bounds.left() + 8.0,
            (bounds.right() - menu_w - 8.0).max(bounds.left() + 8.0),
        );
        let bot_y = trigger_rect.top() - 6.0 + (1.0 - ease) * 6.0;
        (Align2::LEFT_BOTTOM, pos2(left_x.round(), bot_y.round()))
    };

    let approx_full_h = 520.0;
    let clip_h = (approx_full_h * ease).max(12.0);
    let area_resp = Area::new(Id::unique("three_dots_browser_menu"))
        .order(Order::Foreground)
        .fixed_pos(anchor_pos)
        .pivot(pivot)
        .show(ctx, |ui| {
            ui.set_opacity(ease);
            if open_t < 0.999 {
                let max_r = ui.available_rect_before_wrap();
                let clip_rect = if open_downward {
                    Rect::from_min_size(max_r.min, Vec2::new(max_r.width(), clip_h))
                } else {
                    Rect::from_min_max(
                        pos2(
                            max_r.left(),
                            (max_r.bottom() - clip_h).max(bounds.top() + 8.0),
                        ),
                        max_r.max,
                    )
                };
                ui.set_clip_rect(clip_rect);
            }
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(6))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha((110.0 * ease).round() as u8),
                })
                .show(ui, |ui| {
                    ui.set_width(menu_w - 12.0);

                    if menu_row(ui, p, "New Tab", "Ctrl+T").clicked() {
                        actions.push(UiAction::NewTab);
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "New Window", "Ctrl+N").clicked() {
                        actions.push(UiAction::NewWindow);
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "New Incognito Window", "Ctrl+Shift+N").clicked() {
                        actions.push(UiAction::NewIncognitoWindow);
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "Reopen Closed Tab", "Ctrl+Shift+T").clicked() {
                        actions.push(UiAction::ReopenClosedTab);
                        *menu_open = false;
                    }

                    menu_separator(ui, p);

                    if menu_row(ui, p, "Bookmarks", "Ctrl+Shift+O").clicked() {
                        actions.push(UiAction::ToggleBookmarksPanel);
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "History", "Ctrl+H").clicked() {
                        actions.push(UiAction::OpenInternal {
                            url: "browser://history",
                            title: "History",
                        });
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "Downloads", "Ctrl+J").clicked() {
                        actions.push(UiAction::OpenInternal {
                            url: "browser://downloads",
                            title: "Downloads",
                        });
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "Tab Discards", "browser://discards").clicked() {
                        actions.push(UiAction::OpenInternal {
                            url: "browser://discards",
                            title: "Tab Discards",
                        });
                        *menu_open = false;
                    }

                    menu_separator(ui, p);

                    if menu_row(ui, p, "Find in Page", "Ctrl+F").clicked() {
                        actions.push(UiAction::OpenFind);
                        *menu_open = false;
                    }

                    // Inline Zoom row: - / 100% / +
                    ui.horizontal(|ui| {
                        ui.set_height(26.0);
                        ui.add_space(8.0);
                        ui.label(RichText::new("Zoom").size(12.0).color(p.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if zoom_mini_btn(ui, p, "+").clicked() {
                                actions.push(UiAction::ZoomIn);
                            }
                            if zoom_mini_btn(ui, p, &format!("{zoom_percent}%")).clicked() {
                                actions.push(UiAction::ZoomReset);
                            }
                            if zoom_mini_btn(ui, p, "-").clicked() {
                                actions.push(UiAction::ZoomOut);
                            }
                        });
                    });

                    if menu_row(ui, p, "Fullscreen", "F11").clicked() {
                        actions.push(UiAction::ToggleFullscreen);
                        *menu_open = false;
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        for (layout, label) in [
                            (TabLayout::HorizontalTopBar, "Horizontal"),
                            (TabLayout::VerticalSidebar, "Vertical"),
                            (TabLayout::TopbarWithVerticalTabs, "Combined"),
                        ] {
                            let active = tab_layout == layout;
                            let btn =
                                Button::new(RichText::new(label).size(11.0).color(if active {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                }))
                                .fill(if active {
                                    p.surface_active
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::new(1.0, if active { p.accent } else { p.border }))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(62.0, 22.0));
                            if ui.add(btn).clicked() {
                                actions.push(UiAction::SetTabLayout(layout));
                                *menu_open = false;
                            }
                        }
                    });
                    ui.add_space(2.0);
                    if menu_row(ui, p, "Bookmarks Bar", "Ctrl+Shift+B").clicked() {
                        actions.push(UiAction::ToggleBookmarksBar);
                        *menu_open = false;
                    }

                    menu_separator(ui, p);

                    if menu_row(ui, p, "Settings", "Ctrl+,").clicked() {
                        actions.push(UiAction::OpenInternal {
                            url: "browser://settings",
                            title: "Settings",
                        });
                        *menu_open = false;
                    }
                    if menu_row(ui, p, "Quit", "").clicked() {
                        actions.push(UiAction::Quit);
                        *menu_open = false;
                    }
                });
        });

    let area_rect = area_resp.response.rect;
    ctx.data_mut(|d| d.insert_temp(Id::unique("browser_menu_rect"), area_rect));

    if *menu_open
        && crate::ui::should_dismiss_outside_click(
            ctx,
            menu_guard_id,
            true,
            area_rect,
            Some(trigger_rect),
        )
    {
        crate::ui::clear_popover_guard(ctx, menu_guard_id);
        ctx.data_mut(|d| d.remove::<Rect>(Id::unique("browser_menu_rect")));
        *menu_open = false;
    }
}

fn menu_row(ui: &mut Ui, p: &Palette, label: &str, shortcut: &str) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("bmenu_hover", label)), resp.hovered(), 0.075);
    if hover_t > 0.01 {
        let hover_fill = if p.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 48)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 24)
        };
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            lerp_color(Color32::TRANSPARENT, hover_fill, hover_t),
        );
    }
    ui.painter().text(
        pos2((rect.left() + 8.0).round(), rect.center().y.round()),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        p.text_primary,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            pos2((rect.right() - 8.0).round(), rect.center().y.round()),
            Align2::RIGHT_CENTER,
            shortcut,
            FontId::monospace(10.5),
            p.text_secondary,
        );
    }
    resp
}

fn zoom_mini_btn(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    ui.add(
        Button::new(
            RichText::new(label)
                .size(11.0)
                .monospace()
                .color(p.text_primary),
        )
        .fill(p.surface_elevated)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(CHROME_RADIUS))
        .min_size(Vec2::new(24.0, 22.0)),
    )
}

fn menu_separator(ui: &mut Ui, p: &Palette) {
    ui.add_space(4.0);
    draw_hairline(ui, p);
    ui.add_space(4.0);
}

fn draw_hairline(ui: &mut Ui, p: &Palette) {
    let rect = ui.available_rect_before_wrap();
    let y = rect.top().round();
    ui.painter().line_segment(
        [pos2(rect.left(), y), pos2(rect.right(), y)],
        Stroke::new(1.0, p.border),
    );
    ui.add_space(1.0);
}

pub(crate) fn nav_icon_button(
    ui: &mut Ui,
    p: &Palette,
    id_tag: &str,
    tooltip: &str,
    kind: IconKind,
) -> egui::Response {
    nav_icon_button_colored(ui, p, id_tag, tooltip, kind, false)
}

pub(crate) fn nav_icon_button_colored(
    ui: &mut Ui,
    p: &Palette,
    id_tag: &str,
    tooltip: &str,
    kind: IconKind,
    highlighted: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("nav_hover", id_tag)), resp.hovered(), 0.12);
    let nudge_t = ui.ctx().animate_bool_with_time(
        Id::unique(("nav_nudge", id_tag)),
        resp.hovered() || resp.is_pointer_button_down_on(),
        0.12,
    );
    let dx = match kind {
        IconKind::ArrowLeft => -1.5 * nudge_t,
        IconKind::ArrowRight => 1.5 * nudge_t,
        _ => 0.0,
    };
    let bg = lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t);
    let base_col = if highlighted {
        p.accent
    } else {
        p.text_secondary
    };
    let icon_col = lerp_color(
        base_col,
        p.text_primary,
        if highlighted { 0.0 } else { hover_t },
    );

    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);
    icons::paint(
        ui,
        pos2(rect.center().x + dx, rect.center().y),
        kind,
        icon_col,
    );
    resp.on_hover_text(tooltip)
}

pub(crate) fn reload_icon_button(
    ui: &mut Ui,
    p: &Palette,
    id_tag: &str,
    is_loading: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("reload_hover", id_tag)), resp.hovered(), 0.12);
    let bg = lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);

    let tint = if is_loading {
        p.accent
    } else {
        lerp_color(p.text_secondary, p.text_primary, hover_t)
    };

    icons::paint(ui, rect.center(), IconKind::Reload, tint);
    resp.on_hover_text("Reload (Ctrl+R)")
}

pub(crate) fn morphing_menu_button(
    ui: &mut Ui,
    p: &Palette,
    id_tag: &str,
    open: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("menu_hover", id_tag)), resp.hovered(), 0.08);
    let open_t = ui
        .ctx()
        .animate_bool_with_time(Id::unique(("menu_morph", id_tag)), open, 0.12);

    let bg = lerp_color(
        lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
        p.surface_active,
        open_t,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);

    let col = lerp_color(
        lerp_color(p.text_secondary, p.text_primary, hover_t),
        p.accent,
        open_t,
    );
    let c = rect.center();
    if open_t < 0.5 {
        let spread = 4.5 * (1.0 - open_t * 2.0);
        let r = 1.35 + 0.25 * hover_t;
        for dy in [-spread, 0.0, spread] {
            ui.painter()
                .circle_filled(pos2(c.x, c.y + dy), r, col);
        }
    } else {
        let arm = 4.5 * ((open_t - 0.5) * 2.0);
        let stroke = Stroke::new(1.5, col);
        ui.painter().line_segment(
            [pos2(c.x - arm, c.y - arm), pos2(c.x + arm, c.y + arm)],
            stroke,
        );
        ui.painter().line_segment(
            [pos2(c.x + arm, c.y - arm), pos2(c.x - arm, c.y + arm)],
            stroke,
        );
    }
    resp.on_hover_text("Menu")
}

fn paint_essential_icon_at(
    ui: &mut Ui,
    center: egui::Pos2,
    slot: &core::EssentialSlot,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    is_discarded: bool,
    text_color: Color32,
) {
    let host = extract_host(&slot.url).unwrap_or_default();
    let fav_url = slot
        .tab_id
        .and_then(|id| favicon_urls.get(&id).map(String::as_str));
    if let Some(tex) = favicons.get_or_fetch(ui.ctx(), &host, fav_url) {
        let icon_rect = Rect::from_center_size(center, Vec2::splat(18.0));
        let tint = if is_discarded {
            Color32::from_white_alpha(120)
        } else {
            Color32::WHITE
        };
        ui.painter().image(
            tex.id(),
            icon_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            tint,
        );
    } else {
        let monogram = slot.title.chars().next().unwrap_or('E').to_string();
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            monogram,
            FontId::proportional(14.0),
            text_color,
        );
    }
}

fn paint_tab_icon_at(
    ui: &mut Ui,
    icon_center: egui::Pos2,
    tab: &core::TabState,
    favicons: &mut FaviconCache,
    favicon_urls: &HashMap<TabId, String>,
    p: &Palette,
    is_active: bool,
) {
    let is_discarded = tab.lifecycle == TabLifecycle::Discarded;
    let fallback_icon = internal_tab_icon(&tab.url);
    let fallback_color = if is_discarded {
        p.text_discarded
    } else if is_active {
        p.text_primary
    } else {
        p.text_secondary
    };
    if is_discarded {
        icons::paint_sized(
            ui.painter(),
            icon_center,
            fallback_icon,
            14.0,
            fallback_color,
        );
    } else if tab.protection.is_muted {
        icons::paint(ui, icon_center, IconKind::VolumeOff, p.text_secondary);
    } else if tab.protection.playing_audio {
        icons::paint(ui, icon_center, IconKind::Volume2, p.accent);
    } else if tab.protection.is_loading {
        icons::paint_spinner(ui, icon_center, 6.2, p.accent);
    } else if tab.url.is_empty() {
        if let Some(tex) = crate::ui::viewport::shizu_logo_texture(ui.ctx()) {
            let img_rect = Rect::from_center_size(icon_center, Vec2::splat(16.0));
            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            icons::paint_sized(
                ui.painter(),
                icon_center,
                fallback_icon,
                14.0,
                fallback_color,
            );
        }
    } else if parse_internal_url(&tab.url).is_none() {
        let host = extract_host(&tab.url).unwrap_or_default();
        let fav_url = favicon_urls.get(&tab.id).map(String::as_str);
        if let Some(tex) = favicons.get_or_fetch(ui.ctx(), &host, fav_url) {
            let img_rect = Rect::from_center_size(icon_center, Vec2::splat(16.0));
            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            icons::paint(ui, icon_center, fallback_icon, fallback_color);
        }
    } else {
        icons::paint_sized(
            ui.painter(),
            icon_center,
            fallback_icon,
            14.0,
            fallback_color,
        );
    }
}

fn compact_tile_button(
    ui: &mut Ui,
    p: &Palette,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    is_active: bool,
    is_discarded: bool,
) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let hover_t = ui.ctx().animate_bool_with_time(
        Id::unique(("compact_hover", &id_salt)),
        resp.hovered() && !is_active,
        0.10,
    );
    let active_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("compact_active", &id_salt)), is_active, 0.12);
    let bg = lerp_color(
        lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
        p.surface_active,
        active_t,
    );
    let _ = is_discarded;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), bg);
    (rect, resp)
}

pub(crate) fn show_tab_context_menu(
    ctx: &egui::Context,
    state: &BrowserState,
    p: &Palette,
    menu: &TabContextMenu,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let slot = &mut anim.tab_context_menu;
    let Some(tab) = state.tab(menu.tab_id) else {
        *slot = None;
        return;
    };

    let screen = ctx.content_rect();
    let menu_w = 204.0;
    let menu_pos = pos2(
        menu.screen_pos
            .x
            .min((screen.right() - menu_w - 8.0).max(8.0)),
        menu.screen_pos.y.min((screen.bottom() - 240.0).max(8.0)),
    );

    let is_pinned = state.is_pinned_essential(tab.id);
    let is_protected = tab.protection.is_user_protected;
    let is_muted = tab.protection.is_muted;
    let is_discarded = tab.is_discarded();
    let in_group = anim.tab_groups.iter().any(|g| g.tab_ids.contains(&tab.id));

    let area_resp = Area::new(Id::unique("tab_row_context_menu"))
        .order(Order::Foreground)
        .fixed_pos(menu_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(menu_w);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                    if menu_row(ui, p, "Add to new group", "").clicked() {
                        const GROUP_COLORS: [[u8; 3]; 6] = [
                            [0xF4, 0x9B, 0x9B], // Coral
                            [0x8C, 0xC4, 0xFF], // Sky
                            [0xB8, 0xE9, 0x86], // Lime
                            [0xFF, 0xD2, 0x7F], // Amber
                            [0xC4, 0xA7, 0xFF], // Lavender
                            [0x80, 0xE5, 0xC3], // Mint
                        ];
                        let gid = anim.next_group_id + 1;
                        anim.next_group_id = gid;
                        let color = GROUP_COLORS[((gid - 1) as usize) % GROUP_COLORS.len()];
                        for g in &mut anim.tab_groups {
                            g.tab_ids.retain(|id| *id != tab.id);
                        }
                        anim.tab_groups.push(crate::ui::TabGroup {
                            id: gid,
                            name: format!("Group {gid}"),
                            color,
                            collapsed: false,
                            tab_ids: vec![tab.id],
                        });
                        *slot = None;
                    }
                    let existing_groups: Vec<(u64, String, [u8; 3], bool)> = anim
                        .tab_groups
                        .iter()
                        .map(|g| (g.id, g.name.clone(), g.color, g.tab_ids.contains(&tab.id)))
                        .collect();
                    if !existing_groups.is_empty() {
                        for (gid, gname, gcolor, is_member) in existing_groups {
                            if is_member {
                                continue;
                            }
                            let label = format!("Add to group: {gname}");
                            let resp = menu_row(ui, p, &label, "");
                            let dot_c = Color32::from_rgb(gcolor[0], gcolor[1], gcolor[2]);
                            ui.painter().circle_filled(
                                pos2(resp.rect.right() - 12.0, resp.rect.center().y),
                                4.0,
                                dot_c,
                            );
                            if resp.clicked() {
                                crate::session::assign_tab_to_group(
                                    &mut anim.tab_groups,
                                    tab.id,
                                    gid,
                                );
                                *slot = None;
                            }
                        }
                    }
                    if in_group && menu_row(ui, p, "Remove from group", "").clicked() {
                        crate::session::remove_tab_from_groups(&mut anim.tab_groups, tab.id);
                        *slot = None;
                    }
                    draw_hairline(ui, p);

                    let pin_label = if is_pinned {
                        "Unpin from Essentials"
                    } else {
                        "Pin to Essentials"
                    };
                    if menu_row(ui, p, pin_label, "").clicked() {
                        if is_pinned {
                            actions.push(UiAction::UnpinEssential(tab.id));
                        } else {
                            actions.push(UiAction::PinEssential(tab.id));
                        }
                        *slot = None;
                    }

                    if menu_row(ui, p, "Duplicate tab", "").clicked() {
                        actions.push(UiAction::DuplicateTab(tab.id));
                        *slot = None;
                    }

                    let prot_label = if is_protected {
                        "Unprotect"
                    } else {
                        "Protect from discard"
                    };
                    if menu_row(ui, p, prot_label, "").clicked() {
                        actions.push(UiAction::ToggleTabProtect(tab.id));
                        *slot = None;
                    }

                    let mute_label = if is_muted { "Unmute tab" } else { "Mute tab" };
                    if menu_row(ui, p, mute_label, "").clicked() {
                        actions.push(UiAction::ToggleMuteTab(tab.id));
                        *slot = None;
                    }

                    menu_separator(ui, p);

                    if !is_discarded && menu_row(ui, p, "Discard now", "").clicked() {
                        actions.push(UiAction::DiscardTab(tab.id));
                        *slot = None;
                    }
                    if menu_row(ui, p, "Close tabs to the right", "").clicked() {
                        actions.push(UiAction::CloseTabsToRight(tab.id));
                        *slot = None;
                    }
                    if menu_row(ui, p, "Close other tabs", "").clicked() {
                        actions.push(UiAction::CloseOtherTabs(tab.id));
                        *slot = None;
                    }
                    if menu_row(ui, p, "Close tab", "").clicked() {
                        actions.push(UiAction::CloseTab(tab.id));
                        *slot = None;
                    }
                });
        });

    let guard_id = Id::unique("guard_tab_row_ctx_menu");
    if crate::ui::should_dismiss_outside_click(ctx, guard_id, true, area_resp.response.rect, None)
        || ctx.input(|i| i.key_pressed(Key::Escape))
    {
        crate::ui::clear_popover_guard(ctx, guard_id);
        *slot = None;
    }
}

fn show_essential_edit_popover(
    ctx: &egui::Context,
    p: &Palette,
    edit_slot: &mut Option<EssentialEditState>,
    actions: &mut Vec<UiAction>,
) {
    let Some(mut edit) = edit_slot.clone() else {
        return;
    };
    let screen = ctx.content_rect();
    let pos = pos2(
        edit.screen_pos.x.min((screen.right() - 240.0).max(8.0)),
        edit.screen_pos.y.min((screen.bottom() - 160.0).max(8.0)),
    );

    let guard_id = Id::unique("guard_essential_edit_popover");
    let is_first_frame = ctx.data(|d| d.get_temp::<u64>(guard_id).is_none());
    let mut close_popover = false;
    let area_resp = Area::new(Id::unique("essential_edit_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.surface_elevated)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(CHROME_RADIUS))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(220.0);
                    ui.label(
                        RichText::new(format!("EDIT ESSENTIAL #{}", edit.index + 1))
                            .size(10.5)
                            .monospace()
                            .color(p.accent),
                    );
                    ui.add_space(6.0);
                    let title_resp = ui.add(
                        TextEdit::singleline(&mut edit.title)
                            .hint_text("Title")
                            .desired_width(200.0),
                    );
                    if is_first_frame {
                        title_resp.request_focus();
                    }
                    ui.add_space(4.0);
                    ui.add(
                        TextEdit::singleline(&mut edit.url)
                            .hint_text("https://...")
                            .desired_width(200.0),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.small_button("Save").clicked() {
                            actions.push(UiAction::EditEssential {
                                index: edit.index,
                                title: edit.title.trim().to_owned(),
                                url: edit.url.trim().to_owned(),
                            });
                            close_popover = true;
                            return;
                        }
                        if ui.small_button("Unpin").clicked() {
                            actions.push(UiAction::RemoveEssential(edit.index));
                            close_popover = true;
                            return;
                        }
                        if ui.small_button("Cancel").clicked() {
                            close_popover = true;
                        }
                    });
                });
        });

    let outside =
        crate::ui::should_dismiss_outside_click(ctx, guard_id, true, area_resp.response.rect, None);
    if close_popover || outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
        crate::ui::clear_popover_guard(ctx, guard_id);
        *edit_slot = None;
    } else {
        *edit_slot = Some(edit);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum WindowControlKind {
    Minimize,
    Maximize,
    Close,
}

/// Renders macOS-style `14×14px` traffic-light dots (`10px` gap) with `×`, `−`, `⤢` glyphs revealed on group hover.
fn show_traffic_light_dots(ui: &mut Ui, p: &Palette, rtl: bool, actions: &mut Vec<UiAction>) {
    let dots_ltr = [
        (
            WindowControlKind::Close,
            "Close",
            Color32::from_rgb(0xE0, 0x62, 0x5A),
            IconKind::Close,
        ),
        (
            WindowControlKind::Minimize,
            "Minimize",
            Color32::from_rgb(0xDF, 0xA8, 0x4A),
            IconKind::Minimize,
        ),
        (
            WindowControlKind::Maximize,
            "Maximize / Restore",
            Color32::from_rgb(0x5E, 0xB8, 0x6A),
            IconKind::Maximize,
        ),
    ];
    let order: [usize; 3] = if rtl { [2, 1, 0] } else { [0, 1, 2] };
    ui.spacing_mut().item_spacing.x = 10.0;
    let group_w = 14.0 * 3.0 + 10.0 * 2.0;
    let group_rect = if rtl {
        Rect::from_min_size(
            pos2(ui.cursor().right() - group_w, ui.cursor().center().y - 10.0),
            Vec2::new(group_w, 20.0),
        )
    } else {
        Rect::from_min_size(
            pos2(ui.cursor().left(), ui.cursor().center().y - 10.0),
            Vec2::new(group_w, 20.0),
        )
    };
    let group_hovered = ui.input(|i| {
        i.pointer
            .hover_pos()
            .is_some_and(|pt| group_rect.contains(pt))
    });
    for idx in order {
        let (kind, tip, hover_col, glyph) = dots_ltr[idx];
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
        let bg = if group_hovered || resp.hovered() {
            hover_col
        } else {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, if p.is_dark { 32 } else { 48 })
        };
        ui.painter().circle_filled(rect.center(), 7.0, bg);
        if group_hovered || resp.hovered() {
            icons::paint_sized(
                ui.painter(),
                rect.center(),
                glyph,
                8.5,
                Color32::from_rgb(0x1E, 0x1A, 0x18),
            );
        }
        if resp.on_hover_text(tip).clicked() {
            match kind {
                WindowControlKind::Close => actions.push(UiAction::Quit),
                WindowControlKind::Minimize => actions.push(UiAction::MinimizeWindow),
                WindowControlKind::Maximize => actions.push(UiAction::ToggleMaximizeWindow),
            }
        }
    }
}

/// Renders a single crisp circular `×` button (`26×26px` subtle circle on idle/hover).
fn show_close_only_button(ui: &mut Ui, p: &Palette, actions: &mut Vec<UiAction>) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let hov_t = ui.ctx().animate_bool_with_time(
        Id::unique("win_ctrl_close_only_hov"),
        resp.hovered(),
        0.10,
    );
    let bg = lerp_color(
        Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, if p.is_dark { 14 } else { 18 }),
        Color32::from_rgba_unmultiplied(0xE0, 0x52, 0x52, 200),
        hov_t,
    );
    ui.painter().circle_filled(rect.center(), 12.0, bg);
    let fg = lerp_color(p.text_secondary, Color32::WHITE, hov_t);
    icons::paint_sized(ui.painter(), rect.center(), IconKind::Close, 12.0, fg);
    if resp.on_hover_text("Close").clicked() {
        actions.push(UiAction::Quit);
    }
}

/// Renders window controls according to `style` and `position` (`rtl` indicates `Layout::right_to_left`).
pub fn render_window_controls(
    ui: &mut Ui,
    p: &Palette,
    style: crate::config::WindowControlsStyle,
    _position: crate::config::WindowControlsPosition,
    rtl: bool,
    actions: &mut Vec<UiAction>,
) {
    match style {
        crate::config::WindowControlsStyle::None => {}
        crate::config::WindowControlsStyle::CloseOnly => show_close_only_button(ui, p, actions),
        crate::config::WindowControlsStyle::TrafficLights => {
            show_traffic_light_dots(ui, p, rtl, actions);
        }
        crate::config::WindowControlsStyle::Standard => {
            ui.spacing_mut().item_spacing.x = 2.0;
            if rtl {
                if window_control_button(ui, p, "Close", WindowControlKind::Close).clicked() {
                    actions.push(UiAction::Quit);
                }
                if window_control_button(ui, p, "Maximize / Restore", WindowControlKind::Maximize)
                    .clicked()
                {
                    actions.push(UiAction::ToggleMaximizeWindow);
                }
                if window_control_button(ui, p, "Minimize", WindowControlKind::Minimize).clicked() {
                    actions.push(UiAction::MinimizeWindow);
                }
            } else {
                if window_control_button(ui, p, "Minimize", WindowControlKind::Minimize).clicked() {
                    actions.push(UiAction::MinimizeWindow);
                }
                if window_control_button(ui, p, "Maximize / Restore", WindowControlKind::Maximize)
                    .clicked()
                {
                    actions.push(UiAction::ToggleMaximizeWindow);
                }
                if window_control_button(ui, p, "Close", WindowControlKind::Close).clicked() {
                    actions.push(UiAction::Quit);
                }
            }
        }
    }
}

/// Returns a distinct Phosphor icon for blank New Tab and `browser://*` internal pages.
#[must_use]
pub(crate) fn internal_tab_icon(url: &str) -> IconKind {
    if url.trim().is_empty() {
        return IconKind::Plus;
    }
    match parse_internal_url(url) {
        Some(crate::ui::internal_pages::InternalPage::Settings) => IconKind::Gear,
        Some(crate::ui::internal_pages::InternalPage::Extensions) => IconKind::PuzzlePiece,
        Some(crate::ui::internal_pages::InternalPage::Bookmarks) => IconKind::Star,
        Some(crate::ui::internal_pages::InternalPage::History) => IconKind::Clock,
        Some(crate::ui::internal_pages::InternalPage::Downloads) => IconKind::Download,
        Some(crate::ui::internal_pages::InternalPage::Discards) => IconKind::Cpu,
        Some(crate::ui::internal_pages::InternalPage::Gpu) => IconKind::Cpu,
        Some(crate::ui::internal_pages::InternalPage::About) => IconKind::Info,
        Some(crate::ui::internal_pages::InternalPage::Updates) => IconKind::Reload,
        Some(crate::ui::internal_pages::InternalPage::Welcome) => IconKind::Star,
        Some(crate::ui::internal_pages::InternalPage::Invaders) => IconKind::Cpu,
        Some(crate::ui::internal_pages::InternalPage::Mods) => IconKind::Star,
        None => IconKind::Globe,
    }
}

/// Renders compact in-window Close / Maximize / Minimize buttons (expects a right-to-left layout).
#[allow(dead_code)]
pub fn show_window_controls(ui: &mut Ui, p: &Palette, actions: &mut Vec<UiAction>) {
    ui.spacing_mut().item_spacing.x = 2.0;
    if window_control_button(ui, p, "Close", WindowControlKind::Close).clicked() {
        actions.push(UiAction::Quit);
    }
    if window_control_button(ui, p, "Maximize / Restore", WindowControlKind::Maximize).clicked() {
        actions.push(UiAction::ToggleMaximizeWindow);
    }
    if window_control_button(ui, p, "Minimize", WindowControlKind::Minimize).clicked() {
        actions.push(UiAction::MinimizeWindow);
    }
}

fn window_control_button(
    ui: &mut Ui,
    p: &Palette,
    tooltip: &str,
    kind: WindowControlKind,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 20.0), Sense::click());
    let hov_t = ui.ctx().animate_bool_with_time(
        Id::unique(("win_ctrl_hov", tooltip)),
        resp.hovered(),
        0.08,
    );
    let fg = lerp_color(p.text_secondary, p.accent, hov_t);
    let _ = kind == WindowControlKind::Close;

    let icon_kind = match kind {
        WindowControlKind::Minimize => IconKind::Minimize,
        WindowControlKind::Maximize => IconKind::Maximize,
        WindowControlKind::Close => IconKind::Close,
    };
    let icon_size = match kind {
        WindowControlKind::Maximize => 11.0,
        _ => 13.0,
    };
    icons::paint_sized(ui.painter(), rect.center(), icon_kind, icon_size, fg);
    resp.on_hover_text(tooltip)
}

/// Renders the shared right-click context menu (Collapse/Expand, Rename, Recolor,
/// Ungroup) and rename modal for collapsible tab groups in both layouts.
pub(crate) fn show_tab_group_overlays(
    ctx: &egui::Context,
    p: &Palette,
    anim: &mut SidebarAnimState,
) {
    const GROUP_COLORS: [[u8; 3]; 6] = [
        [0xF4, 0x9B, 0x9B], // Coral
        [0x8C, 0xC4, 0xFF], // Sky
        [0xB8, 0xE9, 0x86], // Lime
        [0xFF, 0xD2, 0x7F], // Amber
        [0xC4, 0xA7, 0xFF], // Lavender
        [0x80, 0xE5, 0xC3], // Mint
    ];

    if let Some((gid, pos)) = anim.group_context_menu {
        let Some((gname, gcollapsed, gcolor)) = anim
            .tab_groups
            .iter()
            .find(|g| g.id == gid)
            .map(|g| (g.name.clone(), g.collapsed, g.color))
        else {
            anim.group_context_menu = None;
            return;
        };

        let mut close_menu = false;
        let area_resp = Area::new(Id::unique("tab_group_context_menu"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.popover_bg)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(188.0);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        let toggle_label = if gcollapsed {
                            "Expand group"
                        } else {
                            "Collapse group"
                        };
                        if menu_row(ui, p, toggle_label, "").clicked() {
                            crate::session::toggle_group_collapsed(&mut anim.tab_groups, gid);
                            close_menu = true;
                        }
                        if menu_row(ui, p, "Rename group...", "").clicked() {
                            anim.group_rename_dialog = Some((gid, gname.clone()));
                            close_menu = true;
                        }
                        draw_hairline(ui, p);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(RichText::new("Color").size(11.0).color(p.text_secondary));
                            ui.add_space(6.0);
                            for c in GROUP_COLORS {
                                let (sr, sresp) =
                                    ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::click());
                                let fill = Color32::from_rgb(c[0], c[1], c[2]);
                                ui.painter().circle_filled(sr.center(), 6.5, fill);
                                if c == gcolor {
                                    ui.painter().circle_stroke(
                                        sr.center(),
                                        7.5,
                                        Stroke::new(1.5, p.text_primary),
                                    );
                                }
                                if sresp.clicked() {
                                    if let Some(g) =
                                        anim.tab_groups.iter_mut().find(|g| g.id == gid)
                                    {
                                        g.color = c;
                                    }
                                    close_menu = true;
                                }
                            }
                        });
                        draw_hairline(ui, p);
                        if menu_row(ui, p, "Ungroup", "").clicked() {
                            anim.tab_groups.retain(|g| g.id != gid);
                            close_menu = true;
                        }
                    });
            });

        if close_menu
            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
            || (ctx.input(|i| i.pointer.any_click())
                && ctx
                    .input(|i| i.pointer.interact_pos())
                    .is_some_and(|pt| !area_resp.response.rect.contains(pt)))
        {
            anim.group_context_menu = None;
        }
    }

    if let Some((gid, mut draft)) = anim.group_rename_dialog.take() {
        let mut keep_open = true;
        egui::Window::new("Rename Tab Group")
            .id(Id::unique("tab_group_rename_modal"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(240.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .hint_text("Group name")
                        .desired_width(220.0),
                );
                resp.request_focus();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let commit = ui.button("Save").clicked()
                        || (resp.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)));
                    if commit {
                        let trimmed = draft.trim();
                        if !trimmed.is_empty() {
                            if let Some(g) = anim.tab_groups.iter_mut().find(|g| g.id == gid) {
                                g.name = trimmed.to_owned();
                            }
                        }
                        keep_open = false;
                    }
                    if ui.button("Cancel").clicked()
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        keep_open = false;
                    }
                });
            });
        if keep_open {
            anim.group_rename_dialog = Some((gid, draft));
        }
    }
}
