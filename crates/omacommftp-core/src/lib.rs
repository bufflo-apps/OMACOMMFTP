//! OMA-CommanderFTP core logic.
//! Pure helpers taken from BuffloExplorer v29 `src-tauri/src/ftp_ssh.rs`
//! (Bufflo instruction 2026-12-23: bring the SSH/FTP code made in
//! Explorer and package it separately). Function bodies are unchanged;
//! only visibility was widened so the Tauri layer and tests can use them.
//! Additions for the standalone two-pane app are marked "OMA-CommanderFTP v1".
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: String,
    pub size_bytes: u64,
    // v25: same date column as the local explorer.
    pub modified: String,
}

pub fn expand(p: &str) -> PathBuf {
    if p == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    }
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(p)
}

pub fn check_host(host: &str) -> Result<String, String> {
    let h = host.trim();
    if h.is_empty()
        || h.starts_with('-')
        || !h
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c))
    {
        return Err("주소가 올바르지 않아요".into());
    }
    Ok(h.to_string())
}
pub fn check_user(user: &str) -> Result<String, String> {
    let u = user.trim();
    if u.starts_with('-')
        || !u
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_@\\".contains(c))
    {
        return Err("계정이 올바르지 않아요".into());
    }
    Ok(u.to_string())
}
pub fn check_port(port: u16, default: u16) -> u16 {
    if port == 0 {
        default
    } else {
        port
    }
}
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
pub fn parse_ls(text: &str) -> Vec<RemoteEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        // MLSD: type=file;size=123;modify=20260101000000; name
        if line.contains(';') && line.contains("type=") {
            if let Some((facts, name)) = line.split_once("; ") {
                let name = name.trim().to_string();
                if name == "." || name == ".." || name.is_empty() {
                    continue;
                }
                let size = facts
                    .split(';')
                    .find_map(|f| f.strip_prefix("size="))
                    .unwrap_or("")
                    .to_string();
                let modified = facts
                    .split(';')
                    .find_map(|f| f.strip_prefix("modify="))
                    .unwrap_or("")
                    .to_string();
                let size_bytes = size.parse::<u64>().unwrap_or(0);
                out.push(RemoteEntry {
                    is_dir: facts.contains("type=dir"),
                    size,
                    size_bytes,
                    modified,
                    name,
                });
                continue;
            }
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        // Windows FTP: 01-01-26  10:00AM       <DIR>          folder
        if parts.len() >= 4 && (parts[2] == "<DIR>" || parts[2].chars().all(|c| c.is_ascii_digit()))
        {
            let name = parts[3..].join(" ");
            if name != "." && name != ".." {
                out.push(RemoteEntry {
                    is_dir: parts[2] == "<DIR>",
                    size_bytes: parts[2].parse::<u64>().unwrap_or(0),
                    size: if parts[2] == "<DIR>" {
                        String::new()
                    } else {
                        parts[2].to_string()
                    },
                    modified: format!("{} {}", parts[0], parts[1]),
                    name,
                });
            }
            continue;
        }
        if parts.len() >= 9
            && (line.starts_with('d') || line.starts_with('-') || line.starts_with('l'))
        {
            let name = parts[8..].join(" ");
            let name = name.split(" -> ").next().unwrap_or(&name).to_string();
            if name == "." || name == ".." {
                continue;
            }
            out.push(RemoteEntry {
                is_dir: line.starts_with('d'),
                size_bytes: parts[4].parse::<u64>().unwrap_or(0),
                size: parts[4].to_string(),
                modified: parts[5..8].join(" "),
                name,
            });
            continue;
        }
        // 이름만 오는 목록(NLST 등)
        let name = line
            .trim()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();
        if !name.is_empty() && name != "." && name != ".." {
            out.push(RemoteEntry {
                is_dir: line.trim().ends_with('/'),
                size_bytes: 0,
                size: String::new(),
                modified: String::new(),
                name,
            });
        }
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
    out
}

