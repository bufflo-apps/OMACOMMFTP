// FTP + SSH connect, brought from BuffloExplorer v29
// (src-tauri/src/ftp_ssh.rs) into OMA-CommanderFTP v2 (Total Commander-style, separate from OMA SCP explorer), per Bufflo instruction
// 2026-12-23: "SCP만 SSH, FTP Explorer에 만들어 놓은 것 가져와서
// 별도 포장 배포".
// Original BuffloBox remote used system ssh/scp (sshpass -e for password);
// FTP had no dedicated original feature, so this uses system curl.
// Passwords: per-connection, or in the 0600 bookmark file only
// (Bufflo exception 2026-12-22); never in argv, logs, or settings.
// Pure helpers (parse_ls, host checks, FTP URL) live in omacommftp-core,
// bodies unchanged. Blocking work runs in `imp` on a blocking thread
// (async command wrappers below) so progress/cancel stay responsive;
// Explorer ran them as synchronous commands.
use omacommftp_core::{
    check_host, check_identity_file, check_jump_host, check_new_name, check_port, check_user,
    clamp_concurrency, expand, ftp_url, is_conn_limit, normalize_ftp_host, parse_ls,
    sftp_remote_path, shell_quote, RemoteEntry, TransferStats,
};

/// v33 SSH options chosen in the connection bar / bookmark.
/// Stored per host+port+user and applied by ssh_cmd; the frontend
/// sets them (ssh_options_set) before SSH invokes. Passwords are
/// never part of this.
#[derive(Clone)]
pub struct SshOptions {
    pub identity_file: String,
    pub jump_host: String,
    pub use_agent: bool,
    pub host_key_policy: String, // ask | accept-new | strict
}
impl Default for SshOptions {
    fn default() -> Self {
        Self { identity_file: String::new(), jump_host: String::new(),
               use_agent: true, host_key_policy: "ask".into() }
    }
}
static SSH_OPTIONS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, SshOptions>>> =
    std::sync::OnceLock::new();
fn ssh_options_map() -> &'static std::sync::Mutex<std::collections::HashMap<String, SshOptions>> {
    SSH_OPTIONS.get_or_init(|| std::sync::Mutex::new(Default::default()))
}
pub fn ssh_options_for(host: &str, port: u16, user: &str) -> SshOptions {
    ssh_options_map().lock().map(|m| m.get(&format!("{user}@{host}:{port}")).cloned().unwrap_or_default())
        .unwrap_or_default()
}
#[tauri::command]
pub fn ssh_options_set(host: String, port: u16, user: String, identity_file: String,
                       jump_host: String, use_agent: bool, host_key_policy: String)
    -> Result<String, String> {
    let host = check_host(&host)?;
    let user = check_user(&user)?;
    let port = check_port(port, 22);
    let identity_file = check_identity_file(&identity_file)?;
    if !identity_file.is_empty() && !expand(&identity_file).is_file() {
        return Err(format!("SSH 키 파일을 찾을 수 없어요: {identity_file}"));
    }
    let jump_host = check_jump_host(&jump_host)?;
    let host_key_policy = match host_key_policy.as_str() {
        "accept-new" | "strict" => host_key_policy,
        _ => "ask".into(),
    };
    let opts = SshOptions { identity_file, jump_host, use_agent, host_key_policy };
    ssh_options_map().lock().map_err(|_| "SSH 옵션 저장 실패".to_string())?
        .insert(format!("{user}@{host}:{port}"), opts);
    Ok("SSH 옵션 적용".into())
}
use std::io::Write;
use std::process::{Command, Stdio};

mod imp {
    use super::*;

    /// v8: real-time byte progress. Before this, job-progress fired
    /// only when a whole item finished, so one 3.1GB file sat at 0%
    /// and jumped straight to 100%. A monitor thread polls the
    /// destination size (local file/dir, SSH stat/du, FTP SIZE) every
    /// ~0.5-1s while the transfer runs and reports absolute bytes
    /// for that item; run_parallel_job sums the items.
    /// v10: the second value is completed real files inside the item
    /// (None = unknown). A folder of 360 files previously reported
    /// bytes only, so remaining size fell while remaining count sat
    /// at 360 until the whole folder finished.
    pub type ByteProgress = std::sync::Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

