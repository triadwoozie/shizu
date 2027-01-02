//! Native in-page Translate bubble powered by `ureq` (no external tab redirect).

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use egui::{
    pos2, Area, Button, Color32, CornerRadius, Frame, Id, Key, Margin, Order, Rect, RichText,
    Stroke,
};

use crate::session::percent_encode_query;
use crate::theme::{Palette, CHROME_RADIUS, MODAL_RADIUS};
use crate::ui::UiAction;

/// Supported target languages shown in the Translate bubble selector.
pub const TARGET_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("ja", "Japanese"),
    ("zh-CN", "Chinese"),
    ("ko", "Korean"),
    ("pt", "Portuguese"),
    ("hi", "Hindi"),
    ("ru", "Russian"),
    ("ar", "Arabic"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TranslateViewTab {
    Detected,
    #[default]
    Translated,
}

/// Console message prefix used by the injected DOM text walker.
#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
pub const TR_CONSOLE_PREFIX: &str = "__SHIZU_TR__:";

/// Parses a `__SHIZU_TR__:[...]` console message emitted by [`build_extract_dom_js`].
#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
#[must_use]
pub fn parse_dom_extract_message(message: &str) -> Option<Vec<String>> {
    let json = message.strip_prefix(TR_CONSOLE_PREFIX)?;
    let vals: Vec<String> = serde_json::from_str(json).ok()?;
    Some(vals)
}

/// Returns JS that walks visible text nodes, stores originals for instant toggle-back,
/// and sends the extracted array back to Rust via `console.debug`.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[must_use]
pub fn build_extract_dom_js() -> &'static str {
    r#"(function(){
      var skip = {SCRIPT:1,STYLE:1,CODE:1,PRE:1,INPUT:1,TEXTAREA:1,NOSCRIPT:1,SVG:1};
      var nodes = [], orig = [];
      var w = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT, {
        acceptNode: function(n) {
          if (!n.parentElement || skip[n.parentElement.tagName]) return NodeFilter.FILTER_REJECT;
          var t = (n.nodeValue || '').trim();
          if (!t || t.length < 2) return NodeFilter.FILTER_REJECT;
          return NodeFilter.FILTER_ACCEPT;
        }
      });
      var cur;
      while ((cur = w.nextNode()) && nodes.length < 220) {
        nodes.push(cur);
        orig.push(cur.nodeValue);
      }
      window.__shizuTrNodes = nodes;
      window.__shizuTrOrig = orig;
      window.__shizuTrDone = orig.slice();
      console.debug('__SHIZU_TR__:' + JSON.stringify(orig));
    })();"#
}

/// Returns JS that applies a translated batch back into `window.__shizuTrNodes`.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[must_use]
pub fn build_apply_batch_js(start_idx: usize, texts: &[String]) -> String {
    let json = serde_json::to_string(texts).unwrap_or_else(|_| "[]".to_owned());
    format!(
        "(function(){{var a={json},n=window.__shizuTrNodes||[],d=window.__shizuTrDone||[];for(var i=0;i<a.length;i++){{var k={start_idx}+i;if(n[k]){{d[k]=a[i];n[k].nodeValue=a[i];}}}}window.__shizuTrDone=d;}})();"
    )
}

/// Returns JS that toggles every tracked DOM text node between original and translated text.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[must_use]
pub fn build_toggle_dom_js(show_translated: bool) -> &'static str {
    if show_translated {
        "(function(){var n=window.__shizuTrNodes||[],d=window.__shizuTrDone||[];for(var i=0;i<n.length;i++){if(n[i]&&d[i]!==undefined)n[i].nodeValue=d[i];}})();"
    } else {
        "(function(){var n=window.__shizuTrNodes||[],o=window.__shizuTrOrig||[];for(var i=0;i<n.length;i++){if(n[i]&&o[i]!==undefined)n[i].nodeValue=o[i];}})();"
    }
}

#[derive(Clone, Debug, Default)]
pub struct TranslateBubbleState {
    pub open: bool,
    pub is_selection: bool,
    pub view_tab: TranslateViewTab,
    pub target_lang: String,
    pub detected_lang: Option<String>,
    pub source_text: String,
    pub translated_text: String,
    pub loading: bool,
    pub error: Option<String>,
    pub page_done: usize,
    pub page_total: usize,
    pub pending_dom_toggle: Option<bool>,
    pub pending_retranslate_page: bool,
    pub pending_result: Arc<Mutex<Option<Result<(String, Option<String>), String>>>>,
    pub pending_page_batches: Arc<Mutex<Vec<(usize, Vec<String>, Option<String>)>>>,
    pub pending_page_error: Arc<Mutex<Option<String>>>,
}

impl TranslateBubbleState {
    #[allow(dead_code)]
    #[must_use]
    pub fn new() -> Self {
        Self {
            target_lang: "en".to_owned(),
            ..Default::default()
        }
    }

