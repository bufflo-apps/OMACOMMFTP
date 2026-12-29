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

/// Join an upload destination with a selected item name without
/// duplicating the folder: dest "mnt-date" + selected "mnt-date"
/// is "mnt-date", not "mnt-date/mnt-date" (v23: the user was
/// already inside the remote folder of the same name, so compare/
/// upload nested everything one level too deep and compared
/// against the wrong tree). Only the first segment of `name` is
/// folded, and only when it equals dest's last segment.
pub fn remote_join_dedup(dir: &str, name: &str) -> String {
    // A pasted spec ("gdrive:mnt-date") folds to the plain path.
    let strip_spec = |p: &str| -> String {
        let p = normalize_remote_path(p);
        match p.split_once(':') {
            Some((_, rest)) if !rest.is_empty() => rest.to_string(),
            _ => p,
        }
    };
    let d = strip_spec(dir);
    let name = strip_spec(name);
    if d.is_empty() || name.is_empty() {
        return remote_join_path(&d, &name);
    }
    let last = d.rsplit('/').next().unwrap_or("");
    let (first, rest) = match name.split_once('/') {
        Some((f, r)) => (f, Some(r)),
        None => (name.as_str(), None),
    };
    if last == first {
        match rest {
            Some(r) if !r.is_empty() => format!("{d}/{r}"),
            _ => d,
        }
    } else {
        format!("{d}/{name}")
    }
}

/// True when the compare target folder already IS the single
/// selected local folder (remote "mnt-date" vs selected
/// "mnt-date"): local relative paths then carry no name prefix,
/// matching the remote listing taken inside that folder.
pub fn compare_strip_prefix(remote_path: &str, selected: &[String]) -> bool {
    if selected.len() != 1 {
        return false;
    }
    let rp = normalize_remote_path(remote_path);
    let sel = normalize_remote_path(&selected[0]);
    !sel.is_empty() && !sel.contains('/')
        && rp.rsplit('/').next() == Some(sel.as_str())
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
        "kib" | "kb" | "k" | "ki" => 1024.0,
        "mib" | "mb" | "m" | "mi" => 1024.0_f64.powi(2),
        "gib" | "gb" | "g" | "gi" => 1024.0_f64.powi(3),
        "tib" | "tb" | "t" | "ti" => 1024.0_f64.powi(4),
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
        total += n * match c { 'w' => 604800, 'd' => 86400, 'h' => 3600, 'm' => 60, 's' => 1, _ => return None };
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


/// v24: one file rclone is transferring right now, from a stats
/// block line: " * sub/file.db:  45% /3.052Gi, 9Mi/s, 1m".
/// A bulk folder copy is ONE rclone process with --transfers N
/// inside it, so without parsing these lines the transfer tab
/// showed a single aggregate row and no per-file speed (user:
/// "전송창이 4개로 나와야지 왜 1개로 나오고 속도도 안나오는데?").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveTransfer {
    pub name: String,
    pub percent: u32,
    pub size_bytes: u64,
    pub done_bytes: u64,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
}

pub fn parse_transferring_line(line: &str) -> Option<ActiveTransfer> {
    // Tolerate log prefixes ("2026/.. NOTICE:  * name: ...").
    let at = line.find("* ")?;
    let rest = line[at + 2..].trim();
    // Name may contain ':'; the stats tail is ": NN% /SIZE, ...".
    // Scan for the LAST ": " that is followed by digits + '%'.
    let bytes = rest.as_bytes();
    let mut split = None;
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b':' && bytes[i + 1] == b' ' {
            let tail = rest[i + 2..].trim_start();
            let pct_len = tail.chars().take_while(|c| c.is_ascii_digit()).count();
            if pct_len > 0 && tail[pct_len..].starts_with('%') {
                split = Some(i);
            }
        }
    }
    let i = split?;
    let name = rest[..i].trim().to_string();
    if name.is_empty() { return None; }
    let tail = rest[i + 2..].trim_start();
    let (pct_s, tail) = tail.split_once('%')?;
    let percent: u32 = pct_s.trim().parse().ok()?;
    let tail = tail.trim().strip_prefix('/')?.trim();
    let mut segs = tail.split(',');
    let size_bytes = parse_human_bytes(segs.next()?.trim())?;
    let mut speed_bps = 0;
    let mut eta_secs = None;
    for seg in segs {
        let seg = seg.trim().trim_end_matches('"');
        if let Some(v) = seg.strip_suffix("/s") {
            speed_bps = parse_human_bytes(v.trim()).unwrap_or(0);
        } else if seg == "-" {
            eta_secs = None;
        } else {
            eta_secs = parse_eta(seg);
        }
    }
    Some(ActiveTransfer {
        done_bytes: size_bytes * percent.min(100) as u64 / 100,
        name, percent, size_bytes, speed_bps, eta_secs,
    })
}


/// v24 diagnostics: "Checks: 123 / 387892, 0%" and "Errors: 3"
/// from a stats block, plus quota/retry classification so a
/// 3 KB/s crawl can be told apart: checking bottleneck vs
/// small files vs Drive quota (403/429 rateLimitExceeded).
pub fn parse_checks_line(line: &str) -> Option<(u64, u64)> {
    let at = line.find("Checks:")?;
    let rest = line[at + 7..].trim();
    let (a, b) = rest.split_once('/')?;
    let num = |x: &str| x.trim().trim_end_matches(',')
        .replace(',', "").parse::<u64>().ok();
    Some((num(a)?, num(b.split(',').next()?)?))
}
pub fn parse_errors_line(line: &str) -> Option<u64> {
    let at = line.find("Errors:")?;
    line[at + 7..].trim().split_whitespace().next()?
        .replace(',', "").parse().ok()
}
/// Some("quota"|"retry"|"error") for lines worth surfacing.
pub fn classify_rclone_message(line: &str) -> Option<&'static str> {
    let l = line.to_ascii_lowercase();
    if l.contains("% /") { return None; } // per-file stats line
    if l.contains("ratelimitexceeded") || l.contains("userratelimitexceeded")
        || l.contains("quota") || l.contains(" 403") || l.contains(" 429")
        || l.contains("too many requests") {
        Some("quota")
    } else if l.contains("retry") || l.contains("trying again") {
        Some("retry")
    } else if l.contains("error") || l.contains("failed") {
        Some("error")
    } else { None }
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
    /// v19: local empty folders with no remote counterpart; an
    /// upload creates them so empty folders are not silently lost.
    pub missing_empty_dirs: Vec<String>,
    /// v19: the remote folder itself did not exist yet, so every
    /// local file is only-local (uploading creates the folder).
    pub remote_missing: bool,
    /// v19: "size-time" (default) or "size".
    pub criterion: String,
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
/// root-relative paths. Folders themselves are not compared as files;
/// use parse_lsjson_recursive_and_dirs to also get folder paths
/// (empty-folder detection, v19).
pub fn parse_lsjson_recursive(text: &str) -> Result<Vec<CompareEntry>, String> {
    Ok(parse_lsjson_recursive_and_dirs(text)?.0)
}

