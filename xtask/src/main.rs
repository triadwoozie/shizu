use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must live inside workspace root")
        .to_path_buf()
}

fn run_cmd(
    root: &Path,
    program: &str,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.current_dir(root).args(args);
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("failed to spawn `{program}`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`{program} {}` exited with {status}",
            args.join(" ")
        ));
    }
    Ok(())
}

fn task_check(root: &Path) -> Result<(), String> {
    let rustflags = env::var("RUSTFLAGS")
        .map(|existing| {
            if existing.contains("-D warnings") {
                existing
            } else {
                format!("{existing} -D warnings")
            }
        })
        .unwrap_or_else(|_| "-D warnings".to_owned());

    run_cmd(
        root,
        "cargo",
        &["check", "-p", "app", "--no-default-features", "--offline"],
        &[("RUSTFLAGS", &rustflags)],
    )?;
    run_cmd(
        root,
        "cargo",
        &["check", "-p", "app", "--features", "cef", "--offline"],
        &[("RUSTFLAGS", &rustflags)],
    )?;
    Ok(())
}

fn task_test(root: &Path) -> Result<(), String> {
    run_cmd(root, "cargo", &["test", "--workspace", "--offline"], &[])
}

fn task_build(root: &Path) -> Result<(), String> {
    run_cmd(
        root,
        "cargo",
        &["build", "--release", "-p", "app", "--features", "cef"],
        &[],
    )?;
    let runner = root.join("scripts/run-browser.sh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta =
            std::fs::metadata(&runner).map_err(|e| format!("missing {}: {e}", runner.display()))?;
        if meta.permissions().mode() & 0o111 == 0 {
            return Err(format!("{} is not executable", runner.display()));
        }
    }
    #[cfg(not(unix))]
    if !runner.is_file() {
        return Err(format!("missing {}", runner.display()));
    }
    Ok(())
}

fn task_verify_script(root: &Path) -> Result<(), String> {
    run_cmd(root, "python3", &["scripts/verify_browser.py"], &[])
}

fn task_smoke(root: &Path) -> Result<(), String> {
    task_verify_script(root)?;
    run_cmd(
        root,
        "cargo",
        &[
            "test",
            "-p",
            "app",
            "--offline",
            "settings_json_round_trip_and_corrupt_fallback",
        ],
        &[],
    )?;
    run_cmd(
        root,
        "cargo",
        &[
            "test",
            "-p",
            "app",
            "--offline",
            "layout_zoom_and_headless_smoke_initialization",
        ],
        &[],
    )?;
    Ok(())
}

fn task_verify(root: &Path) -> Result<(), String> {
    task_check(root)?;
    task_test(root)?;
    task_verify_script(root)?;
    Ok(())
}

struct ViewSpec {
    name: &'static str,
    file: &'static str,
    args: &'static str,
    desc: &'static str,
}

const DEFAULT_VIEWS: &[&str] = &["horizontal", "vertical", "menu_open", "settings"];

const ALL_VIEWS: &[ViewSpec] = &[
    ViewSpec { name: "horizontal", file: "horizontal.png", args: "--tab-layout horizontal", desc: "Horizontal tab strip + nav bar + bookmarks bar" },
    ViewSpec { name: "horizontal_home", file: "horizontal_home.png", args: "--tab-layout horizontal --show-home-button", desc: "Horizontal layout showing House Home button" },
    ViewSpec { name: "vertical", file: "vertical.png", args: "--tab-layout vertical", desc: "Zen vertical sidebar expanded" },
    ViewSpec { name: "menu_open", file: "menu_open.png", args: "--open-menu", desc: "3-dot browser dropdown menu" },
    ViewSpec { name: "settings", file: "settings.png", args: "--open-url browser://settings", desc: "Settings (Get started)" },
    ViewSpec { name: "settings_appearance", file: "settings_appearance.png", args: "--open-url browser://settings --settings-section appearance", desc: "Settings Appearance (sliders, swatches, window controls)" },
    ViewSpec { name: "bookmarks", file: "bookmarks.png", args: "--open-url browser://bookmarks", desc: "Bookmarks manager page" },
    ViewSpec { name: "bookmarks_hidden", file: "bookmarks_hidden.png", args: "--tab-layout horizontal --no-bookmarks-bar", desc: "Horizontal layout with bookmarks bar hidden" },
    ViewSpec { name: "omnibox", file: "omnibox.png", args: "--focus-url --query rust", desc: "Omnibox focused with autocomplete query" },
    ViewSpec { name: "omnibox_wide", file: "omnibox_wide.png", args: "--tab-layout horizontal --wide-url-bar --focus-url --query rust", desc: "Wide address bar with flush autocomplete dropdown" },
    ViewSpec { name: "full_urls", file: "full_urls.png", args: "--tab-layout horizontal --always-full-urls --open-url https://www.instagram.com/explore/", desc: "Unfocused omnibox showing full URL" },
    ViewSpec { name: "short_urls", file: "short_urls.png", args: "--tab-layout horizontal --open-url https://www.instagram.com/explore/", desc: "Unfocused omnibox showing shortened host" },
    ViewSpec { name: "omnibox_zoom", file: "omnibox_zoom.png", args: "--tab-layout horizontal --zoom 125", desc: "Omnibox showing non-100% zoom reset pill" },
    ViewSpec { name: "density_comfortable", file: "density_comfortable.png", args: "--tab-layout horizontal --density comfortable", desc: "Comfortable density tier (horizontal top bar)" },
    ViewSpec { name: "extensions_popover", file: "extensions_popover.png", args: "--tab-layout horizontal --open-extensions", desc: "Toolbar Extensions popover" },
    ViewSpec { name: "downloads_popover", file: "downloads_popover.png", args: "--tab-layout horizontal --open-downloads", desc: "Toolbar Downloads popover" },
    ViewSpec { name: "site_info", file: "site_info.png", args: "--tab-layout horizontal --open-site-info", desc: "Site info & per-site permissions popover" },
    ViewSpec { name: "extensions_page", file: "extensions_page.png", args: "--open-url browser://extensions", desc: "Extensions management page" },
    ViewSpec { name: "discards", file: "discards.png", args: "--open-url browser://discards", desc: "Tab Discards & memory page" },
    ViewSpec { name: "history", file: "history.png", args: "--open-url browser://history", desc: "History page" },
    ViewSpec { name: "downloads_page", file: "downloads_page.png", args: "--open-url browser://downloads", desc: "Downloads page" },
    ViewSpec { name: "compact_horizontal", file: "compact_horizontal.png", args: "--tab-layout horizontal --compact", desc: "Compact Mode (horizontal top bar)" },
    ViewSpec { name: "compact_vertical", file: "compact_vertical.png", args: "--tab-layout vertical --compact", desc: "Compact Mode (vertical sidebar)" },
    ViewSpec { name: "palette", file: "palette.png", args: "--open-palette", desc: "Command palette modal" },
];

