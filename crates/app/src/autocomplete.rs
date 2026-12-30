//! Asynchronous omnibox autocomplete with frecency ranking, inline URL autofill,
//! debounced live suggestions, and bolded match highlighting.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core::{BrowserState, TabId};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    pos2, Area, Color32, Context, CornerRadius, FontId, Frame, Id, Margin, Order, Rect, Stroke,
    Vec2,
};

use crate::config::SearchEngine;
use crate::storage::{Bookmark, HistoryEntry};
use crate::theme::{lerp_color, Palette, CHROME_RADIUS};
use crate::ui::icons::{self, IconKind};
use crate::ui::UiAction;

const INTERNAL_PAGES: &[(&str, &str)] = &[
    ("Settings", "browser://settings"),
    ("Bookmarks", "browser://bookmarks"),
    ("History", "browser://history"),
    ("Downloads", "browser://downloads"),
    ("Tab Discards", "browser://discards"),
    ("GPU & System", "browser://gpu"),
    ("About Internal URLs", "browser://about"),
];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    PrimaryAction,
    OpenTab(TabId),
    Bookmark,
    History,
    Internal,
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OmniboxSuggestion {
    pub kind: SuggestionKind,
    pub title: String,
    pub url: String,
    pub display_url: String,
}

/// Parses OpenSearch/DuckDuckGo/Brave JSON suggestion format: `["query", ["s1", "s2", ...]]`.
#[must_use]
pub fn parse_opensearch_suggestions(raw: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let Some(items) = arr.get(1).and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .take(5)
        .collect()
}

fn stripped_host_path(url: &str) -> String {
    let s = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    s.strip_prefix("www.").unwrap_or(s).to_owned()
}

#[inline]
fn stripped_host_path_slice(url: &str) -> &str {
    let bytes = url.as_bytes();
    let after_scheme = if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        &url[8..]
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        &url[7..]
    } else {
        url
    };
    let ab = after_scheme.as_bytes();
    if ab.len() >= 4 && ab[..4].eq_ignore_ascii_case(b"www.") {
        &after_scheme[4..]
    } else {
        after_scheme
    }
}

#[inline]
fn starts_with_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let hb = haystack.as_bytes();
    hb.len() >= needle_lower.len() && hb[..needle_lower.len()].eq_ignore_ascii_case(needle_lower)
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let n = needle_lower.len();
    if n == 0 {
        return true;
    }
    let hb = haystack.as_bytes();
    if hb.len() < n {
        return false;
    }
    hb.windows(n).any(|w| w.eq_ignore_ascii_case(needle_lower))
}

fn match_score(query_lower: &[u8], title: &str, url: &str, base_bonus: i32) -> Option<i32> {
    let host = stripped_host_path_slice(url);

    let text_score = if starts_with_ascii_ci(host, query_lower)
        || starts_with_ascii_ci(url, query_lower)
    {
        100
    } else if starts_with_ascii_ci(title, query_lower) {
        70
    } else if contains_ascii_ci(host, query_lower) || contains_ascii_ci(url, query_lower) {
        40
    } else if contains_ascii_ci(title, query_lower) {
        25
    } else {
        return None;
    };

    Some(text_score + base_bonus)
}

/// Builds frecency-ranked local suggestions from open tabs, bookmarks, history, and `browser://` pages.
#[allow(dead_code)]
#[must_use]
pub fn build_local_suggestions(
    query: &str,
    state: &BrowserState,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
) -> Vec<OmniboxSuggestion> {
    build_local_suggestions_filtered(query, state, bookmarks, history, true, true, true)
}