/// v19: like parse_lsjson_recursive, plus the relative folder paths
/// (case-sensitive, Korean/spaces preserved by JSON parsing).
pub fn parse_lsjson_recursive_and_dirs(
    text: &str,
) -> Result<(Vec<CompareEntry>, Vec<String>), String> {
    let v: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("rclone 목록을 읽지 못했어요: {e}"))?;
    let arr = v.as_array().ok_or("rclone 목록 형식이 잘못됐어요")?;
    let mut out = Vec::new();
    let mut dirs = Vec::new();
    for it in arr {
        let is_dir = it.get("IsDir").and_then(|x| x.as_bool()).unwrap_or(false);
        let path = it.get("Path").and_then(|x| x.as_str())
            .or_else(|| it.get("Name").and_then(|x| x.as_str()))
            .unwrap_or("")
            .replace('\\', "/");
        let path = path.trim_matches('/').to_string();
        if path.is_empty() { continue; }
        if is_dir {
            dirs.push(path);
            continue;
        }
        out.push(CompareEntry {
            size_bytes: it.get("Size").and_then(|x| x.as_i64()).unwrap_or(-1),
            modified_secs: it.get("ModTime").and_then(|x| x.as_str())
                .and_then(parse_rfc3339_secs).unwrap_or(0),
            path,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    dirs.sort();
    dirs.dedup();
    Ok((out, dirs))
}

/// Every file under a local folder, recursively, with relative
/// paths. Hidden files are included (a compare is of the whole
/// folder); symlinks are skipped and counted, never followed into
/// a loop. Returns (entries, skipped).
pub fn local_recursive_entries(root: &str) -> Result<(Vec<CompareEntry>, u64), String> {
    let (entries, _dirs, skipped) = local_recursive_entries_and_dirs(root)?;
    Ok((entries, skipped))
}

/// v19: like local_recursive_entries, plus relative folder paths
/// (for empty-folder detection).
pub fn local_recursive_entries_and_dirs(
    root: &str,
) -> Result<(Vec<CompareEntry>, Vec<String>, u64), String> {
    local_compare_scope(root, &[])
}

/// v19 compare scope: when `selected` (names/relative paths inside
/// the local pane folder) is non-empty, compare only those items —
/// a selected file keeps its name, a selected folder keeps its
/// name as prefix for everything inside it — against the remote
/// pane folder. Empty selection = the whole local folder.
/// Returns (file entries, folder paths, skipped symlinks/unreadable).
pub fn local_compare_scope(
    root: &str,
    selected: &[String],
) -> Result<(Vec<CompareEntry>, Vec<String>, u64), String> {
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
    // (absolute dir to walk, relative prefix for its contents)
    let mut stack: Vec<(PathBuf, String)> = Vec::new();
    let mut out = Vec::new();
    let mut dirs: Vec<String> = Vec::new();
    let mut skipped = 0u64;
    if selected.is_empty() {
        stack.push((root.clone(), String::new()));
    } else {
        for name in selected {
            let rel = check_rel_path(name)?;
            let abs = root.join(&rel);
            let ft = match abs.symlink_metadata() {
                Ok(m) => m.file_type(),
                Err(_) => { skipped += 1; continue; }
            };
            if ft.is_symlink() { skipped += 1; continue; }
            if ft.is_dir() {
                dirs.push(rel.clone());
                stack.push((abs, rel));
            } else if ft.is_file() {
                match abs.metadata() {
                    Ok(m) => out.push(CompareEntry {
                        path: rel,
                        size_bytes: m.len() as i64,
                        modified_secs: m.modified().ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64).unwrap_or(0),
                    }),
                    Err(_) => skipped += 1,
                }
            } else {
                skipped += 1;
            }
        }
    }
    while let Some((dir, prefix)) = stack.pop() {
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
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if ft.is_dir() {
                dirs.push(rel.clone());
                stack.push((p, rel));
                continue;
            }
            if !ft.is_file() { skipped += 1; continue; }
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
    out.dedup_by(|a, b| a.path == b.path);
    dirs.sort();
    dirs.dedup();
    Ok((out, dirs, skipped))
}

/// Pure compare: same relative path on both sides is "same" when
/// sizes match and modified times are within 2 s (or either time
/// is unknown). A remote size of -1 (unknown) counts as different
/// so the file is re-uploaded rather than silently trusted.
/// Paths are case-sensitive (A.txt and a.txt are different files).
pub fn compare_entries(local: &[CompareEntry], remote: &[CompareEntry]) -> CompareResult {
    compare_entries_ex(local, remote, &[], &[], false, false)
}

/// v19 compare with options: `size_only` ignores modified times
/// (same size = same, for remotes that do not preserve mtimes);
/// local/remote dir lists find empty local folders missing on the
/// remote; `remote_missing` marks a not-yet-existing remote folder.
pub fn compare_entries_ex(
    local: &[CompareEntry],
    remote: &[CompareEntry],
    local_dirs: &[String],
    remote_dirs: &[String],
    size_only: bool,
    remote_missing: bool,
) -> CompareResult {
    use std::collections::HashMap;
    let remote_map: HashMap<&str, &CompareEntry> =
        remote.iter().map(|e| (e.path.as_str(), e)).collect();
    let local_paths: std::collections::HashSet<&str> =
        local.iter().map(|e| e.path.as_str()).collect();
    let mut r = CompareResult {
        criterion: if size_only { "size".into() } else { "size-time".into() },
        remote_missing,
        ..Default::default()
    };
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
                } else if !size_only && l.modified_secs > 0 && rem.modified_secs > 0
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
    // Empty local folders (no file anywhere under them) that the
    // remote does not have: uploading creates them (v19).
    let remote_dir_set: std::collections::HashSet<&str> =
        remote_dirs.iter().map(|d| d.as_str()).collect();
    // v20: ancestor set, O(files x depth). The v19 form scanned
    // every local file for every local folder (56k folders x 408k
    // files in the reported freeze = ~23 billion prefix checks).
    let mut dirs_with_files: std::collections::HashSet<&str> =
        std::collections::HashSet::new();
    for e in local {
        let mut p = e.path.as_str();
        while let Some(i) = p.rfind('/') {
            p = &p[..i];
            if !dirs_with_files.insert(p) { break; }
        }
    }
    for d in local_dirs {
        if !dirs_with_files.contains(d.as_str())
            && !remote_dir_set.contains(d.as_str()) {
            r.missing_empty_dirs.push(d.clone());
        }
    }
    r.upload_count = (r.only_local.len() + r.different.len()) as u64;
    r.upload_bytes = r.only_local.iter().chain(r.different.iter())
        .map(|i| i.local_size.max(0) as u64).sum();
    r
}

/// v19: rclone transfer flags for one item (pure, unit-tested).
/// `ignore_existing` adds --ignore-existing so anything already on
/// the destination is skipped, never overwritten; -v makes rclone
/// log each skipped file so the row can say 건너뜀 honestly.
/// Without resume, --ignore-times forces re-transfer.
pub fn rclone_transfer_flags(
    resume: bool,
    ignore_existing: bool,
) -> Vec<String> {
    rclone_transfer_flags_conc(resume, ignore_existing, 8)
}

/// v25: normal rclone folder transfers must honour the header
/// concurrency too. v24 hard-coded --transfers 8 inside every
/// item while the label said 동시 N개, so the row count/speed
/// never matched the setting the user picked.
pub fn rclone_transfer_flags_conc(
    resume: bool,
    ignore_existing: bool,
    concurrency: usize,
) -> Vec<String> {
    rclone_transfer_flags_conc_ex(resume, ignore_existing, concurrency, false)
}

/// v27: --transfers parallelises FILES, never one file. A single
/// huge file therefore ran as 1 stream while the header said
/// 동시 4개 (user: 3.2%, 1.1 MB/s, 3 days left). Downloads get
/// --multi-thread-streams = concurrency with a 64Mi cutoff (the
/// rclone default cutoff is 256Mi, streams default 4 regardless
/// of the app setting); uploads cannot split one file, so Drive
/// gets a 64M chunk (fewer round-trips) here too — v26 only did
/// that for compare bulk uploads, normal uploads used the 8Mi
/// default. --order-by size,mixed,50 starts big files early
/// (mixed = begin after half the listing) so the tail is not one
/// huge file transferring alone while other slots sit idle.
pub fn rclone_transfer_flags_conc_ex(
    resume: bool,
    ignore_existing: bool,
    concurrency: usize,
    is_drive: bool,
) -> Vec<String> {
    let conc = clamp_concurrency(concurrency);
    let mut flags: Vec<String> = [
        "--stats", "500ms", "--stats-log-level", "NOTICE",
        "--stats-file-name-length", "100",
        "--buffer-size", "4Mi",
        "--retries", "3",
        "--low-level-retries", "10",
        // v36: a stalled check/connect must retry or error,
        // never sit at 확인 0개 forever (60GB Drive upload).
        "--contimeout", "30s", "--timeout", "120s",
    ]
    .iter().map(|s| s.to_string()).collect();
    flags.push("--transfers".into());
    flags.push(conc.to_string());
    flags.push("--checkers".into());
    flags.push((conc * 2).min(16).max(conc).to_string());
    flags.push("--multi-thread-streams".into());
    flags.push(conc.to_string());
    flags.push("--multi-thread-cutoff".into());
    flags.push("64Mi".into());
    flags.push("--order-by".into());
    flags.push("size,mixed,50".into());
    if is_drive {
        flags.push("--drive-chunk-size".into());
        flags.push("64M".into());
    }
    // v25: -v always so per-file "Copied (new)" lines reach the
    // log (user: 모든 전송 로그 다 나오게).
    flags.push("-v".into());
    if ignore_existing {
        flags.push("--ignore-existing".into());
    } else if !resume {
        flags.push("--ignore-times".into());
    }
    flags
}


/// v36: selected FILES (not folders) were already conflict-checked
/// in the UI and overwrite was confirmed, so rclone checking the
/// destination again only adds a Drive listing + a full local hash
/// of a huge file before byte 0 moves (확인 0개 · 0 B/s forever on a
/// 60GB upload). --no-check-dest starts transferring immediately.
/// Folders keep the check (resume/skip identical inside a tree),
/// and --ignore-existing needs the check to know what to skip.
pub fn rclone_flags_no_check_dest(
    mut flags: Vec<String>,
    all_files: bool,
    ignore_existing: bool,
) -> Vec<String> {
    if all_files && !ignore_existing
        && !flags.iter().any(|f| f == "--no-check-dest") {
        flags.push("--no-check-dest".into());
    }
    flags
}

/// v20 compare summary: the ONLY compare shape sent to the
/// frontend. v19 returned every only-local / only-remote /
/// different / empty-dir entry over Tauri IPC (371,176 + 106,419
/// + 56,424 entries in the reported freeze), then JS mapped and
/// reduced over all of them to render a modal that showed 100
/// rows. Counts, byte totals and small samples are enough.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct CompareSummary {
    pub same_count: u64,
    pub same_bytes: u64,
    pub only_local_count: u64,
    pub only_local_bytes: u64,
    pub only_remote_count: u64,
    pub only_remote_bytes: u64,
    pub different_count: u64,
    pub different_bytes: u64,
    /// only-local + different (the "없는 것 + 다른 것" button).
    pub upload_count: u64,
    pub upload_bytes: u64,
    pub missing_empty_dir_count: u64,
    pub skipped: u64,
    pub remote_missing: bool,
    pub criterion: String,
    pub only_local_sample: Vec<CompareItem>,
    pub only_remote_sample: Vec<CompareItem>,
    pub different_sample: Vec<CompareItem>,
    pub missing_empty_dirs_sample: Vec<String>,
}

