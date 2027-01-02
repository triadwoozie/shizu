//! Chrome-only image sticker overlays with interactive move/resize Edit Mode.
//! Stickers are clipped strictly outside the webview `viewport_rect` so they can
//! never cover or bleed onto webpages.

use egui::{
    pos2, Align2, Area, Button, Color32, CornerRadius, FontId, Frame, Id, Margin, Order, Rect,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, Vec2,
};

use crate::config::{ChromeSticker, UiConfig};
use crate::theme::{Palette, MODAL_RADIUS};
use crate::ui::UiAction;

/// Temp flag ID controlling sticker drag/resize edit mode.
pub fn edit_mode_id() -> Id {
    Id::unique("shizu_stickers_edit_mode")
}

/// Returns whether sticker edit mode is currently active.
#[must_use]
pub fn is_editing(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(edit_mode_id()).unwrap_or(false))
}

fn load_sticker_texture(ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
    let key = Id::unique(("sticker_tex", path));
    if let Some(tex) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        return Some(tex);
    }
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let tex = ctx.load_texture(
        format!("sticker_{path}"),
        color_img,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    Some(tex)
}

/// Paints all chrome stickers onto `LayerId::background()`, clipped strictly outside
/// `viewport_rect` so they sit above the window gradient and BEHIND every button, URL bar,
/// tab, and webpage. Must be called right after painting the gradient backdrop and before
/// `show_topbar` / `show_sidebar` / `show_viewport`.
pub fn paint_stickers_backdrop(ctx: &egui::Context, config: &UiConfig, viewport_rect: Rect) {
    if config.stickers.is_empty() {
        return;
    }

    let bounds = ctx.content_rect();
    if bounds.width() < 10.0 || bounds.height() < 10.0 {
        return;
    }

    // Split the window into 4 non-overlapping chrome strips strictly OUTSIDE viewport_rect
    // so stickers can mathematically never enter the webpage area.
    let chrome_clips = [
        // Top chrome strip
        Rect::from_min_max(
            bounds.min,
            pos2(bounds.right(), viewport_rect.top().max(bounds.top())),
        ),
        // Bottom chrome strip
        Rect::from_min_max(
            pos2(bounds.left(), viewport_rect.bottom().min(bounds.bottom())),
            bounds.max,
        ),
        // Left chrome strip
        Rect::from_min_max(
            pos2(bounds.left(), viewport_rect.top().max(bounds.top())),
            pos2(
                viewport_rect.left().max(bounds.left()),
                viewport_rect.bottom().min(bounds.bottom()),
            ),
        ),
        // Right chrome strip
        Rect::from_min_max(
            pos2(
                viewport_rect.right().min(bounds.right()),
                viewport_rect.top().max(bounds.top()),
            ),
            pos2(bounds.right(), viewport_rect.bottom().min(bounds.bottom())),
        ),
    ];

    let painter = ctx.layer_painter(egui::LayerId::background());
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

    for (idx, sticker) in config.stickers.iter().enumerate() {
        let Some(tex) = load_sticker_texture(ctx, &sticker.path) else {
            continue;
        };
        let [tw, th] = tex.resolution();
        if tw == 0 || th == 0 {
            continue;
        }
        let base_w = (sticker.width_px as f32).clamp(24.0, 4096.0);
        // Scale stickers proportionally relative to the window width where they were placed
        // so resizing/tiling the window keeps their visual proportions and prevents overlap.
        let ref_w_id = Id::unique(("sticker_ref_win_w", idx, &sticker.path));
        let ref_w = ctx
            .data(|d| d.get_temp::<f32>(ref_w_id))
            .unwrap_or_else(|| {
                ctx.data_mut(|d| d.insert_temp(ref_w_id, bounds.width()));
                bounds.width()
            });
        let win_scale = (bounds.width() / ref_w.max(1.0)).clamp(0.35, 2.5);
        let draw_w = (base_w * win_scale).clamp(24.0, 4096.0);
        let draw_h = draw_w * (th as f32 / tw as f32);
        let center = sticker_center(ctx, idx, sticker, bounds);
        let img_rect = Rect::from_center_size(center, Vec2::new(draw_w, draw_h));
        let alpha = ((sticker.opacity_pct.clamp(10, 100) as f32 / 100.0) * 255.0).round() as u8;
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

        for clip in chrome_clips {
            if clip.width() > 0.5 && clip.height() > 0.5 && clip.intersects(img_rect) {
                painter
                    .with_clip_rect(clip)
                    .image(tex.id(), img_rect, uv, tint);
            }
        }
    }
}

