// rclone backend (OMA-CommanderRclone v5, merged into OMA-Commander v14): system `rclone` command.
// Same commander structure as Commander FTP v11; the remote side is
// an rclone remote (gdrive:, nas:, ...) instead of FTP/SSH.
// Nothing runs automatically: listing/transfer/delete start only
// from Connect / transfer / delete buttons in the UI. rclone keeps
// its own credentials in rclone.conf; this app stores none.
use omacommftp_core::{
    bulk_caps, check_remote, clamp_concurrency, expand, is_not_found_error,
    is_rclone_skipped_line, normalize_remote_path_for, parse_lsjson,
    format_bwlimit_mbps, parse_progress_line, parse_size_json,
    parse_transferring_line, ActiveTransfer, parse_checks_line, parse_copied_line,
    parse_errors_line, classify_rclone_message,
    compare_lsjson_args, compare_strip_prefix, rclone_bulk_copy_flags_ex,
    sanitize_bwlimit_mbps,
    rclone_flags_for_share, rclone_transfer_flags_conc_ex, rclone_flags_no_check_dest,
    format_rclone_args, stream_local_compare_ex, LsjsonStreamParser,
    ProgressSplitter, remote_join_dedup, remote_spec, RemoteEntry,
    StreamingCompare, TransferStats,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::process::{Child, Command, Stdio};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::sync::{Arc, Mutex};
use tauri::Emitter;

fn rclone_bin() -> Result<String, String> {
    // v16: cache - this ran `rclone version` once per selected
    // item, so parallel rows sat queued while it re-probed.
    static BIN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if let Some(cached) = BIN.get() {
        return cached.clone().ok_or_else(|| {
            "rclone이 설치돼 있지 않아요. 먼저 rclone을 설치하고 `rclone config`로 remote를 만들어 주세요.".to_string()
        });
    }
    let found = rclone_bin_probe();
    let _ = BIN.set(found.clone());
    found.ok_or_else(|| {
        "rclone이 설치돼 있지 않아요. 먼저 rclone을 설치하고 `rclone config`로 remote를 만들어 주세요.".to_string()
    })
}

fn rclone_bin_probe() -> Option<String> {
    for cand in ["rclone", "/usr/bin/rclone", "/usr/local/bin/rclone"] {
        if Command::new(cand)
            .arg("version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some(cand.to_string());
        }
    }
    None
}

fn run_capture(args: &[&str]) -> Result<String, String> {
    let bin = rclone_bin()?;
    let out = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|e| format!("rclone 실행 실패: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let msg = stderr
            .lines()
            .filter(|l| !l.trim().is_empty())
            .last()
            .unwrap_or("rclone 오류")
            .trim()
            .to_string();
        Err(format!(
            "rclone 실패 (종료 코드 {}): {msg}",
            out.status.code().unwrap_or(-1)
        ))
    }
}

/// v21: stream the compare lsjson straight off the pipe into
/// the classifier. v20 captured the whole recursive listing as
/// one String, built a serde_json::Value tree over it, then
/// local+remote Vecs and HashMap indexes — measured 204 MB peak
/// RSS at the reported scale (570k entries) in this process
/// alone, on top of rclone's own listing memory. Streaming
/// peaks at 16.5 MB for the same input (core example
/// compare_bench). Registered so [비교 취소] kills the process
/// group mid-listing; progress events throttle to 1/s.
fn emit_compare_progress(
    app: &tauri::AppHandle, compare_id: &str, phase: &str, count: u64,
) {
    let _ = app.emit("compare-progress", serde_json::json!({
        "compareId": compare_id, "phase": phase, "count": count,
    }));
}

fn stream_lsjson_into(
    app: &tauri::AppHandle,
    args: &[&str],
    jobs: &Arc<RemoteJobs>,
    compare_id: &str,
    cmp: &mut StreamingCompare,
) -> Result<(), String> {
    if jobs.is_compare_cancelled(compare_id) {
        return Err("비교를 취소했어요".into());
    }
    let bin = rclone_bin()?;
    let mut cmd = Command::new(&bin);
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("rclone 실행 실패: {e}"))?;
    let pid = child.id();
    jobs.compare_pids.lock().unwrap()
        .insert(compare_id.to_string(), pid);
    if jobs.is_compare_cancelled(compare_id) {
        signal_process_group(pid, "-TERM");
    }
    // stderr: keep only a small tail for the error message.
    let stderr_thread = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let mut tail: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match err.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        tail.extend_from_slice(&buf[..n]);
                        if tail.len() > 8192 {
                            let cut = tail.len() - 8192;
                            tail.drain(..cut);
                        }
                    }
                }
            }
            String::from_utf8_lossy(&tail).into_owned()
        })
    });
    let mut parser = LsjsonStreamParser::new();
    let mut parse_result: Result<(), String> = Ok(());
    let mut last_emit = std::time::Instant::now()
        - std::time::Duration::from_secs(2);
    if let Some(mut out) = child.stdout.take() {
        let mut buf = [0u8; 65536];
        loop {
            match out.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if parse_result.is_ok() {
                        parse_result = (|| {
                            for e in parser.feed(&buf[..n])? {
                                cmp.add_remote(e)?;
                            }
                            Ok(())
                        })();
                        if parse_result.is_err() {
                            signal_process_group(pid, "-TERM");
                        }
                    }
                    if last_emit.elapsed()
                        >= std::time::Duration::from_secs(1) {
                        last_emit = std::time::Instant::now();
                        emit_compare_progress(app, compare_id,
                            "remote", cmp.remote_count);
                    }
                }
                Err(_) => break,
            }
        }
    }
    let status = child.wait();
    jobs.compare_pids.lock().unwrap().remove(compare_id);
    let stderr = stderr_thread
        .and_then(|t| t.join().ok()).unwrap_or_default();
    if jobs.is_compare_cancelled(compare_id) {
        return Err("비교를 취소했어요".into());
    }
    parse_result?;
    parser.finish()?;
    let status = status.map_err(|e| format!("rclone 실행 실패: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        let msg = stderr.lines().filter(|l| !l.trim().is_empty())
            .last().unwrap_or("rclone 오류").trim().to_string();
        Err(format!("rclone 실패 (종료 코드 {}): {msg}",
            status.code().unwrap_or(-1)))
    }
}