/// Builds frecency-ranked local suggestions respecting Settings > Appearance toggles.
#[must_use]
pub fn build_local_suggestions_filtered<'a>(
    query: &str,
    state: &'a BrowserState,
    bookmarks: &'a [Bookmark],
    history: &'a [HistoryEntry],
    include_history: bool,
    include_bookmarks: bool,
    include_open_tabs: bool,
) -> Vec<OmniboxSuggestion> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let qb = q.as_bytes();

    let mut scored: Vec<(i32, OmniboxSuggestion)> = Vec::new();
    let mut seen_urls: HashSet<&'a str> = HashSet::new();

    for &(title, url) in INTERNAL_PAGES {
        if let Some(score) = match_score(qb, title, url, 15) {
            if seen_urls.insert(url) {
                scored.push((
                    score,
                    OmniboxSuggestion {
                        kind: SuggestionKind::Internal,
                        title: title.to_owned(),
                        url: url.to_owned(),
                        display_url: url.to_owned(),
                    },
                ));
            }
        }
    }

    if include_bookmarks {
        for bm in bookmarks {
            if let Some(score) = match_score(qb, &bm.title, &bm.url, 30) {
                if seen_urls.insert(bm.url.as_str()) {
                    scored.push((
                        score,
                        OmniboxSuggestion {
                            kind: SuggestionKind::Bookmark,
                            title: bm.title.clone(),
                            url: bm.url.clone(),
                            display_url: bm.url.clone(),
                        },
                    ));
                }
            }
        }
    }

    if include_open_tabs {
        for tab in state.tabs() {
            if tab.url.is_empty() {
                continue;
            }
            if let Some(score) = match_score(qb, &tab.title, &tab.url, 20) {
                if seen_urls.insert(tab.url.as_str()) {
                    scored.push((
                        score,
                        OmniboxSuggestion {
                            kind: SuggestionKind::OpenTab(tab.id),
                            title: tab.title.clone(),
                            url: tab.url.clone(),
                            display_url: format!("Switch to tab ({})", tab.url),
                        },
                    ));
                }
            }
        }
    }

    if include_history && !history.is_empty() {
        let mut counts: HashMap<&str, i32> = HashMap::with_capacity(history.len().min(512));
        for h in history {
            *counts.entry(h.url.as_str()).or_insert(0) += 1;
        }
        let total = history.len().max(1) as f32;
        for (idx, h) in history.iter().enumerate().rev() {
            if seen_urls.contains(h.url.as_str()) {
                continue;
            }
            let visit_bonus = (counts.get(h.url.as_str()).copied().unwrap_or(1) * 4).min(40);
            let recency_bonus = (((idx + 1) as f32 / total) * 20.0).round() as i32;
            if let Some(score) = match_score(qb, &h.title, &h.url, 10 + visit_bonus + recency_bonus) {
                seen_urls.insert(h.url.as_str());
                scored.push((
                    score,
                    OmniboxSuggestion {
                        kind: SuggestionKind::History,
                        title: h.title.clone(),
                        url: h.url.clone(),
                        display_url: h.url.clone(),
                    },
                ));
            }
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(6).map(|(_, s)| s).collect()
}

/// Returns an inline domain/URL completion (e.g. `you` -> `youtube.com/`) if a local match
/// starts with the user's typed prefix.
#[must_use]
pub fn inline_autofill_for(typed: &str, suggestions: &[OmniboxSuggestion]) -> Option<String> {
    let q = typed.trim();
    if q.len() < 2 || q.contains(' ') || q.contains("://") {
        return None;
    }
    let q_lower = q.to_ascii_lowercase();

    for s in suggestions {
        if matches!(
            s.kind,
            SuggestionKind::PrimaryAction | SuggestionKind::Search | SuggestionKind::Internal
        ) {
            continue;
        }
        let candidate = stripped_host_path(&s.url);
        let cand_lower = candidate.to_ascii_lowercase();
        if cand_lower.starts_with(&q_lower) && candidate.len() > q.len() {
            // Preserve the user's exact typed prefix case + append the matched suffix
            if let Some(host_only) = candidate.split('/').next() {
                if host_only.len() > q.len() && host_only.to_ascii_lowercase().starts_with(&q_lower) {
                    return Some(format!("{q}{}/", &host_only[q.len()..]));
                }
            }
            return Some(format!("{q}{}", &candidate[q.len()..]));
        }
    }
    None
}

/// Percent-encodes a query string for HTTP GET requests.
#[must_use]
pub fn encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn looks_like_url(raw: &str) -> bool {
    let t = raw.trim();
    !t.is_empty()
        && !t.contains(' ')
        && (t.contains("://")
            || t.starts_with("localhost")
            || (t.contains('.') && !t.ends_with('.')))
}

/// Mutable omnibox state owned by `BrowserApp`.
#[derive(Default)]
pub struct OmniboxState {
    pub open: bool,
    pub selected_idx: Option<usize>,
    pub last_query: String,
    pub remote_suggestions: Vec<String>,
    pending_remote: Arc<Mutex<Option<(u64, String, Vec<String>)>>>,
    generation: u64,
    pending_debounce: Option<(String, Instant)>,
    in_flight_gen: Option<u64>,
}

impl OmniboxState {
    pub fn reset(&mut self) {
        self.open = false;
        self.selected_idx = None;
        self.pending_debounce = None;
    }

    /// Drains completed background suggestions and triggers a debounced (~120ms) fetch.
    pub fn update(
        &mut self,
        ctx: &Context,
        query: &str,
        enabled: bool,
        engine: SearchEngine,
        custom_template: &str,
    ) {
        let ready = {
            let mut guard = self.pending_remote.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        if let Some((res_gen, _q, items)) = ready {
            if self.in_flight_gen == Some(res_gen) {
                self.in_flight_gen = None;
            }
            if res_gen == self.generation {
                self.remote_suggestions = items;
            }
        }

        let trimmed = query.trim();
        if trimmed != self.last_query {
            self.last_query = trimmed.to_owned();
            self.selected_idx = None;
            self.generation = self.generation.wrapping_add(1);
            if trimmed.is_empty() {
                self.remote_suggestions.clear();
                self.pending_debounce = None;
                return;
            }
            self.pending_debounce = Some((trimmed.to_owned(), Instant::now()));
        }

        if !enabled || trimmed.len() < 2 || trimmed.contains("://") {
            return;
        }

        if let Some((debounced_q, since)) = &self.pending_debounce {
            if debounced_q == trimmed && since.elapsed() >= Duration::from_millis(120) {
                let req_gen = self.generation;
                if self.in_flight_gen == Some(req_gen) {
                    return;
                }
                self.pending_debounce = None;
                self.in_flight_gen = Some(req_gen);

                let encoded = encode_query(trimmed);
                let suggest_url = match engine {
                    SearchEngine::BraveSearch => {
                        format!("https://search.brave.com/api/suggest?q={encoded}")
                    }
                    _ => format!("https://duckduckgo.com/ac/?q={encoded}&type=list"),
                };
                let _ = custom_template;

                let q_owned = trimmed.to_owned();
                let pending = Arc::clone(&self.pending_remote);
                let ctx_clone = ctx.clone();

                std::thread::spawn(move || {
                    let agent = ureq::Agent::config_builder()
                        .timeout_global(Some(Duration::from_secs(2)))
                        .build()
                        .new_agent();
                    let items = agent
                        .get(&suggest_url)
                        .call()
                        .ok()
                        .and_then(|r| r.into_body().read_to_string().ok())
                        .map(|body| parse_opensearch_suggestions(&body))
                        .unwrap_or_default();
                    if let Ok(mut guard) = pending.lock() {
                        *guard = Some((req_gen, q_owned, items));
                    }
                    ctx_clone.request_repaint();
                });
            } else {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
        }
    }

    /// Combines the instant Enter action row, local frecency matches, and live search suggestions.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn combined_suggestions(
        &self,
        query: &str,
        state: &BrowserState,
        bookmarks: &[Bookmark],
        history: &[HistoryEntry],
        engine: SearchEngine,
        custom_template: &str,
        include_history: bool,
        include_bookmarks: bool,
        include_open_tabs: bool,
        include_search: bool,
    ) -> Vec<OmniboxSuggestion> {
        let q = query.trim();
        if q.is_empty() {
            let mut list = Vec::new();
            let mut seen = std::collections::HashSet::new();
            if include_history {
                for h in history.iter().rev() {
                    if h.url.is_empty() || h.url.starts_with("browser://") {
                        continue;
                    }
                    if seen.insert(h.url.clone()) {
                        let title = if h.title.trim().is_empty() {
                            crate::ui::url_bar::format_display_url(&h.url)
                        } else {
                            h.title.clone()
                        };
                        list.push(OmniboxSuggestion {
                            kind: SuggestionKind::History,
                            title,
                            url: h.url.clone(),
                            display_url: crate::ui::url_bar::format_display_url(&h.url),
                        });
                        if list.len() >= 8 {
                            return list;
                        }
                    }
                }
            }
            if include_bookmarks {
                for b in bookmarks {
                    if b.url.is_empty() || b.url.starts_with("browser://") {
                        continue;
                    }
                    if seen.insert(b.url.clone()) {
                        list.push(OmniboxSuggestion {
                            kind: SuggestionKind::Bookmark,
                            title: b.title.clone(),
                            url: b.url.clone(),
                            display_url: crate::ui::url_bar::format_display_url(&b.url),
                        });
                        if list.len() >= 8 {
                            return list;
                        }
                    }
                }
            }
            return list;
        }

        let mut list = Vec::new();
        let primary = if looks_like_url(q) {
            OmniboxSuggestion {
                kind: SuggestionKind::PrimaryAction,
                title: q.to_owned(),
                url: q.to_owned(),
                display_url: "Navigate".to_owned(),
            }
        } else {
            let encoded = encode_query(q);
            OmniboxSuggestion {
                kind: SuggestionKind::PrimaryAction,
                title: q.to_owned(),
                url: engine.search_url_with_template(&encoded, custom_template),
                display_url: format!("Search {} for \"{}\"", engine.label(), q),
            }
        };
        list.push(primary);

        let local = build_local_suggestions_filtered(
            q,
            state,
            bookmarks,
            history,
            include_history,
            include_bookmarks,
            include_open_tabs,
        );
        list.extend(local);

        if include_search && !q.contains("://") {
            for s in &self.remote_suggestions {
                if list.len() >= 8 {
                    break;
                }
                if s.eq_ignore_ascii_case(q) {
                    continue;
                }
                let encoded = encode_query(s);
                let url = engine.search_url_with_template(&encoded, custom_template);
                if !list.iter().any(|existing| existing.title.eq_ignore_ascii_case(s)) {
                    list.push(OmniboxSuggestion {
                        kind: SuggestionKind::Search,
                        title: s.clone(),
                        url,
                        display_url: format!("Search {}", engine.label()),
                    });
                }
            }
        }
        list
    }
}

fn build_highlighted_job(
    text: &str,
    query: &str,
    base_color: Color32,
    highlight_color: Color32,
    max_width: f32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap = TextWrapping::truncate_at_width(max_width);
    let q = query.trim();
    if q.is_empty() {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: FontId::proportional(12.5),
                color: base_color,
                ..Default::default()
            },
        );
        return job;
    }

    let text_l = text.to_ascii_lowercase();
    let q_l = q.to_ascii_lowercase();
    if let Some(byte_idx) = text_l.find(&q_l) {
        let end_idx = (byte_idx + q_l.len()).min(text.len());
        if text.is_char_boundary(byte_idx) && text.is_char_boundary(end_idx) {
            if byte_idx > 0 {
                job.append(
                    &text[..byte_idx],
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(12.5),
                        color: base_color,
                        ..Default::default()
                    },
                );
            }
            job.append(
                &text[byte_idx..end_idx],
                0.0,
                TextFormat {
                    font_id: FontId::proportional(12.5),
                    color: highlight_color,
                    ..Default::default()
                },
            );
            if end_idx < text.len() {
                job.append(
                    &text[end_idx..],
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(12.5),
                        color: base_color,
                        ..Default::default()
                    },
                );
            }
            return job;
        }
    }

    job.append(
        text,
        0.0,
        TextFormat {
            font_id: FontId::proportional(12.5),
            color: base_color,
            ..Default::default()
        },
    );
    job
}

