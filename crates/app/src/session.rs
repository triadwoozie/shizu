//! Session snapshot/restore and omnibox URL normalization helpers extracted from `main.rs`.

use core::{BrowserState, TabLifecycle, WorkspaceId};

use crate::config::SearchEngine;
use crate::storage::{
    SessionEssential, SessionSnapshot, SessionTab, SessionTabGroup, SessionWorkspace,
};
use crate::ui::internal_pages::{parse_internal_url, InternalPage};

/// Parses omnibox quick-search bang prefixes (`@g`, `@yt`, `@gh`, `@ddg`).
/// Returns `Some((engine_label, target_url))` when a bang matches.
#[must_use]
pub(crate) fn parse_search_bang(raw: &str) -> Option<(&'static str, String)> {
    let trimmed = raw.trim();
    let (prefix, rest) = trimmed.split_once(char::is_whitespace)?;
    let query = rest.trim();
    if query.is_empty() {
        return None;
    }
    let encoded = percent_encode_query(query);
    match prefix.to_ascii_lowercase().as_str() {
        "@g" => Some((
            "Google",
            format!("https://www.google.com/search?q={encoded}"),
        )),
        "@yt" => Some((
            "YouTube",
            format!("https://www.youtube.com/results?search_query={encoded}"),
        )),
        "@gh" => Some(("GitHub", format!("https://github.com/search?q={encoded}"))),
        "@ddg" => Some(("DDG", format!("https://duckduckgo.com/?q={encoded}"))),
        _ => None,
    }
}

pub(crate) fn normalize_or_search_url(raw: &str, engine: SearchEngine) -> String {
    if let Some((_, url)) = parse_search_bang(raw) {
        return url;
    }
    if raw.contains("://") {
        return raw.to_owned();
    }
    if !raw.contains(' ') {
        if raw.starts_with("localhost") || raw.starts_with("127.0.0.1") {
            return format!("http://{raw}");
        }
        if raw.contains('.') {
            return format!("https://{raw}");
        }
    }
    engine.search_url(&percent_encode_query(raw))
}

pub(crate) fn internal_title(url: &str) -> String {
    match parse_internal_url(url) {
        Some(InternalPage::Settings) => "Settings".to_owned(),
        Some(InternalPage::Extensions) => "Extensions".to_owned(),
        Some(InternalPage::Bookmarks) => "Bookmarks".to_owned(),
        Some(InternalPage::History) => "History".to_owned(),
        Some(InternalPage::Downloads) => "Downloads".to_owned(),
        Some(InternalPage::Discards) => "Tab Discards".to_owned(),
        Some(InternalPage::Gpu) => "GPU & System".to_owned(),
        Some(InternalPage::About) => "Internal URLs".to_owned(),
        Some(InternalPage::Updates) => "Updates".to_owned(),
        Some(InternalPage::Welcome) => "Welcome".to_owned(),
        Some(InternalPage::Mods) => "Mods".to_owned(),
        Some(InternalPage::Invaders) => "Invaders".to_owned(),
        None => url.to_owned(),
    }
}