pub const COMPARE_SAMPLE_MAX: usize = 50;
pub const COMPARE_EMPTY_DIR_SAMPLE_MAX: usize = 20;

/// Classify without keeping the full lists: counts/bytes for
/// every category, first COMPARE_SAMPLE_MAX items as samples.
pub fn compare_summary(
    local: &[CompareEntry],
    remote: &[CompareEntry],
    local_dirs: &[String],
    remote_dirs: &[String],
    size_only: bool,
    remote_missing: bool,
) -> CompareSummary {
    use std::collections::{HashMap, HashSet};
    let remote_map: HashMap<&str, &CompareEntry> =
        remote.iter().map(|e| (e.path.as_str(), e)).collect();
    let local_paths: HashSet<&str> =
        local.iter().map(|e| e.path.as_str()).collect();
    let mut r = CompareSummary {
        criterion: if size_only { "size".into() } else { "size-time".into() },
        remote_missing,
        ..Default::default()
    };
    for l in local {
        match remote_map.get(l.path.as_str()) {
            None => {
                r.only_local_count += 1;
                r.only_local_bytes += l.size_bytes.max(0) as u64;
                if r.only_local_sample.len() < COMPARE_SAMPLE_MAX {
                    r.only_local_sample.push(CompareItem {
                        path: l.path.clone(), local_size: l.size_bytes,
                        remote_size: -1, reason: "only-local".into(),
                    });
                }
            }
            Some(rem) => {
                let reason = if rem.size_bytes < 0
                    || rem.size_bytes != l.size_bytes {
                    Some("size")
                } else if !size_only && l.modified_secs > 0
                    && rem.modified_secs > 0
                    && (l.modified_secs - rem.modified_secs).abs() > 2 {
                    Some("modified")
                } else { None };
                match reason {
                    Some(reason) => {
                        r.different_count += 1;
                        r.different_bytes += l.size_bytes.max(0) as u64;
                        if r.different_sample.len() < COMPARE_SAMPLE_MAX {
                            r.different_sample.push(CompareItem {
                                path: l.path.clone(),
                                local_size: l.size_bytes,
                                remote_size: rem.size_bytes,
                                reason: reason.into(),
                            });
                        }
                    }
                    None => {
                        r.same_count += 1;
                        r.same_bytes += l.size_bytes.max(0) as u64;
                    }
                }
            }
        }
    }
    for rem in remote {
        if !local_paths.contains(rem.path.as_str()) {
            r.only_remote_count += 1;
            r.only_remote_bytes += rem.size_bytes.max(0) as u64;
            if r.only_remote_sample.len() < COMPARE_SAMPLE_MAX {
                r.only_remote_sample.push(CompareItem {
                    path: rem.path.clone(), local_size: -1,
                    remote_size: rem.size_bytes,
                    reason: "only-remote".into(),
                });
            }
        }
    }
    let remote_dir_set: HashSet<&str> =
        remote_dirs.iter().map(|d| d.as_str()).collect();
    let mut dirs_with_files: HashSet<&str> = HashSet::new();
    for e in local {
        let mut p = e.path.as_str();
        while let Some(i) = p.rfind('/') {
            p = &p[..i];
            if !dirs_with_files.insert(p) { break; }
        }
    }
    for d in local_dirs {
        if !dirs_with_files.contains(d.as_str())
            && !remote_dir_set.contains(d.as_str()) {
            r.missing_empty_dir_count += 1;
            if r.missing_empty_dirs_sample.len()
                < COMPARE_EMPTY_DIR_SAMPLE_MAX {
                r.missing_empty_dirs_sample.push(d.clone());
            }
        }
    }
    r.upload_count = r.only_local_count + r.different_count;
    r.upload_bytes = r.only_local_bytes + r.different_bytes;
    r
}