fn task_visual(root: &Path, extra_args: &[String]) -> Result<(), String> {
    let mut out_dir = PathBuf::from("/tmp/browser-shots");
    let mut delay_ms = "650".to_owned();
    let mut capture_all = false;
    let mut requested: Vec<String> = Vec::new();
    let mut list_only = false;

    let mut i = 0;
    while i < extra_args.len() {
        match extra_args[i].as_str() {
            "--all" => capture_all = true,
            "--list" => list_only = true,
            "--out-dir" => {
                i += 1;
                if let Some(p) = extra_args.get(i) {
                    out_dir = PathBuf::from(p);
                }
            }
            "--delay-ms" => {
                i += 1;
                if let Some(ms) = extra_args.get(i) {
                    delay_ms = ms.clone();
                }
            }
            "--views" => {
                i += 1;
                while i < extra_args.len() && !extra_args[i].starts_with("--") {
                    for part in extra_args[i].split(',') {
                        let name = part.trim();
                        if !name.is_empty() {
                            requested.push(name.to_owned());
                        }
                    }
                    i += 1;
                }
                continue;
            }
            other => {
                for part in other.split(',') {
                    let name = part.trim();
                    if !name.is_empty() {
                        requested.push(name.to_owned());
                    }
                }
            }
        }
        i += 1;
    }

    if list_only {
        println!("Default views: {}", DEFAULT_VIEWS.join(", "));
        println!("All available views:");
        for v in ALL_VIEWS {
            println!("  {:22} {} — {}", v.name, v.file, v.desc);
        }
        return Ok(());
    }

    let selected: Vec<&ViewSpec> = if capture_all {
        ALL_VIEWS.iter().collect()
    } else if !requested.is_empty() {
        let mut out = Vec::new();
        for name in &requested {
            let Some(spec) = ALL_VIEWS.iter().find(|v| v.name == name) else {
                return Err(format!(
                    "unknown visual view `{name}` (run `cargo xtask visual --list`)"
                ));
            };
            out.push(spec);
        }
        out
    } else {
        DEFAULT_VIEWS
            .iter()
            .filter_map(|name| ALL_VIEWS.iter().find(|v| v.name == *name))
            .collect()
    };

    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;

    let bin = root.join("target/release/app");
    if !bin.is_file() {
        task_build(root)?;
    }

    let script = root.join("scripts/capture-visual.sh");
    let out_str = out_dir.to_string_lossy().into_owned();
    let specs: Vec<String> = selected
        .iter()
        .map(|v| format!("{}::{}", v.file, v.args))
        .collect();
    let mut cmd_args: Vec<&str> = vec![out_str.as_str(), delay_ms.as_str()];
    for s in &specs {
        cmd_args.push(s.as_str());
    }
    run_cmd(
        root,
        script.to_str().unwrap_or("scripts/capture-visual.sh"),
        &cmd_args,
        &[],
    )?;
    Ok(())
}

fn print_usage() {
    eprintln!("Usage: cargo xtask <check|test|build|smoke|visual|verify>");
    eprintln!("  visual flags: [--list] [--all] [--views a,b,c] [--out-dir DIR] [--delay-ms MS]");
}

fn main() -> ExitCode {
    let root = repo_root();
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return ExitCode::from(2);
    };

    let res = match cmd {
        "check" => task_check(&root),
        "test" => task_test(&root),
        "build" => task_build(&root),
        "smoke" => task_smoke(&root),
        "visual" => task_visual(&root, &args[1..]),
        "verify" => task_verify(&root),
        _ => {
            print_usage();
            return ExitCode::from(2);
        }
    };

    match res {
        Ok(()) => {
            println!("xtask {cmd}: OK");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("xtask {cmd} failed: {err}");
            ExitCode::FAILURE
        }
    }
}
