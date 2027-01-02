//! Sharp-cornered main webview viewport (`0px` corner radius, `0px` outer padding)
//! plus native `browser://*` / `chrome://*` internal pages.

use adblock_engine::AdblockEngine;
use core::{BrowserState, TabLifecycle};
use egui::{
    pos2, Align2, Area, Button, CentralPanel, Color32, CornerRadius, CursorIcon, Frame, Id, Key,
    Margin, Order, Rect, RichText, Sense, Stroke, TextEdit, TextureId, Ui, Vec2,
};

use crate::config::UiConfig;
use crate::retro_audio::RetroAudio;
use crate::storage::{Bookmark, DownloadEntry, HistoryEntry};
use crate::theme::{Palette, CHROME_RADIUS, MODAL_RADIUS, SPACING_ITEM, VIEWPORT_CARD_RADIUS};
use crate::ui::internal_pages::{parse_internal_url, show_internal_page, InternalPageState};
use crate::ui::invaders::InvadersGame;
use crate::ui::{
    AuthPromptPopup, CertErrorPopup, ContextMenuPopup, FindBarState, JsDialogPopup,
    PermissionPromptPopup, SidebarAnimState, UiAction,
};

/// Renders the main viewport area (native internal page, opaque CEF webview, or New Tab standby)
/// and returns its `Rect` in logical points.
#[allow(clippy::too_many_arguments)]
pub fn show_viewport(
    ui: &mut Ui,
    state: &BrowserState,
    config: &UiConfig,
    adblock: &AdblockEngine,
    cef_texture: Option<(TextureId, u32, u32)>,
    secondary_cef_texture: Option<(TextureId, u32, u32)>,
    webview_cursor: CursorIcon,
    is_fullscreen: bool,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    downloads: &[DownloadEntry],
    credentials: &[crate::storage::SavedCredential],
    page_state: &mut InternalPageState,
    anim: &mut SidebarAnimState,
    invaders: &mut InvadersGame,
    audio: &mut RetroAudio,
    find_bar: &mut FindBarState,
    context_menu: &mut Option<ContextMenuPopup>,
    actions: &mut Vec<UiAction>,
) -> Rect {
    let p = Palette::for_ctx(ui.ctx(), config);

    let active_tab = state.active_tab_id().and_then(|id| state.tab(id));
    let internal_page = active_tab.and_then(|t| parse_internal_url(&t.url));
    let active_has_error = active_tab.is_some_and(|t| anim.page_errors.contains_key(&t.id));
    let has_opaque_page = internal_page.is_none()
        && !active_has_error
        && cef_texture.is_some()
        && active_tab.is_some_and(|t| !t.url.is_empty() && !t.is_discarded());

    let metrics = crate::theme::LayoutMetrics::for_density(config.ui_density);
    let card_inset = if is_fullscreen {
        0
    } else {
        metrics.viewport_card_inset
    };
    let card_radius = if is_fullscreen {
        CornerRadius::ZERO
    } else {
        CornerRadius::same(VIEWPORT_CARD_RADIUS)
    };

    let frame = if has_opaque_page {
        Frame::new()
            .fill(Color32::TRANSPARENT)
            .inner_margin(Margin::same(card_inset))
            .outer_margin(Margin::ZERO)
            .stroke(Stroke::NONE)
    } else {
        Frame::new()
            .fill(Color32::TRANSPARENT)
            .inner_margin(Margin::same(card_inset))
            .outer_margin(Margin::ZERO)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::ZERO)
    };

    let mut inner_viewport_rect: Option<Rect> = None;
    let resp = CentralPanel::default().frame(frame).show(ui, |ui| {
        inner_viewport_rect = Some(ui.max_rect());
        if !has_opaque_page && !is_fullscreen {
            let card_rect = ui.max_rect();
            let scrim = if p.is_dark {
                let alpha = if internal_page.is_some() { 76 } else { 32 };
                Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, alpha)
            } else if internal_page.is_some() {
                Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 14)
            } else {
                p.viewport_bg
            };
            let is_horiz = config.tab_layout == crate::config::TabLayout::HorizontalTopBar;
            ui.painter().rect_filled(card_rect, card_radius, scrim);
            let border_stroke = Stroke::new(1.0, p.border);
            if is_horiz {
                let p_in = 0.5;
                ui.painter().line_segment(
                    [
                        pos2(card_rect.left() + p_in, card_rect.top()),
                        pos2(card_rect.left() + p_in, card_rect.bottom()),
                    ],
                    border_stroke,
                );
                ui.painter().line_segment(
                    [
                        pos2(card_rect.right() - p_in, card_rect.top()),
                        pos2(card_rect.right() - p_in, card_rect.bottom()),
                    ],
                    border_stroke,
                );
                ui.painter().line_segment(
                    [
                        pos2(card_rect.left(), card_rect.bottom() - p_in),
                        pos2(card_rect.right(), card_rect.bottom() - p_in),
                    ],
                    border_stroke,
                );
            } else {
                ui.painter().rect_stroke(
                    card_rect,
                    card_radius,
                    border_stroke,
                    egui::StrokeKind::Inside,
                );
            }
        }
        if let Some(page) = internal_page {
            show_internal_page(
                ui,
                page,
                state,
                config,
                adblock,
                &p,
                bookmarks,
                history,
                downloads,
                credentials,
                page_state,
                anim,
                invaders,
                audio,
                actions,
            );
            return;
        }

        let avail_rect = ui.available_rect_before_wrap();

        if let (Some((tex_id, tex_w, tex_h)), Some(tab)) = (cef_texture, active_tab) {
            if !active_has_error && !tab.url.is_empty() && !tab.is_discarded() {
                let (raw_rect, resp) =
                    ui.allocate_exact_size(avail_rect.size(), Sense::click_and_drag());
                let ppp = ui.ctx().pixels_per_point().max(0.5);
                let left_px = (raw_rect.left() * ppp).round();
                let top_px = (raw_rect.top() * ppp).round();
                let frame_rect = Rect::from_min_max(
                    pos2(left_px / ppp, top_px / ppp),
                    pos2(
                        (raw_rect.right() * ppp).round() / ppp,
                        (raw_rect.bottom() * ppp).round() / ppp,
                    ),
                );
                let active_split = anim
                    .split_secondary_tab
                    .filter(|&sid| sid != tab.id && state.tab(sid).is_some());
                if let Some(_sec_id) = active_split {
                    let (la, _da, ra) = crate::session::compute_split_pane_rects(
                        frame_rect.left(),
                        frame_rect.top(),
                        frame_rect.right(),
                        frame_rect.bottom(),
                        anim.split_ratio,
                        4.0,
                    );
                    let left_rect = Rect::from_min_max(pos2(la[0], la[1]), pos2(la[2], la[3]));
                    let right_rect = Rect::from_min_max(pos2(ra[0], ra[1]), pos2(ra[2], ra[3]));
                    let lp = ui.painter().with_clip_rect(left_rect);
                    let opaque_bg =
                        Color32::from_rgb(p.viewport_bg.r(), p.viewport_bg.g(), p.viewport_bg.b());
                    lp.rect_filled(left_rect, CornerRadius::ZERO, opaque_bg);
                    lp.image(
                        tex_id,
                        left_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    let rp = ui.painter().with_clip_rect(right_rect);
                    rp.rect_filled(right_rect, CornerRadius::ZERO, opaque_bg);
                    if let Some((sec_tex, _, _)) = secondary_cef_texture {
                        rp.image(
                            sec_tex,
                            right_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        rp.text(
                            right_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "Loading split tab...",
                            egui::FontId::proportional(13.0),
                            p.text_secondary,
                        );
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(webview_cursor);
                    }
                    return;
                }
                let pin_id = Id::unique("viewport_resize_pin");
                let origin_id = Id::unique("viewport_pinned_origin");
                let fade_id = Id::unique("viewport_resize_fade");
                let pin_active = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(pin_id).unwrap_or(false));
                let fade_alpha = ui.ctx().data(|d| d.get_temp::<f32>(fade_id).unwrap_or(0.0));

                // Keep cached texture pinned at its pre-resize origin/size during sidebar
                // animation or active drag resize so the page never jumps or flickers;
                // CEF resizes once when drag stops and fills the exact new viewport.
                let (draw_origin_x, draw_origin_y) = if pin_active {
                    let saved = ui.ctx().data(|d| d.get_temp::<(f32, f32)>(origin_id));
                    saved.unwrap_or((left_px, top_px))
                } else {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(origin_id, (left_px, top_px)));
                    (left_px, top_px)
                };
                let natural_w = tex_w as f32 / ppp;
                let natural_h = tex_h as f32 / ppp;
                let draw_rect = Rect::from_min_size(
                    pos2(draw_origin_x / ppp, draw_origin_y / ppp),
                    Vec2::new(natural_w, natural_h),
                );
                let clipped_rect = draw_rect.intersect(frame_rect);
                if clipped_rect.width() > 0.0 && clipped_rect.height() > 0.0 {
                    let uv_left = ((clipped_rect.left() - draw_rect.left()) / natural_w.max(1.0))
                        .clamp(0.0, 1.0);
                    let uv_top = ((clipped_rect.top() - draw_rect.top()) / natural_h.max(1.0))
                        .clamp(0.0, 1.0);
                    let uv_right = ((clipped_rect.right() - draw_rect.left()) / natural_w.max(1.0))
                        .clamp(0.0, 1.0);
                    let uv_bottom = ((clipped_rect.bottom() - draw_rect.top())
                        / natural_h.max(1.0))
                    .clamp(0.0, 1.0);
                    let painter = ui.painter().with_clip_rect(frame_rect);
                    painter.rect_filled(frame_rect, card_radius, p.viewport_bg);
                    let uv_rect =
                        Rect::from_min_max(pos2(uv_left, uv_top), pos2(uv_right, uv_bottom));
                    if is_fullscreen || card_radius == CornerRadius::ZERO {
                        painter.image(tex_id, clipped_rect, uv_rect, Color32::WHITE);
                    } else {
                        paint_rounded_image(
                            &painter,
                            tex_id,
                            clipped_rect,
                            frame_rect,
                            uv_rect,
                            card_radius.nw as f32,
                        );
                    }
                    if fade_alpha > 0.005 {
                        let a = (fade_alpha * 110.0).clamp(0.0, 110.0).round() as u8;
                        painter.rect_filled(
                            frame_rect,
                            card_radius,
                            Color32::from_rgba_unmultiplied(
                                p.viewport_bg.r(),
                                p.viewport_bg.g(),
                                p.viewport_bg.b(),
                                a,
                            ),
                        );
                    }
                }
                if !is_fullscreen && config.tab_layout != crate::config::TabLayout::HorizontalTopBar
                {
                    let border_stroke = Stroke::new(1.0, p.border);
                    ui.painter().rect_stroke(
                        frame_rect,
                        card_radius,
                        border_stroke,
                        egui::StrokeKind::Inside,
                    );
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(webview_cursor);
                }
                return;
            }
        }

        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.35);

                let Some(tab) = active_tab else {
                    ui.label(
                        RichText::new("No active tab — press Ctrl+T to open one")
                            .size(15.0)
                            .color(p.text_secondary),
                    );
                    return;
                };

                if tab.url.is_empty() {
                    // Optional custom New Tab background image (center-cropped cover + dimming scrim)
                    if !config.new_tab_bg_path.is_empty() {
                        if let Some(bg_tex) = new_tab_bg_texture(ui.ctx(), &config.new_tab_bg_path)
                        {
                            let card_rect = ui.max_rect();
                            let uv = cover_uv(card_rect.size(), bg_tex.resolution_vec2());
                            ui.painter()
                                .image(bg_tex.id(), card_rect, uv, Color32::WHITE);
                            let dim_a = ((config.new_tab_bg_dim as f32 / 100.0) * 255.0)
                                .clamp(0.0, 220.0)
                                .round() as u8;
                            if dim_a > 0 {
                                ui.painter().rect_filled(
                                    card_rect,
                                    card_radius,
                                    Color32::from_black_alpha(dim_a),
                                );
                            }
                        }
                    }
                    let is_incognito = ui.ctx().data(|d| {
                        d.get_temp::<bool>(Id::unique("window_is_incognito"))
                            .unwrap_or(false)
                    });
                    let logo_tex = if is_incognito {
                        shizu_logo_mono_texture(ui.ctx())
                    } else {
                        shizu_logo_texture(ui.ctx())
                    };
                    if let Some(tex) = logo_tex {
                        let size = Vec2::splat(96.0);
                        let (raw_rect, _) = ui.allocate_exact_size(size, Sense::hover());
                        let rect = raw_rect.round();
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            if is_incognito {
                                Color32::from_white_alpha(220)
                            } else {
                                Color32::WHITE
                            },
                        );
                        if is_incognito {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Incognito mode")
                                    .size(13.0)
                                    .color(p.text_secondary),
                            );
                            ui.add_space(14.0);
                        } else {
                            ui.add_space(20.0);
                        }
                    }

                    // Clean centered New Tab search pill (clicking focuses the URL bar)
                    let pill_w = (ui.available_width() - 64.0).clamp(260.0, 520.0);
                    let (pill_rect, pill_resp) =
                        ui.allocate_exact_size(Vec2::new(pill_w, 44.0), Sense::click());
                    let pill_bg = if pill_resp.hovered() {
                        p.surface_hover
                    } else {
                        p.surface_elevated
                    };
                    ui.painter().rect(
                        pill_rect,
                        CornerRadius::same(22),
                        pill_bg,
                        Stroke::new(
                            1.0,
                            if pill_resp.hovered() {
                                p.border_contrast
                            } else {
                                p.border
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    crate::ui::icons::paint_sized(
                        ui.painter(),
                        pos2(
                            (pill_rect.left() + 20.0).round(),
                            pill_rect.center().y.round(),
                        ),
                        crate::ui::icons::IconKind::Search,
                        16.0,
                        p.text_secondary,
                    );
                    ui.painter().text(
                        pos2(
                            (pill_rect.left() + 42.0).round(),
                            pill_rect.center().y.round(),
                        ),
                        Align2::LEFT_CENTER,
                        "Search or enter address",
                        egui::FontId::proportional(13.5),
                        p.text_secondary,
                    );
                    if pill_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::Text);
                    }
                    if pill_resp.clicked() {
                        ui.ctx()
                            .memory_mut(|m| m.request_focus(Id::unique("compact_url_pill")));
                    }

                    // Subtle bottom-right Customize button (opens gradient/layout popover)
                    let cust_id = Id::unique("newtab_customize_open");
                    let mut cust_open = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(cust_id).unwrap_or(false));
                    let card_rect = ui.ctx().content_rect();
                    let btn_rect = Rect::from_center_size(
                        pos2(card_rect.right() - 40.0, card_rect.bottom() - 40.0),
                        Vec2::splat(34.0),
                    );
                    let btn_resp =
                        ui.interact(btn_rect, Id::unique("newtab_cust_btn"), Sense::click());
                    ui.painter().circle_filled(
                        btn_rect.center(),
                        16.0,
                        if btn_resp.hovered() || cust_open {
                            p.surface_active
                        } else {
                            p.surface_elevated
                        },
                    );
                    crate::ui::icons::paint_sized(
                        ui.painter(),
                        btn_rect.center(),
                        crate::ui::icons::IconKind::Sliders,
                        15.0,
                        if btn_resp.hovered() || cust_open {
                            p.text_primary
                        } else {
                            p.text_secondary
                        },
                    );
                    if btn_resp.on_hover_text("Customize New Tab").clicked() {
                        cust_open = !cust_open;
                        ui.ctx().data_mut(|d| d.insert_temp(cust_id, cust_open));
                    }
                    let cust_guard_id = Id::unique("guard_newtab_cust_panel");
                    if cust_open {
                        let cust_resp = Area::new(Id::unique("newtab_cust_panel"))
                            .order(Order::Foreground)
                            .fixed_pos(pos2(btn_rect.right(), btn_rect.top() - 8.0))
                            .pivot(Align2::RIGHT_BOTTOM)
                            .show(ui.ctx(), |ui| {
                                Frame::new()
                                    .fill(p.popover_bg)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::same(16))
                                    .shadow(egui::Shadow {
                                        offset: [0, 10],
                                        blur: 24,
                                        spread: 0,
                                        color: Color32::from_black_alpha(120),
                                    })
                                    .show(ui, |ui| {
                                        ui.set_width(390.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Customize appearance")
                                                    .size(14.0)
                                                    .strong()
                                                    .color(p.text_primary),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            Button::new(
                                                                RichText::new("More settings")
                                                                    .size(11.5)
                                                                    .color(p.accent),
                                                            )
                                                            .fill(Color32::TRANSPARENT)
                                                            .stroke(Stroke::NONE),
                                                        )
                                                        .clicked()
                                                    {
                                                        ui.ctx().data_mut(|d| {
                                                            d.insert_temp(cust_id, false)
                                                        });
                                                        actions.push(UiAction::OpenInternal {
                                                            url: "browser://settings",
                                                            title: "Settings",
                                                        });
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(10.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                            for &g in crate::config::GradientTheme::ALL {
                                                let [c0, _, c2] = g.swatch();
                                                let (sr, sresp) = ui.allocate_exact_size(
                                                    Vec2::splat(26.0),
                                                    Sense::click(),
                                                );
                                                ui.painter().circle_filled(
                                                    sr.center(),
                                                    11.0,
                                                    Color32::from_rgb(
                                                        ((c0[0] as u16 + c2[0] as u16) / 2) as u8,
                                                        ((c0[1] as u16 + c2[1] as u16) / 2) as u8,
                                                        ((c0[2] as u16 + c2[2] as u16) / 2) as u8,
                                                    ),
                                                );
                                                let selected = config.gradient_theme == g
                                                    && !config.custom_gradient.enabled;
                                                if selected {
                                                    ui.painter().circle_stroke(
                                                        sr.center(),
                                                        12.0,
                                                        Stroke::new(2.0, p.accent),
                                                    );
                                                } else if sresp.hovered() {
                                                    ui.painter().circle_stroke(
                                                        sr.center(),
                                                        12.0,
                                                        Stroke::new(1.0, p.border_contrast),
                                                    );
                                                }
                                                if sresp.on_hover_text(g.label()).clicked() {
                                                    actions.push(UiAction::SetGradientTheme(g));
                                                }
                                            }
                                        });
                                        ui.add_space(12.0);
                                        ui.painter().line_segment(
                                            [
                                                pos2(ui.cursor().left(), ui.cursor().top()),
                                                pos2(
                                                    ui.cursor().left() + ui.available_width(),
                                                    ui.cursor().top(),
                                                ),
                                            ],
                                            Stroke::new(1.0, p.border),
                                        );
                                        ui.add_space(10.0);
                                        crate::ui::settings_page::show_custom_gradient_maker(
                                            ui, config, &p, actions,
                                        );
                                        ui.add_space(12.0);
                                        ui.painter().line_segment(
                                            [
                                                pos2(ui.cursor().left(), ui.cursor().top()),
                                                pos2(
                                                    ui.cursor().left() + ui.available_width(),
                                                    ui.cursor().top(),
                                                ),
                                            ],
                                            Stroke::new(1.0, p.border),
                                        );
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Custom background")
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text_primary),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    if !config.new_tab_bg_path.is_empty()
                                                        && ui
                                                            .add(
                                                                Button::new(
                                                                    RichText::new("Clear")
                                                                        .size(11.5)
                                                                        .color(p.danger),
                                                                )
                                                                .fill(p.surface_elevated)
                                                                .stroke(Stroke::new(1.0, p.border))
                                                                .corner_radius(CornerRadius::same(
                                                                    6,
                                                                )),
                                                            )
                                                            .clicked()
                                                    {
                                                        actions.push(UiAction::SetNewTabBgPath(
                                                            String::new(),
                                                        ));
                                                    }
                                                    if ui
                                                        .add(
                                                            Button::new(
                                                                RichText::new("Choose image...")
                                                                    .size(11.5)
                                                                    .color(p.text_primary),
                                                            )
                                                            .fill(p.surface_elevated)
                                                            .stroke(Stroke::new(1.0, p.border))
                                                            .corner_radius(CornerRadius::same(6)),
                                                        )
                                                        .clicked()
                                                    {
                                                        actions.push(UiAction::PickNewTabBgImage);
                                                    }
                                                },
                                            );
                                        });
                                        if !config.new_tab_bg_path.is_empty() {
                                            ui.add_space(6.0);
                                            let mut dim = config.new_tab_bg_dim as i32;
                                            if ui
                                                .add(
                                                    egui::Slider::new(&mut dim, 0..=85)
                                                        .text("Dim")
                                                        .suffix("%"),
                                                )
                                                .changed()
                                            {
                                                actions.push(UiAction::SetNewTabBgDim(
                                                    dim.clamp(0, 85) as u8,
                                                ));
                                            }
                                        }
                                    });
                            });
                        if crate::ui::should_dismiss_outside_click(
                            ui.ctx(),
                            cust_guard_id,
                            true,
                            cust_resp.response.rect,
                            Some(btn_rect),
                        ) || ui.ctx().input(|i| i.key_pressed(Key::Escape))
                        {
                            crate::ui::clear_popover_guard(ui.ctx(), cust_guard_id);
                            ui.ctx().data_mut(|d| d.insert_temp(cust_id, false));
                        }
                    } else {
                        crate::ui::clear_popover_guard(ui.ctx(), cust_guard_id);
                    }
                    return;
                }

                let (status_text, status_color) = match tab.lifecycle {
                    TabLifecycle::Live => ("LIVE", p.accent),
                    TabLifecycle::Discarded => ("DISCARDED (0 MB)", p.text_discarded),
                };

                ui.label(RichText::new(status_text).size(11.0).color(status_color));
                ui.add_space(8.0);
                ui.label(
                    RichText::new(&tab.title)
                        .size(20.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&tab.url)
                        .size(13.0)
                        .monospace()
                        .color(p.text_secondary),
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new(format!(
                        "Workspace: {}  |  Adblock: {}",
                        state.active_workspace().name,
                        if config.adblock_enabled {
                            "Active"
                        } else {
                            "Paused"
                        }
                    ))
                    .size(12.0)
                    .color(p.text_secondary),
                );

                if tab.is_discarded() {
                    ui.add_space(16.0);
                    let wake_btn = Button::new(
                        RichText::new("Wake / Reload Tab")
                            .size(13.0)
                            .color(p.text_primary),
                    )
                    .fill(p.surface_active)
                    .stroke(Stroke::new(1.0, p.border_contrast))
                    .corner_radius(CornerRadius::same(CHROME_RADIUS))
                    .min_size(Vec2::new(150.0, 32.0));

                    if ui.add(wake_btn).clicked() {
                        actions.push(UiAction::ActivateTab(tab.id));
                    }
                }
            });
        });
    });

    let viewport_rect = inner_viewport_rect.unwrap_or(resp.response.rect);

    if find_bar.open {
        show_find_bar(ui.ctx(), viewport_rect, &p, find_bar, actions);
    }

    if let Some(menu) = context_menu.clone() {
        show_context_menu(ui.ctx(), &p, &menu, context_menu, actions);
    } else {
        crate::ui::clear_popover_guard(ui.ctx(), Id::unique("guard_webview_ctx_menu"));
    }

    if let Some(qr_url) = anim.qr_popover_url.clone() {
        crate::ui::qr_popover::show_qr_popover(
            ui.ctx(),
            &p,
            &qr_url,
            &mut anim.qr_popover_url,
            actions,
        );
    }

    // Native minimal error page ("No internet" / "This site can't be reached").
    if let Some(tab_id) = state.active_tab_id() {
        if let Some((kind, err_code, failed_url)) = anim.page_errors.get(&tab_id).cloned() {
            // 100% opaque theme background so Chromium's built-in error page never bleeds through.
            let opaque_bg =
                Color32::from_rgb(p.viewport_bg.r(), p.viewport_bg.g(), p.viewport_bg.b());
            ui.painter().rect_filled(
                viewport_rect,
                CornerRadius::same(VIEWPORT_CARD_RADIUS),
                opaque_bg,
            );
            let card_rect = Rect::from_center_size(
                viewport_rect.center(),
                Vec2::new(viewport_rect.width().min(440.0), 220.0),
            );
            let mut card_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(card_rect)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            card_ui.add_space(16.0);
            let (heading, hint) = match kind {
                crate::session::PageErrorKind::NoInternet => (
                    "No internet".to_owned(),
                    "Check your connection or proxy settings and try again.".to_owned(),
                ),
                crate::session::PageErrorKind::NotFound => {
                    let host = failed_url
                        .strip_prefix("https://")
                        .or_else(|| failed_url.strip_prefix("http://"))
                        .unwrap_or(&failed_url)
                        .split('/')
                        .next()
                        .unwrap_or(&failed_url);
                    (
                        format!("This site can't be reached"),
                        format!("Check if there is a typo in {host}, or search for it instead."),
                    )
                }
            };
            card_ui.vertical_centered(|ui| {
                let icon_btn = ui.add(
                    Button::new(RichText::new("!").size(20.0).color(p.text_secondary))
                        .fill(p.surface_elevated)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(18))
                        .min_size(Vec2::splat(36.0)),
                );
                if icon_btn
                    .on_hover_text("Press Space to play Invaders")
                    .clicked()
                {
                    actions.push(UiAction::LaunchInvadersEasterEgg);
                }
                ui.add_space(12.0);
                ui.label(
                    RichText::new(heading)
                        .size(20.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(6.0);
                ui.label(RichText::new(hint).size(12.5).color(p.text_secondary));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(err_code)
                        .size(11.0)
                        .monospace()
                        .color(p.text_discarded),
                );
                ui.add_space(16.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(320.0, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        let total_w = 240.0;
                        ui.add_space(((ui.available_width() - total_w) * 0.5).max(0.0));
                        if ui
                            .add(
                                Button::new(
                                    RichText::new("Reload").size(12.5).color(p.text_primary),
                                )
                                .fill(p.surface_active)
                                .stroke(Stroke::new(1.0, p.border_contrast))
                                .corner_radius(CornerRadius::same(CHROME_RADIUS))
                                .min_size(Vec2::new(88.0, 30.0)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::Reload);
                        }
                        ui.add_space(8.0);
                        if kind == crate::session::PageErrorKind::NoInternet {
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new("Play game instead")
                                            .size(12.5)
                                            .color(p.text_primary),
                                    )
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS))
                                    .min_size(Vec2::new(140.0, 30.0)),
                                )
                                .clicked()
                            {
                                actions.push(UiAction::LaunchInvadersEasterEgg);
                            }
                        } else if !failed_url.is_empty() {
                            let q = failed_url
                                .strip_prefix("https://")
                                .or_else(|| failed_url.strip_prefix("http://"))
                                .unwrap_or(&failed_url)
                                .trim_end_matches('/');
                            let short_q = if q.len() > 18 { &q[..18] } else { q };
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new(format!("Search \"{short_q}\""))
                                            .size(12.5)
                                            .color(p.text_primary),
                                    )
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS))
                                    .min_size(Vec2::new(140.0, 30.0)),
                                )
                                .clicked()
                            {
                                // Always search via configured engine (never navigate back to raw failed host).
                                let url = config
                                    .search_engine
                                    .search_url(&crate::session::percent_encode_query(q));
                                actions.push(UiAction::NavigateUrl(url));
                            }
                        }
                    },
                );
            });

            let url_focused = ui
                .ctx()
                .memory(|m| m.has_focus(Id::unique("compact_url_pill")));
            if crate::session::should_launch_invaders_on_key(
                true,
                url_focused,
                ui.input(|i| i.key_pressed(Key::Space)),
            ) {
                actions.push(UiAction::LaunchInvadersEasterEgg);
            }
        }
    }

    // Native in-page Translate bubble (top-right of viewport).
    crate::translate::show_translate_bubble(
        ui.ctx(),
        &p,
        viewport_rect,
        &mut anim.translate,
        actions,
    );

    // Lightweight translucent Split View drop-zone preview while dragging a tab over outer 25% edges.
    if let Some(drag_id) = anim.dragging_tab {
        if let Some(ptr) = ui.ctx().pointer_latest_pos() {
            let side = crate::session::split_drop_zone(
                viewport_rect.left(),
                viewport_rect.top(),
                viewport_rect.right(),
                viewport_rect.bottom(),
                ptr.x,
                ptr.y,
            );
            anim.split_preview_side = side;
            if let Some(s) = side {
                let preview_rect = match s {
                    crate::session::SplitDropSide::Left => Rect::from_min_max(
                        viewport_rect.left_top(),
                        pos2(viewport_rect.center().x - 4.0, viewport_rect.bottom()),
                    ),
                    crate::session::SplitDropSide::Right => Rect::from_min_max(
                        pos2(viewport_rect.center().x + 4.0, viewport_rect.top()),
                        viewport_rect.right_bottom(),
                    ),
                }
                .shrink(10.0);
                let tint =
                    Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 42);
                ui.painter()
                    .rect_filled(preview_rect, CornerRadius::same(12), tint);
                ui.painter().rect_stroke(
                    preview_rect,
                    CornerRadius::same(12),
                    Stroke::new(2.0, p.accent),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    preview_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    match s {
                        crate::session::SplitDropSide::Left => "Drop to split left",
                        crate::session::SplitDropSide::Right => "Drop to split right",
                    },
                    egui::FontId::proportional(14.0),
                    p.text_primary,
                );
                if ui.input(|i| i.pointer.primary_released()) {
                    actions.push(UiAction::ActivateSplitView {
                        secondary_tab: drag_id,
                        side: s,
                    });
                    anim.dragging_tab = None;
                    anim.split_preview_side = None;
                }
            }
        }
        if ui.input(|i| i.pointer.primary_released()) {
            anim.dragging_tab = None;
            anim.split_preview_side = None;
        }
    } else {
        anim.split_preview_side = None;
    }

    // Draggable center divider & header strip when Split View is active.
    if let Some(sec_id) = anim.split_secondary_tab {
        if state.tab(sec_id).is_none() || state.active_tab_id() == Some(sec_id) {
            anim.split_secondary_tab = None;
        } else {
            let ratio = crate::session::clamp_split_ratio(if anim.split_ratio <= 0.0 {
                0.5
            } else {
                anim.split_ratio
            });
            anim.split_ratio = ratio;
            let split_x = viewport_rect.left() + viewport_rect.width() * ratio;
            let div_rect = Rect::from_min_max(
                pos2(split_x - 3.0, viewport_rect.top()),
                pos2(split_x + 3.0, viewport_rect.bottom()),
            );
            let div_resp = ui.interact(
                div_rect,
                Id::unique("split_view_divider"),
                Sense::click_and_drag(),
            );
            if div_resp.hovered() || div_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if div_resp.dragged() {
                if let Some(ptr) = ui.ctx().pointer_latest_pos() {
                    let new_r = (ptr.x - viewport_rect.left()) / viewport_rect.width().max(1.0);
                    anim.split_ratio = crate::session::clamp_split_ratio(new_r);
                }
            }
            ui.painter().rect_filled(
                Rect::from_center_size(div_rect.center(), Vec2::new(2.0, viewport_rect.height())),
                CornerRadius::ZERO,
                if div_resp.hovered() || div_resp.dragged() {
                    p.accent
                } else {
                    p.border_contrast
                },
            );
        }
    }

    viewport_rect
}