    /* v16: per-ITEM cancel registry. v15 keyed pids/cancel by job
       only, so there was no way to stop one of several parallel
       files, and the queue table showed one row per job. Children
       now register under (job_id, item_index); cancelling an item
       TERMs only that item's process group, cancelling the job
       TERMs every item group of the job. Queued items of a running
       job check the cancelled set before they start, and retry
       loops check it too, so a cancelled item never resurrects. */
    type PidRegistry = std::sync::Mutex<
        std::collections::HashMap<String, std::collections::HashSet<u32>>>;
    static JOB_PIDS: std::sync::OnceLock<PidRegistry> = std::sync::OnceLock::new();
    static JOB_CANCELLED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    thread_local! {
        static CURRENT_ITEM: std::cell::RefCell<Option<(String, usize)>> =
            const { std::cell::RefCell::new(None) };
    }
    fn item_key(job_id: &str, idx: usize) -> String { format!("{job_id}#{idx}") }
    fn job_pids() -> &'static PidRegistry {
        JOB_PIDS.get_or_init(|| std::sync::Mutex::new(Default::default()))
    }
    fn job_cancelled() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
        JOB_CANCELLED.get_or_init(|| std::sync::Mutex::new(Default::default()))
    }
    pub fn set_current_item(job_id: &str, idx: usize) {
        CURRENT_ITEM.with(|c| *c.borrow_mut() = Some((job_id.to_string(), idx)));
    }
    pub fn item_cancelled(job_id: &str, idx: usize) -> bool {
        let set = job_cancelled().lock().unwrap();
        set.contains(job_id) || set.contains(&item_key(job_id, idx))
    }
    pub fn current_item_cancelled() -> bool {
        CURRENT_ITEM.with(|c| {
            c.borrow().as_ref()
                .map(|(id, idx)| item_cancelled(id, *idx))
                .unwrap_or(false)
        })
    }
    fn register_child(pid: u32) {
        CURRENT_ITEM.with(|c| {
            if let Some((id, idx)) = c.borrow().as_ref() {
                job_pids().lock().unwrap()
                    .entry(item_key(id, *idx)).or_default().insert(pid);
            }
        });
    }
    fn unregister_child(pid: u32) {
        CURRENT_ITEM.with(|c| {
            if let Some((id, idx)) = c.borrow().as_ref() {
                let key = item_key(id, *idx);
                let mut map = job_pids().lock().unwrap();
                if let Some(set) = map.get_mut(&key) {
                    set.remove(&pid);
                    if set.is_empty() { map.remove(&key); }
                }
            }
        });
    }
    fn signal_group(pid: u32, signal: &str) {
        #[cfg(unix)]
        {
            let ok = Command::new("kill")
                .args([signal, &format!("-{pid}")])
                .stdout(Stdio::null()).stderr(Stdio::null())
                .status().map(|s| s.success()).unwrap_or(false);
            if ok { return; }
        }
        let _ = Command::new("kill")
            .args([signal, &pid.to_string()])
            .stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    fn kill_keys(keys: Vec<String>) {
        let pids: Vec<u32> = {
            let map = job_pids().lock().unwrap();
            keys.iter().filter_map(|k| map.get(k))
                .flat_map(|s| s.iter().copied()).collect()
        };
        for pid in &pids { signal_group(*pid, "-TERM"); }
        if !pids.is_empty() {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                // Only KILL groups still registered (pid-reuse guard).
                let left: Vec<u32> = {
                    let map = job_pids().lock().unwrap();
                    keys.iter().filter_map(|k| map.get(k))
                        .flat_map(|s| s.iter().copied()).collect()
                };
                for pid in left { signal_group(pid, "-KILL"); }
            });
        }
    }
    pub fn cancel_job_processes(job_id: &str) {
        job_cancelled().lock().unwrap().insert(job_id.to_string());
        let prefix = format!("{job_id}#");
        let keys: Vec<String> = job_pids().lock().unwrap().keys()
            .filter(|k| k.starts_with(&prefix)).cloned().collect();
        kill_keys(keys);
    }
    pub fn cancel_item_processes(job_id: &str, idx: usize) {
        job_cancelled().lock().unwrap().insert(item_key(job_id, idx));
        kill_keys(vec![item_key(job_id, idx)]);
    }
    pub fn clear_job_cancel(job_id: &str) {
        let prefix = format!("{job_id}#");
        job_cancelled().lock().unwrap()
            .retain(|k| k != job_id && !k.starts_with(&prefix));
        job_pids().lock().unwrap()
            .retain(|k, _| !k.starts_with(&prefix));
    }
    /// Spawn in its own process group and register for cancel.
    fn spawn_registered(cmd: &mut Command) -> std::io::Result<std::process::Child> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.spawn()?;
        register_child(child.id());
        if current_item_cancelled() {
            signal_group(child.id(), "-TERM");
        }
        Ok(child)
    }
    fn wait_registered(child: std::process::Child)
        -> std::io::Result<std::process::Output> {
        let pid = child.id();
        let out = child.wait_with_output();
        unregister_child(pid);
        out
    }

    fn local_path_bytes(p: &std::path::Path) -> Option<u64> {
        let md = std::fs::metadata(p).ok()?;
        if md.is_file() {
            return Some(md.len());
        }
        if md.is_dir() {
            let mut total = 0u64;
            let mut stack = vec![p.to_path_buf()];
            while let Some(d) = stack.pop() {
                if let Ok(rd) = std::fs::read_dir(&d) {
                    for e in rd.flatten() {
                        if let Ok(m) = e.metadata() {
                            if m.is_dir() {
                                stack.push(e.path());
                            } else {
                                total += m.len();
                            }
                        }
                    }
                }
            }
            return Some(total);
        }
        None
    }

    fn local_file_count(p: &std::path::Path) -> u64 {
        match std::fs::metadata(p) {
            Ok(md) if md.is_file() => 1,
            Ok(md) if md.is_dir() => {
                let mut total = 0u64;
                let mut stack = vec![p.to_path_buf()];
                while let Some(d) = stack.pop() {
                    if let Ok(rd) = std::fs::read_dir(&d) {
                        for e in rd.flatten() {
                            if let Ok(m) = e.metadata() {
                                if m.is_dir() { stack.push(e.path()); }
                                else { total += 1; }
                            }
                        }
                    }
                }
                total
            }
            _ => 0,
        }
    }

    /// Relative-path -> size manifest of every file under a folder,
    /// used to tell which destination files are actually complete
    /// (size matches) while scp -r copies the folder as one process.
    fn local_manifest(root: &std::path::Path) -> std::collections::HashMap<String, u64> {
        let mut out = std::collections::HashMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    if let Ok(m) = e.metadata() {
                        if m.is_dir() {
                            stack.push(e.path());
                        } else if let Ok(rel) = e.path().strip_prefix(root) {
                            out.insert(rel.to_string_lossy().replace('\\', "/"), m.len());
                        }
                    }
                }
            }
        }
        out
    }

    /// (bytes present, files complete) under a local destination
    /// folder, judged against the source manifest: a file counts
    /// only when its size matches the source, so the in-flight
    /// partial file does not drop the remaining count early.
    fn manifest_progress_local(
        root: &std::path::Path,
        manifest: &std::collections::HashMap<String, u64>,
    ) -> Option<(u64, Option<u64>)> {
        if !root.is_dir() { return None; }
        let mut bytes = 0u64;
        let mut files = 0u64;
        for (rel, size) in manifest {
            if let Ok(md) = std::fs::metadata(root.join(rel)) {
                bytes += md.len().min(*size);
                if md.len() == *size { files += 1; }
            }
        }
        Some((bytes, Some(files)))
    }

    type Monitor = (std::sync::Arc<std::sync::atomic::AtomicBool>, std::thread::JoinHandle<()>);
    fn spawn_monitor<F>(progress: &Option<ByteProgress>, resume: bool, interval_ms: u64, poll: F) -> Option<Monitor>
    where
        F: Fn() -> Option<(u64, Option<u64>)> + Send + 'static,
    {
        let progress = progress.clone()?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::spawn(move || {
            // An existing destination file starts at its old size and
            // drops when the transfer truncates it. Until that drop,
            // report 0 (or the partial size when resuming) instead of
            // flashing the old size as 100%.
            let initial = poll().map(|(b, _)| b).unwrap_or(0);
            let mut dropped = resume || initial == 0;
            let mut reported = if resume { initial } else { 0 };
            let mut reported_files: Option<u64> = None;
            if reported > 0 {
                progress(reported, None);
            }
            while !flag.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(interval_ms));
                if flag.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                if let Some((cur, files)) = poll() {
                    if !dropped && cur < initial {
                        dropped = true;
                    }
                    let value = if dropped { cur } else { cur.saturating_sub(initial) };
                    // v10: report when EITHER bytes or completed-file
                    // count moved; small files can finish between
                    // byte polls and must still drop the remaining
                    // count right away.
                    let files_moved = files.is_some() && files != reported_files;
                    if value > reported || files_moved {
                        reported = reported.max(value);
                        if files.is_some() { reported_files = files; }
                        progress(reported, reported_files);
                    }
                }
            }
        });
        Some((stop, handle))
    }
    fn stop_monitor(m: &mut Option<Monitor>) {
        if let Some((flag, _handle)) = m.take() {
            // Do not join: a poll can block on a slow server (8s
            // timeout) and must not delay the finished transfer.
            // The thread sees the flag and exits on its own; a late
            // byte event only moves the bar forward within the total.
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    /// Only monitor files big enough for the percent to visibly sit
    /// still; small files finish and report through the done event.
    fn worth_monitoring(progress: &Option<ByteProgress>, known_bytes: Option<u64>) -> bool {
        progress.is_some() && known_bytes.map(|n| n > 4 * 1024 * 1024).unwrap_or(true)
    }

    fn curl_ftp(user: &str, password: &str, url: &str, extra: &[&str], create_dirs: bool) -> Result<String, String> {
        let user = if user.is_empty() { "anonymous" } else { user };
        let password = if password.is_empty() && user == "anonymous" {
            "bufflo@example.com"
        } else {
            password
        };
        let mut cmd = Command::new("curl");
        cmd.args(["-sS", "--connect-timeout", "8", "--speed-limit", "1", "--speed-time", "120"]);
        if create_dirs {
            cmd.arg("--ftp-create-dirs");
        }
        cmd.args(["-K", "-"]);
        cmd.args(extra);
        cmd.arg(url);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn_registered(&mut cmd).map_err(|e| format!("curl 실행 실패: {e}"))?;
        // credentials via stdin config, not argv
        let cfg = format!(
            "user = \"{}:{}\"\n",
            user.replace('\\', "\\\\").replace('"', "\\\""),
            password.replace('\\', "\\\\").replace('"', "\\\"")
        );
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(cfg.as_bytes());
        }
        let o = wait_registered(child).map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(String::from_utf8_lossy(&o.stdout).into_owned())
        } else {
            // v5: keep the curl exit code + whatever curl printed, so a
            // large-file failure shows its real reason on screen.
            let err = String::from_utf8_lossy(&o.stderr);
            let out = String::from_utf8_lossy(&o.stdout);
            let detail = if err.trim().is_empty() { out.trim() } else { err.trim() };
            Err(format!(
                "FTP 실패 (curl {}): {}",
                o.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
                if detail.is_empty() { "서버가 이유 없이 연결을 끊었어요" } else { detail }
            ))
        }
    }

    /// Remote file size via FTP SIZE (213 reply), for upload progress.
    /// None when the server does not support SIZE - progress then
    /// falls back to the finished-item event, as before.
    fn ftp_remote_size(host: &str, port: u16, user: &str, password: &str, remote: &str) -> Option<u64> {
        let user = if user.is_empty() { "anonymous" } else { user };
        let password = if password.is_empty() && user == "anonymous" {
            "bufflo@example.com"
        } else {
            password
        };
        let url = ftp_url(host, port, "/");
        let mut cmd = Command::new("curl");
        cmd.args(["-sS", "-v", "--connect-timeout", "8", "-K", "-",
                  "-Q", &format!("SIZE {remote}"), &url]);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().ok()?;
        let cfg = format!(
            "user = \"{}:{}\"\n",
            user.replace('\\', "\\\\").replace('"', "\\\""),
            password.replace('\\', "\\\\").replace('"', "\\\"")
        );
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(cfg.as_bytes());
        }
        let o = child.wait_with_output().ok()?;
        let text = String::from_utf8_lossy(&o.stderr);
        for line in text.lines() {
            let line = line.trim().trim_start_matches('<').trim();
            if let Some(rest) = line.strip_prefix("213 ") {
                if let Ok(n) = rest.trim().parse::<u64>() {
                    return Some(n);
                }
            }
        }
        None
    }

    pub fn ftp_list(
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
    ) -> Result<Vec<RemoteEntry>, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        let p = if path.trim().is_empty() {
            "/".into()
        } else {
            path.trim().to_string()
        };
        let url = ftp_url(&host, port, &format!("{}/", p.trim_end_matches('/')));
        let text = match curl_ftp(&user, &password, &url, &[], false) {
            Ok(t) => t,
            Err(first) => {
                // v2: EPSV 문제로 보일 때만 재시도한다. 로그인 실패 등을
                // 무조건 다시 시도하면 접속이 두 배로 늦어졌다.
                let low = first.to_lowercase();
                if low.contains("epsv") || low.contains("229") || low.contains("425") {
                    curl_ftp(&user, &password, &url, &["--disable-epsv"], false)
                        .map_err(|_| first)?
                } else {
                    return Err(first);
                }
            }
        };
        let items = parse_ls(&text);
        if items.is_empty() && text.trim().is_empty() {
            // LIST가 비는 서버는 MLSD로 다시 묻는다.
            if let Ok(mlsd) = curl_ftp(&user, &password, &url, &["-X", "MLSD"], false) {
                let items = parse_ls(&mlsd);
                if !items.is_empty() {
                    return Ok(items);
                }
            }
        }
        Ok(items)
    }

    pub fn ftp_download(
        host: String, port: u16, user: String, password: String,
        remote_path: String, local_dir: String, resume: bool,
    ) -> Result<String, String> {
        ftp_download_p(host, port, user, password, remote_path, local_dir, resume, None)
    }
    fn ftp_download_p(
        host: String,
        port: u16,
        user: String,
        password: String,
        remote_path: String,
        local_dir: String,
        resume: bool,
        progress: Option<ByteProgress>,
    ) -> Result<String, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        let dir = expand(local_dir.trim());
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let remote = remote_path.trim().trim_end_matches('/').to_string();
        let name = remote.rsplit('/').next().unwrap_or("file").to_string();
        let dst = dir.join(&name);
        let url = ftp_url(&host, port, &remote);
        let dst_s = dst.to_string_lossy().into_owned();
        // v8: poll the growing local file/dir for real-time bytes.
        let mut monitor = if worth_monitoring(&progress, None) {
            let dst_poll = dst.clone();
            spawn_monitor(&progress, resume, 700, move || local_path_bytes(&dst_poll).map(|b| (b, None)))
        } else { None };
        // v5: a big file that drops mid-transfer retries with resume
        // (-C -) instead of failing outright; the partial file is kept.
        let mut attempt = 0;
        let first = loop {
            attempt += 1;
            let partial = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
            let dl_args: Vec<&str> = if (resume || attempt > 1) && partial > 0 {
                vec!["-C", "-", "-o", &dst_s]
            } else {
                vec!["-o", &dst_s]
            };
            match curl_ftp(&user, &password, &url, &dl_args, false) {
                Ok(_) => { stop_monitor(&mut monitor); return Ok(format!("다운로드했어요: {}", dst.display())); }
                Err(e) => {
                    let got = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                    if got > 0 && attempt < 4 && !current_item_cancelled() {
                        std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                        continue;
                    }
                    if got > 0 {
                        stop_monitor(&mut monitor);
                        return Err(format!(
                            "{e} ({}바이트까지 받았고 부분 파일은 남겨뒀어요. 다시 내리면 이어받아요)",
                            got
                        ));
                    }
                    break e;
                }
            }
        };
        {
            let first = first;
                // 폴더면 목록을 받아 안쪽까지 재귀 다운로드한다.
                // 없는 파일/폴더는 목록도 실패하므로 원래 오류를 돌려준다.
                let items = match ftp_list(
                    host.clone(), port, user.clone(), password.clone(), remote.clone(),
                ) {
                    Ok(v) => v,
                    Err(_) => { stop_monitor(&mut monitor); return Err(first); }
                };
                if dst.is_file() {
                    let _ = std::fs::remove_file(&dst);
                }
                if let Err(e) = std::fs::create_dir_all(&dst) { stop_monitor(&mut monitor); return Err(e.to_string()); }
                // v10: count each finished entry's real files, not
                // just bytes. The outer byte monitor stops here; the
                // recursion reports base + in-flight bytes/files.
                stop_monitor(&mut monitor);
                let base_bytes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
                let base_files = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
                for item in items {
                    let entry_progress: Option<ByteProgress> = progress.as_ref().map(|up| {
                        let up = up.clone();
                        let base_bytes = base_bytes.clone();
                        let base_files = base_files.clone();
                        let reporter: ByteProgress = std::sync::Arc::new(move |bytes: u64, files: Option<u64>| {
                            up(
                                base_bytes.load(std::sync::atomic::Ordering::Relaxed) + bytes,
                                Some(base_files.load(std::sync::atomic::Ordering::Relaxed) + files.unwrap_or(0)),
                            );
                        });
                        reporter
                    });
                    match ftp_download_p(
                        host.clone(),
                        port,
                        user.clone(),
                        password.clone(),
                        format!("{remote}/{}", item.name),
                        dst.to_string_lossy().into_owned(),
                        resume,
                        entry_progress,
                    ) {
                        Ok(v) => v,
                        Err(e) => { return Err(e); }
                    };
                    let done_path = dst.join(&item.name);
                    base_bytes.fetch_add(
                        local_path_bytes(&done_path).unwrap_or(0),
                        std::sync::atomic::Ordering::Relaxed);
                    base_files.fetch_add(
                        local_file_count(&done_path),
                        std::sync::atomic::Ordering::Relaxed);
                    if let Some(up) = &progress {
                        up(
                            base_bytes.load(std::sync::atomic::Ordering::Relaxed),
                            Some(base_files.load(std::sync::atomic::Ordering::Relaxed)),
                        );
                    }
                }
                Ok(format!("다운로드했어요: {}", dst.display()))
        }
    }

    pub fn ftp_upload(
        host: String, port: u16, user: String, password: String,
        local_path: String, remote_dir: String, resume: bool,
    ) -> Result<String, String> {
        ftp_upload_p(host, port, user, password, local_path, remote_dir, resume, None)
    }
    fn ftp_upload_p(
        host: String,
        port: u16,
        user: String,
        password: String,
        local_path: String,
        remote_dir: String,
        resume: bool,
        progress: Option<ByteProgress>,
    ) -> Result<String, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        let src = expand(local_path.trim());
        if src.is_dir() {
            let name = src
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let rd = remote_dir.trim().trim_end_matches('/');
            let target = format!("{rd}/{name}");
            // 빈 폴더도 생기도록 먼저 만든다(이미 있으면 목록 확인으로 통과).
            let root_url = ftp_url(&host, port, "/");
            if let Err(e) = curl_ftp(
                &user,
                &password,
                &root_url,
                &["-Q", &format!("MKD {target}")],
                false,
            ) {
                ftp_list(host.clone(), port, user.clone(), password.clone(), target.clone())
                    .map_err(|_| e)?;
            }
            let mut entries: Vec<_> = std::fs::read_dir(&src)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            entries.sort_by_key(|e| e.file_name());
            // v8: folder upload progress = finished entries' bytes
            // plus the in-flight file's bytes, reported upward.
            // v10: finished entries' real file count too, so the
            // remaining count falls as each file completes.
            let base = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let base_files = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            for entry in entries {
                let entry_progress: Option<ByteProgress> = progress.as_ref().map(|up| {
                    let up = up.clone();
                    let base = base.clone();
                    let base_files = base_files.clone();
                    let reporter: ByteProgress = std::sync::Arc::new(move |bytes: u64, files: Option<u64>| {
                        up(
                            base.load(std::sync::atomic::Ordering::Relaxed) + bytes,
                            Some(base_files.load(std::sync::atomic::Ordering::Relaxed) + files.unwrap_or(0)),
                        );
                    });
                    reporter
                });
                ftp_upload_p(
                    host.clone(),
                    port,
                    user.clone(),
                    password.clone(),
                    entry.path().to_string_lossy().into_owned(),
                    target.clone(),
                    resume,
                    entry_progress,
                )?;
                if let Some(n) = local_path_bytes(&entry.path()) {
                    base.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                }
                base_files.fetch_add(
                    local_file_count(&entry.path()),
                    std::sync::atomic::Ordering::Relaxed);
                if let Some(up) = &progress {
                    up(
                        base.load(std::sync::atomic::Ordering::Relaxed),
                        Some(base_files.load(std::sync::atomic::Ordering::Relaxed)),
                    );
                }
            }
            return Ok(format!("업로드했어요: {target}"));
        }
        if !src.is_file() {
            return Err(format!("파일이 없어요: {}", src.display()));
        }
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rd = remote_dir.trim().trim_end_matches('/');
        let url = ftp_url(&host, port, &format!("{rd}/{name}"));
        let src_s = src.to_string_lossy().into_owned();
        // v8: poll remote SIZE for real-time uploaded bytes.
        let local_size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        let mut monitor = if worth_monitoring(&progress, Some(local_size)) {
            let (h, u, pw, remote) = (host.clone(), user.clone(), password.clone(),
                format!("{rd}/{name}"));
            spawn_monitor(&progress, resume, 1000, move || {
                ftp_remote_size(&h, port, &u, &pw, &remote).map(|b| (b, None))
            })
        } else { None };
        // v5: big-file upload retries with resume (-C -); if the server
        // cannot resume (no REST), one plain retry from the start.
        let mut attempt = 0;
        let mut use_resume = resume;
        let mut note = "";
        loop {
            attempt += 1;
            let up_args: Vec<&str> = if use_resume {
                vec!["-C", "-", "-T", &src_s]
            } else {
                vec!["-T", &src_s]
            };
            match curl_ftp(&user, &password, &url, &up_args, true) {
                Ok(_) => break,
                Err(e) => {
                    let low = e.to_lowercase();
                    let cannot_resume = use_resume && (low.contains("resume")
                        || low.contains("rest") || low.contains("554")
                        || low.contains("not supported"));
                    if cannot_resume && attempt < 4 && !current_item_cancelled() {
                        use_resume = false;
                        note = " (서버가 이어올리기를 지원하지 않아 처음부터 다시 보냈어요)";
                        continue;
                    }
                    if attempt < 4 && !current_item_cancelled() {
                        use_resume = true;
                        std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                        continue;
                    }
                    stop_monitor(&mut monitor);
                    return Err(format!(
                        "{e} ({}바이트 파일, {attempt}번 시도했어요. 다시 올리면 이어올려요)",
                        std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0)
                    ));
                }
            }
        }
        stop_monitor(&mut monitor);
        Ok(format!("업로드했어요: {rd}/{name}{note}"))
    }

    // ---------- SSH (system ssh/scp, original remote 방식) ----------
    fn ssh_cmd(host: &str, port: u16, user: &str, password: &str, program: &str) -> Command {
        let mut cmd = if password.is_empty() {
            Command::new(program)
        } else {
            let mut c = Command::new("sshpass");
            c.arg("-e").arg(program);
            c.env("SSHPASS", password);
            c
        };
        if program == "scp" || program == "sftp" {
            cmd.args(["-P", &port.to_string()]);
        } else {
            cmd.args(["-p", &port.to_string()]);
        }
        let opts = ssh_options_for(host, port, user);
        if !opts.identity_file.is_empty() {
            cmd.arg("-i").arg(expand(&opts.identity_file));
            cmd.args(["-o", "IdentitiesOnly=yes"]);
        }
        if !opts.jump_host.is_empty() {
            cmd.args(["-J", &opts.jump_host]);
        }
        if !opts.use_agent {
            cmd.args(["-o", "IdentityAgent=none"]);
        }
        let host_key = if opts.host_key_policy == "accept-new" {
            "StrictHostKeyChecking=accept-new"
        } else {
            // ask/strict: unknown or changed keys fail; the UI shows
            // the fingerprint first and only then records it.
            "StrictHostKeyChecking=yes"
        };
        cmd.args([
            "-o",
            "ConnectTimeout=8",
            "-o",
            host_key,
            "-o",
            // v5: was 5s x2 - a 10s stall (slow disk/NFS on the server
            // during a multi-GB transfer) killed the connection.
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=8",
            "-o",
            "TCPKeepAlive=yes",
            "-o",
            "NumberOfPasswordPrompts=1",
            // v2: reuse one SSH connection per site so listing/transfer
            // after the first connect does not pay handshake+login again.
            "-o",
            "ControlMaster=auto",
            "-o",
            &format!("ControlPath=/tmp/omacommftp-{}-%r@%h:%p",
                opts.identity_file.len() * 31 + opts.jump_host.len() * 17
                + opts.host_key_policy.len()),
            "-o",
            "ControlPersist=120",
        ]);
        cmd
    }
    fn ssh_target(host: &str, user: &str) -> String {
        if user.is_empty() {
            host.to_string()
        } else {
            format!("{user}@{host}")
        }
    }
    fn run(cmd: &mut Command, what: &str) -> Result<String, String> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = spawn_registered(cmd)
            .map_err(|e| format!("{what} 실행 실패: {e}"))?;
        let o = wait_registered(child)
            .map_err(|e| format!("{what} 실행 실패: {e}"))?;
        if o.status.success() {
            Ok(String::from_utf8_lossy(&o.stdout).into_owned())
        } else {
            let err = String::from_utf8_lossy(&o.stderr);
            let out = String::from_utf8_lossy(&o.stdout);
            let detail = if err.trim().is_empty() { out.trim() } else { err.trim() };
            Err(format!(
                "{what} 실패 (종료 코드 {}): {}",
                o.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
                if detail.is_empty() { "서버가 이유 없이 연결을 끊었어요" } else { detail }
            ))
        }
    }

    pub fn ssh_test(host: String, port: u16, user: String, password: String) -> Result<String, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        let mut cmd = ssh_cmd(&host, port, &user, &password, "ssh");
        cmd.arg(ssh_target(&host, &user))
            .arg("echo ssh-ok; hostname; pwd");
        let out = run(&mut cmd, "SSH 접속")?;
        Ok(format!("SSH 접속됐어요\n{out}"))
    }

    pub fn ssh_list(
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
    ) -> Result<Vec<RemoteEntry>, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        let p = if path.trim().is_empty() {
            "~".into()
        } else {
            path.trim().to_string()
        };
        // v6: -L follows symlinks, so a symlink to a folder lists as
        // 'd' and double-click can enter it (plain -la gave 'l',
        // is_dir=false, and it was treated as a file download).
        let remote = if p == "~" {
            "ls -laL -- ~".to_string()
        } else if let Some(rest) = p.strip_prefix("~/") {
            // '~/폴더'를 통째로 따옴표로 감싸면 ~가 안 풀려 하위 폴더가
            // 열리지 않았다. ~는 밖에 두고 나머지만 감싼다.
            format!("ls -laL -- ~/{}", shell_quote(rest))
        } else {
            format!("ls -laL -- {}", shell_quote(&p))
        };
        let mut cmd = ssh_cmd(&host, port, &user, &password, "ssh");
        cmd.arg(ssh_target(&host, &user)).arg(remote);
        let out = run(&mut cmd, "SSH 목록")?;
        Ok(parse_ls(&out))
    }


    fn sftp_quote(p: &str) -> String {
        format!("\"{}\"", p.replace('\\', "\\\\").replace('"', "\\\""))
    }
    fn sftp_batch(host: &str, port: u16, user: &str, password: &str, batch: &str) -> Result<String, String> {
        let mut cmd = ssh_cmd(host, port, user, password, "sftp");
        cmd.args(["-b", "-", &ssh_target(host, user)]);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = spawn_registered(&mut cmd).map_err(|e| format!("sftp 실행 실패: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(batch.as_bytes());
        }
        let o = wait_registered(child).map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(String::from_utf8_lossy(&o.stdout).into_owned())
        } else {
            let err = String::from_utf8_lossy(&o.stderr);
            let out = String::from_utf8_lossy(&o.stdout);
            let detail = if err.trim().is_empty() { out.trim() } else { err.trim() };
            Err(format!(
                "SFTP 실패 (종료 코드 {}): {}",
                o.status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
                if detail.is_empty() { "서버가 이유 없이 연결을 끊었어요" } else { detail }
            ))
        }
    }
    fn ssh_is_dir(host: &str, port: u16, user: &str, password: &str, path: &str) -> bool {
        let mut cmd = ssh_cmd(host, port, user, password, "ssh");
        cmd.arg(ssh_target(host, user))
            .arg(format!("test -d {} && echo dir || echo file", remote_shell_path(path)));
        run(&mut cmd, "SSH 확인").map(|o| o.trim() == "dir").unwrap_or(false)
    }

    fn ssh_remote_size(host: &str, port: u16, user: &str, password: &str, path: &str) -> Option<u64> {
        let mut cmd = ssh_cmd(host, port, user, password, "ssh");
        cmd.arg(ssh_target(host, user))
            .arg(format!("stat -c %s -- {} 2>/dev/null", remote_shell_path(path)));
        run(&mut cmd, "SSH 크기 확인").ok()
            .and_then(|o| o.trim().parse::<u64>().ok())
    }

    fn ssh_remote_du(host: &str, port: u16, user: &str, password: &str, path: &str) -> Option<u64> {
        let mut cmd = ssh_cmd(host, port, user, password, "ssh");
        cmd.arg(ssh_target(host, user))
            .arg(format!("du -sb -- {} 2>/dev/null | cut -f1", remote_shell_path(path)));
        run(&mut cmd, "SSH 크기 확인").ok()
            .and_then(|o| o.trim().parse::<u64>().ok())
    }

    /// Remote manifest: relative path -> size for every file under
    /// a remote folder (one ssh find). None when find/printf is not
    /// available on the server.
    fn ssh_remote_manifest(
        host: &str, port: u16, user: &str, password: &str, path: &str,
    ) -> Option<std::collections::HashMap<String, u64>> {
        let mut cmd = ssh_cmd(host, port, user, password, "ssh");
        cmd.arg(ssh_target(host, user)).arg(format!(
            "find {} -type f -printf '%s\\t%P\\n' 2>/dev/null",
            remote_shell_path(path)));
        let out = run(&mut cmd, "SSH 목록 확인").ok()?;
        let mut map = std::collections::HashMap::new();
        for line in out.lines() {
            if let Some((size, rel)) = line.split_once('\t') {
                if let Ok(n) = size.trim().parse::<u64>() {
                    map.insert(rel.to_string(), n);
                }
            }
        }
        Some(map)
    }

    /// (bytes present, files complete) in a remote destination
    /// folder judged against the local source manifest. Falls back
    /// to du bytes with unknown count when find is unavailable.
    fn ssh_manifest_progress(
        host: &str, port: u16, user: &str, password: &str, path: &str,
        manifest: &std::collections::HashMap<String, u64>,
    ) -> Option<(u64, Option<u64>)> {
        match ssh_remote_manifest(host, port, user, password, path) {
            Some(remote) => {
                let mut bytes = 0u64;
                let mut files = 0u64;
                for (rel, size) in manifest {
                    if let Some(got) = remote.get(rel) {
                        bytes += (*got).min(*size);
                        if got == size { files += 1; }
                    }
                }
                Some((bytes, Some(files)))
            }
            None => ssh_remote_du(host, port, user, password, path).map(|b| (b, None)),
        }
    }

    pub fn ssh_download(
        host: String, port: u16, user: String, password: String,
        remote_path: String, local_dir: String, resume: bool,
    ) -> Result<String, String> {
        ssh_download_p(host, port, user, password, remote_path, local_dir, resume, None)
    }
    fn ssh_download_p(
        host: String,
        port: u16,
        user: String,
        password: String,
        remote_path: String,
        local_dir: String,
        resume: bool,
        progress: Option<ByteProgress>,
    ) -> Result<String, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        let dir = expand(local_dir.trim());
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let remote = remote_path.trim().trim_end_matches('/').to_string();
        let is_dir = ssh_is_dir(&host, port, &user, &password, &remote);
        // v8: poll the growing local file/dir for real-time bytes.
        // v10: for a folder, judge completed files against the
        // remote manifest (size match) so remaining count falls
        // file by file during scp -r, not only at the end.
        let mut monitor = if is_dir {
            let manifest = ssh_remote_manifest(&host, port, &user, &password, &remote);
            match (progress.is_some(), manifest) {
                (true, Some(manifest)) => {
                    let dst_poll = dir.join(remote.rsplit('/').next().unwrap_or("file"));
                    spawn_monitor(&progress, resume, 700, move || {
                        manifest_progress_local(&dst_poll, &manifest)
                    })
                }
                _ => {
                    let dst_poll = dir.join(remote.rsplit('/').next().unwrap_or("file"));
                    spawn_monitor(&progress, resume, 700, move || {
                        local_path_bytes(&dst_poll).map(|b| (b, None))
                    })
                }
            }
        } else if worth_monitoring(&progress, None) {
            let dst_poll = dir.join(remote.rsplit('/').next().unwrap_or("file"));
            spawn_monitor(&progress, resume, 700, move || local_path_bytes(&dst_poll).map(|b| (b, None)))
        } else { None };
        if is_dir {
            let mut cmd = ssh_cmd(&host, port, &user, &password, "scp");
            cmd.arg("-r")
                .arg(format!("{}:{}", ssh_target(&host, &user), sftp_remote_path(&remote)))
                .arg(&dir);
            if let Err(e) = run(&mut cmd, "SSH 다운로드") {
                stop_monitor(&mut monitor);
                return Err(e);
            }
        } else {
            let name = remote.rsplit('/').next().unwrap_or("file").to_string();
            let dst = dir.join(&name);
            // v5: pick get/reget by actual sizes and retry a dropped
            // big file with reget instead of failing outright.
            let remote_size = ssh_remote_size(&host, port, &user, &password, &remote);
            let mut attempt = 0;
            loop {
                attempt += 1;
                let local_size = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                if resume && local_size > 0 && remote_size == Some(local_size) {
                    break; // already fully downloaded
                }
                let verb = if (resume || attempt > 1) && local_size > 0
                    && remote_size.map(|r| local_size < r).unwrap_or(true) {
                    "reget"
                } else {
                    "get"
                };
                let batch = format!("{verb} {} {}\n", sftp_quote(&sftp_remote_path(&remote)), sftp_quote(&dst.to_string_lossy()));
                match sftp_batch(&host, port, &user, &password, &batch) {
                    Ok(_) => break,
                    Err(e) => {
                        let got = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                        if attempt < 4 && !current_item_cancelled() {
                            std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                            continue;
                        }
                        stop_monitor(&mut monitor);
                        return Err(format!(
                            "{e} ({got}바이트까지 받았고 부분 파일은 남겨뒀어요. 다시 내리면 이어받아요)"
                        ));
                    }
                }
            }
        }
        stop_monitor(&mut monitor);
        Ok(format!("다운로드했어요: {}", dir.display()))
    }

    pub fn ssh_upload(
        host: String, port: u16, user: String, password: String,
        local_path: String, remote_dir: String, resume: bool,
    ) -> Result<String, String> {
        ssh_upload_p(host, port, user, password, local_path, remote_dir, resume, None)
    }
    fn ssh_upload_p(
        host: String,
        port: u16,
        user: String,
        password: String,
        local_path: String,
        remote_dir: String,
        resume: bool,
        progress: Option<ByteProgress>,
    ) -> Result<String, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        let src = expand(local_path.trim());
        if !src.exists() {
            return Err(format!("파일이 없어요: {}", src.display()));
        }
        let rd = if remote_dir.trim().is_empty() {
            "~".into()
        } else {
            remote_dir.trim().to_string()
        };
        if src.is_dir() {
            // v8: poll remote du for real-time uploaded bytes.
            // v10: poll the remote folder against the local manifest
            // instead - bytes present plus files whose size already
            // matches, so a 360-file folder's remaining count falls
            // as files complete (5.8GB upload case). Monitor runs
            // regardless of total size; count matters for many
            // small files too.
            let mut monitor = if progress.is_some() {
                let (h, u, pw) = (host.clone(), user.clone(), password.clone());
                let remote_poll = format!("{}/{}", rd.trim_end_matches('/'),
                    src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                let manifest = local_manifest(&src);
                spawn_monitor(&progress, resume, 1000, move || {
                    ssh_manifest_progress(&h, port, &u, &pw, &remote_poll, &manifest)
                })
            } else { None };
            let mut cmd = ssh_cmd(&host, port, &user, &password, "scp");
            cmd.arg("-r")
                .arg(&src)
                .arg(format!("{}:{}", ssh_target(&host, &user), sftp_remote_path(&rd)));
            if let Err(e) = run(&mut cmd, "SSH 업로드") {
                stop_monitor(&mut monitor);
                return Err(e);
            }
            stop_monitor(&mut monitor);
        } else {
            let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let remote = format!("{}/{}", rd.trim_end_matches('/'), name);
            // v5: reput only when a smaller partial exists on the
            // server (reput to a missing/complete file can fail);
            // a dropped big file retries with reput.
            let local_size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            // v8: poll remote stat for real-time uploaded bytes -
            // this is the 3.1GB single-file case (0% -> 100% before).
            let mut monitor = if worth_monitoring(&progress, Some(local_size)) {
                let (h, u, pw, remote_poll) =
                    (host.clone(), user.clone(), password.clone(), remote.clone());
                spawn_monitor(&progress, resume, 500, move || {
                    ssh_remote_size(&h, port, &u, &pw, &remote_poll).map(|b| (b, None))
                })
            } else { None };
            let mut attempt = 0;
            loop {
                attempt += 1;
                let remote_size = ssh_remote_size(&host, port, &user, &password, &remote);
                if resume && local_size > 0 && remote_size == Some(local_size) {
                    break; // already fully uploaded
                }
                let verb = if (resume || attempt > 1)
                    && remote_size.map(|r| r > 0 && r < local_size).unwrap_or(false) {
                    "reput"
                } else {
                    "put"
                };
                let batch = format!("{verb} {} {}\n", sftp_quote(&src.to_string_lossy()), sftp_quote(&sftp_remote_path(&remote)));
                match sftp_batch(&host, port, &user, &password, &batch) {
                    Ok(_) => break,
                    Err(e) => {
                        if attempt < 4 && !current_item_cancelled() {
                            std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                            continue;
                        }
                        stop_monitor(&mut monitor);
                        return Err(format!(
                            "{e} ({local_size}바이트 파일, {attempt}번 시도했어요. 다시 올리면 이어올려요)"
                        ));
                    }
                }
            }
            stop_monitor(&mut monitor);
        }
        Ok(format!("업로드했어요: {rd}"))
    }

    // ---------- 멀티 커넥션: 동시 1~16개 병렬 전송 ----------
    fn run_parallel<T, F>(items: Vec<T>, concurrency: usize, job: F) -> Vec<Result<String, String>>
    where
        T: Send,
        F: Fn(usize, T) -> Result<String, String> + Sync,
    {
        let concurrency = clamp_concurrency(concurrency).min(items.len().max(1));
        let queue = std::sync::Mutex::new(items.into_iter().enumerate().collect::<Vec<_>>());
        let results: std::sync::Mutex<Vec<(usize, Result<String, String>)>> =
            std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..concurrency {
                scope.spawn(|| loop {
                    let next = queue.lock().unwrap().pop();
                    let Some((idx, item)) = next else { break };
                    let result = job(idx, item);
                    results.lock().unwrap().push((idx, result));
                });
            }
        });
        let mut out = results.into_inner().unwrap();
        out.sort_by_key(|(idx, _)| *idx);
        out.into_iter().map(|(_, r)| r).collect()
    }
    fn summarize(results: Vec<Result<String, String>>, concurrency: usize) -> Result<String, String> {
        let total = results.len();
        let ok = results.iter().filter(|r| r.is_ok()).count();
        let mut lines = vec![format!(
            "동시 {}개로 {ok}/{total}개 완료",
            clamp_concurrency(concurrency)
        )];
        for r in results {
            match r {
                Ok(m) => lines.push(m),
                Err(e) => lines.push(format!("실패: {e}")),
            }
        }
        if ok == 0 && total > 0 {
            Err(lines.join("\n"))
        } else {
            Ok(lines.join("\n"))
        }
    }

    pub fn ftp_download_many(
        host: String,
        port: u16,
        user: String,
        password: String,
        remote_paths: Vec<String>,
        local_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let results = run_parallel(remote_paths, concurrency, |_, remote_path| {
            ftp_download(
                host.clone(),
                port,
                user.clone(),
                password.clone(),
                remote_path,
                local_dir.clone(),
                resume,
            )
        });
        summarize(results, concurrency)
    }
    pub fn ftp_upload_many(
        host: String,
        port: u16,
        user: String,
        password: String,
        local_paths: Vec<String>,
        remote_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let results = run_parallel(local_paths, concurrency, |_, local_path| {
            ftp_upload(
                host.clone(),
                port,
                user.clone(),
                password.clone(),
                local_path,
                remote_dir.clone(),
                resume,
            )
        });
        summarize(results, concurrency)
    }
    pub fn ssh_download_many(
        host: String,
        port: u16,
        user: String,
        password: String,
        remote_paths: Vec<String>,
        local_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let results = run_parallel(remote_paths, concurrency, |_, remote_path| {
            ssh_download(
                host.clone(),
                port,
                user.clone(),
                password.clone(),
                remote_path,
                local_dir.clone(),
                resume,
            )
        });
        summarize(results, concurrency)
    }
    pub fn ssh_upload_many(
        host: String,
        port: u16,
        user: String,
        password: String,
        local_paths: Vec<String>,
        remote_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let results = run_parallel(local_paths, concurrency, |_, local_path| {
            ssh_upload(
                host.clone(),
                port,
                user.clone(),
                password.clone(),
                local_path,
                remote_dir.clone(),
                resume,
            )
        });
        summarize(results, concurrency)
    }

    // ---- v27: FTP/SSH many-transfer jobs: progress popup + cancel ----
    // Progress is completed-files / total-files; cancel stops files that
    // have not started yet (an in-flight curl/scp finishes its file).
    #[derive(Default, Clone)]
    pub struct RemoteJobs(
        pub std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>>>,
    );

    pub fn remote_job_cancel(state: &RemoteJobs, job_id: String) {
        if let Some(f) = state.0.lock().unwrap().get(&job_id) {
            f.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // Stop in-flight curl/scp/sftp children of every item.
        cancel_job_processes(&job_id);
    }

    /// v16: cancel ONE item of a running job; the other parallel
    /// items keep going. Emits the cancelled event immediately so
    /// the row flips even if the item was still queued inside the
    /// job (it is then skipped when a worker reaches it).
    pub fn remote_item_cancel(app: &tauri::AppHandle, job_id: String, item_index: usize) {
        use tauri::Emitter;
        cancel_item_processes(&job_id, item_index);
        let _ = app.emit("job-progress", serde_json::json!({
            "jobId": job_id, "kind": "item", "status": "cancelled",
            "itemIndex": item_index, "name": "", "error": "취소했어요",
            "total": 0
        }));
    }

    /// Parallel job with progress + cancel. If the server blocks extra
    /// connections (421 / too many / refused ...), failed items are
    /// retried automatically at half concurrency, down to 1.
    fn run_parallel_job<F>(
        app: &tauri::AppHandle,
        state: &RemoteJobs,
        job_id: &str,
        items: Vec<String>,
        concurrency: usize,
        label: &(dyn Fn(&String) -> String + Sync),
        job: F,
    ) -> (Vec<Result<String, String>>, usize)
    where
        F: Fn(String, Option<ByteProgress>) -> Result<String, String> + Sync,
    {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use tauri::Emitter;
        let total = items.len() as u64;
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        state.0.lock().unwrap().insert(job_id.to_string(), flag.clone());
        let done = AtomicU64::new(0);
        // v8: per-item in-flight bytes, summed into one bytesDone.
        let item_bytes = std::sync::Arc::new(std::sync::Mutex::new(vec![0u64; items.len()]));
        // v10: per-item completed real files (folder contents),
        // summed into one filesDone so remaining count is live.
        let item_files = std::sync::Arc::new(std::sync::Mutex::new(vec![0u64; items.len()]));
        // v24: per-item speed from byte delta (FTP/SSH rows had
        // no speed at all).
        let item_speed = std::sync::Arc::new(std::sync::Mutex::new(
            vec![(0u64, std::time::Instant::now(), 0u64); items.len()]));
        let mut results: Vec<Option<Result<String, String>>> = items.iter().map(|_| None).collect();
        let mut pending: Vec<usize> = (0..items.len()).collect();
        let mut cur = clamp_concurrency(concurrency);
        loop {
            let batch: Vec<usize> = pending.clone();
            let batch_items: Vec<String> = batch.iter().map(|&i| items[i].clone()).collect();
            let batch_results = run_parallel(batch_items, cur, |pos, item| {
                let idx = batch[pos];
                set_current_item(job_id, idx);
                let name = label(&item);
                if flag.load(Ordering::Relaxed) || item_cancelled(job_id, idx) {
                    // v16: cancelled before start (row button or
                    // cancel-all) - row shows Cancelled, not Failed.
                    let _ = app.emit("job-progress", serde_json::json!({
                        "jobId": job_id, "kind": "item", "status": "cancelled",
                        "itemIndex": idx, "name": name, "error": "취소했어요",
                        "itemBytesDone": item_bytes.lock().unwrap()[idx],
                        "itemFilesDone": item_files.lock().unwrap()[idx],
                        "total": total, "concurrency": cur
                    }));
                    return Err("취소했어요".into());
                }
                // v11: this selected file/folder started - its own
                // progress row switches Queued -> Running. Parallel
                // items each emit their own index, so up to 16 rows
                // move independently under the whole-transfer bar.
                let _ = app.emit("job-progress", serde_json::json!({
                    "jobId": job_id, "kind": "item", "status": "running",
                    "itemIndex": idx, "name": name,
                    "itemBytesDone": item_bytes.lock().unwrap()[idx],
                    "itemFilesDone": item_files.lock().unwrap()[idx],
                    "total": total, "concurrency": cur
                }));
                let reporter: ByteProgress = {
                    let item_bytes = item_bytes.clone();
                    let item_files = item_files.clone();
                    let item_speed = item_speed.clone();
                    let app = app.clone();
                    let job_id = job_id.to_string();
                    let name = name.clone();
                    std::sync::Arc::new(move |bytes: u64, files: Option<u64>| {
                        let (sum, item_bytes_done) = {
                            let mut map = item_bytes.lock().unwrap();
                            if bytes > map[idx] {
                                map[idx] = bytes;
                            }
                            (map.iter().sum::<u64>(), map[idx])
                        };
                        let (files_done, item_files_done) = {
                            let mut map = item_files.lock().unwrap();
                            if let Some(f) = files {
                                if f > map[idx] { map[idx] = f; }
                            }
                            (map.iter().sum::<u64>(), map[idx])
                        };
                        let speed = {
                            let mut map = item_speed.lock().unwrap();
                            let (b0, t0, sp) = map[idx];
                            let dt = t0.elapsed().as_secs_f64();
                            let sp = if dt >= 0.4 && item_bytes_done > b0 {
                                ((item_bytes_done - b0) as f64 / dt) as u64
                            } else { sp };
                            if dt >= 0.4 {
                                map[idx] = (item_bytes_done,
                                    std::time::Instant::now(), sp);
                            }
                            sp
                        };
                        let _ = app.emit("job-progress", serde_json::json!({
                            "jobId": job_id, "kind": "bytes", "name": name,
                            "bytesDone": sum, "filesDone": files_done,
                            "itemIndex": idx, "itemBytesDone": item_bytes_done,
                            "itemFilesDone": item_files_done,
                            "itemSpeed": speed,
                            "total": total, "concurrency": cur
                        }));
                    })
                };
                let r = job(item, Some(reporter));
                if r.is_ok() {
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let (sum, item_bytes_done) = {
                        let map = item_bytes.lock().unwrap();
                        (map.iter().sum::<u64>(), map[idx])
                    };
                    // A finished single file counts as 1 even though
                    // it never reported inner files; a finished
                    // folder keeps its inner count (frontend tops it
                    // up to the expanded total for that item).
                    let (files_done, item_files_done) = {
                        let mut map = item_files.lock().unwrap();
                        if map[idx] == 0 { map[idx] = 1; }
                        (map.iter().sum::<u64>(), map[idx])
                    };
                    let _ = app.emit("job-progress", serde_json::json!({
                        "jobId": job_id, "kind": "done", "status": "done",
                        "done": d, "total": total, "name": name,
                        "bytesDone": sum, "filesDone": files_done,
                        "itemIndex": idx, "itemBytesDone": item_bytes_done,
                        "itemFilesDone": item_files_done, "concurrency": cur
                    }));
                } else if let Err(e) = &r {
                    // v11: mark only this file's row. A server-limit
                    // failure will be retried at lower concurrency,
                    // so say Retrying, not Failed.
                    let cancelled = flag.load(Ordering::Relaxed)
                        || item_cancelled(job_id, idx);
                    let retrying = cur > 1 && is_conn_limit(e) && !cancelled;
                    let _ = app.emit("job-progress", serde_json::json!({
                        "jobId": job_id, "kind": "item",
                        "status": if cancelled { "cancelled" }
                            else if retrying { "retrying" } else { "failed" },
                        "itemIndex": idx, "name": name, "error": e,
                        "itemBytesDone": item_bytes.lock().unwrap()[idx],
                        "itemFilesDone": item_files.lock().unwrap()[idx],
                        "total": total, "concurrency": cur
                    }));
                }
                r
            });
            let mut retry: Vec<usize> = Vec::new();
            for (pos, r) in batch_results.into_iter().enumerate() {
                let idx = batch[pos];
                match &r {
                    Ok(_) => results[idx] = Some(r),
                    Err(e) if cur > 1 && is_conn_limit(e) && !flag.load(Ordering::Relaxed)
                        && !item_cancelled(job_id, idx) => {
                        retry.push(idx);
                    }
                    Err(_) => results[idx] = Some(r),
                }
            }
            if retry.is_empty() {
                break;
            }
            {
                let mut map = item_bytes.lock().unwrap();
                for &idx in &retry {
                    map[idx] = 0;
                }
            }
            {
                let mut map = item_files.lock().unwrap();
                for &idx in &retry {
                    map[idx] = 0;
                }
            }
            cur = (cur / 2).max(1);
            let _ = app.emit("job-progress", serde_json::json!({
                "jobId": job_id, "done": done.load(Ordering::Relaxed),
                "filesDone": item_files.lock().unwrap().iter().sum::<u64>(),
                "total": total, "name": format!("서버 제한으로 동시 {cur}개로 줄여 다시 시도"),
                "concurrency": cur
            }));
            pending = retry;
        }
        state.0.lock().unwrap().remove(job_id);
        clear_job_cancel(job_id);
        (results.into_iter().map(|r| r.unwrap_or_else(|| Err("취소했어요".into()))).collect(), cur)
    }

    pub fn ftp_download_many_job(
        app: tauri::AppHandle,
        state: RemoteJobs,
        job_id: String,
        host: String,
        port: u16,
        user: String,
        password: String,
        remote_paths: Vec<String>,
        local_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let (results, eff) = run_parallel_job(&app, &state, &job_id, remote_paths, concurrency,
            &|p: &String| p.rsplit('/').next().unwrap_or(p).to_string(),
            |item, progress| ftp_download_p(host.clone(), port, user.clone(), password.clone(), item, local_dir.clone(), resume, progress));
        summarize(results, eff)
    }

    pub fn ftp_upload_many_job(
        app: tauri::AppHandle,
        state: RemoteJobs,
        job_id: String,
        host: String,
        port: u16,
        user: String,
        password: String,
        local_paths: Vec<String>,
        remote_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let (results, eff) = run_parallel_job(&app, &state, &job_id, local_paths, concurrency,
            &|p: &String| p.rsplit('/').next().unwrap_or(p).to_string(),
            |item, progress| ftp_upload_p(host.clone(), port, user.clone(), password.clone(), item, remote_dir.clone(), resume, progress));
        summarize(results, eff)
    }

    pub fn ssh_download_many_job(
        app: tauri::AppHandle,
        state: RemoteJobs,
        job_id: String,
        host: String,
        port: u16,
        user: String,
        password: String,
        remote_paths: Vec<String>,
        local_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let (results, eff) = run_parallel_job(&app, &state, &job_id, remote_paths, concurrency,
            &|p: &String| p.rsplit('/').next().unwrap_or(p).to_string(),
            |item, progress| ssh_download_p(host.clone(), port, user.clone(), password.clone(), item, local_dir.clone(), resume, progress));
        summarize(results, eff)
    }

    pub fn ssh_upload_many_job(
        app: tauri::AppHandle,
        state: RemoteJobs,
        job_id: String,
        host: String,
        port: u16,
        user: String,
        password: String,
        local_paths: Vec<String>,
        remote_dir: String,
        concurrency: usize,
        resume: bool,
    ) -> Result<String, String> {
        let (results, eff) = run_parallel_job(&app, &state, &job_id, local_paths, concurrency,
            &|p: &String| p.rsplit('/').next().unwrap_or(p).to_string(),
            |item, progress| ssh_upload_p(host.clone(), port, user.clone(), password.clone(), item, remote_dir.clone(), resume, progress));
        summarize(results, eff)
    }

    // ---- OMA-CommanderFTP v1 additions: mkdir / delete (preview + confirm in UI) ----

    /// Quote a remote path for the remote shell, keeping ~ expandable
    /// (same trick as ssh_list): "~" / "~/a b" -> ~ / ~/'a b'.
    pub fn remote_shell_path(p: &str) -> String {
        let p = p.trim();
        if p == "~" || p.is_empty() {
            "~".into()
        } else if let Some(rest) = p.strip_prefix("~/") {
            format!("~/{}", shell_quote(rest))
        } else {
            shell_quote(p)
        }
    }

    pub fn ssh_mkdir(
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
    ) -> Result<String, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        let mut cmd = ssh_cmd(&host, port, &user, &password, "ssh");
        cmd.arg(ssh_target(&host, &user))
            .arg(format!("mkdir -- {}", remote_shell_path(&path)));
        run(&mut cmd, "SSH 폴더 만들기")?;
        Ok(format!("폴더를 만들었어요: {path}"))
    }

    pub fn ftp_mkdir(
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
    ) -> Result<String, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        let root_url = ftp_url(&host, port, "/");
        curl_ftp(
            &user,
            &password,
            &root_url,
            &["-Q", &format!("MKD {}", path.trim())],
            false,
        )?;
        Ok(format!("폴더를 만들었어요: {path}"))
    }


    /// Rename over SSH. Refuses when the destination already exists
    /// (mv would silently merge/overwrite a folder otherwise).
    pub fn ssh_rename(
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
        new_path: String,
    ) -> Result<String, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        let _ = check_new_name(new_path.trim_end_matches('/').rsplit('/').next().unwrap_or(""))?;
        let remote = format!(
            "if [ -e {to} ] || [ -L {to} ]; then echo EXISTS; exit 3; fi; mv -- {from} {to}",
            from = remote_shell_path(&path),
            to = remote_shell_path(&new_path)
        );
        let mut cmd = ssh_cmd(&host, port, &user, &password, "ssh");
        cmd.arg(ssh_target(&host, &user)).arg(remote);
        run(&mut cmd, "SSH 이름 바꾸기")?;
        Ok(format!("이름 바꿨어요: {path} -> {new_path}"))
    }

    /// Rename over FTP (RNFR/RNTO in one curl session).
    pub fn ftp_rename(
        host: String,
        port: u16,
        user: String,
        password: String,
        path: String,
        new_path: String,
    ) -> Result<String, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        let _ = check_new_name(new_path.trim_end_matches('/').rsplit('/').next().unwrap_or(""))?;
        let root_url = ftp_url(&host, port, "/");
        curl_ftp(
            &user,
            &password,
            &root_url,
            &["-Q", &format!("RNFR {}", path.trim()),
              "-Q", &format!("RNTO {}", new_path.trim())],
            false,
        )?;
        Ok(format!("이름 바꿨어요: {path} -> {new_path}"))
    }

    /// Delete remote paths over SSH (rm -rf). UI shows the exact list
    /// and asks first; there is no remote trash.
    pub fn ssh_delete(
        host: String,
        port: u16,
        user: String,
        password: String,
        paths: Vec<String>,
    ) -> Result<String, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        if paths.is_empty() {
            return Err("삭제할 항목이 없어요".into());
        }
        for p in &paths {
            let t = p.trim().trim_end_matches('/');
            if t.is_empty() || t == "~" || t == "/" {
                return Err(format!("삭제할 수 없는 경로예요: {p}"));
            }
        }
        let quoted: Vec<String> = paths.iter().map(|p| remote_shell_path(p)).collect();
        let mut cmd = ssh_cmd(&host, port, &user, &password, "ssh");
        cmd.arg(ssh_target(&host, &user))
            .arg(format!("rm -rf -- {}", quoted.join(" ")));
        run(&mut cmd, "SSH 삭제")?;
        Ok(format!("{}개를 삭제했어요", paths.len()))
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DeleteItem {
        pub path: String,
        pub is_dir: bool,
    }

    /// Delete over FTP: files with DELE, folders recursively then RMD.
    pub fn ftp_delete(
        host: String,
        port: u16,
        user: String,
        password: String,
        items: Vec<DeleteItem>,
    ) -> Result<String, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        if items.is_empty() {
            return Err("삭제할 항목이 없어요".into());
        }
        let root_url = ftp_url(&host, port, "/");
        fn delete_one(
            host: &str,
            port: u16,
            user: &str,
            password: &str,
            root_url: &str,
            path: &str,
            is_dir: bool,
        ) -> Result<(), String> {
            let path = path.trim().trim_end_matches('/');
            if path.is_empty() || path == "/" {
                return Err(format!("삭제할 수 없는 경로예요: {path}"));
            }
            if is_dir {
                let children = ftp_list(
                    host.to_string(),
                    port,
                    user.to_string(),
                    password.to_string(),
                    path.to_string(),
                )?;
                for child in children {
                    delete_one(
                        host,
                        port,
                        user,
                        password,
                        root_url,
                        &format!("{path}/{}", child.name),
                        child.is_dir,
                    )?;
                }
                curl_ftp(user, password, root_url, &["-Q", &format!("RMD {path}")], false)?;
            } else {
                curl_ftp(user, password, root_url, &["-Q", &format!("DELE {path}")], false)?;
            }
            Ok(())
        }
        for item in &items {
            delete_one(&host, port, &user, &password, &root_url, &item.path, item.is_dir)?;
        }
        Ok(format!("{}개를 삭제했어요", items.len()))
    }


    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct StatsItem {
        pub path: String,
        pub is_dir: bool,
        pub size_bytes: u64,
    }

    fn ftp_stats_dir(host: &str, port: u16, user: &str, password: &str,
                     path: &str, depth: usize, st: &mut TransferStats) {
        if depth > 32 || st.count > 2_000_000 { st.unknown += 1; return; }
        match ftp_list(host.into(), port, user.into(), password.into(), path.into()) {
            Ok(items) => {
                for item in items {
                    if item.is_dir {
                        ftp_stats_dir(host, port, user, password,
                            &format!("{}/{}", path.trim_end_matches('/'), item.name),
                            depth + 1, st);
                    } else {
                        st.bytes += item.size_bytes;
                        st.count += 1;
                        if item.size_bytes == 0 && item.size.trim().is_empty() { st.unknown += 1; }
                    }
                }
            }
            Err(_) => st.unknown += 1,
        }
    }

    /// Actual file count/bytes inside selected remote items (v4):
    /// folders expand recursively instead of counting as 1 / 0 B.
    pub fn ftp_transfer_stats(host: String, port: u16, user: String, password: String,
                              items: Vec<StatsItem>) -> Result<Vec<TransferStats>, String> {
        let (host, port) = normalize_ftp_host(&host, port)?;
        let user = check_user(&user)?;
        Ok(items.iter().map(|item| {
            let name = item.path.trim_end_matches('/').rsplit('/').next()
                .unwrap_or("").to_string();
            let mut st = TransferStats { name, ..Default::default() };
            if item.is_dir {
                ftp_stats_dir(&host, port, &user, &password, &item.path, 0, &mut st);
            } else {
                st.bytes = item.size_bytes;
                st.count = 1;
                if item.size_bytes == 0 { st.unknown = 1; }
            }
            st
        }).collect())
    }

    pub fn ssh_transfer_stats(host: String, port: u16, user: String, password: String,
                              items: Vec<StatsItem>) -> Result<Vec<TransferStats>, String> {
        let host = check_host(&host)?;
        let user = check_user(&user)?;
        let port = check_port(port, 22);
        Ok(items.iter().map(|item| {
            let name = item.path.trim_end_matches('/').rsplit('/').next()
                .unwrap_or("").to_string();
            let mut st = TransferStats { name, ..Default::default() };
            if !item.is_dir {
                st.bytes = item.size_bytes;
                st.count = 1;
                if item.size_bytes == 0 { st.unknown = 1; }
                return st;
            }
            // One ssh call: every regular file size under the folder.
            let remote = format!(
                "find {} -type f -exec stat -c %s {{}} + 2>/dev/null",
                remote_shell_path(&item.path));
            let mut cmd = ssh_cmd(&host, port, &user, &password, "ssh");
            cmd.arg(ssh_target(&host, &user)).arg(remote);
            match run(&mut cmd, "SSH 용량 확인") {
                Ok(out) => {
                    for line in out.lines() {
                        if let Ok(n) = line.trim().parse::<u64>() {
                            st.bytes += n;
                            st.count += 1;
                        }
                    }
                }
                Err(_) => st.unknown += 1,
            }
            st
        }).collect())
    }

} // mod imp

