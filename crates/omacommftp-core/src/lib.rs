//! OMA Commander FTP core logic.
//! Pure helpers taken from BuffloExplorer v29 `src-tauri/src/ftp_ssh.rs`
//! (Bufflo instruction 2026-12-23: bring the SSH/FTP code made in
//! Explorer and package it separately). Function bodies are unchanged;
//! only visibility was widened so the Tauri layer and tests can use them.
//! Additions for the standalone two-pane app are marked "OMA Commander FTP v1".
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

// ---------- OMA Commander FTP v1 additions (two-pane standalone app) ----------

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

// ---- local pane (OMA Commander FTP v1; Explorer local pane was explorer-core) ----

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