fn show_find_bar(
    ctx: &egui::Context,
    viewport_rect: Rect,
    p: &Palette,
    find_bar: &mut FindBarState,
    actions: &mut Vec<UiAction>,
) {
    let find_id = Id::unique("find_in_page_input");
    if find_bar.focus_requested {
        ctx.memory_mut(|m| m.request_focus(find_id));
        find_bar.focus_requested = false;
    }

    let pos = pos2(
        (viewport_rect.right() - 12.0).round(),
        (viewport_rect.top() + 12.0).round(),
    );

    Area::new(Id::unique("find_bar_area"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .pivot(Align2::RIGHT_TOP)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(CHROME_RADIUS))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = SPACING_ITEM;
                        let resp = ui.add(
                            TextEdit::singleline(&mut find_bar.query)
                                .id(find_id)
                                .frame(Frame::NONE)
                                .hint_text("Find in page...")
                                .text_color(p.text_primary)
                                .desired_width(160.0),
                        );
                        if resp.changed() {
                            actions.push(UiAction::FindQueryChanged);
                        }
                        if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            if ui.input(|i| i.modifiers.shift) {
                                actions.push(UiAction::FindPrev);
                            } else {
                                actions.push(UiAction::FindNext);
                            }
                        }

                        let count_label = if find_bar.query.is_empty() {
                            "0 / 0".to_owned()
                        } else {
                            format!("{} / {}", find_bar.active_match, find_bar.total_matches)
                        };
                        ui.label(
                            RichText::new(count_label)
                                .size(11.0)
                                .monospace()
                                .color(p.text_secondary),
                        );

                        if small_bar_btn(ui, p, "<").clicked() {
                            actions.push(UiAction::FindPrev);
                        }
                        if small_bar_btn(ui, p, ">").clicked() {
                            actions.push(UiAction::FindNext);
                        }
                        if small_bar_btn(ui, p, "x").clicked() {
                            actions.push(UiAction::FindClose);
                        }
                    });
                });
        });
}

