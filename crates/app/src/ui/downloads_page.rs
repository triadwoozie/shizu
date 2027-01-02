//! Native `browser://downloads` internal page extracted from `internal_pages.rs`.

use egui::{
    pos2, Align, Align2, Button, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use crate::storage::{format_date_header, DownloadEntry, DownloadState};
use crate::theme::{lerp_color, Palette};
use crate::ui::icons::{self, IconKind};
use crate::ui::internal_pages::{
    format_download_meta, paint_download_progress_bar, pill_btn, DownloadStatusFilter,
    DownloadTypeFilter, InternalPageState,
};
use crate::ui::UiAction;

fn download_file_icon(filename: &str, p: &Palette) -> (IconKind, Color32) {
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "zip" | "tar" | "gz" | "xz" | "7z" | "rar" | "bz2" | "zst" | "iso" | "dmg" | "appimage"
        | "deb" | "rpm" => (IconKind::FileZip, Color32::from_rgb(0xE8, 0x8B, 0x4A)),
        "mp4" | "mkv" | "webm" | "mov" | "avi" => {
            (IconKind::FileVideo, Color32::from_rgb(0xB0, 0x7C, 0xFF))
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => {
            (IconKind::FileAudio, Color32::from_rgb(0xF0, 0x6A, 0x8A))
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => {
            (IconKind::FileImage, Color32::from_rgb(0x52, 0xC4, 0x8A))
        }
        "sh" | "bash" | "zsh" | "fish" => (IconKind::Terminal, Color32::from_rgb(0x6E, 0xB5, 0xA8)),
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "json" | "toml" | "yaml" | "yml" | "html"
        | "css" | "c" | "cpp" | "h" | "go" | "java" | "sql" | "xml" => {
            (IconKind::FileCode, Color32::from_rgb(0x5E, 0x9B, 0xFF))
        }
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "csv" | "xlsx" | "pptx" | "epub" => {
            (IconKind::FileText, p.accent)
        }
        _ => (IconKind::File, p.text_secondary),
    }
}

fn dl_action_icon_btn(
    ui: &mut Ui,
    p: &Palette,
    _id: impl std::hash::Hash + std::fmt::Debug,
    kind: IconKind,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), p.surface_hover);
    }
    let tint = if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    icons::paint_sized(ui.painter(), rect.center(), kind, 15.0, tint);
    resp.on_hover_text(tooltip)
}

