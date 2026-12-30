# AGENTS.md — Resource-Conscious Rust Browser

This file defines the non-negotiable architecture, performance rules, and pinned stack versions for all agents working in this repository. Keep `CLAUDE.md` and `GEMINI.md` symlinked to this file (`ln -sfn AGENTS.md CLAUDE.md && ln -sfn AGENTS.md GEMINI.md`).

## 1. Mission & Product Scope
We are building a cross-platform (Linux + Windows 10/11) resource-conscious desktop browser in pure Rust (`GPL-3.0-or-later`):
- **Look:** Zen-inspired slim vertical-tab left sidebar (nav row, compact URL pill, 3-across Essentials grid, workspace header, `+ New Tab`, vertical tab rows with dimmed `Discarded` state, bottom utility strip) using translucent dark/pure-black chrome (`~75%` alpha for Hyprland/compositor blur), `Departure Mono Nerd Font` typography, `Pixelarticons` (`24×24` crisp grid) chrome icons, and `0px` sharp inner webview corners.
- **Performance:** Blink/V8 speed from prebuilt CEF, reactive `egui` (zero idle CPU/GPU), native in-process `adblock-rust`, and proactive LRU tab discarding so 30–50 tabs stay flat on RAM.

### Explicitly Dropped in v1 (Do Not Build)
- Local Chromium compilation (always link prebuilt CEF via `CEF_PATH`).
- Rounded inner webview corners or outer padded frame around web pages.
- `backdrop-filter: blur()` inside CSS or continuous idle animations (compositor window blur behind translucent browser chrome is enabled; inner webview stays opaque).
- Gradient builder.
- Split View grouped tab rows (deferred to v2).

## 2. Pinned Stack (Exact Versions)
- **Browser engine:** `tauri-apps/cef-rs` `v158.1.1+158.0.7` (`cef` + `cef-dll-sys` pinned to exact `+158.0.7`), `Alloy` style (no Chrome toolbar UI).
- **UI shell:** `egui` `v0.38.1` (reactive mode only).
- **Ad & tracker blocking:** `adblock` `v0.13.9` (`brave/adblock-rust`, MPL-2.0).
- **UI reference:** `../zen-ref` (`zen-browser/desktop`, read-only sibling clone). Use strictly as a visual/layout token reference — never copy XUL/CSS/JS directly.
- **Media fallback (stock CEF):** System `mpv --hwdec=auto --demuxer-max-bytes=10M <url>`.
- **License:** `GPL-3.0-or-later` (replace all Zen, Brave, and Chromium trademarks).

## 3. Repository Layout & Strict Boundaries
```text
crates/
├── core/        # ZERO CEF or egui deps. Tab metadata, workspaces, Essentials, LRU discarder, persistence.
├── adblock/     # adblock-rust wrapper, FlatBuffers disk cache, async list updater, allowlist.
└── app/         # Reactive egui UI, cef-rs host, subprocess entry, mpv handoff.
    └── src/platform/  # linux.rs (DMA-BUF) & windows.rs (D3D11 shared handle)
scripts/         # CEF_PATH version guard & export/bundle helpers
artifacts/       # Build logs, benchmarks, zen-ui-spec.md (gitignored)
```
- `crates/core` MUST compile and pass `cargo test -p core` in under a second with zero CEF/egui dependencies.
- All platform-specific GPU import code stays under `crates/app/src/platform/`.
- Never commit anything from `../zen-ref` or `artifacts/`.

## 4. Non-Negotiable Technical Gotchas
1. **CEF Subprocess Hook First:** When CEF is enabled, call CEF's subprocess execution hook at the very top of `main()` before initializing `egui`, logging, or opening databases.
2. **Alloy Style + Process Caps:** Always use `Alloy` style (no Chrome UI) and pass `--process-per-site` and `--renderer-process-limit` (starting at `4`–`6`).
3. **Zero-Copy OSR (`OnAcceleratedPaint`):**
   - **Linux:** Use `DMA-BUF` on Wayland/X11. **Do NOT pass `--ozone-platform=headless`** (lacks GBM/DMA-BUF import; falls back to CPU pixmaps).
   - **Windows:** Use `D3D11` shared handles with `ID3D11Device1::OpenSharedResource1` (NOT `OpenSharedResource`).