#[tauri::command]
pub async fn rclone_remotes() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let text = run_capture(&["listremotes"])?;
        Ok(text
            .lines()
            .map(|l| l.trim().trim_end_matches(':').to_string())
            .filter(|l| !l.is_empty())
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rclone_test(remote: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let ver = run_capture(&["version"])?;
        let first = ver.lines().next().unwrap_or("rclone").to_string();
        // Listing the root is the real connection test.
        let items = list(&remote, "")?;
        Ok(format!("{first} · {remote}: 접속됨 ({}개)", items.len()))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn list(remote: &str, path: &str) -> Result<Vec<RemoteEntry>, String> {
    let remote = check_remote(remote)?;
    let path = normalize_remote_path_for(&remote, path);
    let spec = remote_spec(&remote, &path);
    let text = match run_capture(&["lsjson", "--no-mimetype", "--no-modtime=false", &spec]) {
        Ok(t) => t,
        Err(e) if is_not_found_error(&e) => {
            // v2: no retry - the same lsjson failed twice in Bufflo's
            // log. Say which folder is missing and how to recover.
            return Err(format!(
                "폴더가 없어요: {spec} — 원격 폴더 칸을 비우면 루트({remote}:)로 가요. 상위 폴더(↑)나 홈으로 돌아가거나, 있는 폴더 이름인지 확인해 주세요."
            ));
        }
        Err(e) => {
            // Only an old rclone rejecting the flags earns a plain retry.
            let l = e.to_lowercase();
            if l.contains("unknown flag") || l.contains("unknown shorthand") {
                run_capture(&["lsjson", &spec])?
            } else {
                return Err(e);
            }
        }
    };
    parse_lsjson(&text)
}

/// Google Drive remote? (`rclone config show` type = drive)
/// Only then is --drive-chunk-size passed; other backends would
/// reject/ignore it. Failure to tell = false (safe default).
fn remote_is_drive(remote: &str) -> bool {
    run_capture(&["config", "show", remote])
        .map(|t| t.lines().any(|l| {
            let l = l.trim();
            l.starts_with("type") && l.contains("drive")
        }))
        .unwrap_or(false)
}

#[tauri::command]
pub async fn rclone_list(remote: String, path: String) -> Result<Vec<RemoteEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || list(&remote, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StatsItem {
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[tauri::command]
pub async fn rclone_transfer_stats(
    remote: String,
    items: Vec<StatsItem>,
) -> Result<Vec<TransferStats>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        Ok(items
            .iter()
            .map(|it| {
                let name = it
                    .path
                    .trim_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or(&it.path)
                    .to_string();
                if !it.is_dir {
                    return TransferStats {
                        name,
                        bytes: it.size_bytes,
                        count: 1,
                        unknown: 0,
                    };
                }
                // Folder: real inner file count/bytes, not "1 item, 0 B".
                match run_capture(&["size", "--json", &remote_spec(&remote, &it.path)])
                    .ok()
                    .and_then(|t| parse_size_json(&t))
                {
                    Some((bytes, count)) => TransferStats {
                        name,
                        bytes,
                        count,
                        unknown: 0,
                    },
                    None => TransferStats {
                        name,
                        bytes: 0,
                        count: 1,
                        unknown: 1,
                    },
                }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rclone_mkdir(remote: String, path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let spec = remote_spec(&remote, &path);
        run_capture(&["mkdir", &spec])?;
        Ok(format!("폴더 만들었어요: {spec}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn rclone_delete(remote: String, items: Vec<StatsItem>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let mut done = 0;
        for it in &items {
            let spec = remote_spec(&remote, &it.path);
            // Folder = purge (whole tree), file = deletefile.
            // UI previews + confirms first; no remote trash.
            if it.is_dir {
                run_capture(&["purge", &spec])?;
            } else {
                run_capture(&["deletefile", &spec])?;
            }
            done += 1;
        }
        Ok(format!("{done}개 삭제했어요 ({remote}:)"))
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- transfers with whole-batch + per-file progress ----------
#[derive(Default)]
pub struct RemoteJobs {
    cancelled: Mutex<HashSet<String>>,
    /// v16: individually cancelled items of a running job.
    cancelled_items: Mutex<HashSet<(String, usize)>>,
    /// v16: pids keyed by (job, item) so one row's cancel stops
    /// only that item's rclone process group.
    pids: Mutex<HashMap<(String, usize), HashSet<u32>>>,
    /// v20: running compare (lsjson) processes, cancellable from
    /// the compare button while a huge recursive listing runs.
    compare_cancelled: Mutex<HashSet<String>>,
    compare_pids: Mutex<HashMap<String, u32>>,
}

impl RemoteJobs {
    fn is_job_cancelled(&self, job_id: &str) -> bool {
        self.cancelled.lock().unwrap().contains(job_id)
    }
    fn is_cancelled(&self, job_id: &str, idx: usize) -> bool {
        self.is_job_cancelled(job_id)
            || self.cancelled_items.lock().unwrap()
                .contains(&(job_id.to_string(), idx))
    }
    fn register_pid(&self, job_id: &str, idx: usize, pid: u32) {
        self.pids
            .lock()
            .unwrap()
            .entry((job_id.to_string(), idx))
            .or_default()
            .insert(pid);
    }
    fn unregister_pid(&self, job_id: &str, idx: usize, pid: u32) {
        let key = (job_id.to_string(), idx);
        let mut pids = self.pids.lock().unwrap();
        if let Some(set) = pids.get_mut(&key) {
            set.remove(&pid);
            if set.is_empty() {
                pids.remove(&key);
            }
        }
    }
    fn pids_for_job(&self, job_id: &str) -> Vec<u32> {
        self.pids
            .lock()
            .unwrap()
            .iter()
            .filter(|((j, _), _)| j == job_id)
            .flat_map(|(_, set)| set.iter().copied())
            .collect()
    }
    fn is_compare_cancelled(&self, compare_id: &str) -> bool {
        self.compare_cancelled.lock().unwrap().contains(compare_id)
    }
    fn pids_for_item(&self, job_id: &str, idx: usize) -> Vec<u32> {
        self.pids
            .lock()
            .unwrap()
            .get(&(job_id.to_string(), idx))
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }
}

/// Signal a whole rclone process group. Each transfer child is put in
/// its own process group below, so helpers rclone may spawn cannot keep
/// an upload alive after the parent is signalled. Negative PID is the
/// POSIX process-group form; fall back to the single PID if needed.
fn signal_process_group(pid: u32, signal: &str) {
    #[cfg(unix)]
    {
        let group = format!("-{pid}");
        let ok = Command::new("kill")
            .args([signal, &group])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return;
        }
    }
    let _ = Command::new("kill")
        .args([signal, &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// v3 cancel fix. v2 managed `Arc<RemoteJobs>` but this command asked
/// Tauri for `State<RemoteJobs>`, so the invoke could fail before any
/// PID was signalled and the frontend swallowed that error. Ask for the
/// managed Arc type, TERM every live rclone process group now, then
/// KILL any still-registered group after a short grace period. The
/// still-registered check avoids signalling a reused PID.
#[tauri::command]
pub fn rclone_job_cancel(
    state: tauri::State<'_, Arc<RemoteJobs>>,
    job_id: String,
) -> Result<usize, String> {
    let jobs = state.inner().clone();
    jobs.cancelled.lock().unwrap().insert(job_id.clone());
    let pids = jobs.pids_for_job(&job_id);
    for pid in &pids {
        signal_process_group(*pid, "-TERM");
    }
    if !pids.is_empty() {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            for pid in jobs.pids_for_job(&job_id) {
                signal_process_group(pid, "-KILL");
            }
        });
    }
    Ok(pids.len())
}

/// v16: cancel ONE item of a running rclone job; other parallel
/// items keep going. Emits cancelled immediately so the row flips
/// even if the item was still queued inside the job.
#[tauri::command]
pub fn rclone_item_cancel(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<RemoteJobs>>,
    job_id: String,
    item_index: usize,
) -> Result<usize, String> {
    let jobs = state.inner().clone();
    jobs.cancelled_items
        .lock()
        .unwrap()
        .insert((job_id.clone(), item_index));
    let pids = jobs.pids_for_item(&job_id, item_index);
    for pid in &pids {
        signal_process_group(*pid, "-TERM");
    }
    if !pids.is_empty() {
        let (jobs2, job2) = (jobs.clone(), job_id.clone());
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            for pid in jobs2.pids_for_item(&job2, item_index) {
                signal_process_group(pid, "-KILL");
            }
        });
    }
    let _ = app.emit(
        "job-progress",
        serde_json::json!({
            "jobId": job_id, "kind": "item", "status": "cancelled",
            "itemIndex": item_index, "name": "", "error": "취소했어요",
            "total": 0
        }),
    );
    Ok(pids.len())
}

#[derive(Clone, Default)]
struct ItemState {
    bytes_done: u64,
    files_done: u64,
    status: String, // running / done / failed / cancelled / skipped
    error: String,
    speed_bps: u64,
    /// v19: files rclone skipped via --ignore-existing.
    skipped_files: u64,
    /// v21: preparing phase label ("전송 준비 중…" etc.), empty
    /// once real transfer stats arrive.
    phase: String,
    last_emit: Option<std::time::Instant>,
    /// v24: files rclone is transferring inside this item right
    /// now (bulk folder = one process, --transfers N inside).
    /// Bounded to 16; entries unseen for >3s roll off in emit.
    active: Vec<(ActiveTransfer, std::time::Instant)>,
    /// v24: last (bytes, time) sample for delta speed when the
    /// stats line carries no usable speed (small files).
    speed_sample: Option<(u64, std::time::Instant)>,
    checks_done: u64,
    checks_total: u64,
    /// v25: aggregate rclone ETA + totals from the stats line.
    /// Core parsed ETA since v15 but it was dropped here, so
    /// the transfer window never saw it.
    eta_secs: Option<u64>,
    bytes_total: u64,
    files_total: u64,
    /// v25: completed-file log feed (total + recent names).
    completed_total: u64,
    completed_recent: Vec<String>,
    concurrency: usize,
    /// v27: exact rclone argv applied (logged once by the UI).
    applied_args: String,
    errors: u64,
    /// v30: every error/retry line (file + reason), total +
    /// recent buffer, so the UI log shows ALL of them — v29
    /// kept only the last message and a count (오류 42개).
    error_total: u64,
    error_recent: Vec<String>,
    last_message: String,
    message_kind: String,
}

struct JobCtx {
    app: tauri::AppHandle,
    job_id: String,
    total_items: usize,
    states: Mutex<Vec<ItemState>>,
    names: Vec<String>,
}

impl JobCtx {
    fn emit(&self, idx: usize) {
        let states = self.states.lock().unwrap().clone();
        let bytes: u64 = states.iter().map(|s| s.bytes_done).sum();
        let files: u64 = states.iter().map(|s| s.files_done).sum();
        let done_items = states.iter().filter(|s| s.status == "done").count();
        let st = &states[idx];
        let _ = self.app.emit(
            "job-progress",
            serde_json::json!({
                "jobId": self.job_id,
                "done": done_items,
                "total": self.total_items,
                "name": self.names.get(idx).cloned().unwrap_or_default(),
                "bytesDone": bytes,
                "filesDone": files,
                // v15: real kind (v14 always said "bytes", even
                // for done/failed, so batch completion relied on
                // filesDone alone).
                "kind": match st.status.as_str() {
                    "done" => "done",
                    "failed" | "cancelled" | "skipped" => "item",
                    _ => "bytes",
                },
                "skippedFiles": st.skipped_files,
                "phase": st.phase,
                "itemSpeed": st.speed_bps,
                "checksDone": st.checks_done,
                "checksTotal": st.checks_total,
                "itemEtaSecs": st.eta_secs,
                "itemBytesTotal": st.bytes_total,
                "itemFilesTotal": st.files_total,
                "completedTotal": st.completed_total,
                "completedRecent": st.completed_recent,
                "concurrency": st.concurrency,
                "appliedArgs": st.applied_args,
                "errorCount": st.errors,
                "errorTotal": st.error_total,
                "errorRecent": st.error_recent,
                "lastMessage": st.last_message,
                "messageKind": st.message_kind,
                "activeFiles": st.active.iter()
                    .filter(|(_, seen)| seen.elapsed()
                        <= std::time::Duration::from_secs(3))
                    .map(|(a, _)| serde_json::json!({
                        "name": a.name, "percent": a.percent,
                        "sizeBytes": a.size_bytes,
                        "doneBytes": a.done_bytes,
                        "speedBps": a.speed_bps,
                        "etaSecs": a.eta_secs,
                    })).collect::<Vec<_>>(),
                "itemIndex": idx,
                "itemBytesDone": st.bytes_done,
                "itemFilesDone": st.files_done,
                "status": if st.status.is_empty() { "running" } else { &st.status },
                "error": st.error,
            }),
        );
    }
    fn update(&self, idx: usize, f: impl FnOnce(&mut ItemState)) {
        // v21: throttle progress emits to ~5/s per item (a
        // --ignore-existing run can report thousands of skipped
        // files); status/phase changes always go out at once.
        let force = {
            let mut s = self.states.lock().unwrap();
            let before = (s[idx].status.clone(), s[idx].phase.clone());
            f(&mut s[idx]);
            let changed = before != (s[idx].status.clone(),
                s[idx].phase.clone());
            let due = s[idx].last_emit
                .map(|t| t.elapsed() >= std::time::Duration::from_millis(200))
                .unwrap_or(true);
            if changed || due {
                s[idx].last_emit = Some(std::time::Instant::now());
                true
            } else { false }
        };
        if force { self.emit(idx); }
    }
}

fn base_name(p: &str) -> String {
    p.trim_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(p)
        .to_string()
}

/// One transfer row = one or more rclone processes run in
/// sequence ("segments"). Normal upload/download: one segment per
/// selected item. v20 bulk compare upload: ONE row whose segments
/// are the selected roots (or the whole folder), each a single
/// recursive `rclone copy` — never one process per file (v19
/// built 371,176 processes + 56,424 mkdirs and froze). Progress
/// bytes/files accumulate across segments into the one row.
/// Folder segments use `copy`, file segments `copyto`.
#[allow(clippy::too_many_arguments)]
fn transfer_segments(
    ctx: &Arc<JobCtx>,
    jobs: &Arc<RemoteJobs>,
    idx: usize,
    segments: &[(String, String, bool)], // (src, dst, is_dir)
    flags: &[String],
    ignore_existing: bool,
    item_bytes: u64,
    item_count: u64,
    preparing: bool,
) -> Result<(), String> {
    let bin = rclone_bin()?;
    let mut base_bytes = 0u64;
    let mut base_files = 0u64;
    for (src, dst, is_dir) in segments {
        if jobs.is_cancelled(&ctx.job_id, idx) {
            ctx.update(idx, |s| {
                s.status = "cancelled".into();
                s.error = "취소했어요".into();
            });
            return Err("취소했어요".into());
        }
        // v27: log the exact argv actually applied, so
        // "--transfers 4 but only 1 moving" is diagnosable.
        {
            let mut argv = vec!["rclone".to_string(),
                if *is_dir { "copy".into() } else { "copyto".into() },
                src.clone(), dst.clone()];
            argv.extend(flags.iter().cloned());
            let line = format_rclone_args(&argv);
            ctx.update(idx, |s| {
                s.applied_args = line;
                s.concurrency = flags.windows(2)
                    .find(|w| w[0] == "--transfers")
                    .and_then(|w| w[1].parse().ok())
                    .unwrap_or(s.concurrency);
            });
        }
        let mut cmd = Command::new(&bin);
        #[cfg(unix)]
        cmd.process_group(0);
        cmd.arg(if *is_dir { "copy" } else { "copyto" })
            .arg(src)
            .arg(dst)
            .args(flags)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child: Child = cmd.spawn()
            .map_err(|e| format!("rclone 실행 실패: {e}"))?;
        let pid = child.id();
        jobs.register_pid(&ctx.job_id, idx, pid);
        // Race: Cancel may have been clicked between spawn and register.
        if jobs.is_cancelled(&ctx.job_id, idx) {
            signal_process_group(pid, "-TERM");
        }
        if preparing {
            // v21: rclone is up but may spend minutes listing /
            // checking a huge tree before the first stats line;
            // say so instead of looking frozen at 0%.
            ctx.update(idx, |s| {
                s.status = "preparing".into();
                s.phase = "rclone 시작 중… 원격 목록 확인 중".into();
            });
        } else {
            ctx.update(idx, |s| s.status = "running".into());
        }

        // Read BOTH streams incrementally, splitting on \r AND \n
        // (v4: piped rclone ends --stats lines with \n only, so a
        // \r-only read blocked until exit and progress stayed 0).
        let tail = Arc::new(Mutex::new(Vec::<String>::new()));
        let mut readers = Vec::new();
        for stream in [child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>),
                       child.stderr.take().map(|e| Box::new(e) as Box<dyn Read + Send>)]
            .into_iter().flatten()
        {
            let (ctx, tail) = (ctx.clone(), tail.clone());
            readers.push(std::thread::spawn(move || {
                let mut stream = stream;
                let mut splitter = ProgressSplitter::new();
                let mut buf = [0u8; 4096];
                let handle = |line: &str| {
                    if is_rclone_skipped_line(line) {
                        ctx.update(idx, |s| {
                            s.skipped_files += 1;
                            if s.status == "preparing" {
                                s.status = "running".into();
                                s.phase = String::new();
                            }
                        });
                    } else if let Some(name) = parse_copied_line(line) {
                        ctx.update(idx, |s| {
                            s.completed_total += 1;
                            s.completed_recent.push(name);
                            if s.completed_recent.len() > 20 {
                                s.completed_recent.remove(0);
                            }
                            if s.status == "preparing" {
                                s.status = "running".into();
                                s.phase = String::new();
                            }
                        });
                    } else if let Some((done, total)) = parse_checks_line(line) {
                        ctx.update(idx, |s| {
                            s.checks_done = s.checks_done.max(done);
                            s.checks_total = total;
                            // Real rclone: --ignore-existing emits
                            // no per-file skipped line; Checks
                            // counts existing files, all skipped.
                            if ignore_existing {
                                s.skipped_files = s.skipped_files
                                    .max(s.checks_done);
                            }
                            if s.status == "preparing" && done > 0 {
                                s.status = "running".into();
                                s.phase = String::new();
                            }
                        });
                    } else if let Some(n) = parse_errors_line(line) {
                        ctx.update(idx, |s| s.errors = s.errors.max(n));
                    } else if let Some(kind) = classify_rclone_message(line) {
                        let msg: String = line.trim().chars().take(500).collect();
                        ctx.update(idx, |s| {
                            s.last_message = msg.clone();
                            s.message_kind = kind.into();
                            if kind != "retry" { s.errors += 1; }
                            s.error_total += 1;
                            s.error_recent.push(msg);
                            if s.error_recent.len() > 100 {
                                let excess = s.error_recent.len() - 100;
                                s.error_recent.drain(..excess);
                            }
                        });
                    } else if let Some(at) = parse_transferring_line(line) {
                        ctx.update(idx, |s| {
                            if s.status == "preparing" {
                                s.status = "running".into();
                                s.phase = String::new();
                            }
                            let now = std::time::Instant::now();
                            s.active.retain(|(a, seen)| a.name != at.name
                                && seen.elapsed()
                                    <= std::time::Duration::from_secs(3));
                            s.active.push((at, now));
                            if s.active.len() > 16 {
                                let excess = s.active.len() - 16;
                                s.active.drain(..excess);
                            }
                        });
                    } else if let Some(pr) = parse_progress_line(line) {
                        ctx.update(idx, |s| {
                            if s.status == "preparing" {
                                s.status = "running".into();
                                s.phase = String::new();
                            }
                            if let Some(b) = pr.bytes_done {
                                s.bytes_done = s.bytes_done.max(base_bytes + b);
                            }
                            if let Some(f) = pr.files_done {
                                s.files_done = s.files_done.max(base_files + f);
                            }
                            if let Some(t) = pr.bytes_total {
                                s.bytes_total = s.bytes_total.max(t);
                                // Byte stats line: its ETA (or
                                // "ETA -" = None) is current truth.
                                s.eta_secs = pr.eta_secs;
                            }
                            if let Some(t) = pr.files_total {
                                s.files_total = s.files_total.max(t);
                            }
                            if let Some(v) = pr.speed_bps.filter(|v| *v > 0) {
                                s.speed_bps = v;
                            } else if pr.bytes_done.is_some() {
                                // Small files finish between stats
                                // ticks and rclone may report 0/s;
                                // derive speed from byte delta.
                                let now = std::time::Instant::now();
                                if let Some((b0, t0)) = s.speed_sample {
                                    let dt = now.duration_since(t0)
                                        .as_secs_f64();
                                    if dt >= 0.4 && s.bytes_done > b0 {
                                        s.speed_bps = ((s.bytes_done - b0)
                                            as f64 / dt) as u64;
                                    }
                                }
                                if s.speed_sample
                                    .map(|(_, t)| t.elapsed()
                                        >= std::time::Duration::from_millis(400))
                                    .unwrap_or(true) {
                                    s.speed_sample =
                                        Some((s.bytes_done, now));
                                }
                            }
                        });
                    } else if !line.contains("Transferred:")
                        && !line.contains("Checks:")
                        && !line.contains("Elapsed")
                        && !line.contains("Transferring")
                        && !line.contains("NOTICE: *")
                        && !line.trim_start().starts_with('*')
                    {
                        // v36: heartbeat must show the last thing
                        // rclone actually said, not blank.
                        let msg: String = line.trim().chars().take(300).collect();
                        if !msg.is_empty() {
                            ctx.update(idx, |s| s.last_message = msg);
                        }
                        let mut tail = tail.lock().unwrap();
                        tail.push(line.to_string());
                        if tail.len() > 6 {
                            tail.remove(0);
                        }
                    }
                };
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            for line in splitter.push(&buf[..n]) {
                                handle(&line);
                            }
                        }
                        Err(_) => break,
                    }
                }
                for line in splitter.finish() {
                    handle(&line);
                }
            }));
        }
        for r in readers {
            let _ = r.join();
        }
        let tail = tail.lock().unwrap().clone();
        let status = match child.wait() {
            Ok(status) => {
                jobs.unregister_pid(&ctx.job_id, idx, pid);
                status
            }
            Err(e) => {
                jobs.unregister_pid(&ctx.job_id, idx, pid);
                return Err(e.to_string());
            }
        };
        if jobs.is_cancelled(&ctx.job_id, idx) {
            ctx.update(idx, |s| {
                s.status = "cancelled".into();
                s.error = "취소했어요".into();
            });
            return Err("취소했어요".into());
        }
        if !status.success() {
            let reason = tail.last().cloned()
                .unwrap_or_else(|| "rclone 오류".into());
            let msg = format!(
                "{} 실패 (종료 코드 {}): {reason}",
                base_name(src),
                status.code().unwrap_or(-1)
            );
            ctx.update(idx, |s| {
                s.status = "failed".into();
                s.error = msg.clone();
            });
            return Err(msg);
        }
        // Segment done: its transferred totals become the base the
        // next segment's stats add onto.
        {
            let states = ctx.states.lock().unwrap();
            base_bytes = states[idx].bytes_done;
            base_files = states[idx].files_done;
        }
    }
    ctx.update(idx, |s| {
        s.phase = String::new();
        s.active.clear();
        s.speed_bps = 0;
        s.eta_secs = None;
        if ignore_existing && s.skipped_files > 0
            && s.bytes_done == 0 && s.files_done == 0 {
            // Everything already existed; say 건너뜀, do not
            // pretend the bytes were transferred.
            s.status = "skipped".into();
        } else {
            s.status = "done".into();
            if s.skipped_files == 0 {
                // Reconcile to the known totals even if a stats
                // line was missed. With skips, stats are truth.
                s.bytes_done = s.bytes_done.max(item_bytes);
                s.files_done = s.files_done.max(item_count);
            }
        }
    });
    Ok(())
}

fn run_many(
    app: tauri::AppHandle,
    jobs: Arc<RemoteJobs>,
    job_id: String,
    // (segments, display name, total bytes, total count)
    items: Vec<(Vec<(String, String, bool)>, String, u64, u64)>,
    concurrency: usize,
    flags: Vec<String>,
    ignore_existing: bool,
    preparing: bool,
) -> Result<String, String> {
    let total = items.len();
    let ctx = Arc::new(JobCtx {
        app,
        job_id: job_id.clone(),
        total_items: total,
        states: Mutex::new((0..total).map(|_| ItemState {
            concurrency: flags.windows(2)
                .find(|w| w[0] == "--transfers")
                .and_then(|w| w[1].parse().ok()).unwrap_or(concurrency),
            status: if preparing { "preparing".into() } else { String::new() },
            phase: if preparing { "전송 준비 중…".into() } else { String::new() },
            ..Default::default()
        }).collect()),
        names: items.iter().map(|(_, n, ..)| n.clone()).collect(),
    });
    let conc = clamp_concurrency(concurrency).min(total.max(1));
    // v27: concurrency is the TOTAL across running items.
    // 1 folder item -> all of it inside that rclone process;
    // 4 items -> one transfer each (v26 gave every item the
    // full --transfers N on top of N item threads).
    let share = (clamp_concurrency(concurrency) + conc - 1) / conc;
    let flags = rclone_flags_for_share(&flags, share);
    let queue = Arc::new(Mutex::new(
        items.into_iter().enumerate().collect::<Vec<_>>(),
    ));
    let flags = Arc::new(flags);
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut handles = Vec::new();
    for _ in 0..conc {
        let (ctx, jobs, queue, errors, flags) =
            (ctx.clone(), jobs.clone(), queue.clone(), errors.clone(), flags.clone());
        handles.push(std::thread::spawn(move || loop {
            let next = {
                let mut q = queue.lock().unwrap();
                if q.is_empty() {
                    None
                } else {
                    Some(q.remove(0))
                }
            };
            let Some((idx, (segments, _name, item_bytes, item_count))) = next else {
                break;
            };
            if jobs.is_cancelled(&ctx.job_id, idx) {
                ctx.update(idx, |s| {
                    s.status = "cancelled".into();
                    s.error = "취소했어요".into();
                });
                errors.lock().unwrap().push("취소했어요".into());
                continue;
            }
            if let Err(e) = transfer_segments(&ctx, &jobs, idx, &segments,
                &flags, ignore_existing, item_bytes, item_count, preparing) {
                errors.lock().unwrap().push(e);
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    jobs.pids.lock().unwrap().retain(|(j, _), _| j != &job_id);
    let cancelled = jobs.cancelled.lock().unwrap().remove(&job_id);
    jobs.cancelled_items.lock().unwrap().retain(|(j, _)| j != &job_id);
    let errors = errors.lock().unwrap();
    let real_errors: Vec<&String> = errors.iter()
        .filter(|e| !e.contains("취소했어요")).collect();
    let cancelled_count = errors.len() - real_errors.len();
    let skipped_items = {
        let states = ctx.states.lock().unwrap();
        states.iter().filter(|s| s.status == "skipped").count()
    };
    if cancelled && real_errors.is_empty() {
        Err("취소했어요".into())
    } else if real_errors.is_empty() && cancelled_count == 0 && skipped_items > 0 {
        Ok(format!("{}개 전송 완료 · {skipped_items}개 건너뜀 (이미 있음)",
            total - skipped_items))
    } else if real_errors.is_empty() && cancelled_count == 0 {
        Ok(format!("{total}개 전송 완료"))
    } else if real_errors.is_empty() {
        Ok(format!("{}개 전송 완료 · {cancelled_count}개 취소",
            total - cancelled_count))
    } else {
        Err(format!("실패: {}", errors.join("\n")))
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn rclone_upload_many_job(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<RemoteJobs>>,
    job_id: String,
    remote: String,
    local_paths: Vec<String>,
    dest: String,
    concurrency: usize,
    resume: bool,
    ignore_existing: bool,
    item_bytes: Vec<u64>,
    item_counts: Vec<u64>,
) -> Result<String, String> {
    let jobs = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let dest = normalize_remote_path_for(&remote, &dest);
        let items = local_paths
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let src = expand(p.trim());
                let is_dir = src.is_dir();
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| base_name(p));
                (
                    vec![(src.to_string_lossy().into_owned(),
                        remote_spec(&remote, &remote_join_dedup(&dest, &name)),
                        is_dir)],
                    name,
                    item_bytes.get(i).copied().unwrap_or(0),
                    item_counts.get(i).copied().unwrap_or(1),
                )
            })
            .collect();
        let all_files = items.iter().all(|(segs, ..)| segs.iter().all(|(_, _, d)| !d));
        let flags = rclone_flags_no_check_dest(
            rclone_transfer_flags_conc_ex(resume, ignore_existing,
                concurrency, remote_is_drive(&remote)),
            all_files, ignore_existing);
        run_many(app, jobs, job_id, items, concurrency, flags, ignore_existing, false)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn rclone_download_many_job(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<RemoteJobs>>,
    job_id: String,
    remote: String,
    remote_paths: Vec<String>,
    dest: String,
    concurrency: usize,
    resume: bool,
    item_bytes: Vec<u64>,
    item_counts: Vec<u64>,
    // v26: file/folder per item from the frontend listing, so the
    // backend does not probe every path with another lsjson.
    // Optional only for older frontends, which fall back to probing.
    item_is_dir: Option<Vec<bool>>,
) -> Result<String, String> {
    let jobs = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let dest_dir = expand(dest.trim());
        // Folder or file decides copy vs copyto. The frontend
        // listing already knows (v26 item_is_dir); only an older
        // frontend without it earns the lsjson probe per path.
        let items = remote_paths
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let path = normalize_remote_path_for(&remote, p);
                let name = base_name(&path);
                let is_dir = match item_is_dir.as_ref().and_then(|v| v.get(i)) {
                    Some(d) => *d,
                    None => list(&remote, &path)
                        .map(|v| !(v.len() == 1 && !v[0].is_dir && v[0].name == name))
                        .unwrap_or(false),
                };
                let dst = dest_dir.join(&name).to_string_lossy().into_owned();
                (vec![(remote_spec(&remote, &path), dst, is_dir)],
                 name,
                 item_bytes.get(i).copied().unwrap_or(0),
                 item_counts.get(i).copied().unwrap_or(1))
            })
            .collect();
        let all_files = items.iter().all(|(segs, ..)| segs.iter().all(|(_, _, d)| !d));
        let flags = rclone_flags_no_check_dest(
            rclone_transfer_flags_conc_ex(resume, false,
                concurrency, remote_is_drive(&remote)),
            all_files, false);
        run_many(app, jobs, job_id, items, concurrency, flags, false, false)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- compare panes, bulk upload missing / different ----------
// v20 (freeze report: same 37,191, only-local 371,176 files /
// 169 GB, remote-only 106,419, missing empty folders 56,424,
// modal frozen): v19 sent every classified entry to the frontend
// and, on upload, ran one rclone process per file plus one
// mkdir per empty folder. Now compare returns a summary with
// small samples only, and the upload is one bulk `rclone copy`
// per selected root (whole folder = one copy), with
// --create-empty-src-dirs for the empty folders.

/// Compare the local pane folder (or only the selected local
/// items) with the remote pane folder, recursively (relative
/// path + size + modified time, or size only). Read-only. A
/// remote folder that does not exist yet compares as empty.
/// Returns counts/bytes + samples (CompareSummary), never the
/// full lists. v21 streaming: lsjson is parsed off the pipe
/// into a compact sorted remote index, then the local walk
/// classifies on the fly — neither listing is ever held whole
/// (v20 peaked ~204 MB at 570k entries; v21 ~16.5 MB).
/// Progress events ("compare-progress") report phases:
/// preparing -> remote (count) -> local (count) -> done.
/// Cancellable via rclone_compare_cancel at any phase.
#[tauri::command]
pub async fn rclone_compare(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<RemoteJobs>>,
    compare_id: String,
    remote: String,
    local_path: String,
    remote_path: String,
    selected_names: Vec<String>,
    criterion: String,
) -> Result<omacommftp_core::CompareSummary, String> {
    let jobs = state.inner().clone();
    let jobs2 = jobs.clone();
    let id2 = compare_id.clone();
    emit_compare_progress(&app, &compare_id, "preparing", 0);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let path = normalize_remote_path_for(&remote, &remote_path);
        let spec = remote_spec(&remote, &path);
        let size_only = criterion == "size";
        let mut cmp = StreamingCompare::new(size_only);
        let mut remote_missing = false;
        emit_compare_progress(&app, &id2, "remote", 0);
        // v32: listing only (compare_lsjson_args) — a compare
        // never downloads file contents or transfers anything.
        let listing = compare_lsjson_args(&spec, true);
        let listing_refs: Vec<&str> =
            listing.iter().map(|s| s.as_str()).collect();
        match stream_lsjson_into(&app, &listing_refs,
            &jobs2, &id2, &mut cmp) {
            Ok(()) => {}
            Err(e) if is_not_found_error(&e) && cmp.remote_count == 0 => {
                remote_missing = true;
            }
            Err(e) => {
                let l = e.to_lowercase();
                if (l.contains("unknown flag")
                    || l.contains("unknown shorthand"))
                    && cmp.remote_count == 0 {
                    // old rclone without --no-mimetype
                    let mut cmp2 = StreamingCompare::new(size_only);
                    let listing = compare_lsjson_args(&spec, false);
                    let listing_refs: Vec<&str> =
                        listing.iter().map(|s| s.as_str()).collect();
                    match stream_lsjson_into(&app, &listing_refs,
                        &jobs2, &id2, &mut cmp2) {
                        Ok(()) => cmp = cmp2,
                        Err(e2) if is_not_found_error(&e2)
                            && cmp2.remote_count == 0 => {
                            remote_missing = true;
                            cmp = cmp2;
                        }
                        Err(e2) => return Err(e2),
                    }
                } else {
                    return Err(e);
                }
            }
        }
        cmp.finish_remote();
        if jobs2.is_compare_cancelled(&id2) {
            return Err("비교를 취소했어요".into());
        }
        emit_compare_progress(&app, &id2, "local", 0);
        let jobs3 = jobs2.clone();
        let id3 = id2.clone();
        let mut last_emit = std::time::Instant::now()
            - std::time::Duration::from_secs(2);
        let strip = compare_strip_prefix(&path, &selected_names);
        let skipped = stream_local_compare_ex(
            &local_path, &selected_names, strip, &mut cmp,
            &|| jobs3.is_compare_cancelled(&id3),
            &mut |count| {
                if last_emit.elapsed()
                    >= std::time::Duration::from_secs(1) {
                    last_emit = std::time::Instant::now();
                    emit_compare_progress(&app, &id2, "local", count);
                }
            })?;
        if jobs2.is_compare_cancelled(&id2) {
            return Err("비교를 취소했어요".into());
        }
        emit_compare_progress(&app, &id2, "done", cmp.local_count);
        Ok(cmp.finish(skipped, remote_missing))
    })
    .await
    .map_err(|e| e.to_string())?;
    jobs.compare_cancelled.lock().unwrap().remove(&compare_id);
    jobs.compare_pids.lock().unwrap().remove(&compare_id);
    result
}

/// v20: cancel a running compare. Kills the lsjson process
/// group; a compare still walking the local tree discards its
/// result at the next checkpoint.
#[tauri::command]
pub fn rclone_compare_cancel(
    state: tauri::State<'_, Arc<RemoteJobs>>,
    compare_id: String,
) -> Result<usize, String> {
    let jobs = state.inner().clone();
    jobs.compare_cancelled.lock().unwrap().insert(compare_id.clone());
    let pid = jobs.compare_pids.lock().unwrap().get(&compare_id).copied();
    if let Some(pid) = pid {
        signal_process_group(pid, "-TERM");
        let jobs2 = jobs.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if jobs2.compare_pids.lock().unwrap()
                .get(&compare_id) == Some(&pid) {
                signal_process_group(pid, "-KILL");
            }
        });
        Ok(1)
    } else {
        Ok(0)
    }
}

/// v20 bulk compare upload: ONE transfer row, one recursive
/// `rclone copy` per selected root (selected file = copyto,
/// selected folder = copy to dest/name; no selection = copy the
/// whole local folder to dest). mode "missing" passes
/// --ignore-existing so an existing remote file is never
/// overwritten, even one that appeared after the compare; mode
/// "different" is a plain copy (rclone skips identical files,
/// --size-only when that was the criterion). Empty folders are
/// created by rclone itself (--create-empty-src-dirs). Hidden
/// files included; symlinks keep rclone's default (skipped).
/// Remote-only files are never deleted. Cancel (row ✕ / cancel
/// all) kills the running copy's process group.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn rclone_upload_bulk_job(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<RemoteJobs>>,
    job_id: String,
    remote: String,
    local_root: String,
    dest: String,
    selected_names: Vec<String>,
    mode: String,
    criterion: String,
    concurrency: usize,
    bwlimit_mbps: f64,
    resume: bool,
    item_bytes: Vec<u64>,
    item_counts: Vec<u64>,
) -> Result<String, String> {
    let jobs = state.inner().clone();
    // v21: the row already says 전송 준비 중 in the UI; keep the
    // phase honest while we check paths before rclone starts
    // (a huge tree then spends minutes listing/checking inside
    // rclone before the first stats line).
    let (app2, job2) = (app.clone(), job_id.clone());
    let emit_phase = move |phase: &str| {
        let _ = app2.emit("job-progress", serde_json::json!({
            "jobId": job2, "kind": "item", "status": "preparing",
            "itemIndex": 0, "name": "", "phase": phase, "total": 1,
        }));
    };
    emit_phase("전송 준비 중…");
    tauri::async_runtime::spawn_blocking(move || {
        emit_phase("원격 확인 중…");
        let remote = check_remote(&remote)?;
        let root = expand(local_root.trim());
        if !root.is_dir() {
            return Err(format!("폴더가 아니에요: {}", root.display()));
        }
        let dest = normalize_remote_path_for(&remote, &dest);
        let mut segments: Vec<(String, String, bool)> = Vec::new();
        let label = if selected_names.is_empty() {
            segments.push((
                root.to_string_lossy().into_owned(),
                remote_spec(&remote, &dest),
                true,
            ));
            base_name(&root.to_string_lossy())
        } else {
            for name in &selected_names {
                let rel = omacommftp_core::check_rel_path(name)?;
                let src = root.join(&rel);
                let ft = src.symlink_metadata()
                    .map_err(|e| format!("{}: {e}", src.display()))?;
                if ft.file_type().is_symlink() {
                    // Compare skipped symlinks too; bulk copy
                    // would skip them by default anyway.
                    continue;
                }
                segments.push((
                    src.to_string_lossy().into_owned(),
                    remote_spec(&remote, &remote_join_dedup(&dest, &rel)),
                    ft.is_dir(),
                ));
            }
            selected_names.join(", ")
        };
        if segments.is_empty() {
            return Ok("올릴 항목이 없어요 (심볼릭 링크만 선택됨)".into());
        }
        let total_bytes = item_bytes.first().copied().unwrap_or(0);
        let total_count = item_counts.first().copied().unwrap_or(0);
        // v21 adaptive caps: huge sets get fewer transfers/
        // checkers and a small --buffer-size so rclone itself
        // does not balloon (see core bulk_caps).
        let caps = bulk_caps(concurrency, total_count);
        // v22: compare modal choice (default 1 transfer) is the
        // concurrency here; adaptive caps remain an upper bound.
        // Speed limit default 1.5 MB/s, 0 = unlimited.
        let bwlimit = sanitize_bwlimit_mbps(bwlimit_mbps);
        let is_drive = remote_is_drive(&remote);
        let flags = rclone_bulk_copy_flags_ex(
            &mode, &criterion, resume, concurrency, total_count,
            bwlimit, is_drive);
        emit_phase("rclone 시작 중…");
        let items = vec![(segments, label, total_bytes, total_count)];
        // One row; parallelism lives inside rclone (--transfers).
        let done = run_many(app, jobs, job_id, items, caps.transfers, flags,
            mode == "missing", true)?;
        let limit_note = match format_bwlimit_mbps(bwlimit) {
            Some(v) => format!("속도 제한 {}B/s", v),
            None => "속도 제한 없음".to_string(),
        };
        Ok(format!(
            "{done} · 적용 옵션: --transfers {} --checkers {} --buffer-size {} · {}{}",
            caps.transfers, caps.checkers,
            caps.buffer_size.unwrap_or("기본"), limit_note,
            if caps.capped {
                format!(" · 버퍼 {} (대량 메모리 절약)",
                    caps.buffer_size.unwrap_or("기본"))
            } else { String::new() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Rename/move inside one rclone remote (file or folder).
/// UI previews the new name and refuses an existing destination first.
#[tauri::command]
pub async fn rclone_rename(remote: String, path: String, new_path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let from = remote_spec(&remote, &path);
        let to = remote_spec(&remote, &new_path);
        if from == to {
            return Ok(format!("이름 그대로예요: {to}"));
        }
        run_capture(&["moveto", &from, &to])?;
        Ok(format!("이름 바꿨어요: {from} -> {to}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// v30 [오류 확인]: `rclone check --one-way --size-only` for one
/// transferred item. Combined report: `=` same, `-` missing on
/// destination, `+` missing on source, `*` different, `!` error.
/// Returns a one-line summary plus up to 20 problem names so the
/// user never has to count hundreds of files by eye.
#[tauri::command]
pub async fn rclone_verify(
    remote: String,
    local_path: String,
    remote_path: String,
    up: bool,
    is_dir: bool,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let local = expand(local_path.trim()).to_string_lossy().into_owned();
        let remote_spec = remote_spec(&remote, &remote_path);
        let (src, dst) = if up {
            (local, remote_spec)
        } else {
            (remote_spec, local)
        };
        let bin = rclone_bin()?;
        let _ = is_dir; // rclone check handles file vs file too
        let args = vec!["check", src.as_str(), dst.as_str(),
            "--one-way", "--size-only", "--combined", "-",
            "--checkers", "8"];
        let out = Command::new(&bin).args(&args).output()
            .map_err(|e| format!("rclone 실행 실패: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let (mut same, mut missing, mut different, mut errors) = (0u64, 0u64, 0u64, 0u64);
        let mut problems: Vec<String> = Vec::new();
        for line in text.lines() {
            let Some((mark, name)) = line.split_once(' ') else { continue };
            match mark {
                "=" => same += 1,
                "-" | "+" => { missing += 1;
                    { problems.push(format!("없음: {name}")); } }
                "*" => { different += 1;
                    { problems.push(format!("다름: {name}")); } }
                "!" => { errors += 1;
                    { problems.push(format!("오류: {name}")); } }
                _ => {}
            }
        }
        if same + missing + different + errors == 0 && !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let msg = stderr.lines().filter(|l| !l.trim().is_empty())
                .last().unwrap_or("rclone 오류").trim().to_string();
            return Err(format!("확인 실패: {msg}"));
        }
        let head = if missing + different + errors == 0 {
            format!("확인 완료 ✓ 같은 파일 {same}개 · 빠진/다른 파일 없음")
        } else {
            format!("확인 결과: 같음 {same}개 · 없음 {missing}개 · 다름 {different}개 · 오류 {errors}개")
        };
        Ok(if problems.is_empty() { head }
           else { format!("{head}\n{}", problems.join("\n")) })
    })
    .await
    .map_err(|e| e.to_string())?
}
