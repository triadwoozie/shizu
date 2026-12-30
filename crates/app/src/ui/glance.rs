//! Zen-inspired Glance link preview overlay modal.

use egui::{
    Align, Align2, Area, Button, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Order,
    RichText, Stroke, Vec2,
};

use crate::theme::{Palette, CHROME_RADIUS, MODAL_RADIUS};
use crate::ui::UiAction;

/// Runtime state for the floating Glance preview modal.
#[derive(Clone, Debug, Default)]
pub struct GlanceState {
    pub open: bool,
    pub title: String,
    pub url: String,
}

impl GlanceState {
    pub fn open_url(&mut self, title: impl Into<String>, url: impl Into<String>) {
        self.open = true;
        self.title = title.into();
        self.url = url.into();
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

fn split_host_and_path(url: &str) -> (&str, &str, bool) {
    let (is_https, rest) = if let Some(s) = url.strip_prefix("https://") {
        (true, s)
    } else if let Some(s) = url.strip_prefix("http://") {
        (false, s)
    } else {
        (false, url)
    };
    match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..], is_https),
        None => (rest, "/", is_https),
    }
}

/// Renders the centered Glance preview overlay if `glance.open` is `true`.
pub fn show_glance_modal(
    ctx: &egui::Context,
    p: &Palette,
    glance: &mut GlanceState,
    actions: &mut Vec<UiAction>,
) {
    if !glance.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        glance.close();
        return;
    }

    let screen = ctx.content_rect();
    let max_w = (screen.width() - 96.0).clamp(360.0, 760.0);
    let max_h = (screen.height() - 120.0).clamp(260.0, 480.0);
    let url_owned = glance.url.clone();
    let title_owned = glance.title.clone();
    let (host_s, path_s, is_https) = split_host_and_path(&url_owned);
    let host = host_s.to_owned();
    let path = path_s.to_owned();

    Area::new(Id::unique("shizu_glance_modal"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(0))
                .show(ui, |ui| {
                    ui.set_width(max_w);
                    ui.set_min_height(max_h);

                    // Top bar
                    Frame::new()
                        .fill(p.sidebar_bg)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let badge_color = if is_https { p.accent } else { p.danger };
                                let badge_text = if is_https { "HTTPS" } else { "HTTP" };
                                Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0, badge_color))
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(badge_text)
                                                .size(10.0)
                                                .strong()
                                                .color(badge_color),
                                        );
                                    });
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(if title_owned.is_empty() {
                                        host.as_str()
                                    } else {
                                        title_owned.as_str()
                                    })
                                    .size(13.0)
                                    .strong()
                                    .color(p.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            Button::new(
                                                RichText::new("Close")
                                                    .size(11.5)
                                                    .color(p.text_secondary),
                                            )
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::new(1.0, p.border))
                                            .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                        )
                                        .clicked()
                                    {
                                        glance.close();
                                    }
                                    if ui
                                        .add(
                                            Button::new(
                                                RichText::new("Copy URL")
                                                    .size(11.5)
                                                    .color(p.text_primary),
                                            )
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::new(1.0, p.border))
                                            .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(UiAction::ContextCopyText(glance.url.clone()));
                                    }
                                    if ui
                                        .add(
                                            Button::new(
                                                RichText::new("Open in new tab")
                                                    .size(11.5)
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(p.accent)
                                            .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(UiAction::OpenNewTabWithUrl(glance.url.clone()));
                                        glance.close();
                                    }
                                });
                            });
                        });

                    // Body preview card (sharp 0px inner frame)
                    Frame::new()
                        .fill(Color32::from_rgb(10, 11, 14))
                        .inner_margin(Margin::same(28))
                        .show(ui, |ui| {
                            ui.set_min_height(max_h - 56.0);
                            ui.vertical_centered(|ui| {
                                ui.add_space(56.0);
                                ui.label(
                                    RichText::new("GLANCE PREVIEW")
                                        .size(11.0)
                                        .color(p.accent),
                                );
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(host)
                                        .size(24.0)
                                        .strong()
                                        .color(p.text_primary),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(path)
                                        .size(13.0)
                                        .color(p.text_secondary),
                                );
                                ui.add_space(18.0);
                                ui.label(
                                    RichText::new(&glance.url)
                                        .size(11.5)
                                        .color(p.text_discarded),
                                );
                                ui.add_space(24.0);
                                ui.label(
                                    RichText::new(
                                        "Press Enter or click \"Open in new tab\" to promote to a full tab. Press Esc to dismiss.",
                                    )
                                    .size(11.5)
                                    .color(p.text_secondary),
                                );
                            });
                        });
                });
        });
}

#[cfg(test)]
mod tests {
    use super::split_host_and_path;

    #[test]
    fn split_host_and_path_parses_https_and_http() {
        assert_eq!(
            split_host_and_path("https://github.com/triadwoozie/shizu"),
            ("github.com", "/triadwoozie/shizu", true)
        );
        assert_eq!(
            split_host_and_path("http://localhost:8080"),
            ("localhost:8080", "/", false)
        );
    }
}