fn show_context_menu(
    ctx: &egui::Context,
    p: &Palette,
    menu: &ContextMenuPopup,
    slot: &mut Option<ContextMenuPopup>,
    actions: &mut Vec<UiAction>,
) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        *slot = None;
        return;
    }

    let bounds = ctx.content_rect();
    let clamped_pos = pos2(
        menu.screen_pos.x.clamp(
            bounds.left() + 8.0,
            (bounds.right() - 196.0).max(bounds.left() + 8.0),
        ),
        menu.screen_pos.y.clamp(
            bounds.top() + 8.0,
            (bounds.bottom() - 260.0).max(bounds.top() + 8.0),
        ),
    );

    let area_resp = Area::new(Id::unique("webview_context_menu"))
        .order(Order::Foreground)
        .fixed_pos(clamped_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(CHROME_RADIUS))
                .inner_margin(Margin::same(5))
                .show(ui, |ui| {
                    ui.set_width(216.0);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);

                    if !menu.link_url.is_empty() {
                        if ctx_item_sc(ui, p, "Open link in new tab", "").clicked() {
                            actions.push(UiAction::ContextOpenLink(menu.link_url.clone()));
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Copy link address", "").clicked() {
                            actions.push(UiAction::ContextCopyText(menu.link_url.clone()));
                            *slot = None;
                        }
                        ui.separator();
                    }

                    if !menu.src_url.is_empty() {
                        if ctx_item_sc(ui, p, "Copy image address", "").clicked() {
                            actions.push(UiAction::ContextCopyText(menu.src_url.clone()));
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Save image as...", "").clicked() {
                            actions.push(UiAction::ContextSaveImage(menu.src_url.clone()));
                            *slot = None;
                        }
                        if let Some(lens_url) =
                            crate::session::build_search_by_image_url(&menu.src_url)
                        {
                            if ctx_item_sc(ui, p, "Search image with Google Lens", "").clicked() {
                                actions.push(UiAction::OpenNewTabWithUrl(lens_url));
                                *slot = None;
                            }
                        }
                        ui.separator();
                    }

                    if menu.is_editable {
                        if ctx_item_sc(ui, p, "Cut", "Ctrl+X").clicked() {
                            actions.push(UiAction::ContextCut);
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Copy", "Ctrl+C").clicked() {
                            actions.push(UiAction::ContextCopySelection);
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Paste", "Ctrl+V").clicked() {
                            actions.push(UiAction::ContextPaste);
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Select all", "Ctrl+A").clicked() {
                            actions.push(UiAction::ContextSelectAll);
                            *slot = None;
                        }
                        ui.separator();
                    } else if !menu.selection_text.is_empty() {
                        if ctx_item_sc(ui, p, "Copy", "Ctrl+C").clicked() {
                            actions.push(UiAction::ContextCopyText(menu.selection_text.clone()));
                            *slot = None;
                        }
                        ui.separator();
                    }

                    if ctx_item_sc(ui, p, "Back", "Alt+Left").clicked() {
                        actions.push(UiAction::Back);
                        *slot = None;
                    }
                    if ctx_item_sc(ui, p, "Forward", "Alt+Right").clicked() {
                        actions.push(UiAction::Forward);
                        *slot = None;
                    }
                    if ctx_item_sc(ui, p, "Reload", "Ctrl+R").clicked() {
                        actions.push(UiAction::Reload);
                        *slot = None;
                    }
                    ui.separator();

                    if !menu.page_url.is_empty() {
                        if ctx_item_sc(ui, p, "Save as...", "Ctrl+S").clicked() {
                            actions.push(UiAction::SaveAsPdf);
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Print...", "Ctrl+P").clicked() {
                            actions.push(UiAction::PrintPage);
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Copy page link", "").clicked() {
                            actions.push(UiAction::ContextCopyText(menu.page_url.clone()));
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Create QR code for this page", "").clicked() {
                            actions.push(UiAction::CreateQrCode(menu.page_url.clone()));
                            *slot = None;
                        }
                        if ctx_item_sc(ui, p, "Bookmark page", "Ctrl+D").clicked() {
                            actions.push(UiAction::ContextBookmarkPage);
                            *slot = None;
                        }
                    }

                    if !menu.selection_text.trim().is_empty() {
                        if ctx_item_sc(ui, p, "Translate to English", "").clicked() {
                            actions.push(UiAction::TranslateSelection(menu.selection_text.clone()));
                            *slot = None;
                        }
                    } else if !menu.page_url.is_empty()
                        && (menu.page_url.starts_with("http://")
                            || menu.page_url.starts_with("https://"))
                    {
                        if ctx_item_sc(ui, p, "Translate to English", "").clicked() {
                            actions.push(UiAction::TranslatePage(menu.page_url.clone()));
                            *slot = None;
                        }
                    }

                    ui.separator();
                    if !menu.page_url.is_empty()
                        && ctx_item_sc(ui, p, "View page source", "Ctrl+U").clicked()
                    {
                        let src = format!("view-source:{}", menu.page_url);
                        actions.push(UiAction::ContextOpenLink(src));
                        *slot = None;
                    }
                    if ctx_item_sc(ui, p, "Inspect", "F12").clicked() {
                        actions.push(UiAction::ContextInspect);
                        *slot = None;
                    }
                });
        });

    let guard_id = Id::unique("guard_webview_ctx_menu");
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique("webview_ctx_menu_rect"), area_resp.response.rect);
    });
    if crate::ui::should_dismiss_outside_click(ctx, guard_id, true, area_resp.response.rect, None) {
        *slot = None;
    }
}

