//! Shared omnibox URL pill, site-info popover, and bookmarks bar helpers.

use adblock_engine::{extract_host, AdblockEngine};
use core::BrowserState;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat, TextWrapping};
use egui::{
    pos2, Align, Align2, Area, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin,
    Order, Rect, RichText, Sense, Stroke, TextEdit, Ui, Vec2,
};

use crate::autocomplete::{
    inline_autofill_for, show_omnibox_dropdown, OmniboxState, SuggestionKind,
};
use crate::config::UiConfig;
use crate::favicons::FaviconCache;
use crate::storage::{Bookmark, HistoryEntry};
use crate::theme::{
    lerp_color, Palette, BOOKMARKS_BAR_HEIGHT, CHROME_RADIUS, MODAL_RADIUS,
};
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::parse_internal_url;
use crate::ui::{
    BookmarkContextMenu, BookmarkEditState, SidebarAnimState, UiAction,
};

/// Strips `http://` / `https://`, leading `www.`, path, query, fragment, and trailing `/`
/// for clean unfocused URL display.
#[must_use]
pub fn format_display_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("browser://") || trimmed.starts_with("chrome://") {
        return trimmed.to_owned();
    }
    let stripped = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let stripped = stripped.strip_prefix("www.").unwrap_or(stripped);

    let host = stripped
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(stripped)
        .trim_end_matches('/');
    if !host.is_empty() {
        return host.to_owned();
    }
    stripped.trim_end_matches('/').to_owned()
}

/// Returns the string displayed in the omnibox depending on focus and `always_show_full_urls`.
#[must_use]
pub fn omnibox_display_text(raw: &str, always_show_full_urls: bool, has_focus: bool) -> String {
    if raw.is_empty() {
        return String::new();
    }
    if has_focus || always_show_full_urls {
        raw.to_owned()
    } else {
        format_display_url(raw)
    }
}

/// Pure helper returning `Some((opacity, accent_t))` for the omnibox zoom pill,
/// or `None` when settled hidden at `100%`.
/// - `0.0..=2.0s` after a zoom change: full opacity, full accent highlight (`(1.0, 1.0)`).
/// - `2.0..=2.35s`: smooth cubic-out fade (`accent -> grey` if `!= 100%`, `visible -> hidden` if `== 100%`).
/// - `> 2.35s` (or no recent change): persistent muted grey if `!= 100%`, hidden if `== 100%`.
#[must_use]
pub fn zoom_pill_visual(zoom_percent: i32, elapsed_secs: Option<f32>) -> Option<(f32, f32)> {
    const HOLD: f32 = 2.0;
    const FADE: f32 = 0.35;
    let is_default = zoom_percent == 100;
    match elapsed_secs {
        Some(t) if t <= HOLD => Some((1.0, 1.0)),
        Some(t) if t <= HOLD + FADE => {
            let u = ((t - HOLD) / FADE).clamp(0.0, 1.0);
            let inv = (1.0 - u).powi(3);
            if is_default {
                Some((inv, inv))
            } else {
                Some((1.0, inv))
            }
        }
        _ => {
            if is_default {
                None
            } else {
                Some((1.0, 0.0))
            }
        }
    }
}

