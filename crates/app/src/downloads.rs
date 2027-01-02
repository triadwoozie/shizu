//! Parallel HTTP byte-range downloader with automatic single-stream fallback.

#![allow(dead_code)]

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::storage::{DownloadEntry, DownloadState};

/// Minimum file size required to enable parallel byte-range downloads (4 MiB).
pub const MIN_PARALLEL_BYTES: u64 = 4 * 1024 * 1024;
/// Default minimum chunk count when splitting a parallel download.
pub const MIN_CHUNK_COUNT: usize = 4;
/// Maximum chunk count when splitting a large parallel download.
pub const MAX_CHUNK_COUNT: usize = 8;

/// Returns `true` when the server advertises byte-range support and the file
/// is at least [`MIN_PARALLEL_BYTES`].
#[must_use]
pub fn can_parallel_download(total_bytes: u64, accept_ranges: Option<&str>) -> bool {
    if total_bytes < MIN_PARALLEL_BYTES {
        return false;
    }
    accept_ranges.is_some_and(|v| v.trim().eq_ignore_ascii_case("bytes"))
}

/// Chooses between 4 and 8 chunks based on total file size.
#[must_use]
pub fn choose_chunk_count(total_bytes: u64) -> usize {
    const PER_CHUNK_TARGET: u64 = 4 * 1024 * 1024;
    let desired = (total_bytes / PER_CHUNK_TARGET) as usize;
    desired.clamp(MIN_CHUNK_COUNT, MAX_CHUNK_COUNT)
}

/// Partitions `total_bytes` into inclusive HTTP byte ranges `(start, end)`
/// covering `0..total_bytes` with no gaps or overlaps.
#[must_use]
pub fn partition_byte_ranges(total_bytes: u64, num_chunks: usize) -> Vec<(u64, u64)> {
    if total_bytes == 0 || num_chunks == 0 {
        return Vec::new();
    }
    let chunks = (num_chunks as u64).min(total_bytes);
    let base = total_bytes / chunks;
    let rem = total_bytes % chunks;
    let mut out = Vec::with_capacity(chunks as usize);
    let mut start = 0u64;
    for i in 0..chunks {
        let len = base + u64::from(i < rem);
        let end = start + len - 1;
        out.push((start, end));
        start = end + 1;
    }
    out
}

/// Result of attempting a HEAD probe for byte-range capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeProbeResult {
    pub total_bytes: u64,
    pub chunk_count: usize,
}

/// Probes `url` with HTTP `HEAD` and returns `Some(RangeProbeResult)` when
/// parallel byte-range downloading is supported.
#[must_use]
pub fn probe_parallel_range(url: &str) -> Option<RangeProbeResult> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .new_agent();
    let resp = agent.head(url).call().ok()?;
    let accept_ranges = resp
        .headers()
        .get("accept-ranges")
        .and_then(|v| v.to_str().ok());
    let total_bytes = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())?;
    if !can_parallel_download(total_bytes, accept_ranges) {
        return None;
    }
    Some(RangeProbeResult {
        total_bytes,
        chunk_count: choose_chunk_count(total_bytes),
    })
}

/// Tracks active background parallel downloads and emits `DownloadEntry` updates.
#[derive(Clone, Default)]
pub struct ParallelDownloadManager {
    updates: Arc<Mutex<Vec<DownloadEntry>>>,
}