/// Renders the omnibox suggestion dropdown directly beneath `anchor_rect`.
pub fn show_omnibox_dropdown(
    ctx: &Context,
    anchor_rect: Rect,
    p: &Palette,
    query: &str,
    suggestions: &[OmniboxSuggestion],
    selected_idx: Option<usize>,
    url_draft: &mut String,
    omnibox: &mut OmniboxState,
    actions: &mut Vec<UiAction>,
) {
    if suggestions.is_empty() {
        return;
    }

    let bounds = ctx.content_rect();
    let outer_w = anchor_rect
        .width()
        .max(260.0)
        .min((bounds.width() - 16.0).max(260.0));
    let x = anchor_rect
        .left()
        .clamp(
            bounds.left() + 8.0,
            (bounds.right() - outer_w - 8.0).max(bounds.left() + 8.0),
        );
    let pos = pos2(x.round(), (anchor_rect.bottom() + 4.0).round());

    Area::new(Id::unique("omnibox_dropdown"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    // Frame adds 4px inner margin on each side + 1px stroke -> align outer edges flush with anchor_rect.
                    ui.set_width((outer_w - 10.0).max(240.0));
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                    let mut activated = false;
                    for (idx, item) in suggestions.iter().enumerate() {
                        let is_selected = selected_idx == Some(idx);
                        let (row_rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Sense::click(),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let hover_t = ui.ctx().animate_bool_with_time(
                            Id::unique(("omni_row", idx)),
                            resp.hovered() || is_selected,
                            0.12,
                        );
                        if hover_t > 0.01 {
                            let bg = if is_selected {
                                p.surface_active
                            } else {
                                lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t)
                            };
                            ui.painter().rect_filled(
                                row_rect,
                                CornerRadius::same(CHROME_RADIUS),
                                bg,
                            );
                        }

                        let icon = match item.kind {
                            SuggestionKind::PrimaryAction => {
                                if looks_like_url(&item.title) {
                                    IconKind::Globe
                                } else {
                                    IconKind::Search
                                }
                            }
                            SuggestionKind::OpenTab(_) => IconKind::ExternalLink,
                            SuggestionKind::Bookmark => IconKind::StarFilled,
                            SuggestionKind::History => IconKind::Clock,
                            SuggestionKind::Internal => IconKind::Sliders,
                            SuggestionKind::Search => IconKind::Search,
                        };
                        let icon_tint = if is_selected || item.kind == SuggestionKind::PrimaryAction
                        {
                            p.accent
                        } else {
                            p.text_secondary
                        };
                        icons::paint(
                            ui,
                            pos2((row_rect.left() + 14.0).round(), row_rect.center().y.round()),
                            icon,
                            icon_tint,
                        );

                        let title_left = row_rect.left() + 30.0;
                        let max_w = (row_rect.width() - 38.0).max(40.0);
                        let title_clip = Rect::from_min_size(
                            pos2(title_left, row_rect.top()),
                            Vec2::new(max_w, row_rect.height()),
                        );
                        let full_text = format!("{}  —  {}", item.title, item.display_url);
                        let job = build_highlighted_job(
                            &full_text,
                            query,
                            if is_selected { p.text_primary } else { p.text_secondary },
                            p.text_primary,
                            max_w,
                        );
                        let galley = ui.painter().layout_job(job);
                        let title_pos = pos2(
                            title_left.round(),
                            (row_rect.center().y - galley.size().y * 0.5).round(),
                        );
                        ui.painter()
                            .with_clip_rect(title_clip)
                            .galley(title_pos, galley, p.text_primary);

                        if !activated
                            && (resp.clicked() || resp.is_pointer_button_down_on())
                        {
                            activated = true;
                            match item.kind {
                                SuggestionKind::OpenTab(tab_id) => {
                                    actions.push(UiAction::ActivateTab(tab_id));
                                }
                                _ => {
                                    *url_draft = item.url.clone();
                                    actions.push(UiAction::NavigateUrl(item.url.clone()));
                                }
                            }
                            omnibox.reset();
                            ui.ctx().memory_mut(|m| m.surrender_focus(egui::Id::unique("compact_url_pill")));
                        }
                    }
                });
        });
}