// ---------- FTP (curl) ----------
/// 주소 칸에 ftp://, 계정@, 포트, 뒤 경로를 같이 넣어도 받아준다.
pub fn normalize_ftp_host(host: &str, port: u16) -> Result<(String, u16), String> {
    let mut h = host.trim().to_string();
    for prefix in ["ftp://", "ftps://", "FTP://", "FTPS://"] {
        if let Some(rest) = h.strip_prefix(prefix) {
            h = rest.to_string();
            break;
        }
    }
    if let Some((_, rest)) = h.rsplit_once('@') {
        h = rest.to_string();
    }
    h = h.split('/').next().unwrap_or("").to_string();
    let mut port = port;
    if !h.starts_with('[') {
        if let Some((name, p)) = h.rsplit_once(':') {
            if let Ok(parsed) = p.parse::<u16>() {
                h = name.to_string();
                if port == 0 || port == 21 {
                    port = parsed;
                }
            }
        }
    }
    Ok((check_host(&h)?, check_port(port, 21)))
}
pub fn ftp_encode_path(path: &str) -> String {
    let mut out = String::new();
    for (i, seg) in path.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        } else if path.starts_with('/') {
            // leading empty segment: the '/' is added by the next segment
            continue;
        }
        for b in seg.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}
pub fn ftp_url(host: &str, port: u16, path: &str) -> String {
    let p = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    format!("ftp://{host}:{port}{}", ftp_encode_path(&p))
}

// ---------- OMA-CommanderFTP v1 additions (two-pane standalone app) ----------

/// Join a remote directory and a child name, Explorer panel style:
/// "~" + "a" -> "~/a", "/" + "a" -> "/a", "/x/" + "a" -> "/x/a".
pub fn remote_join(dir: &str, name: &str) -> String {
    let d = dir.trim();
    if d.is_empty() || d == "~" {
        return format!("~/{name}");
    }
    if d == "/" {
        return format!("/{name}");
    }
    format!("{}/{name}", d.trim_end_matches('/'))
}

/// Parent of a remote path. "~" and "/" stay put; "~/a" -> "~".
pub fn remote_parent(path: &str) -> String {
    if path.trim() == "/" {
        return "/".into();
    }
    let p = path.trim().trim_end_matches('/');
    if p.is_empty() || p == "~" {
        return "~".into();
    }
    match p.rsplit_once('/') {
        Some(("", _)) => "/".into(),
        Some((parent, _)) if !parent.is_empty() => parent.to_string(),
        _ => "~".into(),
    }
}

/// Normalize a remote path for SFTP/SCP transfer (v7).
/// SFTP does not expand "~": put "~/coreftp-test/ai_search.db" was
/// opened literally under the login home, i.e.
/// "/home/z/~/coreftp-test/ai_search.db" (No such file or directory).
/// SFTP relative paths already start at the login home, so drop the
/// "~/" prefix: "~/a/b" -> "a/b", "~" -> ".". Absolute and plain
/// relative paths pass through unchanged. Shell commands (ls/stat)
/// keep the "~" form, where the remote shell expands it.
pub fn sftp_remote_path(p: &str) -> String {
    let p = p.trim();
    if p.is_empty() || p == "~" || p == "~/" {
        return ".".into();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        let rest = rest.trim_start_matches('/');
        return if rest.is_empty() { ".".into() } else { rest.to_string() };
    }
    if let Some(rest) = p.strip_prefix("/~/") {
        let rest = rest.trim_start_matches('/');
        return if rest.is_empty() { ".".into() } else { rest.to_string() };
    }
    p.to_string()
}

/// Multi-connection count, Explorer range: 1..=16.
pub fn clamp_concurrency(n: usize) -> usize {
    n.clamp(1, 16)
}

