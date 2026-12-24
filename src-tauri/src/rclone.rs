// rclone backend (OMA-CommanderRclone v5, merged into OMA-Commander v14): system `rclone` command.
// Same commander structure as Commander FTP v11; the remote side is
// an rclone remote (gdrive:, nas:, ...) instead of FTP/SSH.
// Nothing runs automatically: listing/transfer/delete start only
// from Connect / transfer / delete buttons in the UI. rclone keeps
// its own credentials in rclone.conf; this app stores none.
use omacommftp_core::{
    check_remote, clamp_concurrency, expand, is_not_found_error,
    normalize_remote_path_for, parse_lsjson,
    parse_progress_line, parse_size_json, ProgressSplitter, remote_join_path, remote_spec, RemoteEntry,
    TransferStats,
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
    status: String, // running / done / failed
    error: String,
    speed_bps: u64,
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
                    "failed" | "cancelled" => "item",
                    _ => "bytes",
                },
                "itemSpeed": st.speed_bps,
                "itemIndex": idx,
                "itemBytesDone": st.bytes_done,
                "itemFilesDone": st.files_done,
                "status": if st.status.is_empty() { "running" } else { &st.status },
                "error": st.error,
            }),
        );
    }
    fn update(&self, idx: usize, f: impl FnOnce(&mut ItemState)) {
        {
            let mut s = self.states.lock().unwrap();
            f(&mut s[idx]);
        }
        self.emit(idx);
    }
}

fn base_name(p: &str) -> String {
    p.trim_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(p)
        .to_string()
}

