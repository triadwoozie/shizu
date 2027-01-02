use std::time::{SystemTime, UNIX_EPOCH};

use adblock_engine::AdblockEngine;

#[test]
fn blocks_known_trackers_and_allows_normal_requests() {
    let engine = AdblockEngine::with_default_rules();

    let ad = engine.should_block(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        "https://news.example/article",
        "script",
    );
    assert!(ad.blocked);

    let tracker = engine.should_block(
        "https://www.google-analytics.com/analytics.js",
        "https://news.example/article",
        "script",
    );
    assert!(tracker.blocked);

    let normal = engine.should_block(
        "https://news.example/assets/app.js",
        "https://news.example/article",
        "script",
    );
    assert!(!normal.blocked);
}

#[test]
fn per_site_allowlist_bypasses_and_restores_blocking() {
    let engine = AdblockEngine::with_default_rules();
    let ad_url = "https://ad.doubleclick.net/ddm/ad.js";
    let page_url = "https://Example.COM/post";

    assert!(engine.should_block(ad_url, page_url, "script").blocked);

    assert!(engine.toggle_allowlist("example.com"));
    assert!(engine.is_allowlisted("EXAMPLE.COM"));
    assert!(!engine.should_block(ad_url, page_url, "script").blocked);

    assert!(!engine.toggle_allowlist("example.com"));
    assert!(!engine.is_allowlisted("example.com"));
    assert!(engine.should_block(ad_url, page_url, "script").blocked);
}

#[test]
fn flatbuffers_disk_cache_round_trip_preserves_blocking() {
    let engine = AdblockEngine::with_default_rules();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let cache_path = std::env::temp_dir().join(format!("browser-adblock-test-{nonce}.fb"));

    engine.save_cache_to_path(&cache_path).unwrap();
    let reloaded = AdblockEngine::load_cache_from_path(&cache_path)
        .unwrap()
        .expect("cache deserialization should succeed");
    let _ = std::fs::remove_file(&cache_path);

    assert!(
        reloaded
            .should_block(
                "https://ads.example.com/banner.png",
                "https://site.org/",
                "image"
            )
            .blocked
    );
    assert!(
        !reloaded
            .should_block("https://site.org/logo.png", "https://site.org/", "image")
            .blocked
    );
}

#[test]
fn cosmetic_resources_return_hidden_selectors_for_matching_site() {
    let engine = AdblockEngine::with_default_rules();

    let selectors = engine.hidden_css_selectors("https://example.com/home");
    assert!(selectors.contains(".ad-banner"));

    let res = engine.url_cosmetic_resources("https://example.com/home");
    assert!(res.hide_selectors.contains(".ad-banner"));

    // Allowlisting the site disables cosmetic hiding too.
    engine.set_allowlisted("example.com", true);
    assert!(engine
        .hidden_css_selectors("https://example.com/home")
        .is_empty());
}

#[test]
fn empty_source_url_post_beacons_and_subdomains_are_hardened() {
    use adblock_engine::extract_host;

    let engine = AdblockEngine::with_default_rules();

    // Missing first-party source URL must NOT silently bypass blocking.
    assert!(
        engine
            .should_block(
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                "",
                "script"
            )
            .blocked
    );

    // Non-GET telemetry beacons (POST) are evaluated properly.
    assert!(
        engine
            .should_block_with_method(
                "https://www.google-analytics.com/g/collect",
                "https://news.example/",
                "ping",
                "POST"
            )
            .blocked
    );

    // Query and fragment without trailing slash still parse cleanly.
    assert_eq!(
        extract_host("https://example.com?foo=bar"),
        Some("example.com".to_owned())
    );
    assert_eq!(
        extract_host("https://sub.example.com#sec"),
        Some("sub.example.com".to_owned())
    );

    // Allowlisting a parent domain covers its subdomains.
    engine.set_allowlisted("example.com", true);
    assert!(engine.is_allowlisted("sub.example.com"));
    assert!(
        !engine
            .should_block(
                "https://ad.doubleclick.net/ad.js",
                "https://sub.example.com/page",
                "script"
            )
            .blocked
    );
}

#[test]
fn custom_rules_block_allow_and_ignore_comments() {
    let engine = AdblockEngine::new_empty();
    engine.set_custom_rules(&[
        "! comment line".to_owned(),
        "@@||safe.ads.example^".to_owned(),
        "||ads.example^".to_owned(),
        "tracking-pixel".to_owned(),
    ]);
    assert!(engine.should_block_bool(
        "https://ads.example/banner.js",
        "https://site.test",
        "script",
        "GET"
    ));
    assert!(engine.should_block_bool(
        "https://sub.ads.example/a.js",
        "https://site.test",
        "script",
        "GET"
    ));
    assert!(!engine.should_block_bool(
        "https://safe.ads.example/ok.js",
        "https://site.test",
        "script",
        "GET"
    ));
    assert!(engine.should_block_bool(
        "https://cdn.test/tracking-pixel.png",
        "https://site.test",
        "image",
        "GET"
    ));
    assert!(!engine.should_block_bool(
        "https://normal.test/app.js",
        "https://site.test",
        "script",
        "GET"
    ));
}