/// Server blocked extra connections? Then parallel transfers retry
/// at half concurrency (16 -> 8 -> 4 -> 2 -> 1).
pub fn is_conn_limit(e: &str) -> bool {
    let l = e.to_lowercase();
    [
        "421",
        "too many",
        "max connections",
        "maximum number of clients",
        "connection refused",
        "connection reset",
        "temporarily unavailable",
        "try again later",
        "530",
        "limit exceeded",
        "rate limit",
    ]
    .iter()
    .any(|k| l.contains(k))
}

/// Bookmark sanitize, from Explorer bookmarks.rs: keep the password
/// field only for ssh/ftp; strip token/secret fields always.
pub fn sanitize_bookmarks(kind: &str, items: &mut serde_json::Value) {
    if let Some(arr) = items.as_array_mut() {
        for item in arr.iter_mut() {
            if let Some(obj) = item.as_object_mut() {
                let bad: Vec<String> = obj
                    .keys()
                    .filter(|k| {
                        let lk = k.to_lowercase();
                        (kind != "ssh" && kind != "ftp"
                            && (lk.contains("password") || lk.contains("passwd") || lk == "pw"))
                            || lk.contains("token")
                            || lk.contains("secret")
                    })
                    .cloned()
                    .collect();
                for k in bad {
                    obj.remove(&k);
                }
            }
        }
    }
}

/// Settings must never carry a password/token/secret (passwords live
/// only in the 0600 bookmark file). Strip those keys recursively.
pub fn strip_secrets(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(obj) => {
            let bad: Vec<String> = obj
                .keys()
                .filter(|k| {
                    let lk = k.to_lowercase();
                    lk.contains("password")
                        || lk.contains("passwd")
                        || lk == "pw"
                        || lk.contains("token")
                        || lk.contains("secret")
                })
                .cloned()
                .collect();
            for k in bad {
                obj.remove(&k);
            }
            for child in obj.values_mut() {
                strip_secrets(child);
            }
        }
        serde_json::Value::Array(arr) => {
            for child in arr.iter_mut() {
                strip_secrets(child);
            }
        }
        _ => {}
    }
}

// ---- local pane (OMA-CommanderFTP v1; Explorer local pane was explorer-core) ----

#[derive(Serialize, Clone, Debug)]
pub struct LocalEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: String,
    pub size_bytes: u64,
    pub modified: String,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// Human size like the remote column (bytes in, short text out).
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

fn fmt_mtime(t: std::time::SystemTime) -> String {
    // Seconds since epoch -> "YYYY-MM-DD HH:MM" in UTC without chrono:
    // good enough for a listing column; remote listings show server text.
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (hh, mm) = (rem / 3600, (rem % 3600) / 60);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
}