/// v32: the ONLY rclone command a compare (compare-only and
/// compare-before-upload alike) ever runs against the remote:
/// `lsjson --recursive`, a metadata listing (name/size/modtime).
/// It never downloads file contents and never uploads, moves,
/// syncs or deletes anything — transfer verbs (copy/sync/move/
/// copyto/moveto/delete) and content flags (--download, --hash)
/// must never appear here. Unit-tested so a future edit cannot
/// quietly turn "비교만 하기" into a transfer. The count the UI
/// shows while this runs is listing entries seen so far
/// (subfolders included), not files received.
pub fn compare_lsjson_args(spec: &str, no_mimetype: bool) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "lsjson".into(), "--recursive".into(),
    ];
    if no_mimetype {
        // MimeType can cost an extra request per object on some
        // backends; compare never uses it.
        args.push("--no-mimetype".into());
    }
    args.push(spec.to_string());
    args
}

/// v20/v22 bulk compare-upload flags (pure, unit-tested). One rclone
/// copy per selected root does the whole tree: --transfers is the
/// app concurrency, --checkers 16 for the huge listing, and
/// --create-empty-src-dirs makes rclone itself create missing
/// empty folders (v19 ran one `rclone mkdir` per folder: 56,424
/// sequential processes). "missing" = --ignore-existing, never
/// overwrite, and deliberately NO -v: logging every skipped file
/// (37k same files) would flood the log/UI. "different" = plain
/// copy (rclone skips identical by size/time), --size-only when
/// that was the compare criterion, --ignore-times only when the
/// resume toggle is off. Hidden files are included (no filter);
/// symlinks keep rclone's default (skipped, no --links).
/// v22 compare-upload speed limit. The modal stores MB/s
/// (default 1.5, 0 = unlimited); rclone takes --bwlimit 1.5M.
/// Sanitize here too so a hand-edited settings file or a bad
/// IPC value can never produce a nonsense flag: non-finite or
/// <= 0 means unlimited, positive values clamp to 0.1..=1000.
pub fn sanitize_bwlimit_mbps(mbps: f64) -> f64 {
    if !mbps.is_finite() || mbps <= 0.0 {
        0.0
    } else {
        (mbps.clamp(0.1, 1000.0) * 100.0).round() / 100.0
    }
}

/// "1.5M" / "2M" / "0.1M"; None when unlimited (0).
pub fn format_bwlimit_mbps(mbps: f64) -> Option<String> {
    let v = sanitize_bwlimit_mbps(mbps);
    if v <= 0.0 {
        return None;
    }
    let mut s = format!("{v:.2}");
    while s.contains('.') && s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    Some(format!("{s}M"))
}

pub fn rclone_bulk_copy_flags(
    mode: &str,
    criterion: &str,
    resume: bool,
    concurrency: usize,
    total_count: u64,
    bwlimit_mbps: f64,
) -> Vec<String> {
    rclone_bulk_copy_flags_ex(mode, criterion, resume, concurrency,
        total_count, bwlimit_mbps, false)
}

/// `is_drive`: Google Drive remotes get a 64M upload chunk
/// (fewer API round-trips on large files; small files are bound
/// by per-file API calls, which is why hundreds of thousands of
/// tiny files crawl at tens of KB/s regardless of bandwidth).
#[allow(clippy::too_many_arguments)]
pub fn rclone_bulk_copy_flags_ex(
    mode: &str,
    criterion: &str,
    resume: bool,
    concurrency: usize,
    total_count: u64,
    bwlimit_mbps: f64,
    is_drive: bool,
) -> Vec<String> {
    // v21: adaptive memory caps for huge sets (see bulk_caps).
    let caps = bulk_caps(concurrency, total_count);
    let mut flags: Vec<String> = [
        "--stats", "500ms", "--stats-log-level", "NOTICE",
        "--stats-file-name-length", "100",
        "--retries", "3",
        "--low-level-retries", "10", "--contimeout", "30s",
        "--timeout", "120s", "--create-empty-src-dirs", "-v",
    ]
    .iter().map(|s| s.to_string()).collect();
    flags.push("--checkers".into());
    flags.push(caps.checkers.to_string());
    flags.push("--transfers".into());
    flags.push(caps.transfers.to_string());
    if let Some(buf) = caps.buffer_size {
        flags.push("--buffer-size".into());
        flags.push(buf.to_string());
    }
    // v27: one huge file inside the tree still gets parallel
    // download streams; big files start early (size,mixed) so
    // slots do not idle behind one giant tail file.
    flags.push("--multi-thread-streams".into());
    flags.push(caps.transfers.to_string());
    flags.push("--multi-thread-cutoff".into());
    flags.push("64Mi".into());
    flags.push("--order-by".into());
    flags.push("size,mixed,50".into());
    // v22: compare-upload speed limit (modal, default
    // 1.5 MB/s, 0 = unlimited). Compare uploads only; normal
    // rclone upload/download flags are built elsewhere.
    if let Some(limit) = format_bwlimit_mbps(bwlimit_mbps) {
        flags.push("--bwlimit".into());
        flags.push(limit);
    }
    if is_drive {
        flags.push("--drive-chunk-size".into());
        flags.push("64M".into());
    }
    if mode == "missing" {
        flags.push("--ignore-existing".into());
    } else {
        if criterion == "size" {
            flags.push("--size-only".into());
        }
        if !resume {
            flags.push("--ignore-times".into());
        }
    }
    flags
}