/// One selected item = one rclone process. Folder items use `copy`
/// (inner files counted by rclone stats), file items `copyto`.
/// --progress stats lines give live bytes + completed file count,
/// so a 3.1GB file and a 360-file folder both move continuously.
#[allow(clippy::too_many_arguments)]
fn transfer_one(
    ctx: &Arc<JobCtx>,
    jobs: &Arc<RemoteJobs>,
    idx: usize,
    src: &str,
    dst: &str,
    is_dir: bool,
    skip_done: bool,
    item_bytes: u64,
    item_count: u64,
) -> Result<(), String> {
    if jobs.is_cancelled(&ctx.job_id, idx) {
        ctx.update(idx, |s| {
            s.status = "cancelled".into();
            s.error = "취소했어요".into();
        });
        return Err("취소했어요".into());
    }
    let bin = rclone_bin()?;
    let mut cmd = Command::new(&bin);
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.arg(if is_dir { "copy" } else { "copyto" })
        .arg(src)
        .arg(dst)
        .args([
            "--progress",
            "--stats",
            "500ms",
            "--stats-log-level",
            "NOTICE",
            "--transfers",
            "4",
            "--checkers",
            "8",
            "--retries",
            "3",
            "--low-level-retries",
            "10",
        ])
        // rclone skips files already identical at the destination by
        // default, so re-running resumes at file level. The checkbox
        // off = force re-transfer of everything.
        .args(if skip_done {
            vec![]
        } else {
            vec!["--ignore-times"]
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child: Child = cmd.spawn().map_err(|e| format!("rclone 실행 실패: {e}"))?;
    let pid = child.id();
    jobs.register_pid(&ctx.job_id, idx, pid);
    // Race: Cancel may have been clicked between spawn and register.
    if jobs.is_cancelled(&ctx.job_id, idx) {
        signal_process_group(pid, "-TERM");
    }
    ctx.update(idx, |s| s.status = "running".into());

    // v4: read BOTH streams incrementally, splitting on \r AND \n.
    // The old code drained stdout blind and read stderr with
    // read_until(b'\r'); piped rclone ends --stats lines with \n
    // only, so that read blocked until exit and percent/counts
    // stayed 0 for the whole transfer (Bufflo). Each completed
    // stats line now emits a progress event immediately.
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
                if let Some(p) = parse_progress_line(line) {
                    ctx.update(idx, |s| {
                        if let Some(b) = p.bytes_done {
                            s.bytes_done = s.bytes_done.max(b);
                        }
                        if let Some(f) = p.files_done {
                            s.files_done = s.files_done.max(f);
                        }
                        if let Some(v) = p.speed_bps {
                            s.speed_bps = v;
                        }
                    });
                } else if !line.starts_with("Transferred:")
                    && !line.starts_with("Checks:")
                    && !line.starts_with("Elapsed")
                    && !line.starts_with('*')
                {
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
    if status.success() {
        ctx.update(idx, |s| {
            s.status = "done".into();
            // v4: reconcile to the item's real totals (known before
            // the transfer) even if a stats line was missed.
            s.bytes_done = s.bytes_done.max(item_bytes);
            s.files_done = s.files_done.max(item_count.max(1));
        });
        Ok(())
    } else {
        let reason = tail.last().cloned().unwrap_or_else(|| "rclone 오류".into());
        let msg = format!(
            "{} 실패 (종료 코드 {}): {reason}",
            base_name(src),
            status.code().unwrap_or(-1)
        );
        ctx.update(idx, |s| {
            s.status = "failed".into();
            s.error = msg.clone();
        });
        Err(msg)
    }
}

fn run_many(
    app: tauri::AppHandle,
    jobs: Arc<RemoteJobs>,
    job_id: String,
    items: Vec<(String, String, bool, u64, u64)>, // (src, dst, is_dir, bytes, count)
    concurrency: usize,
    skip_done: bool,
) -> Result<String, String> {
    let total = items.len();
    let ctx = Arc::new(JobCtx {
        app,
        job_id: job_id.clone(),
        total_items: total,
        states: Mutex::new(vec![ItemState::default(); total]),
        names: items.iter().map(|(s, ..)| base_name(s)).collect(),
    });
    let conc = clamp_concurrency(concurrency).min(total.max(1));
    let queue = Arc::new(Mutex::new(
        items.into_iter().enumerate().collect::<Vec<_>>(),
    ));
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut handles = Vec::new();
    for _ in 0..conc {
        let (ctx, jobs, queue, errors) = (ctx.clone(), jobs.clone(), queue.clone(), errors.clone());
        handles.push(std::thread::spawn(move || loop {
            let next = {
                let mut q = queue.lock().unwrap();
                if q.is_empty() {
                    None
                } else {
                    Some(q.remove(0))
                }
            };
            let Some((idx, (src, dst, is_dir, item_bytes, item_count))) = next else {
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
            if let Err(e) = transfer_one(&ctx, &jobs, idx, &src, &dst, is_dir, skip_done, item_bytes, item_count) {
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
    if cancelled && real_errors.is_empty() {
        Err("취소했어요".into())
    } else if real_errors.is_empty() && cancelled_count == 0 {
        Ok(format!("{total}개 전송 완료"))
    } else if real_errors.is_empty() {
        // Some items cancelled by their row button, the rest done:
        // that is a successful job with cancellations, not a failure.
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
                    src.to_string_lossy().into_owned(),
                    remote_spec(&remote, &remote_join_path(&dest, &name)),
                    is_dir,
                    item_bytes.get(i).copied().unwrap_or(0),
                    item_counts.get(i).copied().unwrap_or(1),
                )
            })
            .collect();
        run_many(app, jobs, job_id, items, concurrency, resume)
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
) -> Result<String, String> {
    let jobs = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let dest_dir = expand(dest.trim());
        // Folder or file? Ask the remote listing stats cache: a path
        // with no extension guess is wrong, so check via lsjson parent
        // is overkill — rclone copy works for both file and folder
        // when dst is a directory; copyto needs exact dst. Use copy
        // with dst dir for folders, copyto for files, decided by a
        // size probe: `rclone size` succeeds on folders and files,
        // so instead probe `lsjson` on the path itself: a file
        // returns one entry with IsDir=false.
        let items = remote_paths
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let path = normalize_remote_path_for(&remote, p);
                let name = base_name(&path);
                let is_dir = list(&remote, &path)
                    .map(|v| !(v.len() == 1 && !v[0].is_dir && v[0].name == name))
                    .unwrap_or(false);
                let dst = dest_dir.join(&name).to_string_lossy().into_owned();
                (remote_spec(&remote, &path), dst, is_dir,
                 item_bytes.get(i).copied().unwrap_or(0),
                 item_counts.get(i).copied().unwrap_or(1))
            })
            .collect();
        run_many(app, jobs, job_id, items, concurrency, resume)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- v5: compare panes, upload only what differs ----------

/// Compare the local pane folder with the remote pane folder,
/// recursively (relative path + size + modified time). Read-only:
/// nothing is uploaded or deleted by comparing.
#[tauri::command]
pub async fn rclone_compare(
    remote: String,
    local_path: String,
    remote_path: String,
) -> Result<omacommftp_core::CompareResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let (local, skipped) = omacommftp_core::local_recursive_entries(&local_path)?;
        let path = normalize_remote_path_for(&remote, &remote_path);
        let spec = remote_spec(&remote, &path);
        let text = match run_capture(&["lsjson", "--recursive", "--no-mimetype", &spec]) {
            Ok(t) => t,
            Err(e) if is_not_found_error(&e) => {
                return Err(format!(
                    "폴더가 없어요: {spec} — 원격 폴더 칸을 비우면 루트({remote}:)로 가요. 상위 폴더(↑)나 홈으로 돌아가거나, 있는 폴더 이름인지 확인해 주세요."
                ));
            }
            Err(e) => {
                let l = e.to_lowercase();
                if l.contains("unknown flag") || l.contains("unknown shorthand") {
                    run_capture(&["lsjson", "--recursive", &spec])?
                } else {
                    return Err(e);
                }
            }
        };
        let remote_entries = omacommftp_core::parse_lsjson_recursive(&text)?;
        if remote_entries.len() > 1_000_000 {
            return Err("파일이 너무 많아 비교를 멈췄어요 (100만 개 초과)".into());
        }
        let mut result = omacommftp_core::compare_entries(&local, &remote_entries);
        result.skipped = skipped;
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Upload only the files a compare marked as different (only-local
/// + size/modified-different), keeping their relative paths under
/// the remote folder. Files only on the remote side are untouched:
/// this never deletes. Same whole-batch + per-file progress and
/// cancel as a normal upload.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn rclone_upload_files_job(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<RemoteJobs>>,
    job_id: String,
    remote: String,
    local_root: String,
    dest: String,
    rel_paths: Vec<String>,
    concurrency: usize,
    resume: bool,
    item_bytes: Vec<u64>,
    item_counts: Vec<u64>,
) -> Result<String, String> {
    let jobs = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let remote = check_remote(&remote)?;
        let root = expand(local_root.trim());
        if !root.is_dir() {
            return Err(format!("폴더가 아니에요: {}", root.display()));
        }
        let dest = normalize_remote_path_for(&remote, &dest);
        let mut items = Vec::new();
        for (i, rel) in rel_paths.iter().enumerate() {
            let rel = omacommftp_core::check_rel_path(rel)?;
            let src = root.join(&rel);
            items.push((
                src.to_string_lossy().into_owned(),
                remote_spec(&remote, &remote_join_path(&dest, &rel)),
                false,
                item_bytes.get(i).copied().unwrap_or(0),
                item_counts.get(i).copied().unwrap_or(1),
            ));
        }
        run_many(app, jobs, job_id, items, concurrency, resume)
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