impl ParallelDownloadManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(dead_code)]
    pub fn take_updates(&self) -> Vec<DownloadEntry> {
        let mut guard = self.updates.lock().unwrap();
        std::mem::take(&mut *guard)
    }

    /// Starts a parallel byte-range download on background threads.
    /// Calls `on_fallback` if any chunk fails so the caller can retry single-stream.
    #[allow(dead_code)]
    pub fn start_download(
        &self,
        id: u32,
        url: String,
        filename: String,
        target_path: PathBuf,
        probe: RangeProbeResult,
        timestamp_unix: u64,
        on_fallback: impl FnOnce() + Send + 'static,
    ) {
        let updates = Arc::clone(&self.updates);
        let total = probe.total_bytes;
        let ranges = partition_byte_ranges(total, probe.chunk_count);

        {
            let mut guard = updates.lock().unwrap();
            guard.push(DownloadEntry {
                id,
                filename: filename.clone(),
                url: url.clone(),
                path: target_path.clone(),
                received_bytes: 0,
                total_bytes: total as i64,
                speed_bps: 0,
                is_paused: false,
                state: DownloadState::InProgress,
                timestamp_unix,
            });
        }

        thread::spawn(move || {
            let file_res = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .read(true)
                .open(&target_path)
                .and_then(|f| f.set_len(total).map(|()| f));
            let Ok(_prealloc) = file_res else {
                on_fallback();
                return;
            };

            let received = Arc::new(AtomicU64::new(0));
            let failed = Arc::new(AtomicBool::new(false));
            let started = Instant::now();

            let mut handles = Vec::with_capacity(ranges.len());
            for (start, end) in ranges {
                let url_c = url.clone();
                let path_c = target_path.clone();
                let received_c = Arc::clone(&received);
                let failed_c = Arc::clone(&failed);
                let updates_c = Arc::clone(&updates);
                let filename_c = filename.clone();
                handles.push(thread::spawn(move || {
                    let agent = ureq::Agent::config_builder()
                        .timeout_connect(Some(Duration::from_secs(10)))
                        .build()
                        .new_agent();
                    let range_hdr = format!("bytes={start}-{end}");
                    let resp = match agent.get(&url_c).header("Range", &range_hdr).call() {
                        Ok(r) if r.status().as_u16() == 206 => r,
                        _ => {
                            failed_c.store(true, Ordering::Release);
                            return;
                        }
                    };
                    let mut out = match OpenOptions::new().write(true).open(&path_c) {
                        Ok(f) => f,
                        Err(_) => {
                            failed_c.store(true, Ordering::Release);
                            return;
                        }
                    };
                    if out.seek(SeekFrom::Start(start)).is_err() {
                        failed_c.store(true, Ordering::Release);
                        return;
                    }
                    let mut reader = resp.into_body().into_reader();
                    let mut buf = [0u8; 64 * 1024];
                    let mut remaining = end - start + 1;
                    let mut last_report = Instant::now();
                    while remaining > 0 {
                        if failed_c.load(Ordering::Acquire) {
                            return;
                        }
                        let to_read = (buf.len() as u64).min(remaining) as usize;
                        match reader.read(&mut buf[..to_read]) {
                            Ok(0) => {
                                failed_c.store(true, Ordering::Release);
                                return;
                            }
                            Ok(n) => {
                                if out.write_all(&buf[..n]).is_err() {
                                    failed_c.store(true, Ordering::Release);
                                    return;
                                }
                                remaining -= n as u64;
                                let total_now =
                                    received_c.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                                if last_report.elapsed() >= Duration::from_millis(120) {
                                    last_report = Instant::now();
                                    let elapsed = started.elapsed().as_secs_f64().max(0.001);
                                    let speed = (total_now as f64 / elapsed) as i64;
                                    let mut guard = updates_c.lock().unwrap();
                                    guard.push(DownloadEntry {
                                        id,
                                        filename: filename_c.clone(),
                                        url: url_c.clone(),
                                        path: path_c.clone(),
                                        received_bytes: total_now as i64,
                                        total_bytes: total as i64,
                                        speed_bps: speed,
                                        is_paused: false,
                                        state: DownloadState::InProgress,
                                        timestamp_unix,
                                    });
                                }
                            }
                            Err(_) => {
                                failed_c.store(true, Ordering::Release);
                                return;
                            }
                        }
                    }
                }));
            }

            for h in handles {
                let _ = h.join();
            }

            if failed.load(Ordering::Acquire) {
                let _ = std::fs::remove_file(&target_path);
                let mut guard = updates.lock().unwrap();
                guard.push(DownloadEntry {
                    id,
                    filename,
                    url,
                    path: target_path,
                    received_bytes: 0,
                    total_bytes: total as i64,
                    speed_bps: 0,
                    is_paused: false,
                    state: DownloadState::Canceled,
                    timestamp_unix,
                });
                on_fallback();
            } else {
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let speed = (total as f64 / elapsed) as i64;
                let mut guard = updates.lock().unwrap();
                guard.push(DownloadEntry {
                    id,
                    filename,
                    url,
                    path: target_path,
                    received_bytes: total as i64,
                    total_bytes: total as i64,
                    speed_bps: speed,
                    is_paused: false,
                    state: DownloadState::Completed,
                    timestamp_unix,
                });
            }
        });
    }
}
