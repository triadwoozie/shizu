//! Local Shizu Mods Store (`browser://mods`) with curated pure-Rust presets.

use egui::{
    Button, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, TextEdit, Ui, Vec2,
};

use crate::config::UiConfig;
use crate::theme::{Palette, CHROME_RADIUS, SPACING_ITEM};
use crate::ui::internal_pages::{pill_btn, InternalPageState};
use crate::ui::UiAction;

/// Static catalog entry for a curated Shizu mod preset.
#[derive(Copy, Clone, Debug)]
pub struct ModEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub author: &'static str,
    pub description: &'static str,
}

pub const MOD_CATALOG: &[ModEntry] = &[
    ModEntry {
        id: "oled-black",
        name: "Pure OLED Black",
        category: "Appearance",
        author: "Shizu Core",
        description: "Maximum pure-black chrome contrast with crisp hairline borders.",
    },
    ModEntry {
        id: "focus-type",
        name: "Focus Typography",
        category: "Appearance",
        author: "Shizu Core",
        description: "Slightly larger UI font scale (14px) for relaxed long reading sessions.",
    },
    ModEntry {
        id: "compact-rail",
        name: "Compact Vertical Rail",
        category: "Appearance",
        author: "Shizu Core",
        description: "Tightens sidebar width (192px) and switches density to compact.",
    },
    ModEntry {
        id: "strict-shields",
        name: "Strict Privacy Shields",
        category: "Privacy",
        author: "Shizu Core",
        description:
            "Enables HTTPS-first, Do Not Track, Strict Site Isolation, and cosmetic blocking.",
    },
    ModEntry {
        id: "battery-lru",
        name: "Battery Saver LRU",
        category: "Performance",
        author: "Shizu Core",
        description: "Enables aggressive Memory Saver mode for flat RAM across 40+ tabs.",
    },
    ModEntry {
        id: "rounded-chrome",
        name: "Soft Chrome Corners",
        category: "Appearance",
        author: "Shizu Core",
        description: "Raises chrome corner radius to 8px while keeping inner webview at 0px sharp.",
    },
];

/// Renders the `browser://mods` store view.
pub(crate) fn show_mods_page(
    ui: &mut Ui,
    config: &UiConfig,
    p: &Palette,
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    let available_w = ui.available_width();
    let max_w = 780.0_f32.min((available_w - 48.0).max(320.0));

    ScrollArea::vertical()
        .id_salt("mods_page_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_max_width(max_w);
                ui.add_space(28.0);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Shizu Mods").size(22.0).strong().color(p.text_primary));
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Curated local browser presets — zero remote code execution, instant toggle.")
                                .size(12.5)
                                .color(p.text_secondary),
                        );
                    });
                });
                ui.add_space(16.0);

                // Search & category filter pills
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut page_state.mods_filter)
                            .hint_text("Filter mods...")
                            .desired_width(220.0),
                    );
                    ui.add_space(10.0);
                    for cat in ["All", "Installed", "Appearance", "Privacy", "Performance"] {
                        let selected = page_state.mods_category == cat;
                        if pill_btn(ui, p, cat, selected).clicked() {
                            page_state.mods_category = cat.to_owned();
                        }
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(16.0);

                let q = page_state.mods_filter.trim().to_ascii_lowercase();
                let mut shown = 0usize;
                for m in MOD_CATALOG {
                    let installed = config.installed_mods.iter().any(|id| id == m.id);
                    let cat_ok = match page_state.mods_category.as_str() {
                        "All" => true,
                        "Installed" => installed,
                        other => m.category == other,
                    };
                    let q_ok = q.is_empty()
                        || m.name.to_ascii_lowercase().contains(&q)
                        || m.description.to_ascii_lowercase().contains(&q)
                        || m.category.to_ascii_lowercase().contains(&q);
                    if !cat_ok || !q_ok {
                        continue;
                    }
                    shown += 1;
                    Frame::new()
                        .fill(p.surface_elevated)
                        .stroke(Stroke::new(1.0, if installed { p.accent } else { p.border }))
                        .corner_radius(CornerRadius::same(CHROME_RADIUS))
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(m.name)
                                                .size(13.5)
                                                .strong()
                                                .color(p.text_primary),
                                        );
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(format!("{} · {}", m.category, m.author))
                                                .size(11.0)
                                                .color(p.text_discarded),
                                        );
                                    });
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(m.description)
                                            .size(12.0)
                                            .color(p.text_secondary),
                                    );
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let btn_text = if installed { "Remove" } else { "Install" };
                                    let fill = if installed {
                                        Color32::TRANSPARENT
                                    } else {
                                        p.accent
                                    };
                                    let text_col = if installed {
                                        p.text_primary
                                    } else {
                                        Color32::WHITE
                                    };
                                    let stroke = if installed {
                                        Stroke::new(1.0, p.border_contrast)
                                    } else {
                                        Stroke::NONE
                                    };
                                    if ui
                                        .add(
                                            Button::new(
                                                RichText::new(btn_text).size(12.0).color(text_col),
                                            )
                                            .fill(fill)
                                            .stroke(stroke)
                                            .min_size(Vec2::new(76.0, 28.0))
                                            .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                        )
                                        .clicked()
                                    {
                                        actions.push(UiAction::ToggleMod(m.id.to_owned()));
                                    }
                                });
                            });
                        });
                    ui.add_space(SPACING_ITEM);
                }

                if shown == 0 {
                    ui.add_space(24.0);
                    ui.label(
                        RichText::new("No mods match your current filter.")
                            .size(12.5)
                            .color(p.text_secondary),
                    );
                }
                ui.add_space(28.0);
            });
        });
}