/// Shows interactive move/resize handles and the floating `Done` pill while Edit Mode is active.
pub fn show_stickers_edit_overlay(
    ctx: &egui::Context,
    config: &UiConfig,
    p: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if !is_editing(ctx) || config.stickers.is_empty() {
        return;
    }
    let bounds = ctx.content_rect();
    if bounds.width() < 10.0 || bounds.height() < 10.0 {
        return;
    }

    // Interactive bounding boxes + drag-to-move + bottom-right resize handles (Foreground order).
    let mut dirty_save = false;
    for (idx, sticker) in config.stickers.iter().enumerate() {
        let Some(tex) = load_sticker_texture(ctx, &sticker.path) else {
            continue;
        };
        let [tw, th] = tex.resolution();
        if tw == 0 || th == 0 {
            continue;
        }
        let base_w = (sticker.width_px as f32).clamp(24.0, 4096.0);
        // Scale stickers proportionally relative to the window width where they were placed
        // so resizing/tiling the window keeps their visual proportions and prevents overlap.
        let ref_w_id = Id::unique(("sticker_ref_win_w", idx, &sticker.path));
        let ref_w = ctx
            .data(|d| d.get_temp::<f32>(ref_w_id))
            .unwrap_or_else(|| {
                ctx.data_mut(|d| d.insert_temp(ref_w_id, bounds.width()));
                bounds.width()
            });
        let win_scale = (bounds.width() / ref_w.max(1.0)).clamp(0.35, 2.5);
        let draw_w = (base_w * win_scale).clamp(24.0, 4096.0);
        let draw_h = draw_w * (th as f32 / tw as f32);
        let center = sticker_center(ctx, idx, sticker, bounds);
        let img_rect = Rect::from_center_size(center, Vec2::new(draw_w, draw_h));

        Area::new(Id::unique(("sticker_edit_box", idx)))
            .order(Order::Foreground)
            .fixed_pos(img_rect.min)
            .show(ctx, |ui| {
                let aspect = th as f32 / tw as f32;
                let (box_rect, _) = ui.allocate_exact_size(img_rect.size(), Sense::hover());

                // Register the bottom-right resize knob FIRST with a generous hit target so
                // egui routes corner drags to resize instead of move.
                let handle_rect =
                    Rect::from_center_size(box_rect.right_bottom(), Vec2::splat(22.0));
                let resize_resp = ui.interact(
                    handle_rect,
                    Id::unique(("sticker_resize", idx)),
                    Sense::click_and_drag(),
                );
                let move_resp =
                    ui.interact(box_rect, Id::unique(("sticker_move", idx)), Sense::drag());

                let stroke_col =
                    if move_resp.dragged() || resize_resp.dragged() || move_resp.hovered() {
                        p.accent
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 190)
                    };
                ui.painter().rect_stroke(
                    box_rect,
                    CornerRadius::same(4),
                    Stroke::new(1.5, stroke_col),
                    StrokeKind::Inside,
                );
                // Bottom-right resize knob
                ui.painter().rect_filled(
                    Rect::from_center_size(handle_rect.center(), Vec2::splat(11.0)),
                    CornerRadius::same(3),
                    p.accent,
                );
                ui.painter().rect_stroke(
                    Rect::from_center_size(handle_rect.center(), Vec2::splat(11.0)),
                    CornerRadius::same(3),
                    Stroke::new(1.0, Color32::WHITE),
                    StrokeKind::Inside,
                );

                if resize_resp.hovered() || resize_resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                } else if move_resp.hovered() || move_resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
                }

                let resize_anchor_id = Id::unique(("sticker_resize_anchor", idx));
                let mut next = sticker.clone();
                if move_resp.hovered() || resize_resp.hovered() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll.abs() > 0.1 {
                        let new_w = (draw_w + scroll * 3.0).clamp(24.0, 4096.0);
                        let new_h = new_w * aspect;
                        let anchor = ui
                            .ctx()
                            .data(|d| d.get_temp::<egui::Pos2>(resize_anchor_id))
                            .unwrap_or(img_rect.min);
                        next.width_px = new_w.round() as u16;
                        write_sticker_center(
                            &mut next,
                            pos2(anchor.x + new_w * 0.5, anchor.y + new_h * 0.5),
                            bounds,
                        );
                        actions.push(UiAction::UpdateSticker {
                            index: idx,
                            sticker: next.clone(),
                            persist: false,
                        });
                    }
                }
                if resize_resp.drag_started() {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(resize_anchor_id, img_rect.min));
                }
                if resize_resp.dragged() {
                    let anchor = ui
                        .ctx()
                        .data(|d| d.get_temp::<egui::Pos2>(resize_anchor_id))
                        .unwrap_or(img_rect.min);
                    let d = resize_resp.drag_delta();
                    let delta = if d.x.abs() >= d.y.abs() {
                        d.x
                    } else {
                        d.y / aspect.max(0.1)
                    };
                    let new_w = (draw_w + delta).clamp(24.0, 4096.0);
                    let new_h = new_w * aspect;
                    next.width_px = new_w.round() as u16;
                    write_sticker_center(
                        &mut next,
                        pos2(anchor.x + new_w * 0.5, anchor.y + new_h * 0.5),
                        bounds,
                    );
                    actions.push(UiAction::UpdateSticker {
                        index: idx,
                        sticker: next,
                        persist: false,
                    });
                } else if move_resp.dragged() {
                    ui.ctx()
                        .data_mut(|d| d.remove::<egui::Pos2>(resize_anchor_id));
                    let d = move_resp.drag_delta();
                    let ncx = (center.x + d.x).clamp(bounds.left(), bounds.right());
                    let ncy = (center.y + d.y).clamp(bounds.top(), bounds.bottom());
                    write_sticker_center(&mut next, pos2(ncx, ncy), bounds);
                    actions.push(UiAction::UpdateSticker {
                        index: idx,
                        sticker: next,
                        persist: false,
                    });
                } else if move_resp.drag_stopped() || resize_resp.drag_stopped() {
                    ui.ctx()
                        .data_mut(|d| d.remove::<egui::Pos2>(resize_anchor_id));
                    dirty_save = true;
                }
            });
    }

    if dirty_save {
        actions.push(UiAction::PersistSettings);
    }

    // Floating "Editing stickers — Done" pill at top-center
    Area::new(Id::unique("stickers_edit_banner"))
        .order(Order::Tooltip)
        .fixed_pos(pos2(bounds.center().x, bounds.top() + 56.0))
        .pivot(Align2::CENTER_TOP)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.accent))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::symmetric(12, 6))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_black_alpha(120),
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.label(
                            RichText::new("Drag stickers to move · corner to resize")
                                .font(FontId::proportional(12.0))
                                .color(p.text_primary),
                        );
                        if ui
                            .add(
                                Button::new(RichText::new("Done").size(12.0).color(Color32::WHITE))
                                    .fill(p.accent)
                                    .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            ctx.data_mut(|d| d.insert_temp(edit_mode_id(), false));
                            actions.push(UiAction::PersistSettings);
                        }
                    });
                });
        });
}

