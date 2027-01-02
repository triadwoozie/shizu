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
use crate::theme::{lerp_color, Palette, BOOKMARKS_BAR_HEIGHT, CHROME_RADIUS, MODAL_RADIUS};
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::parse_internal_url;
use crate::ui::{BookmarkContextMenu, BookmarkEditState, SidebarAnimState, UiAction};

/// Strips `http://` / `https://`, leading `www.`, path, query, fragment, and trailing `/`
/// for clean unfocused URL display.
#[must_use]
pub fn format_display_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("shizu://")
        || trimmed.starts_with("browser://")
        || trimmed.starts_with("chrome://")
    {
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

    let default_h = crate::theme::LayoutMetrics::for_density(config.ui_density).url_pill_height;
    let avail_h = ui.available_height();
    let pill_height = if avail_h > 18.0 && avail_h < default_h + 16.0 {
        avail_h.clamp(22.0, 50.0)
    } else {
        default_h
    };
    let (pill_rect, pill_resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), pill_height), Sense::click());

    let lock_rect = Rect::from_center_size(
        pos2(
            (pill_rect.left() + 14.0).round(),
            pill_rect.center().y.round(),
        ),
        Vec2::splat(22.0),
    );
    let lock_resp = ui.interact(lock_rect, Id::unique("url_pill_lock"), Sense::click());

    let shield_rect = Rect::from_center_size(
        pos2(
            (pill_rect.right() - 16.0).round(),
            pill_rect.center().y.round(),
        ),
        Vec2::splat(22.0),
    );
    let shield_resp = ui.interact(shield_rect, Id::unique("url_pill_shield"), Sense::click());

    let star_rect = Rect::from_center_size(
        pos2(
            (pill_rect.right() - 42.0).round(),
            pill_rect.center().y.round(),
        ),
        Vec2::splat(22.0),
    );
    let star_resp = ui.interact(star_rect, Id::unique("url_pill_star"), Sense::click());

    let active_tab = state.active_tab_id().and_then(|id| state.tab(id));
    let active_url = active_tab.map_or("", |t| t.url.as_str());
    let active_host = active_tab.and_then(|t| extract_host(&t.url));
    let show_copy = !active_url.is_empty() && !has_focus;

    let copy_rect = Rect::from_center_size(
        pos2(
            (pill_rect.right() - 68.0).round(),
            pill_rect.center().y.round(),
        ),
        Vec2::splat(22.0),
    );
    let copy_resp = if show_copy {
        Some(ui.interact(copy_rect, Id::unique("url_pill_copy"), Sense::click()))
    } else {
        None
    };

    let dropdown_rect = ui
        .ctx()
        .data(|d| d.get_temp::<Rect>(Id::unique("omnibox_dropdown_rect")));
    let pointer_in_dropdown = dropdown_rect.is_some_and(|r| {
        ui.input(|i| {
            i.pointer
                .interact_pos()
                .or_else(|| i.pointer.hover_pos())
                .is_some_and(|pos| r.expand(2.0).contains(pos))
        })
    });
    let keep_open_for_click = omnibox.open && pointer_in_dropdown;
    let omni_anim_id = Id::unique("omnibox_card_anim");
    let now_t_omni = ui.ctx().input(|i| i.time);
    let (prev_omni_t, prev_omni_time) = ui
        .ctx()
        .data(|d| d.get_temp::<(f32, f64)>(omni_anim_id).unwrap_or((0.0, 0.0)));
    let dt_omni = if prev_omni_time > 0.0 {
        (now_t_omni - prev_omni_time).clamp(0.0, 0.05) as f32
    } else {
        0.016
    };
    let omni_target =
        if omnibox.open && (has_focus || keep_open_for_click) && config.autocomplete_enabled {
            1.0
        } else {
            0.0
        };
    let (omni_open_t, omni_still_anim) =
        crate::ui::step_anim_progress(prev_omni_t, omni_target, dt_omni, 0.13);
    ui.ctx()
        .data_mut(|d| d.insert_temp(omni_anim_id, (omni_open_t, now_t_omni)));
    if omni_still_anim {
        ui.ctx().request_repaint();
    }

    let pill_radius = crate::theme::scaled_radius(config.rounding_scale_px, 1.15);
    let attached_mode = omni_open_t > 0.01 && (has_focus || keep_open_for_click);
    if attached_mode {
        let top_rounding = CornerRadius {
            nw: pill_radius,
            ne: pill_radius,
            sw: 0,
            se: 0,
        };
        // Fill only — the single continuous outer rounded border is stroked around
        // `pill_rect.union(dropdown_rect)` in `show_omnibox_dropdown` (zero corner spikes or seam).
        ui.painter()
            .rect_filled(pill_rect, top_rounding, p.popover_bg);
    } else {
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(pill_radius),
            p.surface_elevated,
            Stroke::new(1.0, border_color),
            egui::StrokeKind::Inside,
        );
    }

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
        let bar_r = Rect::from_min_size(
            pos2(pill_rect.left() + inset_x, bar_y),
            Vec2::new(fill_w, bar_h),
        );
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
        if star_hovered {
            p.text_primary
        } else {
            p.text_secondary
        },
        p.accent,
        star_pop_t,
    );
    let pop_scale = 1.0 + 0.16 * (star_pop_t * std::f32::consts::PI).sin();
    icons::paint_sized(
        ui.painter(),
        star_rect.center(),
        star_kind,
        15.0 * pop_scale,
        star_col,
    );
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
            ui.painter().rect_filled(
                copy_rect,
                CornerRadius::same(CHROME_RADIUS),
                p.surface_hover,
            );
        }
        let copy_col = if copy_hovered {
            p.text_primary
        } else {
            p.text_discarded
        };
        icons::paint_sized(
            ui.painter(),
            copy_rect.center(),
            IconKind::Copy,
            15.0,
            copy_col,
        );
        if cr.on_hover_text("Copy URL").clicked() {
            crate::copy_text_reliable(ui.ctx(), active_url);
        }
    }

    // Shield icon (quiet monochrome by default; gentle tint on hover)
    let site_shields = active_host
        .as_deref()
        .map(|h| config.shields_for_host(h))
        .unwrap_or_default();
    let site_blocking = adblock.is_enabled()
        && site_shields.enabled
        && active_host
            .as_deref()
            .is_none_or(|h| !adblock.is_allowlisted(h));
    let shield_hovered = shield_resp.hovered();
    let shield_hover_t = ui.ctx().animate_bool_with_time(
        Id::unique("url_shield_hover"),
        shield_hovered || anim.shields_popover_open,
        0.10,
    );
    if shield_hover_t > 0.01 {
        let bg = if anim.shields_popover_open {
            p.surface_active
        } else {
            lerp_color(Color32::TRANSPARENT, p.surface_hover, shield_hover_t)
        };
        ui.painter()
            .rect_filled(shield_rect, CornerRadius::same(CHROME_RADIUS), bg);
    }

    let shield_col = if site_blocking {
        lerp_color(
            p.text_secondary,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 220),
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
    icons::paint_sized(
        ui.painter(),
        shield_rect.center(),
        shield_kind,
        15.0,
        shield_col,
    );

    let blocked_count = active_tab.map_or(0, |t| t.blocked_count);
    if site_blocking && blocked_count > 0 {
        let badge_txt = if blocked_count > 99 {
            "99+".to_owned()
        } else {
            blocked_count.to_string()
        };
        let badge_pos = pos2(shield_rect.right() - 4.0, shield_rect.top() + 4.0);
        let (badge_bg, badge_fg, badge_stroke) = if anim.shields_popover_open {
            (p.accent, Color32::BLACK, Stroke::NONE)
        } else {
            (
                p.surface_active,
                p.text_secondary,
                Stroke::new(1.0, p.border),
            )
        };
        ui.painter().circle(badge_pos, 5.5, badge_bg, badge_stroke);
        ui.painter().text(
            badge_pos,
            Align2::CENTER_CENTER,
            badge_txt,
            FontId::proportional(7.5),
            badge_fg,
        );
    }
    let shield_tip = if site_blocking {
        format!("Shields UP · {blocked_count} blocked")
    } else {
        "Shields DOWN (Allowlisted)".to_owned()
    };
    if shield_resp.on_hover_text(shield_tip).clicked() {
        anim.shields_popover_open = !anim.shields_popover_open;
        anim.shields_popover_anchor = Some(shield_rect);
        if anim.shields_popover_open {
            anim.site_info_open = false;
        }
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
            pos2(
                (z_right - z_w).round(),
                (pill_rect.center().y - 10.0).round(),
            ),
            pos2(z_right.round(), (pill_rect.center().y + 10.0).round()),
        );
        let z_resp = ui.interact(z_rect, Id::unique("url_pill_zoom_reset"), Sense::click());
        let base_bg = if z_resp.hovered() {
            p.surface_active
        } else {
            lerp_color(
                p.surface_hover,
                Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 48),
                accent_t,
            )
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
    let vpad = ((pill_height - 18.0) * 0.25).clamp(1.0, 5.0);
    let url_font_size = (pill_height * 0.44).clamp(11.0, 13.5);
    let text_rect = Rect::from_min_max(
        pos2(pill_rect.left() + 28.0, pill_rect.top() + vpad),
        pos2(pill_rect.right() - right_pad, pill_rect.bottom() - vpad),
    );

    let dropdown_rect = ui
        .ctx()
        .data(|d| d.get_temp::<Rect>(Id::unique("omnibox_dropdown_rect")));
    let _ = dropdown_rect;

    if has_focus || keep_open_for_click {
        let prev_typed_len = omnibox.last_typed_query.chars().count();
        let typed_before_autofill = url_draft.clone();
        let suggest_query = if omnibox.last_typed_query.is_empty() {
            url_draft.clone()
        } else {
            omnibox.last_typed_query.clone()
        };
        if has_focus && config.autocomplete_enabled && omnibox.open {
            omnibox.update(
                ui.ctx(),
                &suggest_query,
                config.search_suggestions,
                config.search_engine,
                &config.custom_search_url,
            );
        }
        let suggestions = if config.autocomplete_enabled {
            omnibox.combined_suggestions(
                &suggest_query,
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

        let down = has_focus && ui.input(|i| i.key_pressed(Key::ArrowDown));
        let up = has_focus && ui.input(|i| i.key_pressed(Key::ArrowUp));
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

        if has_focus && ui.input(|i| i.key_pressed(Key::Tab)) {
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
            .font(FontId::proportional(url_font_size))
            .align(Align2::LEFT_CENTER)
            .hint_text("Search or enter URL...")
            .text_color(p.text_primary)
            .desired_width(text_rect.width())
            .show(&mut child);

        if has_focus {
            let explicit_click = output.response.clicked();
            let typed_changed = output.response.changed();
            omnibox.open = crate::autocomplete::should_open_omnibox_dropdown(
                config.autocomplete_enabled,
                explicit_click,
                typed_changed,
                !url_draft.trim().is_empty(),
                omnibox.open,
            );
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                omnibox.open = false;
            }
        }

        let backspace_or_del =
            ui.input(|i| i.key_pressed(Key::Backspace) || i.key_pressed(Key::Delete));
        if has_focus && output.response.changed() {
            let typed_now = url_draft.clone();
            let typed_now_len = typed_now.chars().count();
            // Compare strictly against the user's previous typed length (never the autofilled length)
            // so inline completion stays monotonic across every letter (y -> yo -> you -> yout -> ...).
            if !backspace_or_del && typed_now_len > prev_typed_len {
                if let Some(autofilled) = inline_autofill_for(&typed_now, &suggestions) {
                    *url_draft = autofilled;
                    let full_chars = url_draft.chars().count();
                    let mut te_state = output.state.clone();
                    te_state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(typed_now_len),
                        CCursor::new(full_chars),
                    )));
                    te_state.store(ui.ctx(), url_id);
                }
            }
            omnibox.last_typed_query = typed_now;
        } else if has_focus && !was_focused {
            omnibox.last_typed_query = typed_before_autofill;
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
            let query_snap = if omnibox.last_typed_query.is_empty() {
                url_draft.clone()
            } else {
                omnibox.last_typed_query.clone()
            };
            show_omnibox_dropdown(
                ui.ctx(),
                pill_rect,
                p,
                &query_snap,
                &suggestions,
                omnibox.selected_idx,
                pill_radius,
                omni_open_t.max(0.05),
                url_draft,
                omnibox,
                actions,
            );
        }
    } else {
        omnibox.open = false;
        omnibox.last_typed_query.clear();
        ui.ctx()
            .data_mut(|d| d.remove::<Rect>(Id::unique("omnibox_dropdown_rect")));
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
                font_id: FontId::proportional(url_font_size),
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

        if pill_resp.clicked() && !shield_hovered && !star_hovered && !lock_hovered && !copy_hovered
        {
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

    let shields_anim_id = Id::unique("shields_popover_anim");
    let now_s = ui.ctx().input(|i| i.time);
    let (prev_s_t, prev_s_time) = ui.ctx().data(|d| {
        d.get_temp::<(f32, f64)>(shields_anim_id)
            .unwrap_or((0.0, 0.0))
    });
    let dt_s = if prev_s_time > 0.0 {
        (now_s - prev_s_time).clamp(0.0, 0.05) as f32
    } else {
        0.016
    };
    let target_s = if anim.shields_popover_open { 1.0 } else { 0.0 };
    let (shields_t, shields_still_anim) =
        crate::ui::step_anim_progress(prev_s_t, target_s, dt_s, 0.12);
    ui.ctx()
        .data_mut(|d| d.insert_temp(shields_anim_id, (shields_t, now_s)));
    if shields_still_anim {
        ui.ctx().request_repaint();
    }
    if anim.shields_popover_open {
        show_shields_popover(
            ui.ctx(),
            anim.shields_popover_anchor.unwrap_or(shield_rect),
            state,
            config,
            adblock,
            p,
            shields_t.max(0.05),
            &mut anim.shields_popover_open,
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
    let pos =
        crate::ui::clamp_popup_pos(menu.screen_pos, Vec2::new(184.0, 160.0), ctx.content_rect());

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
                    for (idx, label) in [
                        "Open",
                        "Open in new tab",
                        icon_toggle_label,
                        "Edit / Rename...",
                        "Move to Root",
                        "Delete",
                    ]
                    .iter()
                    .enumerate()
                    {
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(168.0, 28.0), Sense::click());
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
                                "Edit / Rename..." => {
                                    anim.bookmark_edit = Some(BookmarkEditState {
                                        original_url: bm.url.clone(),
                                        title: bm.title.clone(),
                                        url: bm.url.clone(),
                                        pinned_to_bar: bm.pinned_to_bar,
                                        screen_pos: Some(menu.screen_pos),
                                    });
                                }
                                "Move to Root" => {
                                    actions.push(UiAction::MoveBookmarkToFolder {
                                        url: bm.url.clone(),
                                        folder: None,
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
                    let url_resp =
                        ui.add(TextEdit::singleline(&mut edit.url).desired_width(f32::INFINITY));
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
                        RichText::new("Show on bookmarks bar")
                            .size(12.0)
                            .color(p.text_secondary),
                    );
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Remove").size(12.0).color(p.danger),
                                )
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
                                    egui::Button::new(
                                        RichText::new("Save").size(12.0).color(Color32::WHITE),
                                    )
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
                                    egui::Button::new(
                                        RichText::new("Cancel").size(12.0).color(p.text_primary),
                                    )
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
    } else if url.starts_with("shizu://")
        || url.starts_with("browser://")
        || url.starts_with("chrome://")
        || url.is_empty()
    {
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
                    ui.label(
                        RichText::new(&host)
                            .size(13.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(2.0);
                    ui.label(RichText::new(status).size(11.0).color(
                        if url.starts_with("https://") {
                            p.accent
                        } else {
                            p.text_secondary
                        },
                    ));
                    if !host.is_empty() && host != "local" {
                        let origin = format!("https://{host}");
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Permissions")
                                .size(11.0)
                                .strong()
                                .color(p.text_secondary),
                        );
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
                                    RichText::new(perm_label).size(11.5).color(p.text_primary),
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
                                                    decision:
                                                        crate::config::PermissionDecision::Block,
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
                            if ui
                                .small_button(if site_blocking { "Disable" } else { "Enable" })
                                .clicked()
                            {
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

/// Renders the slim toggleable Bookmarks Bar showing top-level folders and pinned bookmarks
/// with cached favicons, anchored folder dropdowns, and right-click management menus.
pub fn show_bookmarks_bar(
    ui: &mut Ui,
    bookmarks: &[Bookmark],
    favicons: &mut FaviconCache,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let pinned: Vec<&Bookmark> = bookmarks.iter().filter(|b| b.pinned_to_bar).collect();

    // Collect unique top-level folders from bookmarks + empty folders created this session.
    let mut top_folders: Vec<String> = Vec::new();
    for bm in &pinned {
        if let Some(f) = bm
            .folder
            .as_deref()
            .and_then(crate::storage::normalize_folder_path)
        {
            let top = f.split('/').next().unwrap_or(&f).to_owned();
            if !top_folders.contains(&top) {
                top_folders.push(top);
            }
        }
    }
    for f in &anim.empty_bookmark_folders {
        if let Some(norm) = crate::storage::normalize_folder_path(f) {
            let top = norm.split('/').next().unwrap_or(&norm).to_owned();
            if !top_folders.contains(&top) {
                top_folders.push(top);
            }
        }
    }
    let root_bookmarks: Vec<&Bookmark> = pinned
        .iter()
        .copied()
        .filter(|b| {
            b.folder
                .as_deref()
                .and_then(crate::storage::normalize_folder_path)
                .is_none()
        })
        .collect();

    // Allocate full-width background click hitbox FIRST so folders & bookmarks sit on top
    // in egui's hit-test stack and never lose clicks to the empty-bar context menu!
    let full_bar_rect = Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(ui.available_width(), BOOKMARKS_BAR_HEIGHT),
    );
    let bg_resp = ui.interact(
        full_bar_rect,
        Id::unique("bookmarks_bar_bg_ctx"),
        Sense::click(),
    );

    let mut drop_folder: Option<String> = None;
    let mut drop_insert: Option<(usize, f32, f32, f32)> = None;
    let pointer_pos = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));

    let bar_resp = ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), BOOKMARKS_BAR_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if top_folders.is_empty() && root_bookmarks.is_empty() {
                ui.label(
                    RichText::new(
                        "No bookmarks pinned — click the Star icon or right-click to add a folder",
                    )
                    .size(11.0)
                    .color(p.text_discarded),
                );
                return;
            }

            // 1. Render top-level folder chips.
            for folder_name in &top_folders {
                let is_open = anim.open_bookmark_folder.as_deref().is_some_and(|open| {
                    open == folder_name || open.starts_with(&format!("{folder_name}/"))
                });
                let label_font = FontId::proportional(11.5);
                let measured = ui
                    .painter()
                    .layout_no_wrap(folder_name.clone(), label_font.clone(), p.text_secondary)
                    .size()
                    .x;
                let max_text_w = 120.0;
                let text_w = measured.min(max_text_w);
                let chip_w = (6.0 + 15.0 + 5.0 + text_w + 8.0).min(160.0);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(chip_w, 24.0), Sense::click_and_drag());
                if resp.drag_started() && anim.dragging_bookmark.is_none() {
                    anim.dragging_bookmark_folder = Some(folder_name.clone());
                }
                let is_folder_drop_target = anim
                    .dragging_bookmark_folder
                    .as_deref()
                    .is_some_and(|src| src != folder_name)
                    && pointer_pos.is_some_and(|pt| rect.contains(pt));
                if is_folder_drop_target && ui.input(|i| i.pointer.primary_released()) {
                    if let Some(from) = anim.dragging_bookmark_folder.take() {
                        actions.push(UiAction::ReorderBookmarkFolder {
                            from,
                            to: folder_name.clone(),
                        });
                    }
                }
                let is_drop_target = (anim.dragging_bookmark.is_some() || is_folder_drop_target)
                    && pointer_pos.is_some_and(|pt| rect.contains(pt));
                if is_drop_target && anim.dragging_bookmark.is_some() {
                    drop_folder = Some(folder_name.clone());
                }
                let hover_t = ui.ctx().animate_bool_with_time(
                    Id::unique(("bm_folder_hover", folder_name)),
                    resp.hovered() || is_open || is_drop_target,
                    0.08,
                );
                if hover_t > 0.01 || is_drop_target {
                    let bg = if is_open || is_drop_target {
                        p.surface_active
                    } else {
                        lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t)
                    };
                    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                    if is_drop_target {
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(1.2, p.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                let cy = rect.center().y.round();
                let icon_center = pos2((rect.left() + 6.0 + 7.5).round(), cy);
                let icon_col = if is_open || resp.hovered() || is_drop_target {
                    p.accent
                } else {
                    p.text_secondary
                };
                icons::paint_sized(ui.painter(), icon_center, IconKind::Folder, 14.0, icon_col);
                let text_col = if is_open || resp.hovered() {
                    p.text_primary
                } else {
                    p.text_secondary
                };
                let text_left = rect.left() + 6.0 + 15.0 + 5.0;
                let galley = ui
                    .painter()
                    .layout_no_wrap(folder_name.clone(), label_font, text_col);
                ui.painter()
                    .with_clip_rect(Rect::from_min_max(
                        pos2(text_left, rect.top()),
                        pos2(rect.right() - 6.0, rect.bottom()),
                    ))
                    .galley(
                        pos2(text_left.round(), (cy - galley.size().y * 0.5).round()),
                        galley,
                        text_col,
                    );
                if resp.secondary_clicked() {
                    if let Some(pos) = ui.ctx().pointer_latest_pos() {
                        anim.bookmark_folder_menu = Some((Some(folder_name.clone()), pos));
                    }
                } else if resp.middle_clicked() {
                    let prefix = format!("{folder_name}/");
                    for bm in bookmarks.iter().filter(|b| {
                        b.folder
                            .as_deref()
                            .is_some_and(|f| f == folder_name || f.starts_with(&prefix))
                    }) {
                        actions.push(UiAction::OpenBookmarkBackground(bm.url.clone()));
                    }
                } else if anim.dragging_bookmark.is_none()
                    && anim.dragging_bookmark_folder.is_none()
                    && resp
                        .on_hover_text(format!("Folder: {folder_name}"))
                        .clicked()
                {
                    if is_open {
                        anim.open_bookmark_folder = None;
                        anim.bookmark_folder_anchor = None;
                    } else {
                        anim.open_bookmark_folder = Some(folder_name.clone());
                        anim.bookmark_folder_anchor = Some(rect);
                    }
                }
            }

            // 2. Render top-level pinned bookmarks (click, middle/ctrl-click, right-click, drag-to-reorder/folder).
            for (bm_idx, bm) in root_bookmarks.iter().enumerate() {
                let host = extract_host(&bm.url).unwrap_or_default();
                let tex = favicons.get_or_fetch(ui.ctx(), &host, None);
                let is_icon_only = bm.icon_only || bm.title.trim().is_empty();
                let (rect, resp) = if is_icon_only {
                    ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click_and_drag())
                } else {
                    let label_font = FontId::proportional(11.5);
                    let measured = ui
                        .painter()
                        .layout_no_wrap(bm.title.clone(), label_font, p.text_secondary)
                        .size()
                        .x;
                    let text_w = measured.min(132.0);
                    let chip_w = (6.0 + 16.0 + 6.0 + text_w + 7.0).min(168.0);
                    ui.allocate_exact_size(Vec2::new(chip_w, 24.0), Sense::click_and_drag())
                };

                // Drag threshold (~5px) so normal clicks never get swallowed by tiny jitter.
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(start) = pointer_pos {
                        anim.dragging_bookmark_start = Some(start);
                    }
                }
                if resp.dragged_by(egui::PointerButton::Primary) {
                    if let (Some(start), Some(cur)) = (anim.dragging_bookmark_start, pointer_pos) {
                        if start.distance(cur) >= 5.0 {
                            anim.dragging_bookmark = Some(bm.url.clone());
                        }
                    }
                }

                if anim.dragging_bookmark.is_some() && drop_folder.is_none() {
                    if let Some(pt) = pointer_pos {
                        if pt.y >= full_bar_rect.top() - 4.0
                            && pt.y <= full_bar_rect.bottom() + 4.0
                            && pt.x >= rect.left() - 4.0
                            && pt.x <= rect.right() + 4.0
                        {
                            let (tidx, lx) = if pt.x < rect.center().x {
                                (bm_idx, rect.left() - 2.0)
                            } else {
                                (bm_idx + 1, rect.right() + 2.0)
                            };
                            drop_insert = Some((tidx, lx, rect.top() + 3.0, rect.bottom() - 3.0));
                        }
                    }
                }

                let is_being_dragged = anim.dragging_bookmark.as_deref() == Some(bm.url.as_str());
                let hover_t = ui.ctx().animate_bool_with_time(
                    Id::unique(("bm_bar_hover", &bm.url)),
                    resp.hovered() && !is_being_dragged,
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
                let icon_center = if is_icon_only {
                    pos2(rect.center().x.round(), cy)
                } else {
                    pos2((rect.left() + 6.0 + 8.0).round(), cy)
                };
                if let Some(t) = tex {
                    ui.painter().image(
                        t.id(),
                        Rect::from_center_size(icon_center, Vec2::splat(16.0)),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        if is_being_dragged {
                            Color32::from_white_alpha(140)
                        } else {
                            Color32::WHITE
                        },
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

                if !is_icon_only {
                    let label_font = FontId::proportional(11.5);
                    let text_left = rect.left() + 6.0 + 16.0 + 6.0;
                    let text_col = if resp.hovered() {
                        p.text_primary
                    } else {
                        p.text_secondary
                    };
                    let avail_text_w = (rect.right() - 7.0 - text_left).max(16.0);
                    let clip = Rect::from_min_max(
                        pos2(text_left, rect.top()),
                        pos2(rect.right() - 6.0, rect.bottom()),
                    );
                    let galley =
                        ui.painter()
                            .layout_no_wrap(bm.title.clone(), label_font, text_col);
                    let draw_w = galley.size().x.min(avail_text_w);
                    let _ = draw_w;
                    ui.painter().with_clip_rect(clip).galley(
                        pos2(text_left.round(), (cy - galley.size().y * 0.5).round()),
                        galley,
                        text_col,
                    );
                }

                if resp.secondary_clicked() {
                    if let Some(pos) = ui.ctx().pointer_latest_pos() {
                        anim.bookmark_context_menu = Some(BookmarkContextMenu {
                            url: bm.url.clone(),
                            screen_pos: pos,
                        });
                    }
                } else if !is_being_dragged
                    && (resp.middle_clicked()
                        || (resp.clicked()
                            && ui.input(|i| i.modifiers.ctrl || i.modifiers.command)))
                {
                    actions.push(UiAction::OpenBookmarkBackground(bm.url.clone()));
                } else if !is_being_dragged && anim.dragging_bookmark.is_none() {
                    let tip = if is_icon_only && !bm.title.trim().is_empty() {
                        format!("{}\n{}", bm.title, bm.url)
                    } else {
                        bm.url.clone()
                    };
                    if resp.on_hover_text(tip).clicked() {
                        actions.push(UiAction::NavigateUrl(bm.url.clone()));
                    }
                }
            }
        },
    );

    if let Some((_, lx, top, bottom)) = drop_insert {
        ui.painter().line_segment(
            [pos2(lx.round(), top), pos2(lx.round(), bottom)],
            Stroke::new(2.0, p.accent),
        );
    }

    if ui.input(|i| i.pointer.primary_released()) {
        if let Some(drag_url) = anim.dragging_bookmark.take() {
            let from_folder = anim.open_bookmark_folder.is_some();
            if let Some(folder_name) = drop_folder {
                actions.push(UiAction::MoveBookmarkToFolder {
                    url: drag_url,
                    folder: Some(folder_name),
                });
                if from_folder {
                    anim.open_bookmark_folder = None;
                }
            } else if let Some((target_idx, _, _, _)) = drop_insert {
                if from_folder {
                    actions.push(UiAction::MoveBookmarkToRootAt {
                        url: drag_url,
                        target_index: target_idx,
                    });
                } else {
                    actions.push(UiAction::ReorderBookmark {
                        url: drag_url,
                        target_index: target_idx,
                    });
                }
            } else if from_folder
                && pointer_pos.is_some_and(|pt| full_bar_rect.expand(4.0).contains(pt))
            {
                actions.push(UiAction::MoveBookmarkToRootAt {
                    url: drag_url,
                    target_index: root_bookmarks.len(),
                });
            }
        }
        anim.dragging_bookmark_start = None;
    }

    // Empty-space right-click context menu (registered first behind items).
    if bg_resp.secondary_clicked()
        && anim.bookmark_context_menu.is_none()
        && anim.bookmark_folder_menu.is_none()
    {
        if let Some(pos) = ui.ctx().pointer_latest_pos() {
            anim.bookmark_folder_menu = Some((None, pos));
        }
    }

    // Anchored floating folder dropdown with smooth ease-out-cubic slide + fade.
    let folder_anim_id = Id::unique("bm_folder_dropdown_anim");
    let now_t = ui.ctx().input(|i| i.time);
    let (prev_t, prev_time) = ui.ctx().data(|d| {
        d.get_temp::<(f32, f64)>(folder_anim_id)
            .unwrap_or((0.0, 0.0))
    });
    let dt = if prev_time > 0.0 {
        (now_t - prev_time).clamp(0.0, 0.05) as f32
    } else {
        0.016
    };
    let target = if anim.open_bookmark_folder.is_some() {
        1.0
    } else {
        0.0
    };
    let (open_t, still_anim) = crate::ui::step_anim_progress(prev_t, target, dt, 0.12);
    ui.ctx()
        .data_mut(|d| d.insert_temp(folder_anim_id, (open_t, now_t)));
    if still_anim {
        ui.ctx().request_repaint();
    }

    if let Some(open_path) = anim.open_bookmark_folder.clone() {
        show_bookmark_folder_dropdown(
            ui.ctx(),
            &open_path,
            anim.bookmark_folder_anchor
                .unwrap_or(bar_resp.response.rect),
            bookmarks,
            favicons,
            p,
            open_t,
            anim,
            actions,
        );
    }

    if let Some((target_folder, screen_pos)) = anim.bookmark_folder_menu.clone() {
        show_bookmark_folder_context_menu(ui.ctx(), target_folder, screen_pos, p, anim, actions);
    }

    if anim.bookmark_folder_dialog.is_some() {
        show_bookmark_folder_dialog(ui.ctx(), p, anim, actions);
    }
}

#[allow(clippy::too_many_arguments)]
fn show_bookmark_folder_dropdown(
    ctx: &egui::Context,
    folder_path: &str,
    anchor: Rect,
    bookmarks: &[Bookmark],
    favicons: &mut FaviconCache,
    p: &Palette,
    open_t: f32,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        anim.open_bookmark_folder = None;
        return;
    }

    let eased = crate::ui::ease_out_cubic(open_t);
    let slide_y = -4.0 * (1.0 - eased);
    let alpha_u8 = (eased * 255.0).round() as u8;
    let fade = |c: Color32| {
        Color32::from_rgba_unmultiplied(
            c.r(),
            c.g(),
            c.b(),
            ((c.a() as u32 * alpha_u8 as u32) / 255) as u8,
        )
    };

    let prefix = format!("{folder_path}/");
    let mut subfolders: Vec<String> = Vec::new();
    let mut items: Vec<&Bookmark> = Vec::new();
    for bm in bookmarks {
        if let Some(norm) = bm
            .folder
            .as_deref()
            .and_then(crate::storage::normalize_folder_path)
        {
            if norm == folder_path {
                items.push(bm);
            } else if let Some(rest) = norm.strip_prefix(&prefix) {
                let child = rest.split('/').next().unwrap_or(rest);
                let full_child = format!("{folder_path}/{child}");
                if !subfolders.contains(&full_child) {
                    subfolders.push(full_child);
                }
            }
        }
    }
    for ef in &anim.empty_bookmark_folders {
        if let Some(norm) = crate::storage::normalize_folder_path(ef) {
            if let Some(rest) = norm.strip_prefix(&prefix) {
                let child = rest.split('/').next().unwrap_or(rest);
                let full_child = format!("{folder_path}/{child}");
                if !subfolders.contains(&full_child) {
                    subfolders.push(full_child);
                }
            }
        }
    }

    let bounds = ctx.content_rect();
    let pos = pos2(
        anchor.left().clamp(
            bounds.left() + 8.0,
            (bounds.right() - 236.0).max(bounds.left() + 8.0),
        ),
        (anchor.bottom() + 4.0 + slide_y).round(),
    );

    let area_resp = Area::new(Id::unique("bookmark_folder_dropdown"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let shadow = egui::epaint::Shadow {
                offset: [0, 8],
                blur: 18,
                spread: 0,
                color: Color32::from_black_alpha((72.0 * eased).round() as u8),
            };
            Frame::new()
                .fill(fade(p.popover_bg))
                .stroke(Stroke::new(1.0, fade(p.border_contrast)))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .shadow(shadow)
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(220.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                    if let Some((parent, _)) = folder_path.rsplit_once('/') {
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(220.0, 28.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(CHROME_RADIUS),
                                fade(p.surface_hover),
                            );
                        }
                        icons::paint_sized(
                            ui.painter(),
                            pos2(r.left() + 12.0, r.center().y),
                            IconKind::ArrowLeft,
                            13.0,
                            fade(p.text_secondary),
                        );
                        ui.painter().text(
                            pos2(r.left() + 28.0, r.center().y),
                            Align2::LEFT_CENTER,
                            crate::storage::folder_display_name(parent),
                            FontId::proportional(12.0),
                            fade(p.text_secondary),
                        );
                        if resp.clicked() {
                            anim.open_bookmark_folder = Some(parent.to_owned());
                        }
                        ui.separator();
                    }

                    for sf in &subfolders {
                        let name = crate::storage::folder_display_name(sf);
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(220.0, 28.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(CHROME_RADIUS),
                                fade(p.surface_hover),
                            );
                        }
                        icons::paint_sized(
                            ui.painter(),
                            pos2(r.left() + 12.0, r.center().y),
                            IconKind::Folder,
                            14.0,
                            fade(p.accent),
                        );
                        ui.painter().text(
                            pos2(r.left() + 30.0, r.center().y),
                            Align2::LEFT_CENTER,
                            name,
                            FontId::proportional(12.0),
                            fade(p.text_primary),
                        );
                        if resp.clicked() {
                            anim.open_bookmark_folder = Some(sf.clone());
                        } else if resp.secondary_clicked() {
                            if let Some(pos) = ctx.pointer_latest_pos() {
                                anim.bookmark_folder_menu = Some((Some(sf.clone()), pos));
                            }
                        }
                    }

                    for bm in &items {
                        let host = extract_host(&bm.url).unwrap_or_default();
                        let tex = favicons.get_or_fetch(ctx, &host, None);
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(220.0, 28.0), Sense::click_and_drag());
                        let pt_now = ctx
                            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));
                        if resp.drag_started_by(egui::PointerButton::Primary) {
                            if let Some(start) = pt_now {
                                anim.dragging_bookmark_start = Some(start);
                            }
                        }
                        if resp.dragged_by(egui::PointerButton::Primary) {
                            if let (Some(start), Some(cur)) = (anim.dragging_bookmark_start, pt_now)
                            {
                                if start.distance(cur) >= 5.0 {
                                    anim.dragging_bookmark = Some(bm.url.clone());
                                }
                            }
                        }
                        let is_dragging_this =
                            anim.dragging_bookmark.as_deref() == Some(bm.url.as_str());
                        let ht = ctx.animate_bool_with_time(
                            Id::unique(("bm_fd_row", &bm.url)),
                            resp.hovered() && !is_dragging_this,
                            0.08,
                        );
                        if ht > 0.01 {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(CHROME_RADIUS),
                                fade(lerp_color(Color32::TRANSPARENT, p.surface_hover, ht)),
                            );
                        }
                        let ic = pos2(r.left() + 12.0, r.center().y);
                        if let Some(t) = tex {
                            ui.painter().image(
                                t.id(),
                                Rect::from_center_size(ic, Vec2::splat(15.0)),
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::from_white_alpha(if is_dragging_this {
                                    130
                                } else {
                                    alpha_u8
                                }),
                            );
                        } else {
                            icons::paint_sized(
                                ui.painter(),
                                ic,
                                IconKind::Globe,
                                13.5,
                                fade(p.text_secondary),
                            );
                        }
                        let title = if bm.title.trim().is_empty() {
                            bm.url.as_str()
                        } else {
                            bm.title.as_str()
                        };
                        let clip = Rect::from_min_max(
                            pos2(r.left() + 28.0, r.top()),
                            pos2(r.right() - 6.0, r.bottom()),
                        );
                        let galley = ui.painter().layout_no_wrap(
                            title.to_owned(),
                            FontId::proportional(12.0),
                            fade(if resp.hovered() {
                                p.text_primary
                            } else {
                                p.text_secondary
                            }),
                        );
                        ui.painter().with_clip_rect(clip).galley(
                            pos2(r.left() + 28.0, r.center().y - galley.size().y * 0.5),
                            galley,
                            fade(p.text_primary),
                        );
                        if resp.secondary_clicked() {
                            if let Some(pos) = ctx.pointer_latest_pos() {
                                anim.bookmark_context_menu = Some(BookmarkContextMenu {
                                    url: bm.url.clone(),
                                    screen_pos: pos,
                                });
                            }
                        } else if !is_dragging_this && anim.dragging_bookmark.is_none() {
                            if resp.middle_clicked()
                                || (resp.clicked()
                                    && ctx.input(|i| i.modifiers.ctrl || i.modifiers.command))
                            {
                                actions.push(UiAction::OpenBookmarkBackground(bm.url.clone()));
                                anim.open_bookmark_folder = None;
                            } else if resp.on_hover_text(&bm.url).clicked() {
                                actions.push(UiAction::NavigateUrl(bm.url.clone()));
                                anim.open_bookmark_folder = None;
                            }
                        }
                    }

                    if subfolders.is_empty() && items.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Empty folder")
                                .size(11.5)
                                .color(fade(p.text_discarded)),
                        );
                        ui.add_space(4.0);
                    }
                });
        });

    let guard_id = Id::unique("guard_bm_folder_dropdown");
    if anim.dragging_bookmark.is_none()
        && crate::ui::should_dismiss_outside_click(
            ctx,
            guard_id,
            true,
            area_resp.response.rect,
            Some(anchor),
        )
    {
        anim.open_bookmark_folder = None;
    }
}