pub(crate) fn percent_encode_query(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

pub(crate) fn display_title_from_url(url: &str) -> String {
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let stripped = stripped.strip_prefix("www.").unwrap_or(stripped);
    let host = stripped.split('/').next().unwrap_or(stripped);
    let name = host.split('.').next().unwrap_or(host);
    if name.is_empty() {
        return stripped.trim_end_matches('/').to_owned();
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(name.len());
    for c in first.to_uppercase() {
        out.push(c);
    }
    out.push_str(chars.as_str());
    out
}

pub(crate) fn active_tab_url(state: &BrowserState) -> String {
    state
        .active_tab_id()
        .and_then(|id| state.tab(id))
        .map(|t| t.url.clone())
        .unwrap_or_default()
}

pub(crate) fn snapshot_from_state(
    state: &BrowserState,
    restore_on_startup: bool,
) -> SessionSnapshot {
    snapshot_from_state_with_clean_exit(state, restore_on_startup, false)
}

pub(crate) fn snapshot_from_state_with_clean_exit(
    state: &BrowserState,
    restore_on_startup: bool,
    clean_exit: bool,
) -> SessionSnapshot {
    snapshot_from_state_with_groups(state, restore_on_startup, clean_exit, &[])
}

pub(crate) fn snapshot_from_state_with_groups(
    state: &BrowserState,
    restore_on_startup: bool,
    clean_exit: bool,
    groups: &[crate::ui::TabGroup],
) -> SessionSnapshot {
    let active_ws_id = state.active_workspace_id();
    let mut active_workspace_index = 0;
    let mut workspaces = Vec::new();

    for (idx, ws) in state.workspaces().enumerate() {
        if ws.id == active_ws_id {
            active_workspace_index = idx;
        }
        let mut tabs = Vec::new();
        let mut active_tab_index = None;
        for (t_idx, &tid) in ws.tab_ids.iter().enumerate() {
            if ws.active_tab == Some(tid) {
                active_tab_index = Some(t_idx);
            }
            if let Some(tab) = state.tab(tid) {
                tabs.push(SessionTab {
                    title: tab.title.clone(),
                    url: tab.url.clone(),
                    protected: tab.protection.has_dirty_forms,
                });
            }
        }
        let mut tab_groups = Vec::new();
        for g in groups {
            let tab_indices: Vec<usize> = g
                .tab_ids
                .iter()
                .filter_map(|tid| ws.tab_ids.iter().position(|id| id == tid))
                .collect();
            if !tab_indices.is_empty() {
                tab_groups.push(SessionTabGroup {
                    id: g.id,
                    name: g.name.clone(),
                    color: g.color,
                    collapsed: g.collapsed,
                    tab_indices,
                });
            }
        }
        workspaces.push(SessionWorkspace {
            name: ws.name.clone(),
            tabs,
            active_tab_index,
            exempt_from_discard: ws.exempt_from_discard,
            tab_groups,
        });
    }

    let essentials = state
        .essentials()
        .iter()
        .map(|s| SessionEssential {
            index: s.index,
            title: s.title.clone(),
            url: s.url.clone(),
        })
        .collect();

    SessionSnapshot {
        workspaces,
        active_workspace_index,
        essentials,
        restore_on_startup,
        clean_exit,
    }
}

/// Returns `true` when `snap` contains at least one non-blank tab or multiple tabs worth restoring.
pub(crate) fn snapshot_has_restorable_tabs(snap: &SessionSnapshot) -> bool {
    let total_tabs: usize = snap.workspaces.iter().map(|w| w.tabs.len()).sum();
    if total_tabs > 1 {
        return true;
    }
    snap.workspaces
        .iter()
        .flat_map(|w| w.tabs.iter())
        .any(|t| !t.url.trim().is_empty())
}

/// Returns `true` when the previous run exited uncleanly (crash/kill) with restorable tabs.
pub(crate) fn should_auto_restore_on_crash(snap: &SessionSnapshot) -> bool {
    !snap.clean_exit && snapshot_has_restorable_tabs(snap)
}

/// Restores `snap`'s tabs into `state` (replacing a lone unmodified blank tab if present,
/// or appending into the active workspace otherwise), activating the previously active tab.
pub(crate) fn restore_last_closed_session_into(
    state: &mut BrowserState,
    snap: SessionSnapshot,
) -> bool {
    let flat_tabs: Vec<(SessionTab, bool)> = {
        let active_ws = snap
            .workspaces
            .get(snap.active_workspace_index)
            .or_else(|| snap.workspaces.first());
        let mut out = Vec::new();
        for (ws_idx, ws_snap) in snap.workspaces.iter().enumerate() {
            let is_active_ws = active_ws.is_some_and(|_| ws_idx == snap.active_workspace_index)
                || (snap.active_workspace_index >= snap.workspaces.len() && ws_idx == 0);
            for (t_idx, t_snap) in ws_snap.tabs.iter().enumerate() {
                let is_active = is_active_ws && ws_snap.active_tab_index == Some(t_idx);
                out.push((t_snap.clone(), is_active));
            }
        }
        out
    };
    if flat_tabs.is_empty() {
        return false;
    }

    let only_blank_tab_id = {
        let mut iter = state.tabs();
        match (iter.next(), iter.next()) {
            (Some(only), None) if only.url.trim().is_empty() => Some(only.id),
            _ => None,
        }
    };

    let target_ws = state.active_workspace_id();
    let mut activated_any = false;
    let mut last_opened = None;
    for (t_snap, is_active) in flat_tabs {
        if let Some(tid) = state.open_tab(target_ws, &t_snap.title, &t_snap.url, is_active) {
            if let Some(tab) = state.tab_mut(tid) {
                tab.protection.has_dirty_forms = t_snap.protected;
            }
            if is_active {
                activated_any = true;
            }
            last_opened = Some(tid);
        }
    }
    if !activated_any {
        if let Some(tid) = last_opened {
            state.activate_tab(tid);
        }
    }
    if let Some(blank_id) = only_blank_tab_id {
        state.close_tab(blank_id);
    }
    true
}

/// Reopens the most recently closed same-run tab (LIFO), falling back to consuming
/// and restoring `last_closed_session` once if the same-run stack is empty.
pub(crate) fn reopen_closed_tab_or_session(
    state: &mut BrowserState,
    recently_closed: &mut Vec<(WorkspaceId, String, String)>,
    last_closed_session: &mut Option<SessionSnapshot>,
) -> bool {
    if let Some((ws_id, title, url)) = recently_closed.pop() {
        let target_ws = if state.workspace(ws_id).is_some() {
            ws_id
        } else {
            state.active_workspace_id()
        };
        state.switch_workspace(target_ws);
        state.open_tab(target_ws, title, url, true);
        return true;
    }
    if let Some(snap) = last_closed_session.take() {
        return restore_last_closed_session_into(state, snap);
    }
    false
}

pub(crate) fn restore_state_from_snapshot(snap: SessionSnapshot) -> BrowserState {
    let first_name = snap
        .workspaces
        .first()
        .map_or("Workspace 1", |w| w.name.as_str());
    let mut state = BrowserState::new(first_name);
    let mut ws_ids = vec![state.active_workspace_id()];

    for ws_snap in snap.workspaces.iter().skip(1) {
        ws_ids.push(state.create_workspace(&ws_snap.name));
    }

    for (ws_idx, ws_snap) in snap.workspaces.iter().enumerate() {
        let ws_id = ws_ids[ws_idx];
        if ws_snap.exempt_from_discard {
            state.set_workspace_discard_exempt(ws_id, true);
        }
        for (t_idx, t_snap) in ws_snap.tabs.iter().enumerate() {
            let is_ws_active_tab = ws_snap.active_tab_index == Some(t_idx);
            if let Some(tid) = state.open_tab(ws_id, &t_snap.title, &t_snap.url, is_ws_active_tab) {
                if let Some(tab) = state.tab_mut(tid) {
                    tab.protection.has_dirty_forms = t_snap.protected;
                    // Keep non-active restored tabs lazily Discarded so startup stays instant.
                    if !(ws_idx == snap.active_workspace_index && is_ws_active_tab) {
                        tab.lifecycle = TabLifecycle::Discarded;
                    }
                }
            }
        }
    }

    if let Some(&target_ws) = ws_ids.get(snap.active_workspace_index) {
        state.switch_workspace(target_ws);
    }

    for ess in snap.essentials {
        state.set_essential(ess.index, ess.title, ess.url, None);
    }

    state
}

/// Returns `false` for private tabs or empty/internal URLs so they are excluded from history.
#[must_use]
pub(crate) fn should_record_history_entry(is_private: bool, url: &str) -> bool {
    !is_private && !url.trim().is_empty() && parse_internal_url(url).is_none()
}

/// Removes private/incognito tab URLs from a `SessionSnapshot` so they are never persisted
/// to `session.json` or crash recovery.
pub(crate) fn strip_private_tabs_from_snapshot(
    snap: &mut SessionSnapshot,
    private_urls: &std::collections::HashSet<String>,
) {
    if private_urls.is_empty() {
        return;
    }
    for ws in &mut snap.workspaces {
        ws.tabs.retain(|t| !private_urls.contains(&t.url));
        if ws.tabs.is_empty() {
            ws.active_tab_index = None;
        } else if ws.active_tab_index.is_some_and(|i| i >= ws.tabs.len()) {
            ws.active_tab_index = Some(ws.tabs.len() - 1);
        }
    }
}

pub(crate) fn should_use_session_persistence(
    is_incognito: bool,
    is_secondary_window: bool,
) -> bool {
    !is_incognito && !is_secondary_window
}

pub(crate) fn default_new_tab_title(is_incognito: bool) -> &'static str {
    if is_incognito {
        "New Private Tab"
    } else {
        "New Tab"
    }
}

pub(crate) fn restore_groups_from_snapshot(
    state: &BrowserState,
    snap: &SessionSnapshot,
) -> (Vec<crate::ui::TabGroup>, u64) {
    let mut out = Vec::new();
    let mut max_id = 0u64;
    for (ws_idx, ws_snap) in snap.workspaces.iter().enumerate() {
        let Some(ws) = state.workspaces().nth(ws_idx) else {
            continue;
        };
        for gs in &ws_snap.tab_groups {
            let tab_ids: Vec<core::TabId> = gs
                .tab_indices
                .iter()
                .filter_map(|&ti| ws.tab_ids.get(ti).copied())
                .collect();
            if tab_ids.is_empty() {
                continue;
            }
            max_id = max_id.max(gs.id);
            out.push(crate::ui::TabGroup {
                id: gs.id,
                name: gs.name.clone(),
                color: gs.color,
                collapsed: gs.collapsed,
                tab_ids,
            });
        }
    }
    (out, max_id)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn assign_tab_to_group(
    groups: &mut Vec<crate::ui::TabGroup>,
    tab_id: core::TabId,
    group_id: u64,
) {
    for g in groups.iter_mut() {
        g.tab_ids.retain(|id| *id != tab_id);
    }
    if let Some(target) = groups.iter_mut().find(|g| g.id == group_id) {
        if !target.tab_ids.contains(&tab_id) {
            target.tab_ids.push(tab_id);
        }
    }
    groups.retain(|g| !g.tab_ids.is_empty());
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn remove_tab_from_groups(groups: &mut Vec<crate::ui::TabGroup>, tab_id: core::TabId) {
    for g in groups.iter_mut() {
        g.tab_ids.retain(|id| *id != tab_id);
    }
    groups.retain(|g| !g.tab_ids.is_empty());
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn toggle_group_collapsed(groups: &mut [crate::ui::TabGroup], group_id: u64) {
    if let Some(g) = groups.iter_mut().find(|g| g.id == group_id) {
        g.collapsed = !g.collapsed;
    }
}

pub(crate) fn clean_initial_state_for_window(is_incognito: bool) -> BrowserState {
    let mut state = BrowserState::new("Workspace 1");
    let ws = state.active_workspace_id();
    state.open_tab(ws, default_new_tab_title(is_incognito), "", true);
    state
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn clean_initial_state() -> BrowserState {
    clean_initial_state_for_window(false)
}

/// Classifies dropped text into a navigable URL or search query, returning `None` if blank.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn classify_dropped_text_url(text: &str, engine: SearchEngine) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(normalize_or_search_url(trimmed, engine))
}

/// Builds a `Translate to English` URL for selected text (preferred) or the current page URL.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn build_translate_url(selection_text: &str, page_url: &str) -> Option<String> {
    let sel = selection_text.trim();
    if !sel.is_empty() {
        let encoded = percent_encode_query(sel);
        return Some(format!(
            "https://translate.google.com/?sl=auto&tl=en&text={encoded}&op=translate"
        ));
    }
    let page = page_url.trim();
    if page.starts_with("http://") || page.starts_with("https://") {
        let encoded = percent_encode_query(page);
        return Some(format!(
            "https://translate.google.com/translate?sl=auto&tl=en&u={encoded}"
        ));
    }
    None
}

/// Builds a native `Search by Image` URL for an image's `http(s)` source URL.
#[must_use]
pub(crate) fn build_search_by_image_url(src_url: &str) -> Option<String> {
    let trimmed = src_url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return None;
    }
    let encoded = percent_encode_query(trimmed);
    Some(format!("https://lens.google.com/uploadbyurl?url={encoded}"))
}

/// Which side of the viewport a dragged tab is targeting for Split View.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitDropSide {
    Left,
    Right,
}

/// Detects whether `pos` falls inside the outer 25% left/right Split View drop zones.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn split_drop_zone(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    px: f32,
    py: f32,
) -> Option<SplitDropSide> {
    let w = right - left;
    if w <= 1.0 || py < top || py > bottom || px < left || px > right {
        return None;
    }
    let edge = w * 0.25;
    if px <= left + edge {
        Some(SplitDropSide::Left)
    } else if px >= right - edge {
        Some(SplitDropSide::Right)
    } else {
        None
    }
}