/// Renders the shared URL pill with leading lock/site-info button, bookmark star,
/// adblock shield toggle, and asynchronous omnibox autocomplete dropdown.
#[allow(clippy::too_many_arguments)]
pub fn show_url_bar(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    p: &Palette,
    url_draft: &mut String,
    focus_url: &mut bool,
    omnibox: &mut OmniboxState,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let url_id = Id::unique("compact_url_pill");
    let was_focused = ui.ctx().memory(|m| m.has_focus(url_id));
    let mut select_all_on_focus = false;

    if *focus_url {
        ui.ctx().memory_mut(|m| m.request_focus(url_id));
        *focus_url = false;
        select_all_on_focus = true;
    }

    let has_focus = ui.ctx().memory(|m| m.has_focus(url_id));
    let focus_t = ui
        .ctx()
        .animate_bool_with_time(Id::unique("url_focus_anim"), has_focus, 0.10);
    let border_color = lerp_color(
        Color32::TRANSPARENT,
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 150),
        focus_t,
    );

    let pill_height = crate::theme::LayoutMetrics::for_density(config.ui_density).url_pill_height;
    let (pill_rect, pill_resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), pill_height),
        Sense::click(),
    );

    let lock_rect = Rect::from_center_size(
        pos2((pill_rect.left() + 14.0).round(), pill_rect.center().y.round()),
        Vec2::splat(22.0),
    );
    let lock_resp = ui.interact(lock_rect, Id::unique("url_pill_lock"), Sense::click());

    let shield_rect = Rect::from_center_size(
        pos2((pill_rect.right() - 16.0).round(), pill_rect.center().y.round()),
        Vec2::splat(22.0),
    );
    let shield_resp = ui.interact(shield_rect, Id::unique("url_pill_shield"), Sense::click());

    let star_rect = Rect::from_center_size(
        pos2((pill_rect.right() - 42.0).round(), pill_rect.center().y.round()),
        Vec2::splat(22.0),
    );
    let star_resp = ui.interact(star_rect, Id::unique("url_pill_star"), Sense::click());

    let active_tab = state.active_tab_id().and_then(|id| state.tab(id));
    let active_url = active_tab.map_or("", |t| t.url.as_str());
    let active_host = active_tab.and_then(|t| extract_host(&t.url));
    let show_copy = !active_url.is_empty() && !has_focus;

    let copy_rect = Rect::from_center_size(
        pos2((pill_rect.right() - 68.0).round(), pill_rect.center().y.round()),
        Vec2::splat(22.0),
    );
    let copy_resp = if show_copy {
        Some(ui.interact(copy_rect, Id::unique("url_pill_copy"), Sense::click()))
    } else {
        None
    };

    let pill_radius = crate::theme::scaled_radius(config.rounding_scale_px, 1.15);
    ui.painter().rect(
        pill_rect,
        CornerRadius::same(pill_radius),
        p.surface_elevated,
        Stroke::new(1.0, border_color),
        egui::StrokeKind::Inside,
    );

    // Subtle accent-colored loading bar overlay flush along the bottom edge of the omnibox.
    let is_loading = active_tab.is_some_and(|t| t.protection.is_loading);
    let load_state_id = Id::unique("omnibox_load_bar_state");
    let (prev_prog, prev_op, prev_t) = ui.ctx().data(|d| {
        d.get_temp::<(f32, f32, f64)>(load_state_id)
            .unwrap_or((0.0, 0.0, 0.0))
    });
    let now_t = ui.ctx().input(|i| i.time);
    let dt = if prev_t > 0.0 {
        (now_t - prev_t).clamp(0.0, 0.05) as f32
    } else {
        0.016
    };
    let target_prog = if is_loading { 0.72 } else { 1.0 };
    let (next_prog, next_op, still_anim) =
        crate::theme::step_loading_bar(prev_prog, target_prog, is_loading, prev_op, dt);
    ui.ctx()
        .data_mut(|d| d.insert_temp(load_state_id, (next_prog, next_op, now_t)));
    if next_op > 0.005 {
        let bar_h = if config.compact_mode { 1.5 } else { 2.0 };
        let inset_x = (pill_radius as f32 * 0.5).min(6.0);
        let max_w = (pill_rect.width() - inset_x * 2.0).max(0.0);
        let fill_w = (max_w * next_prog).max(0.0);
        let bar_y = pill_rect.bottom() - bar_h;
        let bar_r = Rect::from_min_size(pos2(pill_rect.left() + inset_x, bar_y), Vec2::new(fill_w, bar_h));
        let glow_r = Rect::from_min_size(
            pos2(pill_rect.left() + inset_x, bar_y - 1.0),
            Vec2::new(fill_w, bar_h + 1.0),
        );
        ui.painter().rect_filled(
            glow_r,
            CornerRadius::same(1),
            Color32::from_rgba_unmultiplied(
                p.accent.r(),
                p.accent.g(),
                p.accent.b(),
                (next_op * 75.0).round() as u8,
            ),
        );
        ui.painter().rect_filled(
            bar_r,
            CornerRadius::same(1),
            Color32::from_rgba_unmultiplied(
                p.accent.r(),
                p.accent.g(),
                p.accent.b(),
                (next_op * 235.0).round() as u8,
            ),
        );
        if still_anim || is_loading {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    let leading_kind = if active_url.starts_with("https://") {
        IconKind::Lock
    } else if parse_internal_url(active_url).is_some() {
        IconKind::Info
    } else {
        IconKind::Search
    };
    let lock_hovered = lock_resp.hovered();
    let lock_tint = if lock_hovered || anim.site_info_open {
        p.text_primary
    } else {
        p.text_secondary
    };
    icons::paint(ui, lock_rect.center(), leading_kind, lock_tint);
    if lock_resp.on_hover_text("Site info & Shields").clicked() {
        anim.site_info_open = !anim.site_info_open;
        anim.site_info_anchor = Some(pill_rect);
    }

    // Bookmark star (with subtle scale pop + Edit Bookmark popover when already bookmarked)
    let existing_bm = bookmarks.iter().find(|b| b.url == active_url);
    let is_bookmarked = !active_url.is_empty() && existing_bm.is_some();
    let star_hovered = star_resp.hovered();
    let star_hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique("url_star_hover"), star_hovered, 0.12);
    let star_pop_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique("url_star_pop"), is_bookmarked, 0.15);
    if star_hover_t > 0.01 {
        ui.painter().rect_filled(
            star_rect,
            CornerRadius::same(CHROME_RADIUS),
            lerp_color(Color32::TRANSPARENT, p.surface_hover, star_hover_t),
        );
    }
    let star_kind = if is_bookmarked {
        IconKind::StarFilled
    } else {
        IconKind::Star
    };
    let star_col = lerp_color(
        if star_hovered { p.text_primary } else { p.text_secondary },
        p.accent,
        star_pop_t,
    );
    let pop_scale = 1.0 + 0.16 * (star_pop_t * std::f32::consts::PI).sin();
    icons::paint_sized(ui.painter(), star_rect.center(), star_kind, 15.0 * pop_scale, star_col);
    let star_tip = if is_bookmarked {
        "Edit bookmark (Ctrl+D)"
    } else {
        "Bookmark this page (Ctrl+D)"
    };
    if star_resp.on_hover_text(star_tip).clicked() {
        if let Some(bm) = existing_bm {
            anim.bookmark_edit = Some(BookmarkEditState {
                original_url: bm.url.clone(),
                title: bm.title.clone(),
                url: bm.url.clone(),
                pinned_to_bar: bm.pinned_to_bar,
                screen_pos: Some(pos2(star_rect.right() - 280.0, pill_rect.bottom() + 6.0)),
            });
        } else {
            actions.push(UiAction::ToggleBookmarkCurrent);
        }
    }

    let copy_hovered = copy_resp.as_ref().is_some_and(egui::Response::hovered);
    if let Some(cr) = copy_resp {
        if copy_hovered {
            ui.painter()
                .rect_filled(copy_rect, CornerRadius::same(CHROME_RADIUS), p.surface_hover);
        }
        let copy_col = if copy_hovered {
            p.text_primary
        } else {
            p.text_discarded
        };
        icons::paint_sized(ui.painter(), copy_rect.center(), IconKind::Copy, 15.0, copy_col);
        if cr.on_hover_text("Copy URL").clicked() {
            ui.ctx().copy_text(active_url.to_owned());
        }
    }

    // Shield icon (quiet monochrome by default; gentle tint on hover)
    let site_blocking = adblock.is_enabled()
        && active_host
            .as_deref()
            .is_none_or(|h| !adblock.is_allowlisted(h));
    let shield_hovered = shield_resp.hovered();
    let shield_hover_t =
        ui.ctx()
            .animate_bool_with_time(Id::unique("url_shield_hover"), shield_hovered, 0.10);
    if shield_hover_t > 0.01 {
        ui.painter().rect_filled(
            shield_rect,
            CornerRadius::same(CHROME_RADIUS),
            lerp_color(Color32::TRANSPARENT, p.surface_hover, shield_hover_t),
        );
    }

    let shield_col = if site_blocking {
        lerp_color(
            p.text_secondary,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 210),
            shield_hover_t,
        )
    } else {
        p.text_discarded
    };
    let shield_kind = if site_blocking {
        IconKind::Shield
    } else {
        IconKind::ShieldOff
    };
    icons::paint_sized(ui.painter(), shield_rect.center(), shield_kind, 15.0, shield_col);

    let blocked_count = active_tab.map_or(0, |t| t.blocked_count);
    let shield_tip = if site_blocking {
        format!("BLOCKING ON · {blocked_count} blocked")
    } else {
        "ALLOWLISTED".to_owned()
    };
    if shield_resp.on_hover_text(shield_tip).clicked() {
        actions.push(UiAction::ToggleSiteBlocking);
    }

    // Compact zoom pill (magnifying glass + %) inside the omnibox with two-stage fade.
    let active_zoom = ui
        .ctx()
        .data(|d| d.get_temp::<i32>(Id::unique("active_tab_zoom_pct")))
        .unwrap_or_else(|| {
            active_host
                .as_deref()
                .map_or(config.default_zoom_percent, |h| config.zoom_for_host(h))
        });
    let elapsed_zoom = anim
        .last_zoom_change
        .map(|inst| inst.elapsed().as_secs_f32());
    if let Some(t) = elapsed_zoom {
        if t <= 2.35 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            anim.last_zoom_change = None;
        }
    }
    let zoom_visual = if has_focus {
        None
    } else {
        zoom_pill_visual(active_zoom, elapsed_zoom)
    };
    let show_zoom_pill = zoom_visual.is_some();
    if let Some((pill_op, accent_t)) = zoom_visual {
        let z_label = format!("{active_zoom}%");
        let z_w = 56.0;
        let z_right = pill_rect.right() - if show_copy { 84.0 } else { 58.0 };
        let z_rect = Rect::from_min_max(
            pos2((z_right - z_w).round(), (pill_rect.center().y - 10.0).round()),
            pos2(z_right.round(), (pill_rect.center().y + 10.0).round()),
        );
        let z_resp = ui.interact(z_rect, Id::unique("url_pill_zoom_reset"), Sense::click());
        let base_bg = if z_resp.hovered() {
            p.surface_active
        } else {
            lerp_color(p.surface_hover, Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 48), accent_t)
        };
        let bg_a = ((base_bg.a() as f32) * pill_op).round() as u8;
        ui.painter().rect_filled(
            z_rect,
            CornerRadius::same(10),
            Color32::from_rgba_unmultiplied(base_bg.r(), base_bg.g(), base_bg.b(), bg_a),
        );
        let fg_base = if z_resp.hovered() {
            p.text_primary
        } else {
            lerp_color(p.text_secondary, p.accent, accent_t)
        };
        let fg_a = ((fg_base.a() as f32) * pill_op).round() as u8;
        let z_col = Color32::from_rgba_unmultiplied(fg_base.r(), fg_base.g(), fg_base.b(), fg_a);
        icons::paint_sized(
            ui.painter(),
            pos2((z_rect.left() + 11.0).round(), z_rect.center().y.round()),
            IconKind::Search,
            11.0,
            z_col,
        );
        ui.painter().text(
            pos2((z_rect.left() + 20.0).round(), z_rect.center().y.round()),
            Align2::LEFT_CENTER,
            z_label,
            FontId::proportional(10.5),
            z_col,
        );
        if z_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if z_resp.on_hover_text("Reset zoom to 100%").clicked() {
            actions.push(UiAction::ZoomReset);
        }
    }

    if lock_hovered || star_hovered || shield_hovered || copy_hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if pill_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }

    let base_right_pad = if show_copy { 84.0 } else { 58.0 };
    let right_pad = if show_zoom_pill {
        base_right_pad + 64.0
    } else {
        base_right_pad
    };
    let text_rect = Rect::from_min_max(
        pos2(pill_rect.left() + 28.0, pill_rect.top() + 6.0),
        pos2(pill_rect.right() - right_pad, pill_rect.bottom() - 6.0),
    );

    if has_focus {
        omnibox.open = config.autocomplete_enabled;
        let prev_query = omnibox.last_query.clone();
        if config.autocomplete_enabled {
            omnibox.update(
                ui.ctx(),
                url_draft,
                config.search_suggestions,
                config.search_engine,
                &config.custom_search_url,
            );
        }
        let suggestions = if config.autocomplete_enabled {
            omnibox.combined_suggestions(
                url_draft,
                state,
                bookmarks,
                history,
                config.search_engine,
                &config.custom_search_url,
                config.autocomplete_history,
                config.autocomplete_bookmarks,
                config.autocomplete_open_tabs,
                config.search_suggestions,
            )
        } else {
            Vec::new()
        };

        let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
        let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
        if down && !suggestions.is_empty() {
            omnibox.selected_idx = Some(match omnibox.selected_idx {
                Some(idx) => (idx + 1) % suggestions.len(),
                None => 0,
            });
        } else if up && !suggestions.is_empty() {
            omnibox.selected_idx = Some(match omnibox.selected_idx {
                Some(0) | None => suggestions.len() - 1,
                Some(idx) => idx - 1,
            });
        }

        if ui.input(|i| i.key_pressed(Key::Tab)) {
            if let Some(sel) = omnibox.selected_idx.and_then(|i| suggestions.get(i)) {
                *url_draft = sel.url.clone();
                select_all_on_focus = true;
            }
        }

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let output = TextEdit::singleline(url_draft)
            .id(url_id)
            .frame(Frame::NONE)
            .align(Align2::LEFT_CENTER)
            .hint_text("Search or enter URL...")
            .text_color(p.text_primary)
            .desired_width(text_rect.width())
            .show(&mut child);

        let backspace_or_del =
            ui.input(|i| i.key_pressed(Key::Backspace) || i.key_pressed(Key::Delete));
        if output.response.changed() && !backspace_or_del && url_draft.len() > prev_query.len() {
            if let Some(autofilled) = inline_autofill_for(url_draft, &suggestions) {
                let typed_chars = url_draft.chars().count();
                *url_draft = autofilled;
                let full_chars = url_draft.chars().count();
                let mut te_state = output.state.clone();
                te_state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(typed_chars),
                    CCursor::new(full_chars),
                )));
                te_state.store(ui.ctx(), url_id);
                omnibox.last_query = url_draft.clone();
            }
        }

        if (!was_focused && output.response.has_focus()) || select_all_on_focus {
            let mut state = output.state;
            let len = url_draft.chars().count();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
            state.store(ui.ctx(), url_id);
        }

        if output.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            if let Some(sel) = omnibox.selected_idx.and_then(|i| suggestions.get(i)) {
                match sel.kind {
                    SuggestionKind::OpenTab(tab_id) => {
                        actions.push(UiAction::ActivateTab(tab_id));
                    }
                    _ => {
                        *url_draft = sel.url.clone();
                        actions.push(UiAction::NavigateUrl(sel.url.clone()));
                    }
                }
            } else {
                actions.push(UiAction::NavigateUrl(url_draft.trim().to_owned()));
            }
            omnibox.reset();
        } else if !suggestions.is_empty() && omnibox.open {
            let query_snap = url_draft.clone();
            show_omnibox_dropdown(
                ui.ctx(),
                pill_rect,
                p,
                &query_snap,
                &suggestions,
                omnibox.selected_idx,
                url_draft,
                omnibox,
                actions,
            );
        }
    } else {
        omnibox.open = false;
        let (display, text_color) = if url_draft.is_empty() {
            ("Search or enter URL...".to_owned(), p.text_discarded)
        } else {
            (
                omnibox_display_text(url_draft, config.always_show_full_urls, false),
                p.text_secondary,
            )
        };

        let mut job = LayoutJob::single_section(
            display,
            TextFormat {
                font_id: FontId::proportional(13.0),
                color: text_color,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping::truncate_at_width(text_rect.width());
        let galley = ui.painter().layout_job(job);
        let text_pos = pos2(
            text_rect.left().round(),
            (text_rect.center().y - galley.size().y * 0.5).round(),
        );
        ui.painter()
            .with_clip_rect(text_rect)
            .galley(text_pos, galley, text_color);

        if pill_resp.clicked() && !shield_hovered && !star_hovered && !lock_hovered && !copy_hovered {
            *focus_url = true;
            ui.ctx().memory_mut(|m| m.request_focus(url_id));
        }
        if !url_draft.is_empty() {
            pill_resp.on_hover_text(url_draft.as_str());
        }
    }

    if anim.site_info_open {
        show_site_info_popover(
            ui.ctx(),
            anim.site_info_anchor.unwrap_or(pill_rect),
            state,
            config,
            adblock,
            p,
            &mut anim.site_info_open,
            actions,
        );
    }

    if let Some(bm_ctx) = anim.bookmark_context_menu.clone() {
        show_bookmark_context_menu(ui.ctx(), bookmarks, p, &bm_ctx, anim, actions);
    }

    if anim.bookmark_edit.is_some() {
        show_bookmark_edit_modal(ui.ctx(), p, anim, actions);
    }
}

pub fn show_bookmark_context_menu(
    ctx: &egui::Context,
    bookmarks: &[Bookmark],
    p: &Palette,
    menu: &BookmarkContextMenu,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let Some(bm) = bookmarks.iter().find(|b| b.url == menu.url) else {
        anim.bookmark_context_menu = None;
        return;
    };
    let bm = bm.clone();
    let guard_id = Id::unique("guard_bookmark_ctx_menu");
    let pos = crate::ui::clamp_popup_pos(
        menu.screen_pos,
        Vec2::new(184.0, 160.0),
        ctx.content_rect(),
    );

    let icon_toggle_label = if bm.icon_only {
        "Show title"
    } else {
        "Show icon only"
    };

    let area_resp = Area::new(Id::unique("bookmark_context_menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(176.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                    for (idx, label) in ["Open", "Open in new tab", icon_toggle_label, "Edit...", "Delete"].iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(168.0, 28.0), Sense::click());
                        let ht = ui.ctx().animate_bool_with_time(
                            Id::unique(("bm_ctx_row", idx)),
                            resp.hovered(),
                            0.12,
                        );
                        if ht > 0.01 {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(CHROME_RADIUS),
                                lerp_color(Color32::TRANSPARENT, p.surface_hover, ht),
                            );
                        }
                        let col = if *label == "Delete" {
                            p.danger
                        } else if resp.hovered() {
                            p.text_primary
                        } else {
                            p.text_secondary
                        };
                        ui.painter().text(
                            pos2(r.left() + 10.0, r.center().y),
                            Align2::LEFT_CENTER,
                            *label,
                            FontId::proportional(12.5),
                            col,
                        );
                        if resp.clicked() {
                            match *label {
                                "Open" => actions.push(UiAction::NavigateUrl(bm.url.clone())),
                                "Open in new tab" => {
                                    actions.push(UiAction::OpenNewTabWithUrl(bm.url.clone()))
                                }
                                l if l == icon_toggle_label => {
                                    actions.push(UiAction::ToggleBookmarkIconOnly(bm.url.clone()))
                                }
                                "Edit..." => {
                                    anim.bookmark_edit = Some(BookmarkEditState {
                                        original_url: bm.url.clone(),
                                        title: bm.title.clone(),
                                        url: bm.url.clone(),
                                        pinned_to_bar: bm.pinned_to_bar,
                                        screen_pos: Some(menu.screen_pos),
                                    });
                                }
                                "Delete" => actions.push(UiAction::RemoveBookmark(bm.url.clone())),
                                _ => {}
                            }
                            anim.bookmark_context_menu = None;
                            crate::ui::clear_popover_guard(ctx, guard_id);
                        }
                    }
                });
        });

    if crate::ui::should_dismiss_outside_click(ctx, guard_id, true, area_resp.response.rect, None)
        || ctx.input(|i| i.key_pressed(Key::Escape))
    {
        crate::ui::clear_popover_guard(ctx, guard_id);
        anim.bookmark_context_menu = None;
    }
}