pub fn list_local(path: &str, show_hidden: bool) -> Result<Vec<LocalEntry>, String> {
    let dir = if path.trim().is_empty() || path.trim() == "~" {
        home_dir()
    } else {
        expand(path.trim())
    };
    let rd = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let md = e.metadata().ok();
        let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        out.push(LocalEntry {
            path: e.path().to_string_lossy().into_owned(),
            size_bytes: if is_dir { 0 } else { md.as_ref().map(|m| m.len()).unwrap_or(0) },
            size: if is_dir {
                String::new()
            } else {
                human_size(md.as_ref().map(|m| m.len()).unwrap_or(0))
            },
            modified: md
                .as_ref()
                .and_then(|m| m.modified().ok())
                .map(fmt_mtime)
                .unwrap_or_default(),
            name,
            is_dir,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Move local paths to the freedesktop trash (~/.local/share/Trash/files).
/// Never permanently deletes; name collisions get a numeric suffix.
pub fn trash_local(paths: &[String]) -> Result<Vec<String>, String> {
    let trash = home_dir().join(".local/share/Trash/files");
    std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    for p in paths {
        let src = expand(p.trim());
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| format!("경로가 올바르지 않아요: {}", src.display()))?;
        let mut dst = trash.join(&name);
        let mut n = 1;
        while dst.exists() {
            n += 1;
            dst = trash.join(format!("{name}.{n}"));
        }
        std::fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        done.push(dst.to_string_lossy().into_owned());
    }
    Ok(done)
}

pub fn mkdir_local(parent: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return Err("폴더 이름이 올바르지 않아요".into());
    }
    let dir = if parent.trim().is_empty() || parent.trim() == "~" {
        home_dir()
    } else {
        expand(parent.trim())
    };
    let dst = dir.join(name);
    if dst.exists() {
        return Err(format!("이미 있어요: {}", dst.display()));
    }
    std::fs::create_dir(&dst).map_err(|e| e.to_string())?;
    Ok(dst.to_string_lossy().into_owned())
}

/// Actual transfer totals for one selected top-level item (v4).
/// A folder counts as every file inside it, not as "1 item, 0 B"
/// (Bufflo 2026-12-23: transfer count/size showed 1 / 0 byte).
#[derive(Serialize, Clone, Debug, Default)]
pub struct TransferStats {
    pub name: String,
    pub bytes: u64,
    pub count: u64,
    pub unknown: u64,
}

pub fn local_transfer_stats(paths: &[String]) -> Vec<TransferStats> {
    paths.iter().map(|path| {
        let src = expand(path.trim());
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let mut st = TransferStats { name, ..Default::default() };
        let mut stack = vec![src];
        let mut guard = 0u64;
        while let Some(p) = stack.pop() {
            guard += 1;
            if guard > 2_000_000 { st.unknown += 1; break; }
            match std::fs::metadata(&p) {
                Ok(md) if md.is_dir() => match std::fs::read_dir(&p) {
                    Ok(rd) => stack.extend(rd.flatten().map(|e| e.path())),
                    Err(_) => st.unknown += 1,
                },
                Ok(md) => { st.bytes += md.len(); st.count += 1; }
                Err(_) => st.unknown += 1,
            }
        }
        st
    }).collect()
}

// ---------- rclone (OMA-CommanderRclone v1) ----------
/// A remote name as in `rclone listremotes` (without the colon).
/// Reject anything that could be read as a flag or a local path.
pub fn check_remote(remote: &str) -> Result<String, String> {
    let r = remote.trim().trim_end_matches(':');
    if r.is_empty()
        || r.starts_with('-')
        || r.contains('/')
        || r.contains('\\')
        || !r.chars().all(|c| c.is_ascii_alphanumeric() || "._- ".contains(c))
    {
        return Err("rclone remote 이름이 올바르지 않아요 (예: gdrive)".into());
    }
    Ok(r.to_string())
}

/// Normalize a path inside a remote: "" is the remote root.
/// "~", "/" and leading/trailing slashes all mean root-relative.
/// v2 (Bufflo: lsjson "directory not found", download/download):
/// a pasted spec ("gdrive:download"), "~/download", "./download",
/// "download//sub", "download/./sub" and "download/../x" all fold to
/// the plain root-relative path, so the remote name or "." segments
/// never get joined twice into a folder that does not exist.
pub fn normalize_remote_path(path: &str) -> String {
    normalize_remote_path_for("", path)
}

/// As above, also stripping this remote's own "remote:" prefix.
pub fn normalize_remote_path_for(remote: &str, path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    let remote = remote.trim().trim_end_matches(':');
    if !remote.is_empty() {
        if let Some(rest) = p.strip_prefix(&format!("{remote}:")) {
            p = rest.to_string();
        }
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." | "~" => {}
            ".." => { parts.pop(); }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// rclone said the folder does not exist (lsjson exit 3). Retrying
/// the same listing cannot help; the UI shows where to go instead.
pub fn is_not_found_error(msg: &str) -> bool {
    let l = msg.to_lowercase();
    l.contains("directory not found")
        || l.contains("object not found")
        || l.contains("no such file or directory")
        || l.contains("not found")
}

/// `remote:path` spec for the rclone command line.
pub fn remote_spec(remote: &str, path: &str) -> String {
    let remote = remote.trim().trim_end_matches(':');
    format!("{}:{}", remote, normalize_remote_path_for(remote, path))
}

pub fn remote_join_path(dir: &str, name: &str) -> String {
    let d = normalize_remote_path(dir);
    let name = normalize_remote_path(name);
    if name.is_empty() { d } else if d.is_empty() { name } else { format!("{d}/{name}") }
}

pub fn remote_parent_path(path: &str) -> String {
    let p = normalize_remote_path(path);
    match p.rfind('/') {
        Some(i) => p[..i].to_string(),
        None => String::new(),
    }
}

/// Parse `rclone lsjson remote:path` output into listing rows.
pub fn parse_lsjson(text: &str) -> Result<Vec<RemoteEntry>, String> {
    let v: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("rclone 목록을 읽지 못했어요: {e}"))?;
    let arr = v.as_array().ok_or("rclone 목록 형식이 잘못됐어요")?;
    let mut out = Vec::new();
    for it in arr {
        let name = it.get("Name").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if name.is_empty() || name == "." || name == ".." { continue; }
        let is_dir = it.get("IsDir").and_then(|x| x.as_bool()).unwrap_or(false);
        let size_bytes = it.get("Size").and_then(|x| x.as_i64()).unwrap_or(0).max(0) as u64;
        let modified = it.get("ModTime").and_then(|x| x.as_str()).unwrap_or("")
            .replace('T', " ").chars().take(16).collect();
        out.push(RemoteEntry {
            size: if is_dir { String::new() } else { human_size(size_bytes) },
            size_bytes: if is_dir { 0 } else { size_bytes },
            name, is_dir, modified,
        });
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir)
        .then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

/// Parse `rclone size --json` -> (bytes, count).
pub fn parse_size_json(text: &str) -> Option<(u64, u64)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    Some((v.get("bytes")?.as_u64()?, v.get("count")?.as_u64()?))
}

fn parse_human_bytes(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', "");
    let (num, unit) = s.split_at(s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len()));
    let n: f64 = num.trim().parse().ok()?;
    let mult = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "kib" | "kb" | "k" => 1024.0,
        "mib" | "mb" | "m" => 1024.0_f64.powi(2),
        "gib" | "gb" | "g" => 1024.0_f64.powi(3),
        "tib" | "tb" | "t" => 1024.0_f64.powi(4),
        _ => return None,
    };
    Some((n * mult) as u64)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProgressLine {
    pub bytes_done: Option<u64>,
    pub bytes_total: Option<u64>,
    pub files_done: Option<u64>,
    pub files_total: Option<u64>,
    /// v15: "10 MiB/s" and "ETA 1m0s" from the byte stats line.
    pub speed_bps: Option<u64>,
    pub eta_secs: Option<u64>,
}

fn parse_eta(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    if s.is_empty() || s == "-" { return None; }
    let (mut total, mut num) = (0u64, String::new());
    for c in s.chars() {
        if c.is_ascii_digit() { num.push(c); continue; }
        let n: u64 = num.parse().ok()?;
        num.clear();
        total += n * match c { 'h' => 3600, 'm' => 60, 's' => 1, _ => return None };
    }
    if num.is_empty() { Some(total) } else { None }
}

/// Split a piped rclone output stream into complete lines.
/// v4 (Bufflo: "전송률 개수 전부 0"): the backend read stderr with
/// `read_until(b'\r')`, but when stderr is a pipe (not a terminal)
/// rclone ends its --stats lines with `\n` only, so the read blocked
/// until the process exited and no progress event ever arrived
/// during the transfer - percent and counts sat at 0 the whole time.
/// Split on BOTH terminators, incrementally, so each stats line is
/// delivered as soon as its newline lands.
#[derive(Default)]
pub struct ProgressSplitter {
    buf: Vec<u8>,
}

impl ProgressSplitter {
    pub fn new() -> Self { Self::default() }

    /// Feed one read chunk; returns every line completed by it.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut lines = Vec::new();
        let mut start = 0;
        for i in 0..self.buf.len() {
            if self.buf[i] == b'\n' || self.buf[i] == b'\r' {
                let line = String::from_utf8_lossy(&self.buf[start..i])
                    .trim().to_string();
                if !line.is_empty() { lines.push(line); }
                start = i + 1;
            }
        }
        self.buf.drain(..start);
        lines
    }

    /// Flush a final unterminated line at EOF, if any.
    pub fn finish(&mut self) -> Vec<String> {
        let line = String::from_utf8_lossy(&self.buf).trim().to_string();
        self.buf.clear();
        if line.is_empty() { Vec::new() } else { vec![line] }
    }
}