    pub fn target_label(&self) -> &str {
        TARGET_LANGUAGES
            .iter()
            .find(|(code, _)| *code == self.target_lang.as_str())
            .map_or("English", |(_, label)| *label)
    }

    /// Starts an asynchronous selection translation inside the floating bubble.
    pub fn start_selection(&mut self, ctx: egui::Context, text: String) {
        let trimmed = text.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        if self.target_lang.is_empty() {
            self.target_lang = "en".to_owned();
        }
        self.open = true;
        self.is_selection = true;
        self.view_tab = TranslateViewTab::Translated;
        self.source_text = trimmed.clone();
        self.translated_text.clear();
        self.detected_lang = None;
        self.error = None;
        self.loading = true;
        *self.pending_result.lock().unwrap() = None;

        let target = self.target_lang.clone();
        let slot = Arc::clone(&self.pending_result);
        thread::spawn(move || {
            let res = translate_text_blocking(&trimmed, &target);
            *slot.lock().unwrap() = Some(res);
            ctx.request_repaint();
        });
    }

    /// Opens the bubble in page-translation mode while awaiting extracted DOM nodes.
    pub fn start_page(&mut self, ctx: egui::Context, page_url: String) {
        if self.target_lang.is_empty() {
            self.target_lang = "en".to_owned();
        }
        self.open = true;
        self.is_selection = false;
        self.view_tab = TranslateViewTab::Translated;
        self.source_text = page_url;
        self.translated_text.clear();
        self.detected_lang = None;
        self.error = None;
        self.loading = true;
        self.page_done = 0;
        self.page_total = 0;
        self.pending_dom_toggle = None;
        self.pending_retranslate_page = false;
        self.pending_page_batches.lock().unwrap().clear();
        *self.pending_page_error.lock().unwrap() = None;
        ctx.request_repaint();
    }

    /// Starts translating extracted DOM text nodes in batches on a background thread.
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    pub fn begin_dom_translation(&mut self, ctx: egui::Context, texts: Vec<String>) {
        if texts.is_empty() {
            self.loading = false;
            self.error = Some("No translatable text found on this page.".to_owned());
            return;
        }
        self.page_total = texts.len();
        self.page_done = 0;
        self.loading = true;
        self.error = None;
        let target = self.target_lang.clone();
        let batches_slot = Arc::clone(&self.pending_page_batches);
        let err_slot = Arc::clone(&self.pending_page_error);
        let chunks = chunk_texts_for_translation(&texts, 900);
        thread::spawn(move || {
            const SEP: &str = "\n|||\n";
            for idxs in chunks {
                let Some(&start) = idxs.first() else {
                    continue;
                };
                let joined = idxs
                    .iter()
                    .map(|&i| texts[i].as_str())
                    .collect::<Vec<_>>()
                    .join(SEP);
                match translate_text_blocking(&joined, &target) {
                    Ok((translated, detected)) => {
                        let parts: Vec<String> = translated
                            .split("|||")
                            .map(|s| s.trim().to_owned())
                            .collect();
                        let aligned: Vec<String> = idxs
                            .iter()
                            .enumerate()
                            .map(|(pi, &orig_i)| {
                                parts
                                    .get(pi)
                                    .filter(|s| !s.is_empty())
                                    .cloned()
                                    .unwrap_or_else(|| texts[orig_i].clone())
                            })
                            .collect();
                        batches_slot
                            .lock()
                            .unwrap()
                            .push((start, aligned, detected));
                        ctx.request_repaint();
                    }
                    Err(err) => {
                        *err_slot.lock().unwrap() = Some(err);
                        ctx.request_repaint();
                        return;
                    }
                }
            }
        });
    }

    pub fn poll(&mut self) {
        if !self.is_selection {
            if let Some(err) = self.pending_page_error.lock().unwrap().take() {
                self.loading = false;
                self.error = Some(err);
            }
            return;
        }
        if !self.loading {
            return;
        }
        let result = self.pending_result.lock().unwrap().take();
        if let Some(res) = result {
            self.loading = false;
            match res {
                Ok((translated, detected)) => {
                    self.translated_text = translated;
                    self.detected_lang = detected;
                    self.error = None;
                }
                Err(err) => {
                    self.error = Some(err);
                }
            }
        }
    }
}

/// Parses the JSON array returned by `translate_a/single?client=gtx&sl=auto&tl=<lang>&dt=t`.
/// Returns `(translated_text, detected_source_lang)`.
pub fn parse_translate_single_json(raw: &str) -> Result<(String, Option<String>), String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid translate response: {e}"))?;
    let segments = val
        .get(0)
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Unexpected translate payload".to_owned())?;
    let mut out = String::new();
    for seg in segments {
        if let Some(chunk) = seg.get(0).and_then(|s| s.as_str()) {
            out.push_str(chunk);
        }
    }
    let detected = val
        .get(2)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok((out, detected))
}