fn small_bar_btn(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    ui.add(
        Button::new(
            RichText::new(label)
                .size(11.5)
                .monospace()
                .color(p.text_primary),
        )
        .fill(p.surface_elevated)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(CHROME_RADIUS))
        .min_size(Vec2::new(24.0, 22.0)),
    )
}

/// Renders the non-blocking site permission prompt popover.
pub fn show_permission_prompt_popover(
    ctx: &egui::Context,
    p: &Palette,
    prompt: &PermissionPromptPopup,
    anchor_pos: egui::Pos2,
    actions: &mut Vec<UiAction>,
) {
    Area::new(Id::unique("permission_prompt_popover"))
        .order(Order::Foreground)
        .fixed_pos(anchor_pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.label(
                        RichText::new(format!("{} wants to {}", prompt.origin, prompt.label))
                            .size(13.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                Button::new(
                                    RichText::new("Allow").size(12.0).color(Color32::WHITE),
                                )
                                .fill(p.accent)
                                .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RespondPermissionPrompt {
                                id: prompt.id,
                                allow: true,
                                remember: true,
                            });
                        }
                        if small_bar_btn(ui, p, "Allow this time").clicked() {
                            actions.push(UiAction::RespondPermissionPrompt {
                                id: prompt.id,
                                allow: true,
                                remember: false,
                            });
                        }
                        if ui
                            .add(
                                Button::new(RichText::new("Block").size(12.0).color(p.danger))
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.danger))
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RespondPermissionPrompt {
                                id: prompt.id,
                                allow: false,
                                remember: true,
                            });
                        }
                    });
                });
        });
}