// ---- async command wrappers (same invoke names as Explorer) ----
macro_rules! blocking_cmd {
    ($name:ident, ($($arg:ident : $ty:ty),*), $ret:ty) => {
        #[tauri::command]
        pub async fn $name($($arg: $ty),*) -> Result<$ret, String> {
            tauri::async_runtime::spawn_blocking(move || imp::$name($($arg),*))
                .await
                .map_err(|e| e.to_string())?
        }
    };
}

blocking_cmd!(ftp_list, (host: String, port: u16, user: String, password: String, path: String), Vec<RemoteEntry>);
blocking_cmd!(ftp_download, (host: String, port: u16, user: String, password: String, remote_path: String, local_dir: String, resume: bool), String);
blocking_cmd!(ftp_upload, (host: String, port: u16, user: String, password: String, local_path: String, remote_dir: String, resume: bool), String);
blocking_cmd!(ssh_test, (host: String, port: u16, user: String, password: String), String);
blocking_cmd!(ssh_list, (host: String, port: u16, user: String, password: String, path: String), Vec<RemoteEntry>);
blocking_cmd!(ssh_download, (host: String, port: u16, user: String, password: String, remote_path: String, local_dir: String, resume: bool), String);
blocking_cmd!(ssh_upload, (host: String, port: u16, user: String, password: String, local_path: String, remote_dir: String, resume: bool), String);
blocking_cmd!(ftp_download_many, (host: String, port: u16, user: String, password: String, remote_paths: Vec<String>, local_dir: String, concurrency: usize, resume: bool), String);
blocking_cmd!(ftp_upload_many, (host: String, port: u16, user: String, password: String, local_paths: Vec<String>, remote_dir: String, concurrency: usize, resume: bool), String);
blocking_cmd!(ssh_download_many, (host: String, port: u16, user: String, password: String, remote_paths: Vec<String>, local_dir: String, concurrency: usize, resume: bool), String);
blocking_cmd!(ssh_upload_many, (host: String, port: u16, user: String, password: String, local_paths: Vec<String>, remote_dir: String, concurrency: usize, resume: bool), String);
blocking_cmd!(ssh_mkdir, (host: String, port: u16, user: String, password: String, path: String), String);
blocking_cmd!(ftp_mkdir, (host: String, port: u16, user: String, password: String, path: String), String);
blocking_cmd!(ssh_rename, (host: String, port: u16, user: String, password: String, path: String, new_path: String), String);
blocking_cmd!(ftp_rename, (host: String, port: u16, user: String, password: String, path: String, new_path: String), String);
blocking_cmd!(ssh_delete, (host: String, port: u16, user: String, password: String, paths: Vec<String>), String);
blocking_cmd!(ftp_delete, (host: String, port: u16, user: String, password: String, items: Vec<imp::DeleteItem>), String);