pub(crate) fn show_downloads_page(
    ui: &mut Ui,
    p: &Palette,
    downloads: &[DownloadEntry],
    page_state: &mut InternalPageState,
    actions: &mut Vec<UiAction>,
) {
    // Full-width top header bar: "Download history" | centered search | "Clear all"
    Frame::new()
        .inner_margin(Margin::symmetric(24, 16))
        .show(ui, |ui| {
            let full_w = ui.available_width();
            let search_w = (full_w - 300.0).clamp(200.0, 520.0);
            let row_h = 36.0;
            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, row_h), Sense::hover());

            // Left title
            ui.painter().text(
                pos2(row_rect.left(), row_rect.center().y),
                Align2::LEFT_CENTER,
                "Download history",
                FontId::proportional(17.5),
                p.text_primary,
            );

            // Centered search pill
            let search_rect = Rect::from_center_size(
                pos2(row_rect.center().x, row_rect.center().y),
                Vec2::new(search_w, 34.0),
            );
            let search_id = Id::unique("downloads_search_input");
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
                TextEdit::singleline(&mut page_state.downloads_filter)
                    .id(search_id)
                    .frame(Frame::NONE)
                    .font(FontId::proportional(13.0))
                    .align(Align2::LEFT_CENTER)
                    .hint_text("Search download history")
                    .desired_width(f32::INFINITY),
            );
            if resp.hovered() || resp.has_focus() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }

            // Right "Clear all" outlined button
            let clear_w = 82.0;
            let clear_rect = Rect::from_center_size(
                pos2(row_rect.right() - clear_w * 0.5, row_rect.center().y),
                Vec2::new(clear_w, 32.0),
            );
            let clear_resp =
                ui.interact(clear_rect, Id::unique("dl_clear_all_btn"), Sense::click());
            let clear_bg = if clear_resp.hovered() {
                p.surface_hover
            } else {
                p.surface_elevated
            };
            ui.painter().rect(
                clear_rect,
                CornerRadius::same(7),
                clear_bg,
                Stroke::new(
                    1.0,
                    if clear_resp.hovered() {
                        p.danger
                    } else {
                        p.border_contrast
                    },
                ),
                StrokeKind::Inside,
            );
            ui.painter().text(
                clear_rect.center(),
                Align2::CENTER_CENTER,
                "Clear all",
                FontId::proportional(12.5),
                if clear_resp.hovered() {
                    p.danger
                } else {
                    p.text_primary
                },
            );
            if clear_resp.clicked() && !downloads.is_empty() {
                actions.push(UiAction::ClearDownloads);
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

    ScrollArea::vertical()
        .id_salt(Id::unique("internal_downloads_scroll"))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    let avail = ui.available_width();
                    let col_w = avail.min(720.0);
                    let side_pad = ((avail - col_w) * 0.5).max(0.0);

                    ui.horizontal(|ui| {
                        if side_pad > 0.0 {
                            ui.add_space(side_pad);
                        }
                        ui.vertical(|ui| {
                            ui.set_width(col_w);

                            // Filter pills row (status + file type)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                for &sf in DownloadStatusFilter::ALL {
                                    let sel = page_state.downloads_status_filter == sf;
                                    if pill_btn(ui, p, sf.label(), sel).clicked() {
                                        page_state.downloads_status_filter = sf;
                                    }
                                }
                                ui.add_space(6.0);
                                let (dv, _) =
                                    ui.allocate_exact_size(Vec2::new(1.0, 18.0), Sense::hover());
                                ui.painter().line_segment(
                                    [
                                        pos2(dv.center().x, dv.top()),
                                        pos2(dv.center().x, dv.bottom()),
                                    ],
                                    Stroke::new(1.0, p.border_contrast),
                                );
                                ui.add_space(6.0);
                                for &tf in DownloadTypeFilter::ALL {
                                    let sel = page_state.downloads_type_filter == tf;
                                    if pill_btn(ui, p, tf.label(), sel).clicked() {
                                        page_state.downloads_type_filter = tf;
                                    }
                                }
                            });
                            ui.add_space(18.0);

                            let q = page_state.downloads_filter.trim().to_ascii_lowercase();
                            let filtered: Vec<&DownloadEntry> = downloads
                                .iter()
                                .filter(|dl| {
                                    let matches_q = q.is_empty()
                                        || dl.filename.to_ascii_lowercase().contains(&q)
                                        || dl.url.to_ascii_lowercase().contains(&q);
                                    if !matches_q {
                                        return false;
                                    }
                                    let is_del = dl.is_deleted();
                                    let matches_status = match page_state.downloads_status_filter {
                                        DownloadStatusFilter::All => true,
                                        DownloadStatusFilter::Completed => {
                                            dl.state == DownloadState::Completed && !is_del
                                        }
                                        DownloadStatusFilter::InProgress => {
                                            dl.state == DownloadState::InProgress
                                        }
                                        DownloadStatusFilter::Canceled => {
                                            dl.state == DownloadState::Canceled
                                        }
                                        DownloadStatusFilter::Deleted => is_del,
                                    };
                                    matches_status
                                        && page_state
                                            .downloads_type_filter
                                            .matches_filename(&dl.filename)
                                })
                                .collect();

                            if filtered.is_empty() {
                                Frame::new()
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(20, 28))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.vertical_centered(|ui| {
                                            let (icon_r, _) = ui.allocate_exact_size(
                                                Vec2::splat(32.0),
                                                Sense::hover(),
                                            );
                                            icons::paint_sized(
                                                ui.painter(),
                                                icon_r.center(),
                                                IconKind::Download,
                                                24.0,
                                                p.text_discarded,
                                            );
                                            ui.add_space(6.0);
                                            let msg = if downloads.is_empty() {
                                                "No downloads yet."
                                            } else {
                                                "No downloads match your current filter."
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

                            // Group downloads by formatted date header while preserving order
                            let mut groups: Vec<(String, Vec<&DownloadEntry>)> = Vec::new();
                            for dl in filtered {
                                let header = format_date_header(dl.timestamp_unix);
                                if let Some((_, items)) =
                                    groups.iter_mut().find(|(h, _)| h == &header)
                                {
                                    items.push(dl);
                                } else {
                                    groups.push((header, vec![dl]));
                                }
                            }

                            for (date_header, items) in groups {
                                ui.label(
                                    RichText::new(date_header)
                                        .size(12.5)
                                        .color(p.text_secondary),
                                );
                                ui.add_space(8.0);

                                for dl in items {
                                    show_download_card(ui, p, dl, actions);
                                    ui.add_space(8.0);
                                }
                                ui.add_space(12.0);
                            }
                        });
                    });
                });
        });
}