/// Groups text indices into batches whose combined character length stays within `max_chars`.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub fn chunk_texts_for_translation(texts: &[String], max_chars: usize) -> Vec<Vec<usize>> {
    let limit = max_chars.max(1);
    let mut batches: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut cur_len = 0usize;
    for (idx, t) in texts.iter().enumerate() {
        let t_len = t.chars().count();
        if !current.is_empty() && cur_len + t_len > limit {
            batches.push(std::mem::take(&mut current));
            cur_len = 0;
        }
        current.push(idx);
        cur_len += t_len;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// Blocking HTTP call to `translate_a/single` via `ureq`.
pub fn translate_text_blocking(
    text: &str,
    target_lang: &str,
) -> Result<(String, Option<String>), String> {
    let encoded = percent_encode_query(text);
    let lang = percent_encode_query(target_lang);
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={lang}&dt=t&q={encoded}"
    );
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Translation unavailable: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading translation: {e}"))?;
    parse_translate_single_json(&body)
}

/// Renders the compact floating Translate bubble anchored at the top-right of `viewport_rect`.
pub fn show_translate_bubble(
    ctx: &egui::Context,
    p: &Palette,
    viewport_rect: Rect,
    state: &mut TranslateBubbleState,
    actions: &mut Vec<UiAction>,
) {
    if !state.open {
        return;
    }
    state.poll();

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return;
    }

    let pos = pos2(
        (viewport_rect.right() - 324.0).max(viewport_rect.left() + 8.0),
        viewport_rect.top() + 12.0,
    );
    let mut close = false;
    let mut retranslate = false;

    Area::new(Id::unique("in_page_translate_bubble"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(288.0);

                    // Two-tab pill header + target selector + close button.
                    ui.horizontal(|ui| {
                        let detected_label = state
                            .detected_lang
                            .clone()
                            .unwrap_or_else(|| "Detected Language".to_owned());
                        let target_label = state.target_label().to_owned();
                        let tabs = [
                            (TranslateViewTab::Detected, detected_label),
                            (TranslateViewTab::Translated, target_label),
                        ];
                        for (tab, label) in tabs {
                            let active = state.view_tab == tab;
                            let btn =
                                Button::new(RichText::new(label).size(11.5).color(if active {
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
                                .corner_radius(CornerRadius::same(10));
                            if ui.add(btn).clicked() && state.view_tab != tab {
                                state.view_tab = tab;
                                if !state.is_selection {
                                    state.pending_dom_toggle =
                                        Some(tab == TranslateViewTab::Translated);
                                }
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new("×").size(14.0).color(p.text_secondary),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .frame(false),
                                )
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Target:").size(11.0).color(p.text_secondary));
                        egui::ComboBox::from_id_salt(Id::unique("translate_target_lang"))
                            .selected_text(state.target_label())
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for &(code, name) in TARGET_LANGUAGES {
                                    if ui
                                        .selectable_label(state.target_lang == code, name)
                                        .clicked()
                                        && state.target_lang != code
                                    {
                                        state.target_lang = code.to_owned();
                                        retranslate = true;
                                    }
                                }
                            });
                    });

                    ui.add_space(8.0);
                    if state.loading {
                        let msg = if !state.is_selection && state.page_total > 0 {
                            format!("Translating {}/{}...", state.page_done, state.page_total)
                        } else if !state.is_selection {
                            "Extracting page text...".to_owned()
                        } else {
                            "Translating...".to_owned()
                        };
                        ui.label(RichText::new(msg).size(12.0).color(p.text_secondary));
                    } else if let Some(err) = &state.error {
                        ui.label(RichText::new(err).size(11.5).color(p.danger));
                    } else if state.is_selection {
                        let shown = match state.view_tab {
                            TranslateViewTab::Detected => state.source_text.as_str(),
                            TranslateViewTab::Translated => state.translated_text.as_str(),
                        };
                        ui.add(
                            egui::Label::new(RichText::new(shown).size(12.5).color(p.text_primary))
                                .wrap(),
                        );
                        ui.add_space(8.0);
                        if !shown.is_empty()
                            && ui
                                .add(
                                    Button::new(
                                        RichText::new("Copy").size(11.5).color(p.text_primary),
                                    )
                                    .fill(p.surface_elevated)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(CHROME_RADIUS)),
                                )
                                .clicked()
                        {
                            actions.push(UiAction::ContextCopyText(shown.to_owned()));
                        }
                    } else {
                        let info = match state.view_tab {
                            TranslateViewTab::Detected => "Showing original page text.".to_owned(),
                            TranslateViewTab::Translated if state.page_total > 0 => format!(
                                "Translated {} text blocks. Toggle above to compare.",
                                state.page_done
                            ),
                            TranslateViewTab::Translated => {
                                "Ready to translate this page.".to_owned()
                            }
                        };
                        ui.label(RichText::new(info).size(12.0).color(p.text_secondary));
                    }
                });
        });

    if retranslate {
        if state.is_selection {
            let src = state.source_text.clone();
            state.start_selection(ctx.clone(), src);
        } else {
            state.pending_retranslate_page = true;
        }
    }
    if close {
        state.open = false;
    }
}