fn show_bookmark_folder_context_menu(
    ctx: &egui::Context,
    target_folder: Option<String>,
    screen_pos: egui::Pos2,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        anim.bookmark_folder_menu = None;
        return;
    }
    let pos = crate::ui::clamp_popup_pos(screen_pos, Vec2::new(196.0, 140.0), ctx.content_rect());
    let area_resp = Area::new(Id::unique("bm_folder_ctx_menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(188.0);
                    let mut btn = |label: &str| -> bool {
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(188.0, 28.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(CHROME_RADIUS),
                                p.surface_hover,
                            );
                        }
                        ui.painter().text(
                            pos2(r.left() + 10.0, r.center().y),
                            Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(12.0),
                            p.text_primary,
                        );
                        resp.clicked()
                    };
                    if let Some(ref folder) = target_folder {
                        if btn("Open All in New Tabs") {
                            actions.push(UiAction::OpenFolderInNewTabs(folder.clone()));
                            anim.bookmark_folder_menu = None;
                        }
                        if btn("New Subfolder...") {
                            anim.bookmark_folder_dialog =
                                Some((Some(folder.clone()), String::new(), false));
                            anim.bookmark_folder_menu = None;
                        }
                        if btn("Add Current Page Here") {
                            actions.push(UiAction::AddBookmarkToFolder {
                                title: String::new(),
                                url: String::new(),
                                folder: Some(folder.clone()),
                            });
                            anim.bookmark_folder_menu = None;
                        }
                        if btn("Rename...") {
                            let cur_name = crate::storage::folder_display_name(folder).to_owned();
                            anim.bookmark_folder_dialog =
                                Some((Some(folder.clone()), cur_name, true));
                            anim.bookmark_folder_menu = None;
                        }
                        if btn("Delete") {
                            actions.push(UiAction::DeleteBookmarkFolder(folder.clone()));
                            anim.bookmark_folder_menu = None;
                        }
                    } else {
                        if btn("Add Current Page") {
                            actions.push(UiAction::AddBookmarkToFolder {
                                title: String::new(),
                                url: String::new(),
                                folder: None,
                            });
                            anim.bookmark_folder_menu = None;
                        }
                        if btn("New Folder...") {
                            anim.bookmark_folder_dialog = Some((None, String::new(), false));
                            anim.bookmark_folder_menu = None;
                        }
                        if btn("Toggle Bookmarks Bar") {
                            actions.push(UiAction::ToggleBookmarksBar);
                            anim.bookmark_folder_menu = None;
                        }
                    }
                });
        });

    let guard_id = Id::unique("guard_bm_folder_ctx_menu");
    if crate::ui::should_dismiss_outside_click(ctx, guard_id, true, area_resp.response.rect, None) {
        anim.bookmark_folder_menu = None;
    }
}