pub fn show_bookmark_edit_modal(
    ctx: &egui::Context,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let guard_id = Id::unique("guard_bookmark_edit_modal");
    let focus_id = Id::unique("bookmark_edit_name_input");
    let Some(mut edit) = anim.bookmark_edit.take() else {
        crate::ui::clear_popover_guard(ctx, guard_id);
        return;
    };
    let is_first_frame = ctx.data(|d| d.get_temp::<u64>(guard_id).is_none());
    let mut keep_open = true;
    let raw_pos = edit.screen_pos.unwrap_or_else(|| pos2(280.0, 120.0));
    let pos = crate::ui::clamp_popup_pos(raw_pos, Vec2::new(308.0, 220.0), ctx.content_rect());

    let area_resp = Area::new(Id::unique("bookmark_edit_modal"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(280.0);
                    ui.label(
                        RichText::new("Edit bookmark")
                            .size(14.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);

                    ui.label(RichText::new("Name").size(11.5).color(p.text_secondary));
                    let name_resp = ui.add(
                        TextEdit::singleline(&mut edit.title)
                            .id(focus_id)
                            .desired_width(f32::INFINITY),
                    );
                    if is_first_frame {
                        name_resp.request_focus();
                    }
                    ui.add_space(6.0);

                    ui.label(RichText::new("URL").size(11.5).color(p.text_secondary));
                    let url_resp = ui.add(
                        TextEdit::singleline(&mut edit.url)
                            .desired_width(f32::INFINITY),
                    );
                    if (name_resp.has_focus() || url_resp.has_focus())
                        && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        actions.push(UiAction::UpdateBookmark {
                            original_url: edit.original_url.clone(),
                            title: edit.title.clone(),
                            url: edit.url.clone(),
                            pinned_to_bar: edit.pinned_to_bar,
                        });
                        keep_open = false;
                    }
                    ui.add_space(6.0);

                    ui.checkbox(
                        &mut edit.pinned_to_bar,
                        RichText::new("Show on bookmarks bar").size(12.0).color(p.text_secondary),
                    );
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Remove").size(12.0).color(p.danger))
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.danger))
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RemoveBookmark(edit.original_url.clone()));
                            keep_open = false;
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Save").size(12.0).color(Color32::WHITE))
                                        .fill(p.accent)
                                        .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                )
                                .clicked()
                            {
                                actions.push(UiAction::UpdateBookmark {
                                    original_url: edit.original_url.clone(),
                                    title: edit.title.clone(),
                                    url: edit.url.clone(),
                                    pinned_to_bar: edit.pinned_to_bar,
                                });
                                keep_open = false;
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Cancel").size(12.0).color(p.text_primary))
                                        .fill(p.surface_elevated)
                                        .stroke(Stroke::new(1.0, p.border))
                                        .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                )
                                .clicked()
                            {
                                keep_open = false;
                            }
                        });
                    });
                });
        });

    if crate::ui::should_dismiss_outside_click(ctx, guard_id, true, area_resp.response.rect, None)
        || ctx.input(|i| i.key_pressed(Key::Escape))
    {
        keep_open = false;
    }
    if keep_open {
        anim.bookmark_edit = Some(edit);
    } else {
        crate::ui::clear_popover_guard(ctx, guard_id);
    }
}

