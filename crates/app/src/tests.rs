//! Fast offline unit & smoke test harness for `crates/app` (no display or network required).

use adblock_engine::AdblockEngine;
use core::BrowserState;

use crate::autocomplete::{build_local_suggestions, parse_opensearch_suggestions, SuggestionKind};
use crate::config::{
    load_settings_from, save_settings_to, SearchEngine, StartupBehavior, TabLayout, ThemeMode,
    UiConfig,
};
use crate::favicons::{sanitize_host, FaviconCache};
use crate::storage::{Bookmark, HistoryEntry};
use crate::{clean_initial_state, normalize_or_search_url};

#[test]
fn settings_json_round_trip_and_corrupt_fallback() {
    let tmp =
        std::env::temp_dir().join(format!("browser_test_settings_{}.json", std::process::id()));
    let _ = std::fs::remove_file(&tmp);

    // Missing file -> defaults
    let def = load_settings_from(&tmp);
    assert_eq!(def, UiConfig::default());

    // Round-trip modified settings
    let mut cfg = UiConfig::default();
    cfg.tab_layout = TabLayout::HorizontalTopBar;
    cfg.theme = ThemeMode::Dark;
    cfg.show_bookmarks_bar = true;
    cfg.startup_behavior = StartupBehavior::SpecificUrl;
    cfg.startup_url = "https://example.com".to_owned();
    cfg.search_engine = SearchEngine::BraveSearch;
    cfg.experimental_webgpu = false;
    cfg.set_zoom_for_host("github.com", 125);
    save_settings_to(&tmp, &cfg);

    let loaded = load_settings_from(&tmp);
    assert_eq!(loaded, cfg);
    assert_eq!(loaded.zoom_for_host("github.com"), 125);
    assert_eq!(loaded.zoom_for_host("other.org"), 100);

    // Corrupt JSON -> defaults without panic
    std::fs::write(&tmp, "{not valid json!!!").unwrap();
    assert_eq!(load_settings_from(&tmp), UiConfig::default());

    // Partial JSON migration -> missing fields use defaults
    std::fs::write(&tmp, r#"{"tab_layout": "HorizontalTopBar"}"#).unwrap();
    let migrated = load_settings_from(&tmp);
    assert_eq!(migrated.tab_layout, TabLayout::HorizontalTopBar);
    assert_eq!(migrated.lru_max_live_tabs, 6);

    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn omnibox_url_normalization_local_ranking_and_ddg_parsing() {
    assert_eq!(
        normalize_or_search_url("github.com", SearchEngine::DuckDuckGo),
        "https://github.com"
    );
    assert_eq!(
        normalize_or_search_url("localhost:8080", SearchEngine::DuckDuckGo),
        "http://localhost:8080"
    );
    assert_eq!(
        normalize_or_search_url("rust browser", SearchEngine::BraveSearch),
        "https://search.brave.com/search?q=rust+browser"
    );

    let mut state = BrowserState::new("Personal");
    let ws = state.active_workspace_id();
    state.open_tab(ws, "Rust Lang", "https://www.rust-lang.org", true);

    let bookmarks = vec![Bookmark {
        title: "Rust Docs".to_owned(),
        url: "https://doc.rust-lang.org".to_owned(),
        pinned_to_bar: true,
        icon_only: false,
        folder: None,
    }];
    let history = vec![HistoryEntry {
        title: "Crates.io".to_owned(),
        url: "https://crates.io".to_owned(),
        timestamp_unix: 0,
    }];

    let local = build_local_suggestions("rust", &state, &bookmarks, &history);
    assert!(local.iter().any(|s| s.kind == SuggestionKind::Bookmark));
    assert!(local
        .iter()
        .any(|s| matches!(s.kind, SuggestionKind::OpenTab(_))));

    let internal = build_local_suggestions("settings", &state, &bookmarks, &history);
    assert!(internal.iter().any(|s| s.url == "browser://settings"));

    let ddg_json = r#"["rust", ["rust lang", "rustup", "rust cargo"]]"#;
    assert_eq!(
        parse_opensearch_suggestions(ddg_json),
        vec!["rust lang", "rustup", "rust cargo"]
    );
    assert!(parse_opensearch_suggestions("bad json").is_empty());
}

#[test]
fn bookmarks_and_favicon_key_sanitization() {
    let bm_json = r#"[{"title":"Example","url":"https://example.com"}]"#;
    let parsed: Vec<Bookmark> = serde_json::from_str(bm_json).unwrap();
    assert_eq!(parsed.len(), 1);
    assert!(parsed[0].pinned_to_bar);

    assert_eq!(sanitize_host("en.wikipedia.org"), "en.wikipedia.org");
    assert_eq!(sanitize_host("bad/host:8080"), "bad_host_8080");
}

#[test]
fn layout_zoom_and_headless_smoke_initialization() {
    let mut cfg = UiConfig::default();
    assert_eq!(cfg.tab_layout, TabLayout::TopbarWithVerticalTabs);
    cfg.tab_layout = TabLayout::HorizontalTopBar;
    assert_eq!(cfg.tab_layout.label(), "Top bar + horizontal tabs");

    assert!((UiConfig::percent_to_cef_zoom(100) - 0.0).abs() < 1e-6);
    assert!(UiConfig::percent_to_cef_zoom(120) > 0.9);

    let state = clean_initial_state();
    assert!(state.active_tab_id().is_some());
    assert_eq!(state.tabs().count(), 1);
    assert!(state.essentials().is_empty());

    let adblock = AdblockEngine::with_default_rules();
    assert!(adblock.is_enabled());
}

#[test]
fn permission_persistence_per_origin_round_trip() {
    let dir = std::env::temp_dir().join("browser_perm_test");
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("settings.json");

    let mut cfg = UiConfig::default();
    cfg.set_site_permission(
        "https://meet.example.com",
        "camera",
        crate::config::PermissionDecision::Allow,
    );
    cfg.set_site_permission(
        "https://ads.example.com",
        "notifications",
        crate::config::PermissionDecision::Block,
    );
    crate::config::save_settings_to(&path, &cfg);

    let loaded = crate::config::load_settings_from(&path);
    assert_eq!(
        loaded.get_site_permission("https://meet.example.com", "camera"),
        Some(crate::config::PermissionDecision::Allow)
    );
    assert_eq!(
        loaded.get_site_permission("https://ads.example.com", "notifications"),
        Some(crate::config::PermissionDecision::Block)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn download_collision_path_naming() {
    let dir = std::env::temp_dir().join("browser_dl_collision_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let first = crate::storage::unique_download_path(&dir, "archive.tar.gz");
    assert_eq!(first.file_name().unwrap(), "archive.tar.gz");
    std::fs::write(&first, b"1").unwrap();

    let second = crate::storage::unique_download_path(&dir, "archive.tar.gz");
    assert_eq!(second.file_name().unwrap(), "archive.tar (1).gz");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bookmark_favicon_host_isolation() {
    assert!(
        FaviconCache::is_valid_favicon_url(
            "github.com",
            "https://github.githubassets.com/favicons/favicon.svg"
        ) == false
    );
    assert!(FaviconCache::is_valid_favicon_url(
        "github.com",
        "https://github.com/favicon.ico"
    ));
    assert!(FaviconCache::is_valid_favicon_url(
        "youtube.com",
        "https://www.youtube.com/s/desktop/favicon.ico"
    ));
    assert!(!FaviconCache::is_valid_favicon_url(
        "github.com",
        "https://duckduckgo.com/favicon.ico"
    ));
    assert!(!FaviconCache::is_valid_favicon_url(
        "youtube.com",
        "https://duckduckgo.com/favicon.ico"
    ));
    assert_ne!(sanitize_host("github.com"), sanitize_host("duckduckgo.com"));
    assert_ne!(
        sanitize_host("youtube.com"),
        sanitize_host("duckduckgo.com")
    );
}

#[test]
fn fx_theme_css_color_and_manifest_parsing() {
    use crate::fx_theme::{parse_css_color, FxTheme};
    assert_eq!(parse_css_color("rgb(26, 21, 37)"), Some([26, 21, 37, 255]));
    assert_eq!(
        parse_css_color("rgba(22, 8, 33, 0.5)"),
        Some([22, 8, 33, 128])
    );
    assert_eq!(parse_css_color("#1a1525"), Some([0x1a, 0x15, 0x25, 255]));
    assert_eq!(parse_css_color("#fff"), Some([255, 255, 255, 255]));

    let sample = r#"{
        "name": "test",
        "theme": {
            "colors": {
                "frame": "rgb(22, 8, 33)",
                "toolbar": "rgb(26, 21, 37)",
                "toolbar_field": "rgb(49, 41, 64)"
            }
        }
    }"#;
    let theme = FxTheme::parse_manifest_json(sample).unwrap();
    assert_eq!(theme.name, "test");
    assert!(theme.is_dark());
    assert_eq!(theme.frame, Some([22, 8, 33, 255]));
    assert_eq!(theme.toolbar_field, Some([49, 41, 64, 255]));
}

#[test]
fn url_display_and_internal_tab_icons() {
    use crate::ui::icons::IconKind;
    use crate::ui::sidebar::internal_tab_icon;
    use crate::ui::url_bar::format_display_url;

    assert_eq!(
        format_display_url("https://www.google.com/webhp?hl=en"),
        "google.com"
    );
    assert_eq!(
        format_display_url("https://github.com/org/repo"),
        "github.com"
    );
    assert_eq!(
        format_display_url("browser://settings"),
        "browser://settings"
    );

    assert_eq!(internal_tab_icon(""), IconKind::Plus);
    assert_eq!(internal_tab_icon("browser://settings"), IconKind::Gear);
    assert_eq!(internal_tab_icon("browser://bookmarks"), IconKind::Star);
    assert_eq!(internal_tab_icon("browser://history"), IconKind::Clock);
    assert_eq!(internal_tab_icon("browser://downloads"), IconKind::Download);
}

#[test]
fn webstore_id_and_crx_zip_offset_parsing() {
    use crate::config::{extract_webstore_extension_id, parse_crx_zip_offset};

    let sample_id = "ddkjiahejlhfcafbddmgiahcphecmpfh";
    assert_eq!(
        extract_webstore_extension_id(sample_id).as_deref(),
        Some(sample_id)
    );
    assert_eq!(
        extract_webstore_extension_id(&format!(
            "https://chromewebstore.google.com/detail/ublock-origin-lite/{sample_id}?hl=en"
        ))
        .as_deref(),
        Some(sample_id)
    );
    assert_eq!(
        extract_webstore_extension_id(&format!(
            "https://clients2.google.com/service/update2/crx?response=redirect&x=id%3D{sample_id}%26uc"
        ))
        .as_deref(),
        Some(sample_id)
    );
    assert!(extract_webstore_extension_id("https://example.com/not-an-ext").is_none());

    // Synthetic CRX3 header: "Cr24" + version 3 + header_len 4 + 4 bytes + "PK\x03\x04"
    let mut crx3 = Vec::new();
    crx3.extend_from_slice(b"Cr24");
    crx3.extend_from_slice(&3u32.to_le_bytes());
    crx3.extend_from_slice(&4u32.to_le_bytes());
    crx3.extend_from_slice(&[0xaa, 0xbb, 0xcc, 0xdd]);
    crx3.extend_from_slice(b"PK\x03\x04rest");
    assert_eq!(parse_crx_zip_offset(&crx3), Ok(16));

    // Synthetic CRX2 header: "Cr24" + version 2 + pub_len 2 + sig_len 3 + 5 bytes + "PK\x03\x04"
    let mut crx2 = Vec::new();
    crx2.extend_from_slice(b"Cr24");
    crx2.extend_from_slice(&2u32.to_le_bytes());
    crx2.extend_from_slice(&2u32.to_le_bytes());
    crx2.extend_from_slice(&3u32.to_le_bytes());
    crx2.extend_from_slice(&[1, 2, 3, 4, 5]);
    crx2.extend_from_slice(b"PK\x03\x04rest");
    assert_eq!(parse_crx_zip_offset(&crx2), Ok(21));

    assert!(parse_crx_zip_offset(b"NOT_A_CRX_FILE_AT_ALL").is_err());
}

#[test]
fn base64_and_download_percent_math() {
    use crate::storage::{DownloadEntry, DownloadState};
    assert_eq!(crate::encode_base64(b"hello"), "aGVsbG8=");
    assert_eq!(crate::encode_base64(b"ab"), "YWI=");
    assert_eq!(crate::encode_base64(b""), "");

    let dl = DownloadEntry {
        id: 1,
        filename: "file.iso".to_owned(),
        url: "https://example.com/file.iso".to_owned(),
        path: std::path::PathBuf::from("/tmp/file.iso"),
        received_bytes: 50,
        total_bytes: 200,
        speed_bps: 1024,
        is_paused: false,
        state: DownloadState::InProgress,
        timestamp_unix: 0,
    };
    assert!((dl.percent() - 25.0).abs() < 0.01);

    let unknown = DownloadEntry {
        total_bytes: 0,
        ..dl
    };
    assert_eq!(unknown.percent(), 0.0);
}

#[test]
fn window_controls_styles_positions_and_persistence() {
    use crate::config::{UiConfig, WindowControlsPosition, WindowControlsStyle};

    let styles = [
        WindowControlsStyle::Standard,
        WindowControlsStyle::TrafficLights,
        WindowControlsStyle::CloseOnly,
        WindowControlsStyle::None,
    ];
    let positions = [WindowControlsPosition::Left, WindowControlsPosition::Right];

    assert_eq!(WindowControlsStyle::None.reserved_width(), 0.0);
    assert!(WindowControlsStyle::CloseOnly.reserved_width() > 0.0);
    assert!(
        WindowControlsStyle::TrafficLights.reserved_width()
            > WindowControlsStyle::CloseOnly.reserved_width()
    );
    assert!(
        WindowControlsStyle::Standard.reserved_width()
            >= WindowControlsStyle::TrafficLights.reserved_width()
    );

    for &pos in &positions {
        for &style in &styles {
            let mut cfg = UiConfig::default();
            cfg.window_controls_position = pos;
            cfg.window_controls_style = style;
            let json = serde_json::to_string(&cfg).expect("serialize UiConfig");
            let back: UiConfig = serde_json::from_str(&json).expect("deserialize UiConfig");
            assert_eq!(back.window_controls_position, pos);
            assert_eq!(back.window_controls_style, style);
            assert!(!pos.label().is_empty());
            assert!(!style.label().is_empty());
        }
    }
}

#[test]
fn same_frame_popover_dismissal_guard() {
    use crate::ui::{clamp_popup_pos, popover_outside_click_dismiss};
    use egui::{pos2, Rect, Vec2};

    // Frame N (opening frame): never dismiss even on outside primary click.
    assert!(!popover_outside_click_dismiss(10, 10, true, false, false));
    // Frame N+1: clicking inside popup or trigger keeps it open.
    assert!(!popover_outside_click_dismiss(10, 11, true, true, false));
    assert!(!popover_outside_click_dismiss(10, 11, true, false, true));
    // Frame N+1: no click keeps it open.
    assert!(!popover_outside_click_dismiss(10, 11, false, false, false));
    // Frame N+2: outside primary click dismisses cleanly.
    assert!(popover_outside_click_dismiss(10, 12, true, false, false));

    let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 720.0));
    let clamped = clamp_popup_pos(pos2(1250.0, 700.0), Vec2::new(280.0, 200.0), bounds);
    assert!(clamped.x + 280.0 <= bounds.right() - 8.0);
    assert!(clamped.y + 200.0 <= bounds.bottom() - 8.0);
}

#[test]
fn compact_mode_metrics_across_layouts() {
    use crate::theme::LayoutMetrics;

    let normal = LayoutMetrics::for_compact(false);
    let compact = LayoutMetrics::for_compact(true);

    // Horizontal top bar: 82px normal vs 66px compact.
    assert_eq!(normal.tab_strip_height + normal.nav_toolbar_height, 82.0);
    assert_eq!(compact.tab_strip_height + compact.nav_toolbar_height, 66.0);
    assert!(compact.url_pill_height < normal.url_pill_height);

    // Vertical sidebar: expanded & collapsed are tighter in compact mode.
    assert!(compact.tab_row_height < normal.tab_row_height);
    assert!(compact.sidebar_collapsed_width < normal.sidebar_collapsed_width);
    assert!(compact.sidebar_expanded_min_width < normal.sidebar_expanded_min_width);
    assert!(compact.viewport_card_inset < normal.viewport_card_inset);
}

#[cfg(feature = "cef")]
#[test]
fn reels_mpv_fallback_url_resolution() {
    use crate::cef_host::resolve_mpv_target_url;

    assert_eq!(
        resolve_mpv_target_url(
            "blob:https://www.instagram.com/abc-123",
            "https://www.instagram.com/reel/XYZ/"
        )
        .as_deref(),
        Some("https://www.instagram.com/reel/XYZ/")
    );
    assert_eq!(
        resolve_mpv_target_url("https://scontent.cdninstagram.com/v/video.mp4", "").as_deref(),
        Some("https://scontent.cdninstagram.com/v/video.mp4")
    );
    assert!(resolve_mpv_target_url("blob:https://www.instagram.com/abc", "").is_none());
}

#[test]
fn clipboard_mime_selection_and_uri_parsing() {
    use crate::{parse_uri_list_paths, select_clipboard_mime};

    assert_eq!(
        select_clipboard_mime("text/plain\nimage/png\n"),
        Some("image/png")
    );
    assert_eq!(
        select_clipboard_mime("image/jpeg\ntext/html\n"),
        Some("image/jpeg")
    );
    assert_eq!(select_clipboard_mime("image/webp\n"), Some("image/webp"));
    assert_eq!(select_clipboard_mime("image/gif\n"), Some("image/gif"));
    assert_eq!(
        select_clipboard_mime("text/uri-list\ntext/plain\n"),
        Some("text/uri-list")
    );
    assert_eq!(select_clipboard_mime("text/plain;charset=utf-8\n"), None);

    let tmp = std::env::temp_dir().join("shizu-clipboard-uri-test.txt");
    let _ = std::fs::write(&tmp, b"ok");
    let uri = format!(
        "# comment\nfile://{}\nfile:///nonexistent/missing-shizu-file.png\n",
        tmp.display()
    );
    let paths = parse_uri_list_paths(&uri);
    assert_eq!(paths, vec![tmp.clone()]);
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn accent_presets_serde_aliases_and_no_eva_amber_label() {
    use crate::config::{parse_accent_hex, AccentPreset};
    use crate::theme::ease_out_cubic;

    for &preset in AccentPreset::ALL_SWATCHES {
        assert!(
            !preset.label().contains("EVA"),
            "unexpected label: {}",
            preset.label()
        );
    }
    assert_eq!(AccentPreset::Amber.label(), "Amber");
    assert_eq!(
        serde_json::from_str::<AccentPreset>("\"EvaAmber\"").unwrap(),
        AccentPreset::Amber
    );
    assert_eq!(
        serde_json::from_str::<AccentPreset>("\"Default\"").unwrap(),
        AccentPreset::Blue
    );
    assert_eq!(parse_accent_hex("#ff9a1f"), Some([0xff, 0x9a, 0x1f]));
    assert_eq!(parse_accent_hex("5E9BFF"), Some([0x5e, 0x9b, 0xff]));
    assert_eq!(parse_accent_hex("bad"), None);

    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    assert_eq!(ease_out_cubic(1.5), 1.0);
    assert!(ease_out_cubic(0.5) > 0.8);
}

#[test]
fn loading_bar_smoothing_fade_and_settle() {
    use crate::theme::step_loading_bar;

    let (p1, o1, anim1) = step_loading_bar(0.0, 0.72, true, 0.0, 0.016);
    assert!(p1 > 0.0 && p1 < 0.72);
    assert!(o1 > 0.0);
    assert!(anim1);

    // After finishing load, opacity fades out and settles to (0.0, 0.0, false).
    let (mut p, mut o) = (p1, 1.0);
    let mut still = true;
    for _ in 0..40 {
        let (np, no, s) = step_loading_bar(p, 1.0, false, o, 0.016);
        p = np;
        o = no;
        still = s;
        if !still {
            break;
        }
    }
    assert!(!still);
    assert_eq!(p, 0.0);
    assert_eq!(o, 0.0);
}

#[test]
fn appearance_customization_defaults_clamping_and_reset() {
    use crate::config::{UiConfig, UiDensity, UiFontFamily};
    use crate::theme::scaled_radius;

    let mut cfg = UiConfig::default();
    assert_eq!(cfg.rounding_scale_px, 8);
    assert_eq!(cfg.chrome_opacity_pct, 94);
    assert_eq!(cfg.ui_font_size_px, 13);
    assert_eq!(cfg.ui_font_family, UiFontFamily::SystemDefault);
    assert_eq!(cfg.ui_density, UiDensity::Normal);

    cfg.rounding_scale_px = 99;
    cfg.chrome_opacity_pct = 12;
    cfg.ui_font_size_px = 42;
    cfg.clamp_appearance();
    assert_eq!(cfg.rounding_scale_px, 16);
    assert_eq!(cfg.chrome_opacity_pct, 50);
    assert_eq!(cfg.ui_font_size_px, 16);

    assert_eq!(scaled_radius(0, 1.5), 0);
    assert_eq!(scaled_radius(16, 1.5), 16);

    cfg.reset_appearance_defaults();
    assert_eq!(cfg.rounding_scale_px, 8);
    assert_eq!(cfg.chrome_opacity_pct, 94);
    assert_eq!(cfg.ui_font_size_px, 13);
}

#[test]
fn deferred_cef_resize_debounces_and_fires_once() {
    use crate::DeferredCefResize;
    use std::time::{Duration, Instant};

    let mut r = DeferredCefResize::default();
    let t0 = Instant::now();
    let debounce = Duration::from_millis(90);

    // While animating, never fire CEF resize.
    assert_eq!(r.poll((800, 600, 1.0), true, t0, debounce), None);
    assert!(r.has_pending());
    assert_eq!(
        r.poll(
            (820, 600, 1.0),
            true,
            t0 + Duration::from_millis(120),
            debounce
        ),
        None
    );

    // Animation stops after 130ms (> 90ms debounce from initial change at t0) -> fires immediately (true throttle).
    let t1 = t0 + Duration::from_millis(130);
    assert_eq!(
        r.poll((820, 600, 1.0), false, t1, debounce),
        Some((820, 600, 1.0))
    );
    assert!(!r.has_pending());

    // Subsequent idle poll with same size does not re-fire.
    let t2 = t1 + Duration::from_millis(100);
    assert_eq!(r.poll((820, 600, 1.0), false, t2, debounce), None);
    assert!(!r.has_pending());

    // Same size again -> does not re-fire.
    assert_eq!(
        r.poll(
            (820, 600, 1.0),
            false,
            t1 + Duration::from_millis(200),
            debounce
        ),
        None
    );

    // Subsequent resize within debounce window waits until debounce elapses.
    let t2 = t1 + Duration::from_millis(210);
    assert_eq!(r.poll((860, 600, 1.0), false, t2, debounce), None);
    assert!(r.has_pending());
    assert_eq!(
        r.poll(
            (860, 600, 1.0),
            false,
            t2 + Duration::from_millis(100),
            debounce
        ),
        Some((860, 600, 1.0))
    );
    assert!(!r.has_pending());
}

#[test]
fn extension_click_routing_and_manifest_urls() {
    use crate::config::{
        read_extension_manifest, resolve_extension_click_action, ExtensionClickAction,
    };

    // Left-click with popup -> OpenPopup; without popup -> TriggerAction.
    assert_eq!(
        resolve_extension_click_action(true, false),
        ExtensionClickAction::OpenPopup
    );
    assert_eq!(
        resolve_extension_click_action(false, false),
        ExtensionClickAction::TriggerAction
    );
    // Right-click always opens context menu regardless of popup presence.
    assert_eq!(
        resolve_extension_click_action(true, true),
        ExtensionClickAction::OpenContextMenu
    );
    assert_eq!(
        resolve_extension_click_action(false, true),
        ExtensionClickAction::OpenContextMenu
    );

    // Manifest with 32-char Chrome ID directory parses MV3 action.default_popup and options_ui.page.
    let expected_id = "lkhibglpipabmpokebebeanofnkocccd";
    let dir = std::env::temp_dir()
        .join(format!("shizu_ext_test_{}", std::process::id()))
        .join("sample-ext");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        r#"{
            "name": "Sample Ext",
            "version": "1.2.3",
            "manifest_version": 3,
            "key": "YWJj",
            "action": { "default_popup": "popup.html" },
            "options_ui": { "page": "options.html" }
        }"#,
    )
    .unwrap();
    let info = read_extension_manifest(&dir.to_string_lossy());
    assert_eq!(info.extension_id.as_deref(), Some(expected_id));
    assert_eq!(
        info.popup_url().as_deref(),
        Some("chrome-extension://lkhibglpipabmpokebebeanofnkocccd/popup.html")
    );
    assert_eq!(
        info.options_url().as_deref(),
        Some("chrome-extension://lkhibglpipabmpokebebeanofnkocccd/options.html")
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn deferred_cef_resize_fade_settles_to_zero() {
    use crate::DeferredCefResize;
    use std::time::{Duration, Instant};

    let mut r = DeferredCefResize::default();
    let t0 = Instant::now();
    let debounce = Duration::from_millis(90);

    // Initial resize does not trigger a fade veil (no previous frame yet).
    assert_eq!(r.poll((800, 600, 1.0), false, t0, debounce), None);
    let t1 = t0 + Duration::from_millis(100);
    assert_eq!(
        r.poll((800, 600, 1.0), false, t1, debounce),
        Some((800, 600, 1.0))
    );
    assert_eq!(r.fade_alpha(t1), 0.0);

    // Subsequent resize after animation settles triggers cubic-out fade veil.
    let t2 = t1 + Duration::from_millis(50);
    assert_eq!(r.poll((1000, 600, 1.0), true, t2, debounce), None);
    assert!(r.has_pending());
    // Animation stops after >= debounce since pending changed -> fires immediately.
    let t3 = t2 + Duration::from_millis(120);
    assert_eq!(
        r.poll((1000, 600, 1.0), false, t3, debounce),
        Some((1000, 600, 1.0))
    );

    let a_start = r.fade_alpha(t3);
    let a_mid = r.fade_alpha(t3 + Duration::from_millis(45));
    let a_done = r.fade_alpha(t3 + Duration::from_millis(120));
    assert!((a_start - 1.0).abs() < 0.01);
    assert!(a_mid > 0.0 && a_mid < a_start);
    assert_eq!(a_done, 0.0);
    // Once settled, stays at 0.0 forever (zero idle repaints).
    assert_eq!(r.fade_alpha(t3 + Duration::from_millis(500)), 0.0);
}

#[test]
fn multiple_new_tabs_are_distinct() {
    use core::BrowserState;

    let mut state = BrowserState::new("Workspace 1");
    let ws = state.active_workspace_id();
    let t1 = state.open_tab(ws, "New Tab", "", true).unwrap();
    let t2 = state.open_tab(ws, "New Tab", "", true).unwrap();
    let t3 = state.open_tab(ws, "New Tab", "", true).unwrap();
    assert_ne!(t1, t2);
    assert_ne!(t2, t3);
    assert_ne!(t1, t3);
    let blank_count = state
        .active_workspace()
        .tab_ids
        .iter()
        .filter(|id| state.tab(**id).is_some_and(|t| t.url.is_empty()))
        .count();
    assert!(blank_count >= 3);
}

#[test]
fn extension_icon_rel_path_parsing() {
    use crate::config::parse_extension_icon_rel_path;

    // String form in action.default_icon
    let v_str: serde_json::Value = serde_json::json!({
        "action": { "default_icon": "/icons/pass.png" },
        "icons": { "16": "old16.png", "128": "old128.png" }
    });
    assert_eq!(
        parse_extension_icon_rel_path(&v_str).as_deref(),
        Some("icons/pass.png")
    );

    // Object map in action.default_icon prefers 48 -> 32 -> 64 -> 128 -> 16
    let v_map: serde_json::Value = serde_json::json!({
        "action": { "default_icon": { "16": "i16.png", "32": "i32.png", "128": "i128.png" } }
    });
    assert_eq!(
        parse_extension_icon_rel_path(&v_map).as_deref(),
        Some("i32.png")
    );

    // Fallback to top-level icons map
    let v_icons: serde_json::Value = serde_json::json!({
        "icons": { "16": "ic16.png", "48": "ic48.png", "128": "ic128.png" }
    });
    assert_eq!(
        parse_extension_icon_rel_path(&v_icons).as_deref(),
        Some("ic48.png")
    );
}

#[test]
fn bookmark_title_sanitization_and_chrome_extension_bypass() {
    use crate::config::is_external_protocol_url;
    use crate::storage::sanitize_bookmark_title;

    assert_eq!(sanitize_bookmark_title("(2) Instagram"), "Instagram");
    assert_eq!(sanitize_bookmark_title("(123) YouTube"), "YouTube");
    assert_eq!(sanitize_bookmark_title("  GitHub  "), "GitHub");
    assert_eq!(sanitize_bookmark_title("(note) Keep me"), "(note) Keep me");

    // chrome-extension:// and standard schemes must never trigger external app prompt.
    assert!(!is_external_protocol_url(
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop/popup.html"
    ));
    assert!(!is_external_protocol_url("https://example.com"));
    assert!(!is_external_protocol_url("browser://extensions"));
    // Real external OS schemes still prompt.
    assert!(is_external_protocol_url("mailto:test@example.com"));
    assert!(is_external_protocol_url("discord://invite/abc"));
}

#[test]
fn search_bang_parsing_and_fallback() {
    use crate::parse_search_bang;

    assert_eq!(
        parse_search_bang("@g rust egui"),
        Some((
            "Google",
            "https://www.google.com/search?q=rust+egui".to_owned()
        ))
    );
    assert_eq!(
        parse_search_bang("@yt rust"),
        Some((
            "YouTube",
            "https://www.youtube.com/results?search_query=rust".to_owned()
        ))
    );
    assert_eq!(
        parse_search_bang("@gh shizu"),
        Some(("GitHub", "https://github.com/search?q=shizu".to_owned()))
    );
    assert_eq!(
        parse_search_bang("@ddg privacy"),
        Some(("DDG", "https://duckduckgo.com/?q=privacy".to_owned()))
    );
    assert_eq!(parse_search_bang("plain search query"), None);
    assert_eq!(parse_search_bang("@yt   "), None);
}

#[test]
fn tab_duplicate_close_right_and_close_others_invariants() {
    use core::BrowserState;

    let mut state = BrowserState::new("Workspace 1");
    let ws = state.active_workspace_id();
    let t1 = state.open_tab(ws, "One", "https://one.test", true).unwrap();
    let t2 = state.open_tab(ws, "Two", "https://two.test", true).unwrap();
    let t3 = state
        .open_tab(ws, "Three", "https://three.test", true)
        .unwrap();
    let dup = state.duplicate_tab(t2).unwrap();
    assert_ne!(dup, t2);

    // Close tabs to the right of t2
    let ids = state.active_workspace().tab_ids.clone();
    let idx = ids.iter().position(|id| *id == t2).unwrap();
    for cid in ids.into_iter().skip(idx + 1) {
        state.close_tab(cid);
    }
    let remaining = &state.active_workspace().tab_ids;
    assert!(remaining.contains(&t1));
    assert!(remaining.contains(&t2));
    assert!(!remaining.contains(&t3));

    // Close others keeping t2
    let all = state.active_workspace().tab_ids.clone();
    for cid in all {
        if cid != t2 {
            state.close_tab(cid);
        }
    }
    assert_eq!(state.active_workspace().tab_ids, vec![t2]);
}

#[test]
fn always_show_full_urls_formatting() {
    use crate::ui::url_bar::{format_display_url, omnibox_display_text};

    assert_eq!(
        format_display_url("https://www.instagram.com/"),
        "instagram.com"
    );
    assert_eq!(
        format_display_url("http://www.example.com/a/b?q=1"),
        "example.com"
    );
    assert_eq!(
        format_display_url("https://github.com/user/repo"),
        "github.com"
    );
    assert_eq!(
        format_display_url("browser://settings"),
        "browser://settings"
    );

    // Unfocused with always_show_full_urls=false -> shortened
    assert_eq!(
        omnibox_display_text("https://www.instagram.com/explore/", false, false),
        "instagram.com"
    );
    // Unfocused with always_show_full_urls=true -> full URL
    assert_eq!(
        omnibox_display_text("https://www.instagram.com/explore/", true, false),
        "https://www.instagram.com/explore/"
    );
    // Focused always shows full URL regardless of setting
    assert_eq!(
        omnibox_display_text("https://www.instagram.com/explore/", false, true),
        "https://www.instagram.com/explore/"
    );
}

#[test]
fn density_metrics_scaling_order() {
    use crate::config::UiDensity;
    use crate::theme::LayoutMetrics;

    let compact = LayoutMetrics::for_density(UiDensity::Tight);
    let default = LayoutMetrics::for_density(UiDensity::Normal);
    let comfortable = LayoutMetrics::for_density(UiDensity::Relaxed);

    assert!(comfortable.tab_strip_height > default.tab_strip_height);
    assert!(default.tab_strip_height > compact.tab_strip_height);
    assert!(comfortable.nav_toolbar_height > default.nav_toolbar_height);
    assert!(default.nav_toolbar_height > compact.nav_toolbar_height);
    assert!(comfortable.url_pill_height > default.url_pill_height);
    assert!(default.url_pill_height > compact.url_pill_height);
    assert!(comfortable.bookmarks_bar_height > default.bookmarks_bar_height);
    assert!(default.bookmarks_bar_height > compact.bookmarks_bar_height);
    assert!(comfortable.menu_row_height > default.menu_row_height);
    assert!(default.menu_row_height > compact.menu_row_height);
}

#[test]
fn chromium_extension_id_derivation_matches_chrome() {
    use crate::config::compute_chromium_extension_id;

    // Without a "key" field, Chromium hashes the absolute directory path.
    let no_key = serde_json::json!({ "name": "Dark Reader", "manifest_version": 3 });
    assert_eq!(
        compute_chromium_extension_id(
            "/home/shane/.local/share/browser-profile/extensions/eimadpbcbfnmbkopoojfekhnkhdbieeh",
            &no_key
        ),
        "eghgneleokomnkcabgplhhjfoeejalhk"
    );

    // With a "key" field, Chromium hashes the decoded DER public key bytes.
    // Using "abc" base64 = "YWJj"; SHA256("abc")[:16] = ba7816bf8f01cfea414140de5dae2223
    // -> mapped to 'a'..'p'.
    let with_key = serde_json::json!({ "key": "YWJj" });
    assert_eq!(
        compute_chromium_extension_id("/tmp/any-folder-name", &with_key),
        "lkhibglpipabmpokebebeanofnkocccd"
    );
}

#[test]
fn inline_autofill_is_monotonic_for_youtube_prefix() {
    use crate::autocomplete::{inline_autofill_for, OmniboxSuggestion, SuggestionKind};

    let suggestions = vec![OmniboxSuggestion {
        kind: SuggestionKind::History,
        title: "YouTube".to_owned(),
        url: "https://www.youtube.com/".to_owned(),
        display_url: "youtube.com".to_owned(),
    }];

    for typed in ["yo", "you", "yout", "youtu", "youtub", "youtube"] {
        assert_eq!(
            inline_autofill_for(typed, &suggestions).as_deref(),
            Some("youtube.com/"),
            "failed for typed prefix `{typed}`"
        );
    }
}

#[cfg(feature = "cef")]
#[test]
fn shifted_top_row_digits_map_to_vk_digits_not_nav_keys() {
    use crate::cef_host::winit_key_to_vk;
    use egui_winit::winit::keyboard::Key;

    let cases = [
        ("!", 0x31),
        ("@", 0x32),
        ("#", 0x33),
        ("$", 0x34),
        ("%", 0x35),
        ("^", 0x36),
        ("&", 0x37),
        ("*", 0x38),
        ("(", 0x39),
        (")", 0x30),
    ];
    for (ch, expected_vk) in cases {
        let vk = winit_key_to_vk(&Key::Character(ch.into()));
        assert_eq!(
            vk, expected_vk,
            "shifted digit `{ch}` mapped to wrong VK {vk:#x}"
        );
    }
}

#[cfg(feature = "cef")]
#[test]
fn physical_key_maps_to_linux_x11_keycode_evdev_plus_8() {
    use crate::cef_host::winit_physical_key_to_x11_keycode;
    use egui_winit::winit::keyboard::{KeyCode, PhysicalKey};

    let cases = [
        (KeyCode::KeyW, 25),      // evdev 17 + 8
        (KeyCode::KeyA, 38),      // evdev 30 + 8
        (KeyCode::KeyS, 39),      // evdev 31 + 8
        (KeyCode::KeyD, 40),      // evdev 32 + 8
        (KeyCode::Space, 65),     // evdev 57 + 8
        (KeyCode::ShiftLeft, 50), // evdev 42 + 8
        (KeyCode::Escape, 9),     // evdev 1 + 8
        (KeyCode::ArrowUp, 111),  // evdev 103 + 8
        (KeyCode::Digit1, 10),    // evdev 2 + 8
        (KeyCode::Digit0, 19),    // evdev 11 + 8
    ];
    for (code, expected_x11) in cases {
        let got = winit_physical_key_to_x11_keycode(&PhysicalKey::Code(code));
        assert_eq!(
            got, expected_x11,
            "{code:?} mapped to wrong X11 keycode {got}"
        );
    }
}

#[cfg(feature = "cef")]
#[test]
fn standalone_modifier_keys_set_vk_eventflags_and_suppress_char() {
    use crate::cef_host::{
        cef_key_modifiers, is_pure_modifier_key, winit_key_to_vk, winit_physical_key_to_x11_keycode,
    };
    use egui_winit::winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

    assert_eq!(winit_key_to_vk(&Key::Named(NamedKey::Shift)), 0x10);
    assert_eq!(winit_key_to_vk(&Key::Named(NamedKey::Control)), 0x11);
    assert_eq!(winit_key_to_vk(&Key::Named(NamedKey::Alt)), 0x12);
    assert_eq!(winit_key_to_vk(&Key::Named(NamedKey::Super)), 0x5B);

    assert_eq!(
        winit_physical_key_to_x11_keycode(&PhysicalKey::Code(KeyCode::ShiftLeft)),
        50
    );
    assert_eq!(
        winit_physical_key_to_x11_keycode(&PhysicalKey::Code(KeyCode::ShiftRight)),
        62
    );

    // ShiftLeft keydown immediately sets EVENTFLAG_SHIFT_DOWN (2) | EVENTFLAG_IS_LEFT (1024).
    let sl_down = cef_key_modifiers(
        ModifiersState::empty(),
        false,
        &PhysicalKey::Code(KeyCode::ShiftLeft),
        true,
    );
    assert_eq!(sl_down, 2 | 1024);

    // ShiftRight keyup clears EVENTFLAG_SHIFT_DOWN and keeps EVENTFLAG_IS_RIGHT (2048).
    let sr_up = cef_key_modifiers(
        ModifiersState::SHIFT,
        false,
        &PhysicalKey::Code(KeyCode::ShiftRight),
        false,
    );
    assert_eq!(sr_up, 2048);

    // Pure modifier keys must never emit KEYEVENT_CHAR.
    assert!(is_pure_modifier_key(
        &Key::Named(NamedKey::Shift),
        &PhysicalKey::Code(KeyCode::ShiftLeft)
    ));
    assert!(!is_pure_modifier_key(
        &Key::Character("w".into()),
        &PhysicalKey::Code(KeyCode::KeyW)
    ));
}

#[test]
fn favicon_host_normalization_and_raster_candidate_ordering() {
    use crate::favicons::FaviconCache;

    assert_eq!(
        FaviconCache::normalize_favicon_host("WWW.Gemini.Google.COM"),
        "gemini.google.com"
    );

    let ordered = FaviconCache::select_ordered_icon_urls(&[
        "https://www.gstatic.com/lamda/images/gemini_sparkle.svg".to_owned(),
        "https://www.gstatic.com/lamda/images/favicon.ico".to_owned(),
        "https://www.gstatic.com/lamda/images/icon_32.png".to_owned(),
        "https://www.gstatic.com/lamda/images/icon.webp".to_owned(),
        "javascript:alert(1)".to_owned(),
    ]);
    assert_eq!(
        ordered,
        vec![
            "https://www.gstatic.com/lamda/images/icon_32.png",
            "https://www.gstatic.com/lamda/images/favicon.ico",
            "https://www.gstatic.com/lamda/images/icon.webp",
            "https://www.gstatic.com/lamda/images/gemini_sparkle.svg",
        ]
    );
}

#[test]
fn mouse_move_coalescer_and_pointer_lock_cursor_suppression() {
    use crate::{effective_cursor_icon, MouseMoveCoalescer};
    use egui::CursorIcon;

    let mut c = MouseMoveCoalescer::default();
    c.record_move(10, 20, 0);
    c.record_move(15, 25, 0);
    c.record_move(42, 88, 2);
    assert_eq!(c.take_move(), Some((42, 88, 2)));
    assert_eq!(c.take_move(), None);

    c.record_locked_delta(1.5, -2.0);
    c.record_locked_delta(2.5, 5.0);
    assert_eq!(c.take_locked_delta(), Some((4.0, 3.0)));
    assert_eq!(c.take_locked_delta(), None);

    assert_eq!(
        effective_cursor_icon(true, CursorIcon::Default),
        CursorIcon::None
    );
    assert_eq!(
        effective_cursor_icon(true, CursorIcon::PointingHand),
        CursorIcon::None
    );
    assert_eq!(
        effective_cursor_icon(false, CursorIcon::PointingHand),
        CursorIcon::PointingHand
    );
}

#[test]
fn omnibox_dropdown_stays_closed_on_new_tab_focus() {
    use crate::autocomplete::should_open_omnibox_dropdown;

    // Programmatic focus on a new tab: closed.
    assert!(!should_open_omnibox_dropdown(
        true, false, false, false, false
    ));
    // Typing a non-empty query opens it.
    assert!(should_open_omnibox_dropdown(true, false, true, true, false));
    // Explicit click opens it even when empty.
    assert!(should_open_omnibox_dropdown(
        true, true, false, false, false
    ));
    // Disabled autocomplete never opens it.
    assert!(!should_open_omnibox_dropdown(false, true, true, true, true));
}

#[test]
fn swipe_nav_threshold_cooldown_and_vertical_sidebar_label() {
    use crate::config::TabLayout;
    use crate::SwipeNavState;
    use std::time::{Duration, Instant};

    let t0 = Instant::now();
    let mut sw = SwipeNavState::default();
    // Mostly vertical scroll ignored.
    assert_eq!(sw.feed(100, 120, t0), None);
    // Below threshold accumulates.
    assert_eq!(sw.feed(90, 0, t0 + Duration::from_millis(10)), None);
    // Crossing positive threshold triggers Back.
    assert_eq!(sw.feed(90, 0, t0 + Duration::from_millis(20)), Some(true));
    // Cooldown suppresses immediate second trigger.
    assert_eq!(sw.feed(-250, 0, t0 + Duration::from_millis(100)), None);
    // After cooldown, negative swipe triggers Forward.
    assert_eq!(
        sw.feed(-200, 0, t0 + Duration::from_millis(600)),
        Some(false)
    );

    assert_eq!(TabLayout::VerticalSidebar.label(), "Vertical Sidebar");
    let back: TabLayout =
        serde_json::from_str("\"VerticalSidebar\"").expect("backcompat deserialize");
    assert_eq!(back, TabLayout::VerticalSidebar);
}

#[test]
fn private_tabs_excluded_from_history_and_session_snapshot() {
    use crate::session::{should_record_history_entry, strip_private_tabs_from_snapshot};
    use crate::storage::{SessionSnapshot, SessionTab, SessionWorkspace};
    use std::collections::HashSet;

    assert!(!should_record_history_entry(true, "https://secret.example"));
    assert!(!should_record_history_entry(false, "browser://settings"));
    assert!(should_record_history_entry(false, "https://public.example"));

    let mut snap = SessionSnapshot {
        workspaces: vec![SessionWorkspace {
            name: "Main".to_owned(),
            tabs: vec![
                SessionTab {
                    title: "Public".to_owned(),
                    url: "https://public.example".to_owned(),
                    protected: false,
                },
                SessionTab {
                    title: "[Private] Secret".to_owned(),
                    url: "https://secret.example".to_owned(),
                    protected: false,
                },
            ],
            active_tab_index: Some(1),
            exempt_from_discard: false,
            tab_groups: Vec::new(),
        }],
        active_workspace_index: 0,
        essentials: Vec::new(),
        restore_on_startup: true,
        clean_exit: true,
    };
    let mut priv_set = HashSet::new();
    priv_set.insert("https://secret.example".to_owned());
    strip_private_tabs_from_snapshot(&mut snap, &priv_set);
    assert_eq!(snap.workspaces[0].tabs.len(), 1);
    assert_eq!(snap.workspaces[0].tabs[0].url, "https://public.example");
    assert_eq!(snap.workspaces[0].active_tab_index, Some(0));
}

#[test]
fn incognito_flag_swallowed_shortcut_and_external_monitor_popup_bounds() {
    use crate::{compute_extension_popup_bounds, has_incognito_flag, is_swallowed_cef_shortcut};

    assert!(has_incognito_flag(&["--incognito".to_owned()]));
    assert!(!has_incognito_flag(&["--open-menu".to_owned()]));

    // Ctrl+N (VK_N = 0x4E) must never leak to CEF.
    assert!(is_swallowed_cef_shortcut(true, 0x4E));
    assert!(!is_swallowed_cef_shortcut(false, 0x4E));
    assert!(!is_swallowed_cef_shortcut(true, 0x43));

    // Parent window on external monitor at (1920, 0), size 1920x1080.
    let (x, y, w, h) = compute_extension_popup_bounds(
        (1100, 44),
        (1920, 0),
        (1920, 0),
        (1920, 1080),
        (360, 400),
        1.0,
    );
    assert!(
        x >= 1928 && x + w <= 3832,
        "popup x={x} w={w} escaped external monitor"
    );
    assert!(
        y >= 8 && y + h <= 1072,
        "popup y={y} h={h} escaped external monitor"
    );
}

#[cfg(feature = "cef")]
#[test]
fn incognito_gets_unique_temp_cache_path_distinct_from_profile_dir() {
    use crate::cef_host::cef_cache_dir_for_launch;

    let normal_dir = crate::storage::cef_profile_dir();
    let (incog_dir, cleanup) = cef_cache_dir_for_launch(true, None, 424242);
    assert!(
        cleanup,
        "incognito temp cache dir must be marked for cleanup"
    );
    assert_ne!(
        incog_dir, normal_dir,
        "incognito must not share profile root_cache_path"
    );
    assert!(
        incog_dir
            .to_string_lossy()
            .contains("shizu-incognito-424242"),
        "expected pid-scoped temp cache dir, got {}",
        incog_dir.display()
    );

    let custom = std::path::PathBuf::from("/tmp/shizu-win-999-1");
    let (sec_dir, sec_cleanup) = cef_cache_dir_for_launch(false, Some(&custom), 123);
    assert_eq!(sec_dir, custom);
    assert!(sec_cleanup);

    let (default_dir, def_cleanup) = cef_cache_dir_for_launch(false, None, 123);
    assert_eq!(default_dir, normal_dir);
    assert!(!def_cleanup);
}

#[test]
fn secondary_window_skips_session_and_incognito_uses_private_new_tab_label() {
    use crate::session::{
        clean_initial_state_for_window, default_new_tab_title, should_use_session_persistence,
    };

    // Only the primary normal window loads/persists session.json.
    assert!(should_use_session_persistence(false, false));
    assert!(!should_use_session_persistence(false, true));
    assert!(!should_use_session_persistence(true, false));
    assert!(!should_use_session_persistence(true, true));

    // Secondary normal window starts with exactly one blank "New Tab".
    let normal_state = clean_initial_state_for_window(false);
    let normal_tabs: Vec<_> = normal_state.tabs().collect();
    assert_eq!(normal_tabs.len(), 1);
    assert_eq!(normal_tabs[0].title, "New Tab");
    assert!(normal_tabs[0].url.is_empty());
    assert_eq!(default_new_tab_title(false), "New Tab");

    // Incognito window starts with exactly one blank "New Private Tab".
    let incognito_state = clean_initial_state_for_window(true);
    let incognito_tabs: Vec<_> = incognito_state.tabs().collect();
    assert_eq!(incognito_tabs.len(), 1);
    assert_eq!(incognito_tabs[0].title, "New Private Tab");
    assert!(incognito_tabs[0].url.is_empty());
    assert_eq!(default_new_tab_title(true), "New Private Tab");
}

#[test]
fn ui_scale_clamping_and_round_trip() {
    use crate::config::{clamp_ui_scale, UiConfig};

    assert!((clamp_ui_scale(0.1) - 0.75).abs() < f32::EPSILON);
    assert!((clamp_ui_scale(3.5) - 2.0).abs() < f32::EPSILON);
    assert!((clamp_ui_scale(f32::NAN) - 1.0).abs() < f32::EPSILON);
    assert!((clamp_ui_scale(1.25) - 1.25).abs() < f32::EPSILON);

    let cfg = UiConfig {
        ui_scale: 1.5,
        ..UiConfig::default()
    };
    let json = serde_json::to_string(&cfg).expect("serialize UiConfig");
    let decoded: UiConfig = serde_json::from_str(&json).expect("deserialize UiConfig");
    assert!((decoded.ui_scale - 1.5).abs() < f32::EPSILON);
    assert!(decoded.parallel_downloads);
}

#[test]
fn tab_group_collapse_assign_remove_and_session_round_trip() {
    use crate::session::{
        assign_tab_to_group, remove_tab_from_groups, restore_groups_from_snapshot,
        restore_state_from_snapshot, snapshot_from_state_with_groups, toggle_group_collapsed,
    };
    use crate::ui::TabGroup;
    use core::BrowserState;

    let mut state = BrowserState::new("Work");
    let ws = state.active_workspace_id();
    let t1 = state
        .open_tab(ws, "Docs", "https://example.com/1", true)
        .unwrap();
    let t2 = state
        .open_tab(ws, "API", "https://example.com/2", false)
        .unwrap();
    let t3 = state
        .open_tab(ws, "Notes", "https://example.com/3", false)
        .unwrap();

    let mut groups = vec![TabGroup {
        id: 1,
        name: "Research".to_owned(),
        color: [0x8C, 0xC4, 0xFF],
        collapsed: false,
        tab_ids: vec![t1],
    }];

    assign_tab_to_group(&mut groups, t2, 1);
    assert_eq!(groups[0].tab_ids, vec![t1, t2]);

    toggle_group_collapsed(&mut groups, 1);
    assert!(groups[0].collapsed);

    let snap = snapshot_from_state_with_groups(&state, true, true, &groups);
    assert_eq!(snap.workspaces[0].tab_groups.len(), 1);
    assert_eq!(snap.workspaces[0].tab_groups[0].tab_indices, vec![0, 1]);

    let restored_state = restore_state_from_snapshot(snap.clone());
    let (restored_groups, next_id) = restore_groups_from_snapshot(&restored_state, &snap);
    assert_eq!(next_id, 1);
    assert_eq!(restored_groups.len(), 1);
    assert_eq!(restored_groups[0].name, "Research");
    assert!(restored_groups[0].collapsed);
    assert_eq!(restored_groups[0].tab_ids.len(), 2);

    // Assigning t3 then removing t1 & t2 keeps group intact until last tab is removed.
    assign_tab_to_group(&mut groups, t3, 1);
    remove_tab_from_groups(&mut groups, t1);
    remove_tab_from_groups(&mut groups, t2);
    assert_eq!(groups[0].tab_ids, vec![t3]);
    remove_tab_from_groups(&mut groups, t3);
    assert!(groups.is_empty());
}

#[test]
fn parallel_download_byte_range_partitioning_math() {
    use crate::downloads::{can_parallel_download, partition_byte_ranges, MIN_PARALLEL_BYTES};

    assert!(!can_parallel_download(
        MIN_PARALLEL_BYTES - 1,
        Some("bytes")
    ));
    assert!(!can_parallel_download(MIN_PARALLEL_BYTES, Some("none")));
    assert!(!can_parallel_download(MIN_PARALLEL_BYTES, None));
    assert!(can_parallel_download(MIN_PARALLEL_BYTES, Some("bytes")));
    assert!(can_parallel_download(MIN_PARALLEL_BYTES, Some("Bytes")));

    let ranges = partition_byte_ranges(10, 4);
    assert_eq!(ranges, vec![(0, 2), (3, 5), (6, 7), (8, 9)]);

    let exact = partition_byte_ranges(16 * 1024 * 1024, 4);
    assert_eq!(exact.len(), 4);
    assert_eq!(exact.first().unwrap().0, 0);
    assert_eq!(exact.last().unwrap().1, 16 * 1024 * 1024 - 1);
    for pair in exact.windows(2) {
        assert_eq!(pair[0].1 + 1, pair[1].0);
    }

    assert!(partition_byte_ranges(0, 4).is_empty());
    assert!(partition_byte_ranges(100, 0).is_empty());
}

#[test]
fn proxy_and_tor_cli_flag_formatting() {
    use crate::config::{format_proxy_cli_args, ProxyMode, TOR_PROXY_ADDR};

    assert!(format_proxy_cli_args(ProxyMode::System, "").is_empty());

    let tor = format_proxy_cli_args(ProxyMode::Tor, "");
    assert_eq!(
        tor,
        vec![
            ("proxy-server".to_owned(), TOR_PROXY_ADDR.to_owned()),
            (
                "host-resolver-rules".to_owned(),
                "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1".to_owned()
            ),
        ]
    );

    let custom_socks = format_proxy_cli_args(ProxyMode::Custom, "127.0.0.1:1080");
    assert_eq!(custom_socks.len(), 2);
    assert_eq!(custom_socks[0].1, "socks5://127.0.0.1:1080");

    let custom_http = format_proxy_cli_args(ProxyMode::Custom, "http://127.0.0.1:8080");
    assert_eq!(
        custom_http,
        vec![(
            "proxy-server".to_owned(),
            "http://127.0.0.1:8080".to_owned()
        )]
    );
}

#[test]
fn dropped_text_translate_search_by_image_split_and_layout_helpers() {
    use crate::config::{SearchEngine, TabLayout};
    use crate::session::{
        build_search_by_image_url, build_translate_url, clamp_split_ratio,
        classify_dropped_text_url, next_tab_layout, split_drop_zone, SplitDropSide,
    };

    assert_eq!(
        classify_dropped_text_url("   ", SearchEngine::DuckDuckGo),
        None
    );
    assert_eq!(
        classify_dropped_text_url("example.org", SearchEngine::DuckDuckGo).as_deref(),
        Some("https://example.org")
    );
    assert!(
        classify_dropped_text_url("rust async tutorial", SearchEngine::DuckDuckGo)
            .unwrap()
            .contains("rust+async+tutorial")
    );

    let tr_sel = build_translate_url("bonjour monde", "https://example.com").unwrap();
    assert!(tr_sel.contains("text=bonjour+monde"));
    let tr_page = build_translate_url("", "https://example.com/fr").unwrap();
    assert!(tr_page.contains("u=https%3A%2F%2Fexample.com%2Ffr"));
    assert_eq!(build_translate_url("", "browser://settings"), None);

    let img = build_search_by_image_url("https://example.com/pic.png?a=1").unwrap();
    assert_eq!(
        img,
        "https://lens.google.com/uploadbyurl?url=https%3A%2F%2Fexample.com%2Fpic.png%3Fa%3D1"
    );
    assert_eq!(build_search_by_image_url("data:image/png;base64,abc"), None);

    assert_eq!(
        split_drop_zone(0.0, 0.0, 1000.0, 800.0, 100.0, 400.0),
        Some(SplitDropSide::Left)
    );
    assert_eq!(
        split_drop_zone(0.0, 0.0, 1000.0, 800.0, 900.0, 400.0),
        Some(SplitDropSide::Right)
    );
    assert_eq!(split_drop_zone(0.0, 0.0, 1000.0, 800.0, 500.0, 400.0), None);
    assert!((clamp_split_ratio(0.05) - 0.25).abs() < f32::EPSILON);
    assert!((clamp_split_ratio(0.95) - 0.75).abs() < f32::EPSILON);

    assert_eq!(
        next_tab_layout(TabLayout::TopbarWithVerticalTabs),
        TabLayout::HorizontalTopBar
    );
    assert_eq!(
        next_tab_layout(TabLayout::HorizontalTopBar),
        TabLayout::VerticalSidebar
    );
    assert_eq!(
        next_tab_layout(TabLayout::VerticalSidebar),
        TabLayout::TopbarWithVerticalTabs
    );

    let qr = crate::ui::qr_popover::encode_qr_l(b"https://example.com").expect("qr v1/v2");
    assert!(qr.size == 21 || qr.size == 25);
    assert!(qr.get(0, 0) && qr.get(6, 0) && qr.get(0, 6));
    assert!(crate::ui::qr_popover::encode_qr_l(&vec![b'a'; 200]).is_none());
}

#[test]
fn load_error_classification_translate_parsing_and_reorder_math() {
    use crate::session::{
        classify_load_error_code, reorder_index, should_launch_invaders_on_key, PageErrorKind,
    };
    use crate::translate::{chunk_texts_for_translation, parse_translate_single_json};

    assert_eq!(classify_load_error_code("ERR_ABORTED"), None);
    assert_eq!(
        classify_load_error_code("ERR_INTERNET_DISCONNECTED"),
        Some(PageErrorKind::NoInternet)
    );
    assert_eq!(
        classify_load_error_code("ERR_NAME_NOT_RESOLVED"),
        Some(PageErrorKind::NotFound)
    );
    assert_eq!(
        classify_load_error_code("ERR_CONNECTION_REFUSED"),
        Some(PageErrorKind::NotFound)
    );

    assert!(should_launch_invaders_on_key(true, false, true));
    assert!(!should_launch_invaders_on_key(true, true, true));
    assert!(!should_launch_invaders_on_key(false, false, true));
    assert!(!should_launch_invaders_on_key(true, false, false));

    let sample =
        r#"[[["Hello world","Bonjour le monde",null,null,1],["!","!",null,null,1]],null,"fr"]"#;
    let (translated, detected) = parse_translate_single_json(sample).expect("parse translate");
    assert_eq!(translated, "Hello world!");
    assert_eq!(detected.as_deref(), Some("fr"));

    let texts = vec!["aaaa".to_owned(), "bbbb".to_owned(), "cc".to_owned()];
    assert_eq!(
        chunk_texts_for_translation(&texts, 6),
        vec![vec![0], vec![1, 2]]
    );

    assert_eq!(reorder_index(4, 0, 2), Some(2));
    assert_eq!(reorder_index(4, 1, 1), None);
    assert_eq!(reorder_index(0, 0, 0), None);
}

#[test]
fn split_pane_rects_and_translate_console_bridge_parsing() {
    use crate::session::compute_split_pane_rects;
    use crate::translate::{build_apply_batch_js, parse_dom_extract_message};

    let (l, d, r) = compute_split_pane_rects(0.0, 0.0, 1000.0, 600.0, 0.4, 4.0);
    assert!((l[2] - 398.0).abs() < 0.01);
    assert!((d[0] - 398.0).abs() < 0.01 && (d[2] - 402.0).abs() < 0.01);
    assert!((r[0] - 402.0).abs() < 0.01 && (r[2] - 1000.0).abs() < 0.01);
    assert!(l[2] <= d[0] && d[2] <= r[0]);

    let extracted = parse_dom_extract_message(r#"__SHIZU_TR__:["Bonjour","Monde"]"#)
        .expect("valid __SHIZU_TR__ payload");
    assert_eq!(extracted, vec!["Bonjour".to_owned(), "Monde".to_owned()]);
    assert_eq!(parse_dom_extract_message("unrelated log message"), None);
    assert_eq!(parse_dom_extract_message("__SHIZU_TR__:not-json"), None);

    let js = build_apply_batch_js(2, &["Hello".to_owned(), "World".to_owned()]);
    assert!(js.contains("var k=2+i"));
    assert!(js.contains("Hello"));
}

#[test]
fn split_input_routing_error_search_url_and_invaders_wave_reset() {
    use crate::config::SearchEngine;
    use crate::session::{build_error_search_url, route_split_pointer, SplitPane};
    use crate::ui::invaders::InvadersGame;

    // 1. Split pane coordinate translation & focus switching
    let (p_left, lx, ly) = route_split_pointer(100.0, 50.0, 1100.0, 0.5, 300.0, 200.0);
    assert_eq!(p_left, SplitPane::Primary);
    assert_eq!((lx, ly), (200, 150));

    let (p_right, rx, ry) = route_split_pointer(100.0, 50.0, 1100.0, 0.5, 750.0, 250.0);
    assert_eq!(p_right, SplitPane::Secondary);
    assert_eq!((rx, ry), (150, 200));

    // 2. Search for "<query>" always produces a real search-engine URL (not raw broken host)
    let search_url =
        build_error_search_url("https://nonexistent.invalid/", SearchEngine::DuckDuckGo);
    assert!(search_url.starts_with("https://duckduckgo.com/"));
    assert!(search_url.contains("nonexistent.invalid"));
    assert_ne!(search_url, "https://nonexistent.invalid");

    // 3. Invaders wave reset leaves swarm at top spawn row with zero instant descent even on huge dt spike
    let mut game = InvadersGame::default();
    let initial_y = game.max_alien_y();
    assert!(initial_y < 0.45);
    game.tick_headless(5.0);
    assert!(
        (game.max_alien_y() - initial_y).abs() < 0.001,
        "swarm must not drop onto player on spawn frame or huge dt spike"
    );
    game.spawn_wave();
    assert!((game.max_alien_y() - initial_y).abs() < 0.001);
}

#[cfg(feature = "cef")]
#[test]
fn dirty_rect_coalescing_merges_and_collapses_over_60_percent() {
    use crate::cef_host::{coalesce_dirty_rects, DirtyRect};

    // >60% coverage collapses to full-frame (empty vec).
    let big = [DirtyRect {
        x: 0,
        y: 0,
        width: 800,
        height: 700,
    }];
    assert!(coalesce_dirty_rects(&big, 1000, 900).is_empty());

    // Small set (<=6 rects) under 60% preserved as-is.
    let small = [
        DirtyRect {
            x: 0,
            y: 0,
            width: 50,
            height: 50,
        },
        DirtyRect {
            x: 100,
            y: 100,
            width: 50,
            height: 50,
        },
    ];
    assert_eq!(coalesce_dirty_rects(&small, 1000, 1000).len(), 2);

    // >6 small rects under 60% merge into a single bounding rect.
    let many: Vec<DirtyRect> = (0..8)
        .map(|i| DirtyRect {
            x: i * 10,
            y: i * 10,
            width: 20,
            height: 20,
        })
        .collect();
    let merged = coalesce_dirty_rects(&many, 1000, 1000);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].x, 0);
    assert_eq!(merged[0].y, 0);
    assert_eq!(merged[0].width, 90);
    assert_eq!(merged[0].height, 90);
}

#[test]
fn autocomplete_rejects_mid_word_noise_and_caps_history_at_two() {
    use crate::autocomplete::{
        build_local_suggestions_filtered, is_noisy_history_entry, normalize_history_key,
        suggest_endpoint_url, OmniboxState, SuggestionKind,
    };
    use crate::config::SearchEngine;
    use crate::storage::HistoryEntry;
    use core::BrowserState;

    // 1. Mid-word substring matches are rejected; host-prefix and word-boundary matches pass.
    let state = BrowserState::new("Personal");
    let history = vec![
        // Mid-word match ("rust" inside "frustrated" / "trusted") -> must NOT match
        HistoryEntry {
            title: "Frustrated Developers Forum".to_owned(),
            url: "https://example.com/trusted-guides".to_owned(),
            timestamp_unix: 1,
        },
        // Auth / redirect / challenge noise -> must NOT match
        HistoryEntry {
            title: "Sign in to continue".to_owned(),
            url: "https://accounts.google.com/v3/signin?continue=https%3A%2F%2Fexample.com%2Fvery%2Flong%2Fredirect%2Ftarget%2Fpath".to_owned(),
            timestamp_unix: 2,
        },
        HistoryEntry {
            title: "Client Challenge".to_owned(),
            url: "https://rust-lang.org/challenge".to_owned(),
            timestamp_unix: 3,
        },
        // Valid matches including duplicates with different query strings
        HistoryEntry {
            title: "Rust Language".to_owned(),
            url: "https://www.rust-lang.org/?utm=a".to_owned(),
            timestamp_unix: 4,
        },
        HistoryEntry {
            title: "Rust Language Home".to_owned(),
            url: "https://rust-lang.org/#top".to_owned(),
            timestamp_unix: 5,
        },
        HistoryEntry {
            title: "Rust Book".to_owned(),
            url: "https://doc.rust-lang.org/book/".to_owned(),
            timestamp_unix: 6,
        },
        HistoryEntry {
            title: "Rust Playground".to_owned(),
            url: "https://play.rust-lang.org/".to_owned(),
            timestamp_unix: 7,
        },
    ];

    assert!(is_noisy_history_entry(
        "https://site.example/oauth/callback?state=abc",
        "Redirecting to app..."
    ));
    assert_eq!(
        normalize_history_key("https://www.rust-lang.org/?utm=a#top"),
        "rust-lang.org"
    );

    let local = build_local_suggestions_filtered("rust", &state, &[], &history, true, true, false);
    assert!(
        !local.iter().any(|s| s.title.contains("Frustrated")),
        "mid-word substring should be rejected"
    );
    assert!(
        !local
            .iter()
            .any(|s| s.title.contains("Challenge") || s.title.contains("Sign in")),
        "auth/challenge noise should be filtered out"
    );
    let hist_count = local
        .iter()
        .filter(|s| matches!(s.kind, SuggestionKind::History | SuggestionKind::Bookmark))
        .count();
    assert_eq!(hist_count, 2, "history/bookmark rows must be capped at 2");

    // 2. Live suggestions still get room (up to 6 rows) right beneath primary action + <=2 history.
    let mut omni = OmniboxState::default();
    omni.remote_suggestions = (1..=6).map(|i| format!("rust prediction {i}")).collect();
    let combined = omni.combined_suggestions(
        "rust",
        &state,
        &[],
        &history,
        SearchEngine::BraveSearch,
        "",
        true,
        true,
        false,
        true,
    );
    let live_count = combined
        .iter()
        .filter(|s| s.kind == SuggestionKind::Search)
        .count();
    assert_eq!(live_count, 6, "all 6 live predictions should fit");

    // 3. Keyless public endpoints are used (no keyed API endpoint).
    assert!(suggest_endpoint_url(SearchEngine::BraveSearch, "rust")
        .starts_with("https://duckduckgo.com/ac/?q=rust"));
    assert!(suggest_endpoint_url(SearchEngine::Google, "rust")
        .starts_with("https://suggestqueries.google.com/complete/search?client=firefox&q=rust"));
}

#[test]
fn session_crash_detection_and_ctrl_shift_t_restore_semantics() {
    use crate::session::{
        clean_initial_state, reopen_closed_tab_or_session, should_auto_restore_on_crash,
        snapshot_from_state_with_clean_exit,
    };
    use crate::storage::{SessionSnapshot, SessionTab, SessionWorkspace};
    use core::BrowserState;

    let make_snap = |clean_exit: bool| SessionSnapshot {
        workspaces: vec![SessionWorkspace {
            name: "Work".to_owned(),
            tabs: vec![
                SessionTab {
                    title: "Example".to_owned(),
                    url: "https://example.com".to_owned(),
                    protected: false,
                },
                SessionTab {
                    title: "Docs".to_owned(),
                    url: "https://docs.example.com".to_owned(),
                    protected: true,
                },
            ],
            active_tab_index: Some(1),
            exempt_from_discard: false,
            tab_groups: Vec::new(),
        }],
        active_workspace_index: 0,
        essentials: Vec::new(),
        restore_on_startup: false,
        clean_exit,
    };

    // 1. Crash detection distinguishes clean_exit = false vs true.
    assert!(should_auto_restore_on_crash(&make_snap(false)));
    assert!(!should_auto_restore_on_crash(&make_snap(true)));

    // Older JSON without clean_exit field defaults to clean_exit = true.
    let legacy_json = r#"{"workspaces":[],"active_workspace_index":0,"essentials":[],"restore_on_startup":false}"#;
    let legacy: SessionSnapshot = serde_json::from_str(legacy_json).expect("legacy session parses");
    assert!(legacy.clean_exit);

    // 2. Same-run closed tabs take priority over last_closed_session.
    let mut state = clean_initial_state();
    let ws = state.active_workspace_id();
    let mut recently_closed = vec![(
        ws,
        "SameRun".to_owned(),
        "https://samerun.example".to_owned(),
    )];
    let mut last_closed = Some(make_snap(true));

    assert!(reopen_closed_tab_or_session(
        &mut state,
        &mut recently_closed,
        &mut last_closed
    ));
    assert_eq!(
        state
            .active_tab_id()
            .and_then(|id| state.tab(id))
            .map(|t| t.url.as_str()),
        Some("https://samerun.example")
    );
    assert!(
        last_closed.is_some(),
        "last_closed_session must stay intact until stack is empty"
    );

    // 3. Once same-run stack is empty, Ctrl+Shift+T restores last_closed_session once and consumes it.
    let mut fresh = clean_initial_state();
    let mut empty_stack = Vec::new();
    let mut prev = Some(make_snap(true));

    assert!(reopen_closed_tab_or_session(
        &mut fresh,
        &mut empty_stack,
        &mut prev
    ));
    assert!(
        prev.is_none(),
        "last_closed_session must be consumed after restore"
    );
    let urls: Vec<&str> = fresh
        .active_workspace()
        .tab_ids
        .iter()
        .filter_map(|&id| fresh.tab(id).map(|t| t.url.as_str()))
        .collect();
    assert_eq!(
        urls,
        vec!["https://example.com", "https://docs.example.com"]
    );
    assert_eq!(
        fresh
            .active_tab_id()
            .and_then(|id| fresh.tab(id))
            .map(|t| t.url.as_str()),
        Some("https://docs.example.com")
    );

    // Pressing Ctrl+Shift+T again does nothing (no duplicate tabs).
    assert!(!reopen_closed_tab_or_session(
        &mut fresh,
        &mut empty_stack,
        &mut prev
    ));
    assert_eq!(fresh.tabs().count(), 2);

    // 4. Snapshot helper sets clean_exit flag accurately.
    let running_snap = snapshot_from_state_with_clean_exit(&fresh, false, false);
    assert!(!running_snap.clean_exit);
    let exit_snap = snapshot_from_state_with_clean_exit(&BrowserState::new("W"), false, true);
    assert!(exit_snap.clean_exit);
}

#[test]
fn bookmark_folder_json_backcompat_and_normalization() {
    use crate::storage::{folder_display_name, normalize_folder_path, Bookmark};

    // Existing flat bookmarks.json without "folder" field must deserialize cleanly.
    let legacy =
        r#"[{"title":"Docs","url":"https://docs.rs","pinned_to_bar":true,"icon_only":false}]"#;
    let parsed: Vec<Bookmark> = serde_json::from_str(legacy).expect("legacy bookmarks parse");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].folder, None);

    // Nested folder round-trip.
    let nested = Bookmark {
        title: "Rust".to_owned(),
        url: "https://rust-lang.org".to_owned(),
        pinned_to_bar: true,
        icon_only: false,
        folder: normalize_folder_path(" Work / Languages / "),
    };
    assert_eq!(nested.folder.as_deref(), Some("Work/Languages"));
    assert_eq!(folder_display_name("Work/Languages"), "Languages");
    let json = serde_json::to_string(&nested).expect("serialize nested bookmark");
    let back: Bookmark = serde_json::from_str(&json).expect("deserialize nested bookmark");
    assert_eq!(back, nested);
    assert_eq!(normalize_folder_path("  /  "), None);
}

#[test]
fn animation_progress_clamps_and_settles_to_idle() {
    use crate::ui::{ease_out_cubic, step_anim_progress};

    // ease_out_cubic endpoints and clamping.
    assert_eq!(ease_out_cubic(-1.0), 0.0);
    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    assert_eq!(ease_out_cubic(2.0), 1.0);
    assert!(ease_out_cubic(0.5) > 0.5);

    // Large dt is clamped to 0.05s so animations never jump straight through on frame hitches.
    let (next, active) = step_anim_progress(0.0, 1.0, 10.0, 0.20);
    assert!((next - 0.25).abs() < 1e-4);
    assert!(active);

    // Reaching target settles cleanly with active = false (zero idle repaints).
    let (done, still_active) = step_anim_progress(0.95, 1.0, 0.05, 0.12);
    assert_eq!(done, 1.0);
    assert!(!still_active);

    // Already settled returns false immediately.
    let (idle, idle_active) = step_anim_progress(0.0, 0.0, 0.016, 0.12);
    assert_eq!(idle, 0.0);
    assert!(!idle_active);
}

#[test]
fn per_site_shields_serde_overrides_and_forget_on_close() {
    use crate::config::{SiteShields, TrackerBlockMode, UiConfig};
    use crate::should_forget_host_on_close;
    use core::BrowserState;

    let mut cfg = UiConfig::default();
    assert_eq!(cfg.shields_for_host("example.com"), SiteShields::default());

    let custom = SiteShields {
        enabled: true,
        trackers_mode: TrackerBlockMode::Aggressive,
        block_scripts: true,
        block_fingerprinting: true,
        block_third_party_cookies: true,
        forget_on_close: true,
    };
    cfg.set_shields_for_host("Example.COM", custom.clone());
    assert_eq!(cfg.shields_for_host("example.com"), custom);

    // Round-trip through JSON.
    let json = serde_json::to_string(&cfg).expect("serialize UiConfig with site_shields");
    let back: UiConfig = serde_json::from_str(&json).expect("deserialize UiConfig");
    assert_eq!(back.shields_for_host("example.com"), custom);

    // Returning to default prunes the override entry.
    cfg.set_shields_for_host("example.com", SiteShields::default());
    assert!(cfg.site_shields.is_empty());

    // Forget-on-close triggers only when no remaining open tab matches that host.
    let mut state = BrowserState::new("Work");
    let ws = state.active_workspace_id();
    let t1 = state
        .open_tab(ws, "A", "https://example.com/1", true)
        .unwrap();
    let t2 = state
        .open_tab(ws, "B", "https://example.com/2", false)
        .unwrap();
    assert!(!should_forget_host_on_close(&state, "example.com", true));
    state.close_tab(t1);
    assert!(!should_forget_host_on_close(&state, "example.com", true));
    state.close_tab(t2);
    assert!(should_forget_host_on_close(&state, "example.com", true));
    assert!(!should_forget_host_on_close(&state, "example.com", false));
}

#[test]
fn bookmark_reorder_and_folder_move_preserve_order() {
    use crate::storage::{reorder_root_bookmark, Bookmark};

    let make = |title: &str, url: &str, folder: Option<&str>| Bookmark {
        title: title.to_owned(),
        url: url.to_owned(),
        pinned_to_bar: true,
        icon_only: false,
        folder: folder.map(str::to_owned),
    };

    let mut list = vec![
        make("A", "https://a.example", None),
        make("F1", "https://f1.example", Some("Work")),
        make("B", "https://b.example", None),
        make("C", "https://c.example", None),
    ];

    // Move root bookmark A past B and C (root target index 3 = end of root list).
    reorder_root_bookmark(&mut list, "https://a.example", 3);
    let root_urls: Vec<&str> = list
        .iter()
        .filter(|b| b.folder.is_none())
        .map(|b| b.url.as_str())
        .collect();
    assert_eq!(
        root_urls,
        vec![
            "https://b.example",
            "https://c.example",
            "https://a.example"
        ]
    );
    // Folder item remains untouched in its folder.
    assert!(list
        .iter()
        .any(|b| b.url == "https://f1.example" && b.folder.as_deref() == Some("Work")));

    // Move B into Work folder, then back to root.
    if let Some(b) = list.iter_mut().find(|b| b.url == "https://b.example") {
        b.folder = Some("Work".to_owned());
    }
    assert_eq!(
        list.iter()
            .filter(|b| b.folder.as_deref() == Some("Work"))
            .count(),
        2
    );
    if let Some(b) = list.iter_mut().find(|b| b.url == "https://b.example") {
        b.folder = None;
    }
    assert_eq!(
        list.iter()
            .filter(|b| b.folder.as_deref() == Some("Work"))
            .count(),
        1
    );

    // Move F1 out of folder directly to root index 0 using move_bookmark_to_root_at.
    crate::storage::move_bookmark_to_root_at(&mut list, "https://f1.example", 0);
    let root_urls_after: Vec<&str> = list
        .iter()
        .filter(|b| b.folder.is_none())
        .map(|b| b.url.as_str())
        .collect();
    assert_eq!(
        root_urls_after,
        vec![
            "https://f1.example",
            "https://b.example",
            "https://c.example",
            "https://a.example"
        ]
    );
    assert_eq!(
        list.iter()
            .filter(|b| b.folder.as_deref() == Some("Work"))
            .count(),
        0
    );
}