fn show_bookmark_folder_dialog(
    ctx: &egui::Context,
    p: &Palette,
    anim: &mut SidebarAnimState,
    actions: &mut Vec<UiAction>,
) {
    let Some((target, mut draft, is_rename)) = anim.bookmark_folder_dialog.clone() else {
        return;
    };
    let mut close = false;
    let heading = if is_rename {
        "Rename Folder"
    } else {
        "New Bookmark Folder"
    };
    Area::new(Id::unique("bm_folder_dialog"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(260.0);
                    ui.label(
                        RichText::new(heading)
                            .strong()
                            .size(13.0)
                            .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    let resp = ui.add(
                        TextEdit::singleline(&mut draft)
                            .hint_text("Folder name")
                            .desired_width(250.0),
                    );
                    resp.request_focus();
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let enter = ui.input(|i| i.key_pressed(Key::Enter));
                        if ui
                            .button(if is_rename { "Rename" } else { "Create" })
                            .clicked()
                            || enter
                        {
                            let clean = draft.trim();
                            if !clean.is_empty() {
                                if is_rename {
                                    if let Some(old_path) = &target {
                                        actions.push(UiAction::RenameBookmarkFolder {
                                            old_path: old_path.clone(),
                                            new_name: clean.to_owned(),
                                        });
                                    }
                                } else {
                                    let full = match &target {
                                        Some(parent) => format!("{parent}/{clean}"),
                                        None => clean.to_owned(),
                                    };
                                    actions.push(UiAction::CreateBookmarkFolder { path: full });
                                }
                            }
                            close = true;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            close = true;
                        }
                    });
                });
        });

    if close {
        anim.bookmark_folder_dialog = None;
    } else {
        anim.bookmark_folder_dialog = Some((target, draft, is_rename));
    }
}