fn show_site_info_popover(
    ctx: &egui::Context,
    anchor: Rect,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    open: &mut bool,
    actions: &mut Vec<UiAction>,
) {
    let tab = state.active_tab_id().and_then(|id| state.tab(id));
    let url = tab.map_or("", |t| t.url.as_str());
    let host = extract_host(url).unwrap_or_else(|| "local".to_owned());
    let status = if url.starts_with("https://") {
        "Connection is secure (HTTPS)"
    } else if url.starts_with("browser://") || url.starts_with("chrome://") || url.is_empty() {
        "Internal browser page"
    } else {
        "Connection is not secure (HTTP)"
    };
    let site_blocking = adblock.is_enabled() && !adblock.is_allowlisted(&host);
    let blocked_count = tab.map_or(0, |t| t.blocked_count);

    let guard_id = Id::unique("guard_site_info_popover");
    let pos = crate::ui::clamp_popup_pos(
        pos2(anchor.left(), anchor.bottom() + 4.0),
        Vec2::new(260.0, 180.0),
        ctx.content_rect(),
    );

    let area_resp = Area::new(Id::unique("site_info_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.surface_elevated)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(CHROME_RADIUS))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(240.0);
                    ui.label(RichText::new(&host).size(13.0).strong().color(p.text_primary));
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(status)
                            .size(11.0)
                            .color(if url.starts_with("https://") {
                                p.accent
                            } else {
                                p.text_secondary
                            }),
                    );
                    if !host.is_empty() && host != "local" {
                        let origin = format!("https://{host}");
                        ui.add_space(6.0);
                        ui.label(RichText::new("Permissions").size(11.0).strong().color(p.text_secondary));
                        ui.add_space(2.0);
                        for (perm_key, perm_label) in [
                            ("camera", "Camera"),
                            ("microphone", "Microphone"),
                            ("notifications", "Notifications"),
                            ("clipboard", "Clipboard"),
                        ] {
                            let cur = config.get_site_permission(&origin, perm_key);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(perm_label)
                                        .size(11.5)
                                        .color(p.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_label = match cur {
                                        Some(crate::config::PermissionDecision::Allow) => "Allow",
                                        Some(crate::config::PermissionDecision::Block) => "Block",
                                        None => "Ask",
                                    };
                                    let btn_col = match cur {
                                        Some(crate::config::PermissionDecision::Allow) => p.accent,
                                        Some(crate::config::PermissionDecision::Block) => p.danger,
                                        None => p.text_secondary,
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(btn_label).size(10.5).color(btn_col),
                                            )
                                            .fill(p.surface_hover),
                                        )
                                        .clicked()
                                    {
                                        match cur {
                                            None => actions.push(UiAction::SetSitePermission {
                                                origin: origin.clone(),
                                                key: perm_key.to_owned(),
                                                decision: crate::config::PermissionDecision::Allow,
                                            }),
                                            Some(crate::config::PermissionDecision::Allow) => {
                                                actions.push(UiAction::SetSitePermission {
                                                    origin: origin.clone(),
                                                    key: perm_key.to_owned(),
                                                    decision: crate::config::PermissionDecision::Block,
                                                })
                                            }
                                            Some(crate::config::PermissionDecision::Block) => {
                                                actions.push(UiAction::RevokeSitePermission {
                                                    origin: origin.clone(),
                                                    key: perm_key.to_owned(),
                                                })
                                            }
                                        }
                                    }
                                });
                            });
                        }
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if site_blocking {
                                format!("Shields ON · {blocked_count} blocked")
                            } else {
                                "Shields OFF (Allowlisted)".to_owned()
                            })
                            .size(11.5)
                            .color(p.text_secondary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(if site_blocking { "Disable" } else { "Enable" }).clicked() {
                                actions.push(UiAction::ToggleSiteBlocking);
                            }
                        });
                    });
                    if !url.is_empty() && parse_internal_url(url).is_none() {
                        ui.add_space(6.0);
                        if ui.small_button("Clear cookies & reload").clicked() {
                            actions.push(UiAction::ClearSiteCookiesAndReload(host.clone()));
                            *open = false;
                        }
                    }
                });
        });

    if crate::ui::should_dismiss_outside_click(
        ctx,
        guard_id,
        true,
        area_resp.response.rect,
        Some(anchor),
    ) || ctx.input(|i| i.key_pressed(Key::Escape))
    {
        crate::ui::clear_popover_guard(ctx, guard_id);
        *open = false;
    }
}