macro_rules! job_cmd {
    ($name:ident, $paths:ident) => {
        #[tauri::command]
        pub async fn $name(
            app: tauri::AppHandle,
            state: tauri::State<'_, imp::RemoteJobs>,
            job_id: String,
            host: String,
            port: u16,
            user: String,
            password: String,
            $paths: Vec<String>,
            dest: String,
            concurrency: usize,
            resume: bool,
        ) -> Result<String, String> {
            let state = state.inner().clone();
            tauri::async_runtime::spawn_blocking(move || {
                imp::$name(app, state, job_id, host, port, user, password, $paths, dest, concurrency, resume)
            })
            .await
            .map_err(|e| e.to_string())?
        }
    };
}
// NOTE: job commands take `dest` (local_dir for downloads, remote_dir
// for uploads); Explorer named the two differently, the JS here sends dest.
job_cmd!(ftp_download_many_job, remote_paths);
job_cmd!(ftp_upload_many_job, local_paths);
job_cmd!(ssh_download_many_job, remote_paths);
job_cmd!(ssh_upload_many_job, local_paths);

pub use imp::RemoteJobs;

#[tauri::command]
pub fn remote_job_cancel(state: tauri::State<RemoteJobs>, job_id: String) {
    imp::remote_job_cancel(&state, job_id);
}

#[tauri::command]
pub fn remote_item_cancel(app: tauri::AppHandle, job_id: String, item_index: usize) {
    imp::remote_item_cancel(&app, job_id, item_index);
}

blocking_cmd!(ftp_transfer_stats, (host: String, port: u16, user: String, password: String, items: Vec<imp::StatsItem>), Vec<TransferStats>);
blocking_cmd!(ssh_transfer_stats, (host: String, port: u16, user: String, password: String, items: Vec<imp::StatsItem>), Vec<TransferStats>);