#[allow(clippy::too_many_arguments)]
fn show_shields_popover(
    ctx: &egui::Context,
    anchor: Rect,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    p: &Palette,
    open_t: f32,
    open: &mut bool,
    actions: &mut Vec<UiAction>,
) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        *open = false;
        return;
    }

    let active_tab = state.active_tab_id().and_then(|id| state.tab(id));
    let url = active_tab.map_or("", |t| t.url.as_str());
    let host = extract_host(url).unwrap_or_default();
    let blocked_count = active_tab.map_or(0, |t| t.blocked_count);
    let mut shields = if host.is_empty() {
        crate::config::SiteShields::default()
    } else {
        config.shields_for_host(&host)
    };
    let effective_up = adblock.is_enabled() && shields.enabled;

    let eased = crate::ui::ease_out_cubic(open_t);
    let slide_y = -4.0 * (1.0 - eased);
    let alpha_u8 = (eased * 255.0).round() as u8;
    let fade = |c: Color32| {
        Color32::from_rgba_unmultiplied(
            c.r(),
            c.g(),
            c.b(),
            ((c.a() as u32 * alpha_u8 as u32) / 255) as u8,
        )
    };

    let width = 300.0;
    let bounds = ctx.content_rect();
    let pos = pos2(
        (anchor.right() - width).clamp(
            bounds.left() + 8.0,
            (bounds.right() - width - 8.0).max(bounds.left() + 8.0),
        ),
        (anchor.bottom() + 6.0 + slide_y).round(),
    );

    let area_resp = Area::new(Id::unique("site_shields_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let shadow = egui::epaint::Shadow {
                offset: [0, 8],
                blur: 20,
                spread: 0,
                color: Color32::from_black_alpha((80.0 * eased).round() as u8),
            };
            Frame::new()
                .fill(fade(p.popover_bg))
                .stroke(Stroke::new(1.0, fade(p.border_contrast)))
                .corner_radius(CornerRadius::same(MODAL_RADIUS.max(10)))
                .shadow(shadow)
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(width - 32.0);
                    ui.spacing_mut().item_spacing.y = 10.0;

                    let draw_hairline = |ui: &mut Ui| {
                        let (dr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [pos2(dr.left(), dr.center().y), pos2(dr.right(), dr.center().y)],
                            Stroke::new(1.0, fade(p.border)),
                        );
                    };

                    let draw_pill_toggle = |ui: &mut Ui, on: bool, id_salt: &str| -> bool {
                        let (tr, resp) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::click());
                        let t = ui.ctx().animate_bool_with_time(
                            Id::unique(("shields_sw", id_salt)),
                            on,
                            0.10,
                        );
                        let track_bg = lerp_color(p.surface_elevated, p.accent, t);
                        let track_stroke = if on {
                            Stroke::NONE
                        } else {
                            Stroke::new(1.0, fade(p.border_contrast))
                        };
                        ui.painter().rect(
                            tr,
                            CornerRadius::same(9),
                            fade(track_bg),
                            track_stroke,
                            egui::StrokeKind::Inside,
                        );
                        let thumb_x = tr.left() + 9.0 + t * (tr.width() - 18.0);
                        let thumb_col = if on { Color32::WHITE } else { p.text_secondary };
                        ui.painter().circle_filled(
                            pos2(thumb_x, tr.center().y),
                            6.5,
                            fade(thumb_col),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        resp.clicked()
                    };

                    // Header: Shield icon + host + subtitle + pill toggle switch
                    ui.horizontal(|ui| {
                        let ic_col = fade(if effective_up { p.accent } else { p.text_discarded });
                        let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        icons::paint_sized(
                            ui.painter(),
                            ic_r.center(),
                            if effective_up { IconKind::Shield } else { IconKind::ShieldOff },
                            18.0,
                            ic_col,
                        );
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(
                                RichText::new(if host.is_empty() { "Internal page" } else { &host })
                                    .strong()
                                    .size(13.5)
                                    .color(fade(p.text_primary)),
                            );
                            ui.label(
                                RichText::new(if effective_up {
                                    "Shields are UP for this site"
                                } else {
                                    "Shields are DOWN for this site"
                                })
                                .size(11.0)
                                .color(fade(p.text_secondary)),
                            );
                        });
                        if !host.is_empty() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if draw_pill_toggle(ui, shields.enabled, "main") {
                                    shields.enabled = !shields.enabled;
                                    actions.push(UiAction::UpdateSiteShields {
                                        host: host.clone(),
                                        shields: shields.clone(),
                                        reload: true,
                                    });
                                }
                            });
                        }
                    });

                    draw_hairline(ui);

                    // Counter row
                    Frame::new()
                        .fill(fade(p.surface_elevated))
                        .stroke(Stroke::new(1.0, fade(p.border)))
                        .corner_radius(CornerRadius::same(CHROME_RADIUS.max(6)))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(blocked_count.to_string())
                                        .strong()
                                        .size(17.0)
                                        .color(fade(if effective_up { p.text_primary } else { p.text_discarded })),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("trackers, ads, and more blocked")
                                        .size(11.5)
                                        .color(fade(p.text_secondary)),
                                );
                            });
                        });

                    draw_hairline(ui);

                    // Collapsible Advanced Controls
                    let arrow = if config.shields_advanced_expanded { "v" } else { ">" };
                    let adv_btn = egui::Button::new(
                        RichText::new(format!("{arrow}  Advanced controls"))
                            .size(11.5)
                            .color(fade(p.text_secondary)),
                    )
                    .frame(false);
                    if ui.add(adv_btn).clicked() {
                        actions.push(UiAction::ToggleShieldsAdvanced);
                    }

                    if config.shields_advanced_expanded && !host.is_empty() {
                        // 1. Segmented control inside a subtle sunken track
                        ui.label(
                            RichText::new("Trackers & ads")
                                .size(11.0)
                                .color(fade(p.text_secondary)),
                        );
                        Frame::new()
                            .fill(fade(p.surface_elevated))
                            .stroke(Stroke::new(1.0, fade(p.border)))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::same(2))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    let seg_w = (ui.available_width() - 4.0) / 3.0;
                                    for mode in [
                                        crate::config::TrackerBlockMode::Standard,
                                        crate::config::TrackerBlockMode::Aggressive,
                                        crate::config::TrackerBlockMode::Allow,
                                    ] {
                                        let selected = shields.trackers_mode == mode;
                                        let (sr, sresp) = ui.allocate_exact_size(Vec2::new(seg_w, 22.0), Sense::click());
                                        if selected {
                                            ui.painter().rect(
                                                sr,
                                                CornerRadius::same(5),
                                                fade(p.surface_active),
                                                Stroke::new(1.0, fade(p.border_contrast)),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else if sresp.hovered() {
                                            ui.painter().rect_filled(
                                                sr,
                                                CornerRadius::same(5),
                                                fade(p.surface_hover),
                                            );
                                        }
                                        let txt_col = if selected {
                                            p.text_primary
                                        } else if sresp.hovered() {
                                            p.text_primary
                                        } else {
                                            p.text_secondary
                                        };
                                        ui.painter().text(
                                            sr.center(),
                                            Align2::CENTER_CENTER,
                                            mode.label(),
                                            FontId::proportional(11.0),
                                            fade(txt_col),
                                        );
                                        if sresp.clicked() && !selected {
                                            shields.trackers_mode = mode;
                                            actions.push(UiAction::UpdateSiteShields {
                                                host: host.clone(),
                                                shields: shields.clone(),
                                                reload: true,
                                            });
                                        }
                                    }
                                });
                            });

                        let mut toggle_row = |label: &str, val: bool, tip: &str, id_salt: &str| -> bool {
                            let mut clicked = false;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(label)
                                        .size(11.5)
                                        .color(fade(p.text_primary)),
                                )
                                .on_hover_text(tip);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if draw_pill_toggle(ui, val, id_salt) {
                                        clicked = true;
                                    }
                                });
                            });
                            clicked
                        };

                        if toggle_row(
                            "Block scripts",
                            shields.block_scripts,
                            "Blocks JavaScript files for this site and reloads",
                            "scripts",
                        ) {
                            shields.block_scripts = !shields.block_scripts;
                            actions.push(UiAction::UpdateSiteShields {
                                host: host.clone(),
                                shields: shields.clone(),
                                reload: true,
                            });
                        }

                        if toggle_row(
                            "Block fingerprinting",
                            shields.block_fingerprinting,
                            "Request-level telemetry/fingerprint blocking (Blink canvas noise is not exposed in CEF 158)",
                            "fp",
                        ) {
                            shields.block_fingerprinting = !shields.block_fingerprinting;
                            actions.push(UiAction::UpdateSiteShields {
                                host: host.clone(),
                                shields: shields.clone(),
                                reload: true,
                            });
                        }

                        if toggle_row(
                            "Block third-party cookies",
                            shields.block_third_party_cookies,
                            "Strips Cookie headers on cross-site subresource requests",
                            "3pc",
                        ) {
                            shields.block_third_party_cookies = !shields.block_third_party_cookies;
                            actions.push(UiAction::UpdateSiteShields {
                                host: host.clone(),
                                shields: shields.clone(),
                                reload: true,
                            });
                        }

                        if toggle_row(
                            "Forget me when I close this site",
                            shields.forget_on_close,
                            "Deletes this site's cookies when its last tab closes",
                            "forget",
                        ) {
                            shields.forget_on_close = !shields.forget_on_close;
                            actions.push(UiAction::UpdateSiteShields {
                                host: host.clone(),
                                shields: shields.clone(),
                                reload: false,
                            });
                        }
                    }

                    draw_hairline(ui);

                    // Footer secondary pill buttons
                    ui.horizontal(|ui| {
                        let pill_w = (ui.available_width() - 8.0) * 0.5;
                        for label in ["Filter lists", "Global settings"] {
                            let btn = egui::Button::new(
                                RichText::new(label).size(11.5).color(fade(p.text_secondary)),
                            )
                            .fill(fade(p.surface_elevated))
                            .stroke(Stroke::new(1.0, fade(p.border)))
                            .corner_radius(CornerRadius::same(14))
                            .min_size(Vec2::new(pill_w, 28.0));
                            if ui.add(btn).clicked() {
                                actions.push(UiAction::OpenInternal {
                                    url: "browser://settings",
                                    title: "Settings",
                                });
                                *open = false;
                            }
                        }
                    });
                });
        });

    let guard_id = Id::unique("guard_site_shields_popover");
    if crate::ui::should_dismiss_outside_click(
        ctx,
        guard_id,
        true,
        area_resp.response.rect,
        Some(anchor),
    ) {
        *open = false;
    }
}