/// Clamps Split View divider ratio cleanly to `0.25..=0.75`.
#[must_use]
pub(crate) fn clamp_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.25, 0.75)
    } else {
        0.5
    }
}

/// Partitions a viewport rectangle into non-overlapping `(left, divider, right)` rects
/// matching `ratio` (clamped `0.25..=0.75`). Each array is `[left, top, right, bottom]`.
#[must_use]
pub(crate) fn compute_split_pane_rects(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    ratio: f32,
    divider_px: f32,
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let w = (right - left).max(1.0);
    let r = clamp_split_ratio(ratio);
    let half_div = divider_px.max(1.0) * 0.5;
    let split_x = (left + w * r).clamp(left + half_div, right - half_div);
    (
        [left, top, (split_x - half_div).max(left), bottom],
        [split_x - half_div, top, split_x + half_div, bottom],
        [(split_x + half_div).min(right), top, right, bottom],
    )
}

/// Cycles cleanly across all three tab layout modes so users can never get stuck in one mode.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn next_tab_layout(current: crate::config::TabLayout) -> crate::config::TabLayout {
    use crate::config::TabLayout;
    match current {
        TabLayout::TopbarWithVerticalTabs => TabLayout::HorizontalTopBar,
        TabLayout::HorizontalTopBar => TabLayout::VerticalSidebar,
        TabLayout::VerticalSidebar => TabLayout::TopbarWithVerticalTabs,
    }
}