fn show_download_card(ui: &mut Ui, p: &Palette, dl: &DownloadEntry, actions: &mut Vec<UiAction>) {
    let is_deleted = dl.is_deleted();
    let is_canceled = dl.state == DownloadState::Canceled;
    let is_active = dl.state == DownloadState::InProgress;
    let file_exists = dl.state == DownloadState::Completed && !is_deleted;

    let card_h = if is_active { 66.0 } else { 56.0 };
    let card_w = ui.available_width();
    let (card_rect, card_resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());

    let hover_t = ui.ctx().animate_bool_with_time(
        Id::unique(("dl_card_hov", dl.id)),
        card_resp.hovered(),
        0.12,
    );
    let bg = lerp_color(p.surface_elevated, p.surface_hover, hover_t * 0.6);
    ui.painter().rect(
        card_rect,
        CornerRadius::same(10),
        bg,
        Stroke::new(1.0, p.border),
        StrokeKind::Inside,
    );

    // Left file-type icon badge
    let (icon_kind, raw_tint) = download_file_icon(&dl.filename, p);
    let icon_tint = if is_deleted || is_canceled {
        p.text_discarded
    } else {
        raw_tint
    };
    let badge_rect = Rect::from_center_size(
        pos2(card_rect.left() + 30.0, card_rect.center().y),
        Vec2::splat(30.0),
    );
    let badge_bg = Color32::from_rgba_unmultiplied(icon_tint.r(), icon_tint.g(), icon_tint.b(), 28);
    ui.painter()
        .rect_filled(badge_rect, CornerRadius::same(7), badge_bg);
    icons::paint_sized(
        ui.painter(),
        badge_rect.center(),
        icon_kind,
        17.0,
        icon_tint,
    );

    // Right-side action buttons area
    let action_area_w = if is_active {
        132.0
    } else if file_exists {
        104.0
    } else {
        72.0
    };
    let actions_rect = Rect::from_min_max(
        pos2(card_rect.right() - action_area_w - 10.0, card_rect.top()),
        pos2(card_rect.right() - 10.0, card_rect.bottom()),
    );
    let mut act_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(actions_rect)
            .layout(egui::Layout::right_to_left(Align::Center)),
    );
    act_ui.spacing_mut().item_spacing.x = 4.0;
    if dl_action_icon_btn(
        &mut act_ui,
        p,
        ("dl_rm", dl.id),
        IconKind::Close,
        "Remove from history",
    )
    .clicked()
    {
        actions.push(UiAction::RemoveDownload(dl.id));
    }
    if is_active {
        if dl.is_paused {
            if dl_action_icon_btn(&mut act_ui, p, ("dl_res", dl.id), IconKind::Play, "Resume")
                .clicked()
            {
                actions.push(UiAction::DownloadResume(dl.id));
            }
        } else if dl_action_icon_btn(&mut act_ui, p, ("dl_pau", dl.id), IconKind::Pause, "Pause")
            .clicked()
        {
            actions.push(UiAction::DownloadPause(dl.id));
        }
        if dl_action_icon_btn(
            &mut act_ui,
            p,
            ("dl_can", dl.id),
            IconKind::Close,
            "Cancel download",
        )
        .clicked()
        {
            actions.push(UiAction::DownloadCancel(dl.id));
        }
    } else if file_exists
        && dl_action_icon_btn(
            &mut act_ui,
            p,
            ("dl_dir", dl.id),
            IconKind::Folder,
            "Show in folder",
        )
        .clicked()
    {
        actions.push(UiAction::OpenDownloadFolder(dl.path.clone()));
    }
    if !dl.url.is_empty()
        && dl_action_icon_btn(
            &mut act_ui,
            p,
            ("dl_lnk", dl.id),
            IconKind::Link,
            "Copy download link",
        )
        .clicked()
    {
        actions.push(UiAction::ContextCopyText(dl.url.clone()));
    }

    // Center filename + status + optional progress bar
    let text_rect = Rect::from_min_max(
        pos2(badge_rect.right() + 14.0, card_rect.top() + 8.0),
        pos2(actions_rect.left() - 10.0, card_rect.bottom() - 8.0),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::left_to_right(Align::Center)),
    );
    text_ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let max_name_chars = 54;
            let short_name = if dl.filename.chars().count() > max_name_chars {
                format!(
                    "{}...",
                    dl.filename
                        .chars()
                        .take(max_name_chars - 3)
                        .collect::<String>()
                )
            } else {
                dl.filename.clone()
            };
            if file_exists {
                let mut rt = RichText::new(&short_name)
                    .size(13.0)
                    .underline()
                    .color(p.accent);
                if dl.filename.is_empty() {
                    rt = RichText::new("download").size(13.0).color(p.text_primary);
                }
                let link_resp = ui
                    .add(Button::new(rt).frame(false))
                    .on_hover_text(dl.path.to_string_lossy().as_ref());
                if link_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if link_resp.clicked() {
                    actions.push(UiAction::OpenDownloadFile(dl.path.clone()));
                }
            } else if is_deleted {
                ui.label(
                    RichText::new(&short_name)
                        .size(13.0)
                        .strikethrough()
                        .color(p.text_discarded),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Deleted").size(12.0).color(p.text_secondary));
            } else if is_canceled {
                ui.label(
                    RichText::new(&short_name)
                        .size(13.0)
                        .color(p.text_secondary),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Canceled").size(12.0).color(p.text_discarded));
            } else {
                ui.label(RichText::new(&short_name).size(13.0).color(p.text_primary));
                if dl.is_paused {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Paused").size(11.5).color(p.text_secondary));
                }
            }
        });

        if is_active {
            ui.add_space(4.0);
            let bar_w = ui.available_width().max(80.0);
            let (bar_r, _) = ui.allocate_exact_size(Vec2::new(bar_w, 4.0), Sense::hover());
            paint_download_progress_bar(ui, bar_r, dl, p);
            ui.add_space(2.0);
            let meta = format_download_meta(dl);
            ui.label(RichText::new(meta).size(11.0).color(p.text_secondary));
        }
    });
}