/// Renders a JavaScript alert/confirm/prompt/beforeunload modal.
pub fn show_js_dialog_modal(
    ctx: &egui::Context,
    p: &Palette,
    dlg: &mut JsDialogPopup,
    actions: &mut Vec<UiAction>,
) {
    Area::new(Id::unique("js_dialog_modal"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(360.0);
                    let heading = if dlg.origin.is_empty() {
                        "Page says".to_owned()
                    } else {
                        format!("{} says", dlg.origin)
                    };
                    ui.label(
                        RichText::new(heading)
                            .size(13.5)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&dlg.message)
                            .size(12.5)
                            .color(p.text_secondary),
                    );
                    if dlg.kind == "prompt" {
                        ui.add_space(8.0);
                        ui.add(
                            TextEdit::singleline(&mut dlg.input_text).desired_width(f32::INFINITY),
                        );
                    }
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ok_label = if dlg.kind == "beforeunload" {
                            "Leave"
                        } else {
                            "OK"
                        };
                        if ui
                            .add(
                                Button::new(
                                    RichText::new(ok_label).size(12.0).color(Color32::WHITE),
                                )
                                .fill(p.accent)
                                .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RespondJsDialog {
                                id: dlg.id,
                                accept: true,
                                input: dlg.input_text.clone(),
                            });
                        }
                        if dlg.kind != "alert" && small_bar_btn(ui, p, "Cancel").clicked() {
                            actions.push(UiAction::RespondJsDialog {
                                id: dlg.id,
                                accept: false,
                                input: String::new(),
                            });
                        }
                    });
                });
        });
}