/// Typed load error category rendered natively instead of auto-launching Invaders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageErrorKind {
    #[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
    NoInternet,
    NotFound,
}

/// Classifies a Chromium `Errorcode` name into a native error page kind.
/// Returns `None` for `ERR_ABORTED` and non-navigation errors.
#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
#[must_use]
pub(crate) fn classify_load_error_code(code_name: &str) -> Option<PageErrorKind> {
    match code_name {
        "ERR_ABORTED" => None,
        "ERR_INTERNET_DISCONNECTED" | "ERR_NETWORK_CHANGED" | "ERR_NETWORK_IO_SUSPENDED" => {
            Some(PageErrorKind::NoInternet)
        }
        "ERR_NAME_NOT_RESOLVED"
        | "ERR_NAME_RESOLUTION_FAILED"
        | "ERR_CONNECTION_REFUSED"
        | "ERR_CONNECTION_TIMED_OUT"
        | "ERR_CONNECTION_FAILED"
        | "ERR_ADDRESS_UNREACHABLE"
        | "ERR_INVALID_URL" => Some(PageErrorKind::NotFound),
        _ => None,
    }
}

/// Returns `true` only when the Invaders easter egg should launch from an error page.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn should_launch_invaders_on_key(
    has_page_error: bool,
    url_bar_focused: bool,
    is_space: bool,
) -> bool {
    has_page_error && !url_bar_focused && is_space
}