/// Renders the slim toggleable Bookmarks Bar showing pinned bookmarks with cached favicons.
pub fn show_bookmarks_bar(
    ui: &mut Ui,
    bookmarks: &[Bookmark],
    favicons: &mut FaviconCache,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let pinned: Vec<&Bookmark> = bookmarks.iter().filter(|b| b.pinned_to_bar).collect();
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), BOOKMARKS_BAR_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if pinned.is_empty() {
                ui.label(
                    RichText::new("No bookmarks pinned — click the Star icon in the URL bar")
                        .size(11.0)
                        .color(p.text_discarded),
                );
                return;
            }
            for bm in pinned {
                let host = extract_host(&bm.url).unwrap_or_default();
                let tex = favicons.get_or_fetch(ui.ctx(), &host, None);
                let is_icon_only = bm.icon_only || bm.title.trim().is_empty();
                if is_icon_only {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
                    let hover_t = ui.ctx().animate_bool_with_time(
                        Id::unique(("bm_bar_hover", &bm.url)),
                        resp.hovered(),
                        0.075,
                    );
                    if hover_t > 0.01 {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(6),
                            lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
                        );
                    }
                    let icon_center = pos2(rect.center().x.round(), rect.center().y.round());
                    if let Some(t) = tex {
                        ui.painter().image(
                            t.id(),
                            Rect::from_center_size(icon_center, Vec2::splat(16.0)),
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        icons::paint_sized(
                            ui.painter(),
                            icon_center,
                            IconKind::Globe,
                            14.0,
                            p.text_secondary,
                        );
                    }
                    if resp.secondary_clicked() {
                        if let Some(pos) = ui.ctx().pointer_latest_pos() {
                            anim.bookmark_context_menu = Some(BookmarkContextMenu {
                                url: bm.url.clone(),
                                screen_pos: pos,
                            });
                        }
                    }
                    let tip = if bm.title.trim().is_empty() {
                        bm.url.clone()
                    } else {
                        format!("{}\n{}", bm.title, bm.url)
                    };
                    if resp.on_hover_text(tip).clicked() {
                        actions.push(UiAction::NavigateUrl(bm.url.clone()));
                    }
                    continue;
                }

                let title_text = bm.title.as_str();
                let label_font = FontId::proportional(11.5);
                let measured = ui
                    .painter()
                    .layout_no_wrap(title_text.to_owned(), label_font.clone(), p.text_secondary)
                    .size()
                    .x;
                let max_text_w = 132.0;
                let text_w = measured.min(max_text_w);
                // 6px left pad + 16px favicon + 6px gap + text_w + 7px right pad
                let chip_w = (6.0 + 16.0 + 6.0 + text_w + 7.0).min(168.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(chip_w, 24.0), Sense::click());
                let hover_t = ui.ctx().animate_bool_with_time(
                    Id::unique(("bm_bar_hover", &bm.url)),
                    resp.hovered(),
                    0.075,
                );
                if hover_t > 0.01 {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(6),
                        lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
                    );
                }

                let cy = rect.center().y.round();
                let icon_center = pos2((rect.left() + 6.0 + 8.0).round(), cy);
                if let Some(t) = tex {
                    ui.painter().image(
                        t.id(),
                        Rect::from_center_size(icon_center, Vec2::splat(16.0)),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    icons::paint_sized(ui.painter(), icon_center, IconKind::Globe, 14.0, p.text_secondary);
                }

                let text_left = rect.left() + 6.0 + 16.0 + 6.0;
                let text_col = if resp.hovered() { p.text_primary } else { p.text_secondary };
                let avail_text_w = (rect.right() - 7.0 - text_left).max(16.0);
                let display_title = if measured > avail_text_w {
                    let chars: Vec<char> = title_text.chars().collect();
                    let mut out = String::new();
                    for ch in chars {
                        let cand = format!("{out}{ch}…");
                        if ui
                            .painter()
                            .layout_no_wrap(cand, label_font.clone(), text_col)
                            .size()
                            .x
                            > avail_text_w
                        {
                            break;
                        }
                        out.push(ch);
                    }
                    format!("{out}…")
                } else {
                    title_text.to_owned()
                };
                let galley = ui
                    .painter()
                    .layout_no_wrap(display_title, label_font, text_col);
                let text_pos = pos2(text_left.round(), (cy - galley.size().y * 0.5).round());
                ui.painter().galley(text_pos, galley, text_col);

                if resp.secondary_clicked() {
                    if let Some(pos) = ui.ctx().pointer_latest_pos() {
                        anim.bookmark_context_menu = Some(BookmarkContextMenu {
                            url: bm.url.clone(),
                            screen_pos: pos,
                        });
                    }
                }
                if resp.on_hover_text(&bm.url).clicked() {
                    actions.push(UiAction::NavigateUrl(bm.url.clone()));
                }
            }
        },
    );
}