/// Parse one rclone --progress stats line, e.g.
/// "Transferred:   1.234 GiB / 5.678 GiB, 22%, 10 MiB/s, ETA 1m0s"
/// "Transferred:            12 / 360, 3%"
/// Also tolerates a log prefix ("2026/12/23 14:39:00 NOTICE: ...",
/// JSON-log msg), ANSI colour codes and thousands separators, all
/// of which made the old strip_prefix parser return None (= 0).
/// Returns None for other lines (per-file lines, errors, checks).
pub fn parse_progress_line(line: &str) -> Option<ProgressLine> {
    // Strip ANSI escape sequences.
    let mut clean = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() { break; }
            }
        } else {
            clean.push(c);
        }
    }
    let at = clean.find("Transferred:")?;
    let rest = clean[at + "Transferred:".len()..].trim();
    let (done_s, rest) = rest.split_once('/')?;
    let total_s = rest.split(',').next()?;
    let done_s = done_s.trim();
    // Byte line carries a unit; count line is bare integers
    // (possibly with thousands separators: "1,234 / 5,678" - but the
    // comma split above already cut the total at its separator, so
    // re-join a digit-comma-digit total from the raw rest).
    if done_s.chars().any(|c| c.is_ascii_alphabetic()) {
        // Segments after the total: "22%", "10 MiB/s", "ETA 1m0s".
        let mut speed_bps = None;
        let mut eta_secs = None;
        for seg in rest.split(',').skip(1) {
            let seg = seg.trim().trim_end_matches('"');
            if let Some(v) = seg.strip_suffix("/s") {
                speed_bps = parse_human_bytes(v.trim());
            } else if let Some(v) = seg.strip_prefix("ETA ") {
                eta_secs = parse_eta(v);
            }
        }
        Some(ProgressLine {
            bytes_done: parse_human_bytes(done_s),
            bytes_total: parse_human_bytes(total_s),
            speed_bps,
            eta_secs,
            ..Default::default()
        })
    } else {
        let total_full: String = rest.trim_start().chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',')
            .collect();
        Some(ProgressLine {
            files_done: done_s.replace(',', "").parse().ok(),
            files_total: total_full.replace(',', "").parse().ok(),
            ..Default::default()
        })
    }
}