4. **Hardware Video Decode (Linux):** Pass `--enable-features=AcceleratedVideoDecodeLinuxGL,AcceleratedVideoDecodeLinuxZeroCopyGL`. Verify `GpuVideoDecoder` in `chrome://media-internals` and `DEC` utilization in `amdgpu_top`/`nvtop`.
5. **Stock CEF Codec Gap:** Official prebuilt CEF skips H.264/AAC/HEVC. Trigger `mpv --hwdec=auto --demuxer-max-bytes=10M <url>` on user click or unsupported video error. Later swaps use `CEF_PATH` only — no Rust code changes.
6. **`egui` `0.38.x` Rules:** See the dedicated `## egui Rules` section below.
7. **`adblock-rust` Rules:**
   - Persist serialized FlatBuffers caches on disk for fast cold starts and ~75% lower RAM.
   - Keep `single-thread` OFF if shared across threads (or isolate matching onto one dedicated thread with `single-thread` ON).
   - Keep locks short inside `OnBeforeResourceLoad`; update filter lists asynchronously off the startup path.
8. **Git Identity:** Use the user's global git config (`user.name` / `user.email`); do not override with a hardcoded noreply identity.
9. **CEF Version Guard:** `cef-dll-sys` does not verify `CEF_PATH` matches `Cargo.lock`. Run `scripts/check-cef-version` before CEF builds.
10. **SSD & Disk-Write Hygiene (Do Not Thrash the SSD):**
   - Do **not** run `cargo clean` or wipe `target/` or CEF caches unless explicitly asked or recovering from corruption.
   - Reuse existing build artifacts and prebuilt CEF directories; avoid repeated full rebuilds or redundant debug+release builds in the same task.
   - Prefer `cargo check` for type/lint checks, and limit builds/tests to the specific crate (`-p core`, `-p app`) when iterating.
   - Keep `CARGO_INCREMENTAL=0` for one-off or release builds and avoid generating unnecessary full debuginfo; watch free space and avoid heavy swap activity (cap `-j` if memory gets tight).
   - Do not write large temporary files, repeated screenshots, or unbounded logs to disk (use `/tmp` only for small ephemeral outputs if needed).

## egui Rules
- **Version:** Pinned to `egui` `0.38.1` via `[workspace.dependencies]`.
- **Windowing & Rendering:** Use direct `winit` + `egui-wgpu` (do **not** use `eframe`, so zero-copy OSR `DMA-BUF`/`D3D11` integration stays clean).
- **Reactive Only:** Never run a continuous `request_repaint()` loop; repaint only on input, dirty frames, state changes, or short finite UI transitions (80–160ms, tuned for Intel Iris Xe) that stop repainting immediately once settled.
- **`0.38.x` Breaking Changes:** Keep `default_fonts` OFF (load fonts explicitly), use `Id::unique` instead of deprecated `Id::new`, and pass `impl AsIdSalt` to `Panel` constructors.
- **Visual Rules:** Translucent dark/pure-black chrome (`~75%` alpha) for compositor window blur, opaque inner webview viewport (`0px` sharp corners), `4px` corner rounding on chrome, `1px` hairline borders, `Departure Mono Nerd Font` for UI typography, and `Pixelarticons` (`24×24` grid) for all browser chrome icons. Short finite transitions (80–160ms) are allowed when they settle to idle.

## 5. Verification Before Finishing Any Task
- For `crates/core` changes: run `cargo test -p core` and ensure it stays fast and dependency-free.
- For `crates/app` UI-only changes: build/check without the `cef` feature enabled so no Chromium download is triggered.
- Always double-check that no continuous repaint loop, blur, translucency, or idle animation was introduced.