/// Which pane in Split View currently has input focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SplitPane {
    #[default]
    Primary,
    #[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
    Secondary,
}

/// Routes a viewport-relative pointer coordinate `(px, py)` to its Split View pane
/// and returns `(pane, pane_local_x, pane_local_y)`.
#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
#[must_use]
pub(crate) fn route_split_pointer(
    vp_left: f32,
    vp_top: f32,
    vp_right: f32,
    ratio: f32,
    px: f32,
    py: f32,
) -> (SplitPane, i32, i32) {
    let w = (vp_right - vp_left).max(1.0);
    let split_x = vp_left + w * clamp_split_ratio(ratio);
    let local_y = (py - vp_top).round() as i32;
    if px >= split_x {
        (SplitPane::Secondary, (px - split_x).round() as i32, local_y)
    } else {
        (SplitPane::Primary, (px - vp_left).round() as i32, local_y)
    }
}

/// Always builds a real search-engine URL for a failed navigation host/query
/// (never returning the broken hostname as a direct URL).
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn build_error_search_url(failed_url: &str, engine: SearchEngine) -> String {
    let q = failed_url
        .strip_prefix("https://")
        .or_else(|| failed_url.strip_prefix("http://"))
        .unwrap_or(failed_url)
        .trim_end_matches('/');
    engine.search_url(&percent_encode_query(q))
}

/// Computes the target insertion index when reordering a bookmark folder from `from` to `to`.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub(crate) fn reorder_index(len: usize, from: usize, to: usize) -> Option<usize> {
    if len == 0 || from >= len || to >= len || from == to {
        return None;
    }
    Some(to)
}