// ---------- v5: compare panes, upload only what differs ----------
// Bufflo 2026-12-23: "비교하는 기능이랑 다른것만 올리는 기능".
// Compare the local pane folder with the remote pane folder,
// recursively, by relative path + size + modified time. Upload
// candidates are files only on the local side plus files whose
// size (or, same size, modified time beyond a 2 s window) differs.
// Files only on the remote side are reported, never deleted.

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CompareEntry {
    pub path: String,        // relative, "/" separated
    pub size_bytes: i64,     // -1 = unknown (some remotes, e.g. docs)
    pub modified_secs: i64,  // 0 = unknown
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CompareItem {
    pub path: String,
    pub local_size: i64,
    pub remote_size: i64,
    pub reason: String, // only-local | only-remote | size | modified
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompareResult {
    pub same_count: u64,
    pub same_bytes: u64,
    pub only_local: Vec<CompareItem>,
    pub only_remote: Vec<CompareItem>,
    pub different: Vec<CompareItem>,
    pub upload_count: u64,
    pub upload_bytes: u64,
    pub skipped: u64, // local symlinks / unreadable entries
}

/// Days from civil date (Howard Hinnant's algorithm), inverse of
/// the conversion in fmt_mtime.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Parse an rclone ModTime ("2026-12-23T11:00:00.000Z", optional
/// "+09:00" offset) to epoch seconds. None if unparseable.
pub fn parse_rfc3339_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 19 { return None; }
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) { return None; }
    let mut epoch = days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + sec;
    // Trailing zone: "Z" or "+HH:MM" / "-HH:MM" after the seconds
    // (and optional fractional part).
    let rest = &s[19..];
    if let Some(at) = rest.find(['+', '-']) {
        let zone = &rest[at..];
        if zone.len() >= 6 {
            let zh: i64 = zone[1..3].parse().ok()?;
            let zm: i64 = zone[4..6].parse().ok()?;
            let off = zh * 3600 + zm * 60;
            epoch += if zone.starts_with('+') { -off } else { off };
        }
    }
    Some(epoch)
}