/// Renders an external protocol confirmation modal (`mailto:`, `tel:`, etc.).
pub fn show_external_protocol_modal(
    ctx: &egui::Context,
    p: &Palette,
    url: &str,
    actions: &mut Vec<UiAction>,
) {
    Area::new(Id::unique("external_protocol_modal"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        RichText::new("Open external application?")
                            .size(13.5)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new(url).size(12.0).color(p.text_secondary));
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                Button::new(RichText::new("Open").size(12.0).color(Color32::WHITE))
                                    .fill(p.accent)
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::ConfirmExternalProtocol {
                                url: url.to_owned(),
                                allow: true,
                            });
                        }
                        if small_bar_btn(ui, p, "Cancel").clicked() {
                            actions.push(UiAction::ConfirmExternalProtocol {
                                url: url.to_owned(),
                                allow: false,
                            });
                        }
                    });
                });
        });
}

/// Renders a TLS/SSL certificate error interstitial modal with explicit bypass choice.
pub fn show_cert_error_modal(
    ctx: &egui::Context,
    p: &Palette,
    err: &CertErrorPopup,
    actions: &mut Vec<UiAction>,
) {
    Area::new(Id::unique("cert_error_modal"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.danger))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(400.0);
                    ui.label(
                        RichText::new("Your connection is not private")
                            .size(14.5)
                            .strong()
                            .color(p.danger),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new(&err.url).size(12.0).color(p.text_primary));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&err.reason)
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                Button::new(
                                    RichText::new("Go back (safe)")
                                        .size(12.0)
                                        .color(Color32::WHITE),
                                )
                                .fill(p.accent)
                                .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RespondCertError {
                                id: err.id,
                                proceed: false,
                            });
                        }
                        if ui
                            .add(
                                Button::new(
                                    RichText::new("Proceed anyway").size(12.0).color(p.danger),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0, p.danger))
                                .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::RespondCertError {
                                id: err.id,
                                proceed: true,
                            });
                        }
                    });
                });
        });
}