fn sticker_center(
    ctx: &egui::Context,
    idx: usize,
    sticker: &ChromeSticker,
    bounds: Rect,
) -> egui::Pos2 {
    if let (Some(ox), Some(oy)) = (sticker.x_offset_px, sticker.y_offset_px) {
        let cx = if sticker.right_anchored {
            bounds.right() - ox as f32
        } else {
            bounds.left() + ox as f32
        };
        return pos2(cx, bounds.top() + oy as f32);
    }

    // Legacy stickers saved before pixel offsets existed: lock them to their initial
    // pixel offset from the nearest horizontal edge and top edge on first draw so they
    // never drift when the window is resized or tiled.
    let cache_id = Id::unique((
        "sticker_legacy_anchor",
        idx,
        &sticker.path,
        sticker.x_milli,
        sticker.y_milli,
    ));
    let (right_anchored, ox, oy) = ctx
        .data(|d| d.get_temp::<(bool, f32, f32)>(cache_id))
        .unwrap_or_else(|| {
            let init_cx = bounds.left() + bounds.width() * (sticker.x_milli as f32 / 1000.0);
            let init_cy = bounds.top() + bounds.height() * (sticker.y_milli as f32 / 1000.0);
            let right = sticker.x_milli >= 500;
            let off_x = if right {
                bounds.right() - init_cx
            } else {
                init_cx - bounds.left()
            };
            let off_y = init_cy - bounds.top();
            ctx.data_mut(|d| d.insert_temp(cache_id, (right, off_x, off_y)));
            (right, off_x, off_y)
        });
    let cx = if right_anchored {
        bounds.right() - ox
    } else {
        bounds.left() + ox
    };
    pos2(cx, bounds.top() + oy)
}

fn write_sticker_center(next: &mut ChromeSticker, center: egui::Pos2, bounds: Rect) {
    let right = center.x >= bounds.center().x;
    next.right_anchored = right;
    next.x_offset_px = Some(
        (if right {
            bounds.right() - center.x
        } else {
            center.x - bounds.left()
        })
        .round() as i32,
    );
    next.y_offset_px = Some((center.y - bounds.top()).round() as i32);
    next.x_milli = (((center.x - bounds.left()) / bounds.width().max(1.0)) * 1000.0)
        .clamp(0.0, 1000.0)
        .round() as u16;
    next.y_milli = (((center.y - bounds.top()) / bounds.height().max(1.0)) * 1000.0)
        .clamp(0.0, 1000.0)
        .round() as u16;
}

/// Convenience helper for building a newly added sticker positioned in the top-right chrome.
pub fn new_default_sticker(path: String) -> ChromeSticker {
    ChromeSticker {
        path,
        x_milli: 900,
        y_milli: 40,
        width_px: 220,
        opacity_pct: 90,
        right_anchored: true,
        x_offset_px: Some(130),
        y_offset_px: Some(36),
    }
}