/// Parse `rclone lsjson --recursive` output into file entries with
/// root-relative paths. Folders themselves are not compared (files
/// only), so an empty folder on one side is not a difference.
pub fn parse_lsjson_recursive(text: &str) -> Result<Vec<CompareEntry>, String> {
    let v: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("rclone 목록을 읽지 못했어요: {e}"))?;
    let arr = v.as_array().ok_or("rclone 목록 형식이 잘못됐어요")?;
    let mut out = Vec::new();
    for it in arr {
        if it.get("IsDir").and_then(|x| x.as_bool()).unwrap_or(false) { continue; }
        let path = it.get("Path").and_then(|x| x.as_str()).unwrap_or("")
            .replace('\\', "/");
        let path = path.trim_matches('/').to_string();
        if path.is_empty() { continue; }
        out.push(CompareEntry {
            size_bytes: it.get("Size").and_then(|x| x.as_i64()).unwrap_or(-1),
            modified_secs: it.get("ModTime").and_then(|x| x.as_str())
                .and_then(parse_rfc3339_secs).unwrap_or(0),
            path,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Every file under a local folder, recursively, with relative
/// paths. Hidden files are included (a compare is of the whole
/// folder); symlinks are skipped and counted, never followed into
/// a loop. Returns (entries, skipped).
pub fn local_recursive_entries(root: &str) -> Result<(Vec<CompareEntry>, u64), String> {
    let root = if root.trim().is_empty() || root.trim() == "~" {
        home_dir()
    } else {
        expand(root.trim())
    };
    let md = std::fs::metadata(&root)
        .map_err(|e| format!("{}: {e}", root.display()))?;
    if !md.is_dir() {
        return Err(format!("폴더가 아니에요: {}", root.display()));
    }
    let mut out = Vec::new();
    let mut skipped = 0u64;
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => { skipped += 1; continue; }
        };
        for e in rd.flatten() {
            let p = e.path();
            let ft = match e.file_type() {
                Ok(ft) => ft,
                Err(_) => { skipped += 1; continue; }
            };
            if ft.is_symlink() { skipped += 1; continue; }
            if ft.is_dir() { stack.push(p); continue; }
            if !ft.is_file() { skipped += 1; continue; }
            let rel = match p.strip_prefix(&root) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            match e.metadata() {
                Ok(m) => out.push(CompareEntry {
                    path: rel,
                    size_bytes: m.len() as i64,
                    modified_secs: m.modified().ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64).unwrap_or(0),
                }),
                Err(_) => skipped += 1,
            }
            if out.len() > 1_000_000 {
                return Err("파일이 너무 많아 비교를 멈췄어요 (100만 개 초과)".into());
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((out, skipped))
}

/// Pure compare: same relative path on both sides is "same" when
/// sizes match and modified times are within 2 s (or either time
/// is unknown). A remote size of -1 (unknown) counts as different
/// so the file is re-uploaded rather than silently trusted.
pub fn compare_entries(local: &[CompareEntry], remote: &[CompareEntry]) -> CompareResult {
    use std::collections::HashMap;
    let remote_map: HashMap<&str, &CompareEntry> =
        remote.iter().map(|e| (e.path.as_str(), e)).collect();
    let local_paths: std::collections::HashSet<&str> =
        local.iter().map(|e| e.path.as_str()).collect();
    let mut r = CompareResult::default();
    for l in local {
        match remote_map.get(l.path.as_str()) {
            None => r.only_local.push(CompareItem {
                path: l.path.clone(), local_size: l.size_bytes,
                remote_size: -1, reason: "only-local".into(),
            }),
            Some(rem) => {
                if rem.size_bytes < 0 || rem.size_bytes != l.size_bytes {
                    r.different.push(CompareItem {
                        path: l.path.clone(), local_size: l.size_bytes,
                        remote_size: rem.size_bytes, reason: "size".into(),
                    });
                } else if l.modified_secs > 0 && rem.modified_secs > 0
                    && (l.modified_secs - rem.modified_secs).abs() > 2 {
                    r.different.push(CompareItem {
                        path: l.path.clone(), local_size: l.size_bytes,
                        remote_size: rem.size_bytes, reason: "modified".into(),
                    });
                } else {
                    r.same_count += 1;
                    r.same_bytes += l.size_bytes.max(0) as u64;
                }
            }
        }
    }
    for rem in remote {
        if !local_paths.contains(rem.path.as_str()) {
            r.only_remote.push(CompareItem {
                path: rem.path.clone(), local_size: -1,
                remote_size: rem.size_bytes, reason: "only-remote".into(),
            });
        }
    }
    r.upload_count = (r.only_local.len() + r.different.len()) as u64;
    r.upload_bytes = r.only_local.iter().chain(r.different.iter())
        .map(|i| i.local_size.max(0) as u64).sum();
    r
}

/// A compare upload path must stay inside the local root: reject
/// absolute paths and ".." segments instead of folding them.
pub fn check_rel_path(p: &str) -> Result<String, String> {
    let p = p.trim().replace('\\', "/");
    if p.is_empty() || p.starts_with('/') {
        return Err(format!("경로가 올바르지 않아요: {p}"));
    }
    let mut parts = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => return Err(format!("경로가 올바르지 않아요: {p}")),
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        return Err(format!("경로가 올바르지 않아요: {p}"));
    }
    Ok(parts.join("/"))
}

// ---------- rename (OMA-Commander v14) ----------
/// A new file/folder name: one path segment only, never empty/dot/slash.
pub fn check_new_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." || n.contains('/') || n.contains('\\')
        || n.contains('\0') {
        return Err("이름이 올바르지 않아요 (슬래시 없이 이름만 넣어 주세요)".into());
    }
    Ok(n.to_string())
}

/// Rename a local file/folder in place. Refuses to overwrite.
pub fn rename_local(path: &str, new_name: &str) -> Result<String, String> {
    let name = check_new_name(new_name)?;
    let src = expand(path.trim());
    let parent = src.parent().ok_or("경로가 올바르지 않아요")?;
    if src.file_name().is_none() {
        return Err("경로가 올바르지 않아요".into());
    }
    let dst = parent.join(&name);
    if dst == src {
        return Ok(dst.to_string_lossy().into_owned());
    }
    if dst.exists() || dst.symlink_metadata().is_ok() {
        return Err(format!("이미 있어요: {}", dst.display()));
    }
    std::fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
    Ok(dst.to_string_lossy().into_owned())
}