/// v19: does this rclone output line say a file was skipped
/// because it already exists (--ignore-existing)?
pub fn is_rclone_skipped_line(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    l.contains("skipped copy as --ignore-existing")
        || l.contains("skipped move as --ignore-existing")
        || (l.contains("skipped") && l.contains("ignore-existing"))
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

// ---------- v21: streaming compare (memory) ----------
// v20 still held EVERYTHING at once for a huge compare: the full
// recursive lsjson text (~110 B/entry), a serde_json::Value tree
// over it (several hundred B/entry), local + remote entry Vecs
// with cloned path Strings, then HashMap/HashSet indexes over
// both. At the reported scale (~570k entries) that is several
// hundred MB in this process alone, on top of rclone's own
// listing memory — enough to OOM / take the PC down. v21 never
// holds the text, the Value tree, or the local list: lsjson is
// parsed object-by-object off the pipe, remote files live in one
// sorted Vec<(Box<str>, size, mtime, matched)> (~40 B + path
// bytes per entry), local files are classified as the walk finds
// them, and only counts/bytes + capped samples survive.

/// Hard caps so a pathological tree errors with advice instead of
/// eating RAM until the OOM killer decides. The remote index is
/// the only per-file structure kept, so it gets the tighter cap.
pub const COMPARE_REMOTE_MAX: u64 = 2_000_000;
pub const COMPARE_LOCAL_MAX: u64 = 5_000_000;

/// One entry decoded from the lsjson stream.
#[derive(Clone, Debug, PartialEq)]
pub struct LsjsonEntry {
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: i64,
    pub modified_secs: i64,
}

/// Incremental parser for `rclone lsjson --recursive` output: a
/// JSON array of flat objects. Feed arbitrary byte chunks (chunk
/// boundaries may split UTF-8, escapes, anything); each completed
/// top-level object is decoded and returned. Only the current
/// object's bytes are buffered — never the whole listing. Any
/// malformed input is an error, never a load-everything fallback.
#[derive(Default)]
pub struct LsjsonStreamParser {
    cur: Vec<u8>,
    depth: i32,
    in_string: bool,
    escaped: bool,
    saw_array_start: bool,
    saw_array_end: bool,
}

impl LsjsonStreamParser {
    pub fn new() -> Self { Self::default() }

    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<LsjsonEntry>, String> {
        let mut out = Vec::new();
        for &b in chunk {
            if self.depth == 0 {
                match b {
                    b'[' if !self.saw_array_start => self.saw_array_start = true,
                    b']' if self.saw_array_start => self.saw_array_end = true,
                    b'{' if self.saw_array_start && !self.saw_array_end => {
                        self.depth = 1;
                        self.in_string = false;
                        self.escaped = false;
                        self.cur.clear();
                        self.cur.push(b);
                    }
                    b' ' | b'\t' | b'\n' | b'\r' | b',' => {}
                    _ => return Err("rclone 목록 형식이 잘못됐어요".into()),
                }
                continue;
            }
            self.cur.push(b);
            if self.in_string {
                if self.escaped {
                    self.escaped = false;
                } else if b == b'\\' {
                    self.escaped = true;
                } else if b == b'"' {
                    self.in_string = false;
                }
                continue;
            }
            match b {
                b'"' => self.in_string = true,
                b'{' | b'[' => self.depth += 1,
                b'}' | b']' => {
                    self.depth -= 1;
                    if self.depth == 0 {
                        out.push(decode_lsjson_object(&self.cur)?);
                        self.cur.clear();
                    } else if self.depth < 0 {
                        return Err("rclone 목록 형식이 잘못됐어요".into());
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// Call at EOF: a truncated listing is an error, not a
    /// silently-shorter compare.
    pub fn finish(&self) -> Result<(), String> {
        if self.depth != 0 || self.in_string {
            return Err("rclone 목록이 중간에 끊겼어요".into());
        }
        if !self.saw_array_start {
            return Err("rclone 목록 형식이 잘못됐어요".into());
        }
        Ok(())
    }
}

fn decode_lsjson_object(bytes: &[u8]) -> Result<LsjsonEntry, String> {
    let v: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("rclone 목록을 읽지 못했어요: {e}"))?;
    let is_dir = v.get("IsDir").and_then(|x| x.as_bool()).unwrap_or(false);
    let path = v.get("Path").and_then(|x| x.as_str())
        .or_else(|| v.get("Name").and_then(|x| x.as_str()))
        .unwrap_or("")
        .replace('\\', "/");
    Ok(LsjsonEntry {
        path: path.trim_matches('/').to_string(),
        is_dir,
        size_bytes: v.get("Size").and_then(|x| x.as_i64()).unwrap_or(-1),
        modified_secs: v.get("ModTime").and_then(|x| x.as_str())
            .and_then(parse_rfc3339_secs).unwrap_or(0),
    })
}

/// Streaming classifier. Feed remote entries first, call
/// `finish_remote`, then feed local dirs/files in walk order
/// (a folder before anything inside it — the walk guarantees
/// this, and empty-folder detection relies on it), then
/// `finish`. Memory: remote files one sorted Vec, remote dirs
/// one sorted Vec, local empty-folder candidates one HashSet of
/// dirs only; local files are never stored.
pub struct StreamingCompare {
    size_only: bool,
    // (path, size, mtime, matched-by-a-local-file)
    remote_files: Vec<(Box<str>, i64, i64, bool)>,
    remote_dirs: Vec<Box<str>>,
    remote_ready: bool,
    pub remote_count: u64,
    pub local_count: u64,
    empty_candidates: std::collections::HashSet<Box<str>>,
    summary: CompareSummary,
}

impl StreamingCompare {
    pub fn new(size_only: bool) -> Self {
        StreamingCompare {
            size_only,
            remote_files: Vec::new(),
            remote_dirs: Vec::new(),
            remote_ready: false,
            remote_count: 0,
            local_count: 0,
            empty_candidates: std::collections::HashSet::new(),
            summary: CompareSummary {
                criterion: if size_only { "size".into() }
                    else { "size-time".into() },
                ..Default::default()
            },
        }
    }

    pub fn add_remote(&mut self, e: LsjsonEntry) -> Result<(), String> {
        if e.path.is_empty() { return Ok(()); }
        self.remote_count += 1;
        if self.remote_count > COMPARE_REMOTE_MAX {
            return Err(format!(
                "원격 파일이 너무 많아 비교를 멈췄어요 ({}개 초과). 하위 폴더를 나눠서 비교해 주세요.",
                COMPARE_REMOTE_MAX));
        }
        if e.is_dir {
            self.remote_dirs.push(e.path.into_boxed_str());
        } else {
            self.remote_files.push((
                e.path.into_boxed_str(), e.size_bytes, e.modified_secs, false));
        }
        Ok(())
    }

    /// Sort + dedup the remote index (stable sort keeps the first
    /// of duplicate paths, like the old Vec dedup did).
    pub fn finish_remote(&mut self) {
        self.remote_files.sort_by(|a, b| a.0.cmp(&b.0));
        self.remote_files.dedup_by(|a, b| a.0 == b.0);
        self.remote_dirs.sort();
        self.remote_dirs.dedup();
        self.remote_ready = true;
    }

    pub fn add_local_dir(&mut self, path: &str) {
        if !path.is_empty() {
            self.empty_candidates.insert(path.into());
        }
    }

    pub fn add_local_file(
        &mut self, path: &str, size_bytes: i64, modified_secs: i64,
    ) -> Result<(), String> {
        debug_assert!(self.remote_ready);
        self.local_count += 1;
        if self.local_count > COMPARE_LOCAL_MAX {
            return Err(format!(
                "내 폴더 파일이 너무 많아 비교를 멈췄어요 ({}개 초과). 하위 폴더를 나눠서 비교해 주세요.",
                COMPARE_LOCAL_MAX));
        }
        // Any ancestor folder now provably contains a file.
        let mut p = path;
        while let Some(i) = p.rfind('/') {
            p = &p[..i];
            self.empty_candidates.remove(p);
        }
        let r = &mut self.summary;
        match self.remote_files
            .binary_search_by(|e| e.0.as_ref().cmp(path)) {
            Err(_) => {
                r.only_local_count += 1;
                r.only_local_bytes += size_bytes.max(0) as u64;
                if r.only_local_sample.len() < COMPARE_SAMPLE_MAX {
                    r.only_local_sample.push(CompareItem {
                        path: path.to_string(), local_size: size_bytes,
                        remote_size: -1, reason: "only-local".into(),
                    });
                }
            }
            Ok(idx) => {
                let (_, rsize, rmtime, matched) = &mut self.remote_files[idx];
                *matched = true;
                let (rsize, rmtime) = (*rsize, *rmtime);
                let reason = if rsize < 0 || rsize != size_bytes {
                    Some("size")
                } else if !self.size_only && modified_secs > 0
                    && rmtime > 0 && (modified_secs - rmtime).abs() > 2 {
                    Some("modified")
                } else { None };
                match reason {
                    Some(reason) => {
                        r.different_count += 1;
                        r.different_bytes += size_bytes.max(0) as u64;
                        if r.different_sample.len() < COMPARE_SAMPLE_MAX {
                            r.different_sample.push(CompareItem {
                                path: path.to_string(),
                                local_size: size_bytes,
                                remote_size: rsize,
                                reason: reason.into(),
                            });
                        }
                    }
                    None => {
                        r.same_count += 1;
                        r.same_bytes += size_bytes.max(0) as u64;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn finish(mut self, skipped: u64, remote_missing: bool)
        -> CompareSummary
    {
        if !self.remote_ready { self.finish_remote(); }
        let r = &mut self.summary;
        for (path, size, _, matched) in &self.remote_files {
            if !matched {
                r.only_remote_count += 1;
                r.only_remote_bytes += (*size).max(0) as u64;
                if r.only_remote_sample.len() < COMPARE_SAMPLE_MAX {
                    r.only_remote_sample.push(CompareItem {
                        path: path.to_string(), local_size: -1,
                        remote_size: *size, reason: "only-remote".into(),
                    });
                }
            }
        }
        // Missing empty folders: local dirs with no file under
        // them and no remote counterpart.
        let mut sample: Vec<String> = Vec::new();
        for d in &self.empty_candidates {
            if self.remote_dirs
                .binary_search_by(|x| x.as_ref().cmp(d.as_ref())).is_err() {
                r.missing_empty_dir_count += 1;
                if sample.len() < COMPARE_EMPTY_DIR_SAMPLE_MAX {
                    sample.push(d.to_string());
                }
            }
        }
        sample.sort();
        r.missing_empty_dirs_sample = sample;
        r.upload_count = r.only_local_count + r.different_count;
        r.upload_bytes = r.only_local_bytes + r.different_bytes;
        r.skipped = skipped;
        r.remote_missing = remote_missing;
        self.summary
    }
}

/// Walk the local compare scope feeding `cmp` on the fly (dirs
/// before their contents). Returns skipped (symlinks/unreadable).
/// `cancelled` is polled regularly; `progress` gets the running
/// local file count. Overlapping selections (a folder plus an
/// item inside it, duplicates) are folded so nothing classifies
/// twice. Hidden files included; symlinks skipped + counted.
pub fn stream_local_compare(
    root: &str,
    selected: &[String],
    cmp: &mut StreamingCompare,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> Result<u64, String> {
    stream_local_compare_ex(root, selected, false, cmp, cancelled, progress)
}

/// `strip_selected_prefix`: the remote folder already is the
/// single selected folder, so its contents classify without the
/// folder-name prefix (see compare_strip_prefix).
pub fn stream_local_compare_ex(
    root: &str,
    selected: &[String],
    strip_selected_prefix: bool,
    cmp: &mut StreamingCompare,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> Result<u64, String> {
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
    let mut stack: Vec<(PathBuf, String)> = Vec::new();
    let mut skipped = 0u64;
    if selected.is_empty() {
        stack.push((root.clone(), String::new()));
    } else {
        // Fold overlaps: sort, drop duplicates and anything under
        // an already-kept selected folder.
        let mut rels: Vec<String> = Vec::new();
        for name in selected {
            rels.push(check_rel_path(name)?);
        }
        rels.sort();
        rels.dedup();
        let mut kept_dirs: Vec<String> = Vec::new();
        for rel in rels {
            if kept_dirs.iter().any(|d| {
                rel.len() > d.len() && rel.starts_with(d.as_str())
                    && rel.as_bytes()[d.len()] == b'/'
            }) {
                continue;
            }
            let abs = root.join(&rel);
            let ft = match abs.symlink_metadata() {
                Ok(m) => m.file_type(),
                Err(_) => { skipped += 1; continue; }
            };
            if ft.is_symlink() { skipped += 1; continue; }
            if ft.is_dir() {
                if strip_selected_prefix {
                    // Remote root of the compare IS this folder:
                    // contents classify prefix-free, and the
                    // folder itself is not a missing empty dir.
                    kept_dirs.push(rel.clone());
                    stack.push((abs, String::new()));
                } else {
                    cmp.add_local_dir(&rel);
                    kept_dirs.push(rel.clone());
                    stack.push((abs, rel));
                }
            } else if ft.is_file() {
                match abs.metadata() {
                    Ok(m) => cmp.add_local_file(&rel, m.len() as i64,
                        m.modified().ok()
                            .and_then(|t| t.duration_since(
                                std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64).unwrap_or(0))?,
                    Err(_) => skipped += 1,
                }
            } else {
                skipped += 1;
            }
        }
    }
    let mut since_check = 0u32;
    while let Some((dir, prefix)) = stack.pop() {
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => { skipped += 1; continue; }
        };
        for e in rd.flatten() {
            since_check += 1;
            if since_check >= 1024 {
                since_check = 0;
                if cancelled() {
                    return Err("비교를 취소했어요".into());
                }
                progress(cmp.local_count);
            }
            let ft = match e.file_type() {
                Ok(ft) => ft,
                Err(_) => { skipped += 1; continue; }
            };
            if ft.is_symlink() { skipped += 1; continue; }
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if ft.is_dir() {
                cmp.add_local_dir(&rel);
                stack.push((e.path(), rel));
                continue;
            }
            if !ft.is_file() { skipped += 1; continue; }
            match e.metadata() {
                Ok(m) => cmp.add_local_file(&rel, m.len() as i64,
                    m.modified().ok()
                        .and_then(|t| t.duration_since(
                            std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64).unwrap_or(0))?,
                Err(_) => skipped += 1,
            }
        }
    }
    progress(cmp.local_count);
    Ok(skipped)
}

/// v21 adaptive bulk caps. rclone's own memory grows with
/// --transfers/--checkers on huge trees (directory listing cache
/// + per-transfer buffers; default --buffer-size is 16MiB PER
/// transfer, so 16 transfers can pin ~256MiB of buffers alone).
/// For huge compare uploads cap transfers/checkers and shrink
/// the buffer; small sets keep the user's concurrency untouched.
/// No GOMEMLIMIT: a soft Go heap limit under a huge live listing
/// just GC-thrashes; fewer workers is the honest lever.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BulkCaps {
    pub transfers: usize,
    pub checkers: usize,
    pub buffer_size: Option<&'static str>,
    pub capped: bool,
}

pub fn bulk_caps(user_concurrency: usize, total_count: u64) -> BulkCaps {
    let user = clamp_concurrency(user_concurrency);
    // v22: checkers never exceed the chosen transfers, so the
    // compare modal's default of 1 transfer also means 1
    // checker (lowest listing memory); the size caps below are
    // still upper bounds when the user picks 8 on a huge set.
    if total_count > 50_000 {
        // v23: 4/4/1Mi starved huge small-file sets (62 KB/s on
        // 387,892 files: per-file API calls, checkers were the
        // bottleneck). 8 transfers x 4Mi buffer = 32MiB of
        // buffers, still far under the v20 blow-up; checkers run
        // ahead of transfers so checking never waits on uploads.
        // A user who picked 1 (safe preset) still gets 1/1.
        let transfers = user.min(8);
        let checkers = if user <= 1 { 1 } else { 8 };
        BulkCaps { transfers, checkers,
            buffer_size: Some("4Mi"), capped: true }
    } else if total_count > 10_000 {
        let transfers = user.min(8);
        BulkCaps { transfers, checkers: transfers.min(8),
            buffer_size: Some("4Mi"), capped: true }
    } else {
        BulkCaps { transfers: user, checkers: user.min(16),
            buffer_size: None, capped: false }
    }
}

/// v27: split the user's total concurrency across the item
/// threads actually running. v26 ran `concurrency` item threads
/// EACH with --transfers concurrency (up to 16x16), while one
/// selected folder was one item whose header count said 1.
/// Now: 1 item -> --transfers N inside it; N items -> 1 each;
/// 2 items at 동시 4 -> 2 each. Checkers stay >= transfers and
/// multi-thread streams follow the per-item share.
pub fn rclone_flags_for_share(flags: &[String], share: usize) -> Vec<String> {
    let share = clamp_concurrency(share);
    let mut out: Vec<String> = Vec::with_capacity(flags.len());
    let mut i = 0;
    while i < flags.len() {
        let f = &flags[i];
        if matches!(f.as_str(), "--transfers" | "--multi-thread-streams")
            && i + 1 < flags.len() {
            out.push(f.clone());
            out.push(share.to_string());
            i += 2;
        } else if f == "--checkers" && i + 1 < flags.len() {
            let cur: usize = flags[i + 1].parse().unwrap_or(share);
            out.push(f.clone());
            out.push(cur.max(share).min(16).max(share).to_string());
            i += 2;
        } else {
            out.push(f.clone());
            i += 1;
        }
    }
    out
}

/// Exact rclone argv for the log (v27: user could not tell what
/// was actually applied). Paths with spaces are quoted; no
/// secrets live in argv (remote credentials stay in rclone
/// config, passwords never reach this command).
pub fn format_rclone_args(args: &[String]) -> String {
    args.iter().map(|a| {
        if a.is_empty() || a.chars().any(|c| c.is_whitespace() || c == '"') {
            format!("\"{}\"", a.replace('"', "\\\""))
        } else { a.clone() }
    }).collect::<Vec<_>>().join(" ")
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

/// v25: per-file completion line from rclone -v:
/// "2026/12/25 21:15:00 INFO  : sub/file.db: Copied (new)"
/// Returns the file name. Real rclone 1.76 verified locally;
/// --ignore-existing emits NO per-file skipped line (only
/// Checks counts + "There was nothing to transfer").
pub fn parse_copied_line(line: &str) -> Option<String> {
    let at = line.find(": Copied (")?;
    let head = &line[..at];
    // Strip "DATE TIME INFO  : " prefix when present.
    let name = match head.rfind(" : ") {
        Some(i) => head[i + 3..].trim(),
        None => head.trim(),
    };
    if name.is_empty() { None } else { Some(name.to_string()) }
}

// ---------- v33: SSH config / sync plan / chmod ----------
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct SshConfigHost {
    pub alias: String,
    pub host_name: String,
    pub user: String,
    pub port: u16,
    pub identity_file: String,
    pub proxy_jump: String,
}

/// Parse concrete Host blocks from ~/.ssh/config. Wildcard and
/// negated patterns are skipped; first value wins (ssh semantics
/// for most options). Include directives are intentionally not
/// followed here—the UI labels this as the main config file.
pub fn parse_ssh_config(text: &str) -> Vec<SshConfigHost> {
    let mut out: Vec<SshConfigHost> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() { continue; }
        let mut split = line.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let key = split.next().unwrap_or("").trim().to_ascii_lowercase();
        let value = split.next().unwrap_or("").trim().trim_start_matches('=').trim();
        if key == "host" {
            current.clear();
            for alias in value.split_whitespace() {
                if alias.contains('*') || alias.contains('?') || alias.starts_with('!') { continue; }
                if let Some(i) = out.iter().position(|h| h.alias == alias) {
                    current.push(i);
                } else {
                    out.push(SshConfigHost { alias: alias.into(), port: 22, ..Default::default() });
                    current.push(out.len() - 1);
                }
            }
            continue;
        }
        if key == "match" { current.clear(); continue; }
        for &i in &current {
            let h = &mut out[i];
            match key.as_str() {
                "hostname" if h.host_name.is_empty() => h.host_name = value.into(),
                "user" if h.user.is_empty() => h.user = value.into(),
                "port" if h.port == 22 => h.port = value.parse().unwrap_or(22),
                "identityfile" if h.identity_file.is_empty() => h.identity_file = value.into(),
                "proxyjump" if h.proxy_jump.is_empty() => h.proxy_jump = value.into(),
                _ => {}
            }
        }
    }
    for h in &mut out {
        if h.host_name.is_empty() { h.host_name = h.alias.clone(); }
    }
    out
}

pub fn check_identity_file(path: &str) -> Result<String, String> {
    let p = path.trim();
    if p.is_empty() { return Ok(String::new()); }
    if p.starts_with('-') || p.contains('\n') || p.contains('\0') {
        return Err("SSH 키 파일 경로가 잘못됐어요".into());
    }
    Ok(p.into())
}

pub fn check_jump_host(jump: &str) -> Result<String, String> {
    let j = jump.trim();
    if j.is_empty() { return Ok(String::new()); }
    // [user@]host[:port], comma-separated hops. No shell/option syntax.
    if j.starts_with('-') || j.chars().any(|c| c.is_whitespace() || ";|&$`\\\"'()<>".contains(c)) {
        return Err("점프 호스트 형식이 잘못됐어요 (예: user@bastion:22)".into());
    }
    for hop in j.split(',') {
        let hostport = hop.rsplit('@').next().unwrap_or("");
        let host = hostport.split(':').next().unwrap_or("");
        check_host(host)?;
        if let Some(user) = hop.split('@').next().filter(|_| hop.contains('@')) {
            check_user(user)?;
        }
        if let Some(port) = hostport.split(':').nth(1) {
            if port.parse::<u16>().is_err() { return Err("점프 호스트 포트가 잘못됐어요".into()); }
        }
    }
    Ok(j.into())
}

pub fn check_chmod_mode(mode: &str) -> Result<String, String> {
    let m = mode.trim();
    if (3..=4).contains(&m.len()) && m.chars().all(|c| ('0'..='7').contains(&c)) {
        Ok(m.into())
    } else {
        Err("권한은 644, 755, 4755 같은 8진수 3~4자리로 입력하세요".into())
    }
}

fn glob_match(pattern: &str, text: &str) -> bool {
    // Iterative wildcard match for * and ? (no character classes).
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1; ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi); mark = ti; pi += 1;
        } else if let Some(s) = star {
            pi = s + 1; mark += 1; ti = mark;
        } else { return false; }
    }
    while pi < p.len() && p[pi] == '*' { pi += 1; }
    pi == p.len()
}

pub fn sync_excluded(path: &str, patterns: &[String]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    patterns.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).any(|p| {
        glob_match(p, path) || glob_match(p, name) || path.split('/').any(|part| glob_match(p, part))
    })
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct SyncPlan {
    pub upload: Vec<String>,
    pub download: Vec<String>,
    pub delete_remote: Vec<String>,
    pub delete_local: Vec<String>,
    pub conflicts: Vec<String>,
    pub same_count: u64,
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub delete_remote_bytes: u64,
    pub delete_local_bytes: u64,
    pub note: String,
}

/// Classify a sync plan. Direction: upload | download |
/// bidirectional. In bidirectional mode delete_extra is ignored
/// (an only-one-side file may be an addition, not a deletion)
/// and equal-mtime size differences become conflicts, never
/// silently overwritten.
pub fn sync_plan(local: &[CompareEntry], remote: &[CompareEntry], direction: &str,
                 delete_extra: bool, excludes: &[String]) -> SyncPlan {
    use std::collections::HashMap;
    let remote_map: HashMap<&str, &CompareEntry> = remote.iter()
        .filter(|e| !sync_excluded(&e.path, excludes))
        .map(|e| (e.path.as_str(), e)).collect();
    let local_map: HashMap<&str, &CompareEntry> = local.iter()
        .filter(|e| !sync_excluded(&e.path, excludes))
        .map(|e| (e.path.as_str(), e)).collect();
    let mut plan = SyncPlan::default();
    if direction == "bidirectional" && delete_extra {
        plan.note = "양방향에서는 삭제 동기화를 하지 않아요. 한쪽에만 있는 파일은 새로 생긴 파일로 보고 복사해요.".into();
    }
    for (path, l) in &local_map {
        match remote_map.get(path) {
            None => match direction {
                "download" if delete_extra => {
                    plan.delete_local.push((*path).into());
                    plan.delete_local_bytes += l.size_bytes.max(0) as u64;
                }
                "download" => {}
                _ => {
                    plan.upload.push((*path).into());
                    plan.upload_bytes += l.size_bytes.max(0) as u64;
                }
            },
            Some(r) => {
                let same = l.size_bytes == r.size_bytes
                    && (l.modified_secs == 0 || r.modified_secs == 0
                        || (l.modified_secs - r.modified_secs).abs() <= 2);
                if same { plan.same_count += 1; continue; }
                let local_newer = l.modified_secs > r.modified_secs + 2;
                let remote_newer = r.modified_secs > l.modified_secs + 2;
                match direction {
                    "upload" => {
                        plan.upload.push((*path).into());
                        plan.upload_bytes += l.size_bytes.max(0) as u64;
                    }
                    "download" => {
                        plan.download.push((*path).into());
                        plan.download_bytes += r.size_bytes.max(0) as u64;
                    }
                    _ if local_newer => {
                        plan.upload.push((*path).into());
                        plan.upload_bytes += l.size_bytes.max(0) as u64;
                    }
                    _ if remote_newer => {
                        plan.download.push((*path).into());
                        plan.download_bytes += r.size_bytes.max(0) as u64;
                    }
                    _ => plan.conflicts.push((*path).into()),
                }
            }
        }
    }
    for (path, r) in &remote_map {
        if local_map.contains_key(path) { continue; }
        match direction {
            "upload" if delete_extra => {
                plan.delete_remote.push((*path).into());
                plan.delete_remote_bytes += r.size_bytes.max(0) as u64;
            }
            "upload" => {}
            _ => {
                plan.download.push((*path).into());
                plan.download_bytes += r.size_bytes.max(0) as u64;
            }
        }
    }
    for v in [&mut plan.upload, &mut plan.download, &mut plan.delete_remote,
              &mut plan.delete_local, &mut plan.conflicts] { v.sort(); }
    plan
}