/// Renders an HTTP Basic/Digest authentication modal.
pub fn show_auth_prompt_modal(
    ctx: &egui::Context,
    p: &Palette,
    auth: &mut AuthPromptPopup,
    actions: &mut Vec<UiAction>,
) {
    Area::new(Id::unique("auth_prompt_modal"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        RichText::new("Authentication required")
                            .size(13.5)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(4.0);
                    let subtitle = if auth.realm.is_empty() {
                        auth.origin.clone()
                    } else {
                        format!("{} — \"{}\"", auth.origin, auth.realm)
                    };
                    ui.label(RichText::new(subtitle).size(11.5).color(p.text_secondary));
                    ui.add_space(10.0);
                    ui.label(RichText::new("Username").size(11.0).color(p.text_secondary));
                    ui.add(TextEdit::singleline(&mut auth.username).desired_width(f32::INFINITY));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Password").size(11.0).color(p.text_secondary));
                    let pass_resp = ui.add(
                        TextEdit::singleline(&mut auth.password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    let submitted_via_enter =
                        pass_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let clicked_ok = ui
                            .add(
                                Button::new(
                                    RichText::new("Sign in").size(12.0).color(Color32::WHITE),
                                )
                                .fill(p.accent)
                                .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                            )
                            .clicked();
                        if clicked_ok || submitted_via_enter {
                            actions.push(UiAction::RespondAuthPrompt {
                                id: auth.id,
                                username: auth.username.clone(),
                                password: auth.password.clone(),
                                submit: true,
                            });
                        }
                        if small_bar_btn(ui, p, "Cancel").clicked() {
                            actions.push(UiAction::RespondAuthPrompt {
                                id: auth.id,
                                username: String::new(),
                                password: String::new(),
                                submit: false,
                            });
                        }
                    });
                });
        });
}

