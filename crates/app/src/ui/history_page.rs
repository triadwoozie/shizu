//! Native `browser://history` internal page extracted from `internal_pages.rs`.

use egui::{
    pos2, Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use crate::storage::{format_history_date_header, format_time_12h, HistoryEntry};
use crate::theme::Palette;
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::{pill_btn, InternalPageState};
use crate::ui::UiAction;

pub(crate) fn show_history_page(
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