/// Renders a clean recovery overlay when a tab's renderer process crashes or terminates.
pub fn show_crashed_tab_overlay(
    ctx: &egui::Context,
    p: &Palette,
    tab_id: core::TabId,
    reason: &str,
    actions: &mut Vec<UiAction>,
) {
    Area::new(Id::unique("crashed_tab_overlay"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(22))
                .show(ui, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        RichText::new("This tab crashed")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("Renderer terminated: {reason}"))
                            .size(12.0)
                            .color(p.text_secondary),
                    );
                    ui.add_space(14.0);
                    if ui
                        .add(
                            Button::new(
                                RichText::new("Reload tab").size(12.0).color(Color32::WHITE),
                            )
                            .fill(p.accent)
                            .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                        )
                        .clicked()
                    {
                        actions.push(UiAction::ReloadCrashedTab(tab_id));
                    }
                });
        });
}

fn cover_uv(box_size: Vec2, img_size: Vec2) -> Rect {
    if box_size.x <= 0.0 || box_size.y <= 0.0 || img_size.x <= 0.0 || img_size.y <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let box_aspect = box_size.x / box_size.y;
    let img_aspect = img_size.x / img_size.y;
    if img_aspect > box_aspect {
        let frac = (box_aspect / img_aspect).clamp(0.0, 1.0);
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let frac = (img_aspect / box_aspect).clamp(0.0, 1.0);
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn new_tab_bg_texture(ctx: &egui::Context, path: &str) -> Option<egui::TextureHandle> {
    let key = Id::unique("new_tab_bg_tex");
    if let Some((cached_path, cached_tex)) =
        ctx.data(|d| d.get_temp::<(String, Option<egui::TextureHandle>)>(key))
    {
        if cached_path == path {
            return cached_tex;
        }
    }
    // Decode PNG natively; for JPG/WebP convert via ffmpeg/magick to PNG bytes if installed.
    let img = match image::open(path) {
        Ok(i) => Some(i.into_rgba8()),
        Err(_) => std::process::Command::new("ffmpeg")
            .args([
                "-loglevel",
                "quiet",
                "-i",
                path,
                "-f",
                "image2pipe",
                "-vcodec",
                "png",
                "-",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success() && !o.stdout.is_empty())
            .map(|o| o.stdout)
            .or_else(|| {
                std::process::Command::new("magick")
                    .args([path, "png:-"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success() && !o.stdout.is_empty())
                    .map(|o| o.stdout)
            })
            .and_then(|png_bytes| image::load_from_memory(&png_bytes).ok())
            .map(|i| i.into_rgba8()),
    };
    let tex = img.map(|img| {
        let size = [img.width() as usize, img.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        ctx.load_texture("new_tab_bg", color_img, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(key, (path.to_owned(), tex.clone())));
    tex
}

pub(crate) fn shizu_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = Id::unique("shizu_logo_tex");
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let bytes = include_bytes!("../../../../assets/shizu.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let tex = ctx.load_texture("shizu_logo", color_img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Monochrome (desaturated grayscale) variant of the Shizu logo for Incognito New Tab pages.
pub(crate) fn shizu_logo_mono_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = Id::unique("shizu_logo_mono_tex");
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let bytes = include_bytes!("../../../../assets/shizu.png");
    let mut img = image::load_from_memory(bytes).ok()?.into_rgba8();
    for px in img.chunks_exact_mut(4) {
        let luma = ((px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000) as u8;
        px[0] = luma;
        px[1] = luma;
        px[2] = luma;
    }
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let tex = ctx.load_texture("shizu_logo_mono", color_img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

fn paint_rounded_image(
    painter: &egui::Painter,
    tex_id: TextureId,
    rect: Rect,
    frame_rect: Rect,
    uv_rect: Rect,
    radius: f32,
) {
    let r = radius
        .min(frame_rect.width() * 0.5)
        .min(frame_rect.height() * 0.5);
    if r <= 0.5 || rect.width() < 2.0 || rect.height() < 2.0 {
        painter.image(tex_id, rect, uv_rect, Color32::WHITE);
        return;
    }
    let uv_at = |pt: egui::Pos2| {
        let tx = ((pt.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let ty = ((pt.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        pos2(
            uv_rect.left() + (uv_rect.right() - uv_rect.left()) * tx,
            uv_rect.top() + (uv_rect.bottom() - uv_rect.top()) * ty,
        )
    };
    let mut ring: Vec<egui::Pos2> = Vec::with_capacity(36);
    let segs = 8usize;
    let corners = [
        (
            pos2(frame_rect.right() - r, frame_rect.top() + r),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        (
            pos2(frame_rect.right() - r, frame_rect.bottom() - r),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            pos2(frame_rect.left() + r, frame_rect.bottom() - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
        (
            pos2(frame_rect.left() + r, frame_rect.top() + r),
            std::f32::consts::PI,
            std::f32::consts::PI * 1.5,
        ),
    ];
    for (c, a0, a1) in corners {
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            let pt = pos2(c.x + a.cos() * r, c.y + a.sin() * r);
            ring.push(pos2(
                pt.x.clamp(rect.left(), rect.right()),
                pt.y.clamp(rect.top(), rect.bottom()),
            ));
        }
    }
    let mut mesh = egui::Mesh::with_texture(tex_id);
    let center = rect.center();
    mesh.colored_vertex(center, Color32::WHITE);
    mesh.vertices[0].uv = uv_at(center);
    let n = ring.len() as u32;
    for &pt in &ring {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: pt,
            uv: uv_at(pt),
            color: Color32::WHITE,
        });
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(mesh);
}

fn ctx_item_sc(ui: &mut Ui, p: &Palette, label: &str, shortcut: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 23.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(CHROME_RADIUS), p.surface_hover);
    }
    ui.painter().text(
        pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.0),
        p.text_primary,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            egui::FontId::proportional(10.5),
            p.text_secondary,
        );
    }
    resp
}
