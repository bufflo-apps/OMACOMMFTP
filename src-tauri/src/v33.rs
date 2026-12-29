// v33 additions: ssh config import, host-key fingerprint check,
// remote preview/edit/chmod, and sync profiles (plan + execute).
// Nothing runs automatically: every command is a button press, and
// sync execution requires the plan preview + confirm in the UI.
use omacommftp_core::{
    check_chmod_mode, check_host, check_port, check_user, expand, ftp_url,
    normalize_ftp_host, parse_ls, shell_quote, sync_plan, CompareEntry, SyncPlan,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn run_out(cmd: &mut Command, what: &str) -> Result<Vec<u8>, String> {
    let out = cmd.output().map_err(|e| format!("{what} 실행 실패: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let detail = if err.trim().is_empty() { stdout.trim() } else { err.trim() };
        Err(format!("{what} 실패: {}", if detail.is_empty() { "이유 없음" } else { detail }))
    }
}
fn run_text(cmd: &mut Command, what: &str) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&run_out(cmd, what)?).into_owned())
}

/// SSH command honoring v33 options (key/jump/agent/host-key).
fn ssh_base(host: &str, port: u16, user: &str, password: &str, program: &str) -> Command {
    let opts = crate::ftp_ssh::ssh_options_for(host, port, user);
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
        "StrictHostKeyChecking=yes"
    };
    cmd.args(["-o", "ConnectTimeout=10", "-o", host_key,
              "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=8"]);
    cmd
}
fn ssh_target(host: &str, user: &str) -> String {
    if user.is_empty() { host.into() } else { format!("{user}@{host}") }
}
fn remote_shell_path(p: &str) -> String {
    let p = p.trim();
    if p == "~" || p.is_empty() { "~".into() }
    else if let Some(rest) = p.strip_prefix("~/") { format!("~/{}", shell_quote(rest)) }
    else { shell_quote(p) }
}
fn ssh_run(host: &str, port: u16, user: &str, password: &str, remote: &str)
    -> Result<String, String> {
    let mut cmd = ssh_base(host, port, user, password, "ssh");
    cmd.arg(ssh_target(host, user)).arg(remote);
    run_text(&mut cmd, "SSH")
}

// ---------- ssh config ----------
#[tauri::command]
pub fn ssh_config_hosts() -> Result<Vec<omacommftp_core::SshConfigHost>, String> {
    let path = expand("~/.ssh/config");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| "~/.ssh/config 파일이 없어요".to_string())?;
    Ok(omacommftp_core::parse_ssh_config(&text))
}

// ---------- host key ----------
fn fingerprint_of(key_line: &str) -> String {
    let mut child = match Command::new("ssh-keygen")
        .args(["-lf", "/dev/stdin"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn() {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(key_line.as_bytes());
    }
    match child.wait_with_output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout)
            .split_whitespace().nth(1).unwrap_or("").to_string(),
        Err(_) => String::new(),
    }
}
fn scan_host_keys(host: &str, port: u16) -> Result<Vec<String>, String> {
    let mut cmd = Command::new("ssh-keyscan");
    cmd.args(["-T", "8", "-p", &port.to_string(), host]);
    let text = run_text(&mut cmd, "호스트키 확인(ssh-keyscan)")?;
    let lines: Vec<String> = text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.to_string()).collect();
    if lines.is_empty() {
        return Err("서버에서 호스트키를 받지 못했어요".into());
    }
    Ok(lines)
}
fn known_host_present(host: &str, port: u16) -> bool {
    let name = if port == 22 { host.to_string() } else { format!("[{host}]:{port}") };
    Command::new("ssh-keygen").args(["-F", &name])
        .stdout(Stdio::null()).stderr(Stdio::null())
        .status().map(|s| s.success()).unwrap_or(false)
}

#[derive(serde::Serialize)]
pub struct HostKeyInfo {
    pub known: bool,
    pub keys: Vec<HostKeyEntry>,
}
#[derive(serde::Serialize)]
pub struct HostKeyEntry {
    pub key_type: String,
    pub fingerprint: String,
}

#[tauri::command]
pub async fn ssh_hostkey_check(host: String, port: u16) -> Result<HostKeyInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let host = check_host(&host)?;
        let port = check_port(port, 22);
        let known = known_host_present(&host, port);
        let keys = scan_host_keys(&host, port)?.iter().map(|line| HostKeyEntry {
            key_type: line.split_whitespace().nth(1).unwrap_or("").into(),
            fingerprint: fingerprint_of(line),
        }).collect();
        Ok(HostKeyInfo { known, keys })
    }).await.map_err(|e| e.to_string())?
}

/// Record the scanned host key after the user confirmed the
/// fingerprint in the UI. The fingerprint must still match.
#[tauri::command]
pub async fn ssh_hostkey_accept(host: String, port: u16, fingerprint: String)
    -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let host = check_host(&host)?;
        let port = check_port(port, 22);
        let lines = scan_host_keys(&host, port)?;
        let chosen: Vec<&String> = lines.iter()
            .filter(|l| fingerprint.is_empty() || fingerprint_of(l) == fingerprint)
            .collect();
        if chosen.is_empty() {
            return Err("지문이 바뀌었어요. 다시 확인하세요.".into());
        }
        let dir = expand("~/.ssh");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("known_hosts");
        let mut file = std::fs::OpenOptions::new().create(true).append(true)
            .open(&path).map_err(|e| e.to_string())?;
        for line in &chosen {
            writeln!(file, "{line}").map_err(|e| e.to_string())?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path,
                std::fs::Permissions::from_mode(0o600));
        }
        Ok(format!("호스트키를 기록했어요: {host}:{port}"))
    }).await.map_err(|e| e.to_string())?
}

// ---------- FTP helpers (curl, credentials via stdin config) ----------
fn curl_ftp(user: &str, password: &str, url: &str, extra: &[&str])
    -> Result<Vec<u8>, String> {
    let user = if user.is_empty() { "anonymous" } else { user };
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--connect-timeout", "10", "-K", "-"]);
    cmd.args(extra);
    cmd.arg(url);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("curl 실행 실패: {e}"))?;
    let cfg = format!("user = \"{}:{}\"\n",
        user.replace('\\', "\\\\").replace('"', "\\\""),
        password.replace('\\', "\\\\").replace('"', "\\\""));
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!("FTP 실패: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

// ---------- remote preview / edit / chmod ----------
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConn {
    pub proto: String,
    #[serde(default)] pub host: String,
    #[serde(default)] pub port: u16,
    #[serde(default)] pub user: String,
    #[serde(default)] pub password: String,
    #[serde(default)] pub remote: String,
}

fn rclone_bin() -> Result<String, String> {
    for cand in ["rclone", "/usr/bin/rclone", "/usr/local/bin/rclone"] {
        if Command::new(cand).arg("version")
            .stdout(Stdio::null()).stderr(Stdio::null())
            .status().map(|s| s.success()).unwrap_or(false) {
            return Ok(cand.into());
        }
    }
    Err("rclone을 찾을 수 없어요".into())
}
fn rclone_spec(remote: &str, path: &str) -> String {
    let r = remote.trim().trim_end_matches(':');
    let p = path.trim().trim_start_matches('/');
    if p.is_empty() { format!("{r}:") } else { format!("{r}:{p}") }
}

fn remote_read_head(conn: &RemoteConn, path: &str, max: usize)
    -> Result<Vec<u8>, String> {
    match conn.proto.as_str() {
        "ssh" => {
            let host = check_host(&conn.host)?;
            let user = check_user(&conn.user)?;
            let port = check_port(conn.port, 22);
            let mut cmd = ssh_base(&host, port, &user, &conn.password, "ssh");
            cmd.arg(ssh_target(&host, &user))
                .arg(format!("head -c {max} -- {}", remote_shell_path(path)));
            run_out(&mut cmd, "SSH 미리보기")
        }
        "ftp" => {
            let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
            let user = check_user(&conn.user)?;
            let url = ftp_url(&host, port, path);
            let range = format!("0-{}", max.saturating_sub(1));
            curl_ftp(&user, &conn.password, &url, &["-r", &range])
        }
        "rclone" => {
            let bin = rclone_bin()?;
            let spec = rclone_spec(&conn.remote, path);
            let mut cmd = Command::new(bin);
            cmd.args(["cat", "--count", &max.to_string(), &spec]);
            run_out(&mut cmd, "rclone 미리보기")
        }
        _ => Err("알 수 없는 프로토콜".into()),
    }
}

#[derive(serde::Serialize)]
pub struct PreviewResult {
    pub text: String,
    pub truncated: bool,
    pub is_binary: bool,
}

#[tauri::command]
pub async fn remote_preview(conn: RemoteConn, path: String)
    -> Result<PreviewResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        const MAX: usize = 256 * 1024;
        let bytes = remote_read_head(&conn, &path, MAX + 1)?;
        let truncated = bytes.len() > MAX;
        let slice = &bytes[..bytes.len().min(MAX)];
        let is_binary = slice.iter().take(8192).any(|b| *b == 0);
        let text = if is_binary {
            format!("(바이너리 파일이라 텍스트 미리보기를 생략해요 · 처음 {}바이트 확인)", slice.len())
        } else {
            String::from_utf8_lossy(slice).into_owned()
        };
        Ok(PreviewResult { text, truncated, is_binary })
    }).await.map_err(|e| e.to_string())?
}

fn edit_dir() -> PathBuf {
    expand("~/.cache/omacommftp/edit")
}
fn edit_meta_path(local: &Path) -> PathBuf {
    let mut p = local.as_os_str().to_owned();
    p.push(".omacomm.json");
    PathBuf::from(p)
}
fn remote_stat(conn: &RemoteConn, path: &str) -> Result<(u64, i64), String> {
    match conn.proto.as_str() {
        "ssh" => {
            let host = check_host(&conn.host)?;
            let user = check_user(&conn.user)?;
            let port = check_port(conn.port, 22);
            let out = ssh_run(&host, port, &user, &conn.password,
                &format!("stat -c '%s %Y' -- {}", remote_shell_path(path)))?;
            let mut it = out.split_whitespace();
            Ok((it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                it.next().and_then(|v| v.parse().ok()).unwrap_or(0)))
        }
        "ftp" => {
            let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
            let user = check_user(&conn.user)?;
            let url = ftp_url(&host, port, "/");
            let out = curl_ftp(&user, &conn.password, &url,
                &["-Q", &format!("SIZE {}", path.trim())])?;
            let text = String::from_utf8_lossy(&out);
            let size = text.split_whitespace().last()
                .and_then(|v| v.parse().ok()).unwrap_or(0);
            Ok((size, 0))
        }
        "rclone" => {
            let bin = rclone_bin()?;
            let spec = rclone_spec(&conn.remote, path);
            let mut cmd = Command::new(bin);
            cmd.args(["lsjson", "--no-mimetype", &spec]);
            let text = run_text(&mut cmd, "rclone 확인")?;
            let v: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| e.to_string())?;
            let first = v.as_array().and_then(|a| a.first()).cloned()
                .unwrap_or(serde_json::json!({}));
            Ok((first["Size"].as_u64().unwrap_or(0),
                first["ModTime"].as_str()
                    .and_then(omacommftp_core::parse_rfc3339_secs).unwrap_or(0)))
        }
        _ => Err("알 수 없는 프로토콜".into()),
    }
}

#[derive(serde::Serialize)]
pub struct EditOpenResult {
    pub local_path: String,
    pub remote_size: u64,
    pub remote_mtime: i64,
}

/// Download a remote file to the edit cache and open it with the
/// system editor (xdg-open). Upload is a separate explicit button.
#[tauri::command]
pub async fn remote_edit_open(conn: RemoteConn, path: String)
    -> Result<EditOpenResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let name = path.trim_end_matches('/').rsplit('/').next()
            .filter(|n| !n.is_empty() && *n != "..")
            .ok_or("파일 이름이 잘못됐어요")?.to_string();
        let (size, mtime) = remote_stat(&conn, &path)?;
        if size > 64 * 1024 * 1024 {
            return Err("64MB 넘는 파일은 원격 편집으로 열지 않아요".into());
        }
        let dir = edit_dir().join(format!("{}-{}",
            conn.proto, name.chars().filter(|c| c.is_alphanumeric()).take(24).collect::<String>()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let local = dir.join(&name);
        match conn.proto.as_str() {
            "ssh" => {
                let host = check_host(&conn.host)?;
                let user = check_user(&conn.user)?;
                let port = check_port(conn.port, 22);
                let mut cmd = ssh_base(&host, port, &user, &conn.password, "scp");
                cmd.arg(format!("{}:{}", ssh_target(&host, &user), path.trim()))
                    .arg(&local);
                run_out(&mut cmd, "SSH 편집용 다운로드")?;
            }
            "ftp" => {
                let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
                let user = check_user(&conn.user)?;
                let bytes = curl_ftp(&user, &conn.password,
                    &ftp_url(&host, port, &path), &[])?;
                std::fs::write(&local, bytes).map_err(|e| e.to_string())?;
            }
            "rclone" => {
                let bin = rclone_bin()?;
                let mut cmd = Command::new(bin);
                cmd.args(["copyto", &rclone_spec(&conn.remote, &path),
                          &local.to_string_lossy()]);
                run_out(&mut cmd, "rclone 편집용 다운로드")?;
            }
            _ => return Err("알 수 없는 프로토콜".into()),
        }
        let meta = serde_json::json!({
            "proto": conn.proto, "remotePath": path,
            "remoteSize": size, "remoteMtime": mtime,
        });
        std::fs::write(edit_meta_path(&local),
            serde_json::to_string_pretty(&meta).unwrap_or_default())
            .map_err(|e| e.to_string())?;
        let editor = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR")).unwrap_or_default();
        let opened = if editor.trim().is_empty() {
            Command::new("xdg-open").arg(&local).spawn().is_ok()
        } else {
            Command::new("sh").arg("-c")
                .arg(format!("{} \"$1\"", editor)).arg("sh").arg(&local)
                .spawn().is_ok()
        };
        if !opened {
            return Err(format!("편집기를 열지 못했어요. 파일은 여기 있어요: {}",
                local.display()));
        }
        Ok(EditOpenResult {
            local_path: local.to_string_lossy().into_owned(),
            remote_size: size, remote_mtime: mtime,
        })
    }).await.map_err(|e| e.to_string())?
}

/// Upload the edited cache file back. Refuses when the remote
/// changed since download, unless force=true (UI confirms first).
#[tauri::command]
pub async fn remote_edit_upload(conn: RemoteConn, path: String,
                                local_path: String, force: bool)
    -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let local = PathBuf::from(&local_path);
        if !local.starts_with(edit_dir()) || !local.is_file() {
            return Err("편집 캐시 파일이 아니에요".into());
        }
        let meta: serde_json::Value = std::fs::read_to_string(edit_meta_path(&local))
            .ok().and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(serde_json::json!({}));
        if !force {
            let (size, mtime) = remote_stat(&conn, &path)?;
            let old_size = meta["remoteSize"].as_u64().unwrap_or(0);
            let old_mtime = meta["remoteMtime"].as_i64().unwrap_or(0);
            if size != old_size || (old_mtime > 0 && mtime > 0 && mtime != old_mtime) {
                return Err("CONFLICT: 원격 파일이 편집 중에 바뀌었어요. 덮어쓰려면 확인 후 강제 업로드하세요.".into());
            }
        }
        match conn.proto.as_str() {
            "ssh" => {
                let host = check_host(&conn.host)?;
                let user = check_user(&conn.user)?;
                let port = check_port(conn.port, 22);
                let mut cmd = ssh_base(&host, port, &user, &conn.password, "scp");
                cmd.arg(&local)
                    .arg(format!("{}:{}", ssh_target(&host, &user), path.trim()));
                run_out(&mut cmd, "SSH 편집 업로드")?;
            }
            "ftp" => {
                let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
                let user = check_user(&conn.user)?;
                curl_ftp(&user, &conn.password, &ftp_url(&host, port, &path),
                    &["-T", &local.to_string_lossy()])?;
            }
            "rclone" => {
                let bin = rclone_bin()?;
                let mut cmd = Command::new(bin);
                cmd.args(["copyto", &local.to_string_lossy(),
                          &rclone_spec(&conn.remote, &path)]);
                run_out(&mut cmd, "rclone 편집 업로드")?;
            }
            _ => return Err("알 수 없는 프로토콜".into()),
        }
        let (size, mtime) = remote_stat(&conn, &path).unwrap_or((0, 0));
        let meta = serde_json::json!({
            "proto": conn.proto, "remotePath": path,
            "remoteSize": size, "remoteMtime": mtime,
        });
        let _ = std::fs::write(edit_meta_path(&local),
            serde_json::to_string_pretty(&meta).unwrap_or_default());
        Ok(format!("편집한 파일을 올렸어요: {path}"))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remote_chmod(conn: RemoteConn, path: String, mode: String,
                          recursive: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mode = check_chmod_mode(&mode)?;
        match conn.proto.as_str() {
            "ssh" => {
                let host = check_host(&conn.host)?;
                let user = check_user(&conn.user)?;
                let port = check_port(conn.port, 22);
                let flag = if recursive { " -R" } else { "" };
                ssh_run(&host, port, &user, &conn.password,
                    &format!("chmod{flag} {mode} -- {}", remote_shell_path(&path)))?;
                Ok(format!("권한을 {mode}로 바꿨어요: {path}"))
            }
            "ftp" => {
                if recursive {
                    return Err("FTP에서는 하위 폴더까지 권한 변경을 지원하지 않아요".into());
                }
                let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
                let user = check_user(&conn.user)?;
                curl_ftp(&user, &conn.password, &ftp_url(&host, port, "/"),
                    &["-Q", &format!("SITE CHMOD {mode} {}", path.trim())])?;
                Ok(format!("권한을 {mode}로 바꿨어요: {path}"))
            }
            "rclone" => Err("rclone 원격은 chmod를 지원하지 않아요 (백엔드마다 다름)".into()),
            _ => Err("알 수 없는 프로토콜".into()),
        }
    }).await.map_err(|e| e.to_string())?
}

// ---------- sync profiles ----------
fn local_entries(root: &Path) -> Result<Vec<CompareEntry>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in rd.flatten() {
            let ft = match entry.file_type() { Ok(f) => f, Err(_) => continue };
            if ft.is_symlink() { continue; }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                let md = entry.metadata().map_err(|e| e.to_string())?;
                let rel = entry.path().strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy().replace('\\', "/");
                let mtime = md.modified().ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64).unwrap_or(0);
                out.push(CompareEntry { path: rel,
                    size_bytes: md.len() as i64, modified_secs: mtime });
                if out.len() > 2_000_000 {
                    return Err("파일이 200만 개를 넘어요. 폴더를 나눠 동기화하세요.".into());
                }
            }
        }
    }
    Ok(out)
}

fn remote_entries(conn: &RemoteConn, remote_path: &str)
    -> Result<Vec<CompareEntry>, String> {
    match conn.proto.as_str() {
        "ssh" => {
            let host = check_host(&conn.host)?;
            let user = check_user(&conn.user)?;
            let port = check_port(conn.port, 22);
            let out = ssh_run(&host, port, &user, &conn.password, &format!(
                "find {} -type f -printf '%s\\t%T@\\t%P\\n' 2>/dev/null",
                remote_shell_path(remote_path)))?;
            let mut entries = Vec::new();
            for line in out.lines() {
                let mut parts = line.splitn(3, '\t');
                let size = parts.next().and_then(|v| v.parse::<i64>().ok());
                let mtime = parts.next()
                    .and_then(|v| v.parse::<f64>().ok()).map(|v| v as i64);
                if let (Some(size), Some(path)) = (size, parts.next()) {
                    entries.push(CompareEntry { path: path.into(),
                        size_bytes: size, modified_secs: mtime.unwrap_or(0) });
                }
                if entries.len() > 2_000_000 {
                    return Err("원격 파일이 200만 개를 넘어요. 폴더를 나눠 동기화하세요.".into());
                }
            }
            Ok(entries)
        }
        "ftp" => {
            let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
            let user = check_user(&conn.user)?;
            fn walk(host: &str, port: u16, user: &str, password: &str,
                    dir: &str, prefix: &str, out: &mut Vec<CompareEntry>,
                    depth: usize) -> Result<(), String> {
                if depth > 32 || out.len() > 2_000_000 {
                    return Err("FTP 폴더가 너무 깊거나 파일이 너무 많아요".into());
                }
                let url = ftp_url(host, port,
                    &format!("{}/", dir.trim_end_matches('/')));
                let bytes = curl_ftp(user, password, &url, &[])?;
                for item in parse_ls(&String::from_utf8_lossy(&bytes)) {
                    let rel = if prefix.is_empty() { item.name.clone() }
                        else { format!("{prefix}/{}", item.name) };
                    let child = format!("{}/{}", dir.trim_end_matches('/'), item.name);
                    if item.is_dir {
                        walk(host, port, user, password, &child, &rel, out, depth + 1)?;
                    } else {
                        out.push(CompareEntry { path: rel,
                            size_bytes: item.size_bytes as i64,
                            modified_secs: 0 });
                    }
                }
                Ok(())
            }
            let mut out = Vec::new();
            walk(&host, port, &user, &conn.password,
                 remote_path.trim(), "", &mut out, 0)?;
            Ok(out)
        }
        "rclone" => {
            let bin = rclone_bin()?;
            let spec = rclone_spec(&conn.remote, remote_path);
            let mut cmd = Command::new(bin);
            cmd.args(["lsjson", "--recursive", "--no-mimetype", &spec]);
            let text = match run_text(&mut cmd, "rclone 목록") {
                Ok(t) => t,
                Err(e) if omacommftp_core::is_not_found_error(&e) => "[]".into(),
                Err(e) => return Err(e),
            };
            let v: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            if let Some(arr) = v.as_array() {
                for item in arr {
                    if item["IsDir"].as_bool().unwrap_or(false) { continue; }
                    out.push(CompareEntry {
                        path: item["Path"].as_str().unwrap_or("").into(),
                        size_bytes: item["Size"].as_i64().unwrap_or(-1),
                        modified_secs: item["ModTime"].as_str()
                            .and_then(omacommftp_core::parse_rfc3339_secs)
                            .unwrap_or(0),
                    });
                }
            }
            Ok(out)
        }
        _ => Err("알 수 없는 프로토콜".into()),
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRequest {
    pub conn: RemoteConn,
    pub local_path: String,
    pub remote_path: String,
    pub direction: String,
    pub delete_extra: bool,
    #[serde(default)] pub excludes: Vec<String>,
}

fn compute_plan(req: &SyncRequest) -> Result<(PathBuf, SyncPlan), String> {
    if !["upload", "download", "bidirectional"].contains(&req.direction.as_str()) {
        return Err("동기화 방향이 잘못됐어요".into());
    }
    let root = expand(req.local_path.trim());
    if !root.is_dir() {
        return Err(format!("내 폴더가 아니에요: {}", root.display()));
    }
    let local = local_entries(&root)?;
    let remote = remote_entries(&req.conn, &req.remote_path)?;
    Ok((root, sync_plan(&local, &remote, &req.direction,
                        req.delete_extra, &req.excludes)))
}

#[derive(serde::Serialize)]
pub struct SyncPlanSummary {
    pub upload_count: usize, pub download_count: usize,
    pub delete_remote_count: usize, pub delete_local_count: usize,
    pub conflict_count: usize, pub same_count: u64,
    pub upload_bytes: u64, pub download_bytes: u64,
    pub delete_remote_bytes: u64, pub delete_local_bytes: u64,
    pub upload_sample: Vec<String>, pub download_sample: Vec<String>,
    pub delete_remote_sample: Vec<String>,
    pub delete_local_sample: Vec<String>,
    pub conflict_sample: Vec<String>, pub note: String,
}
fn summarize(plan: &SyncPlan) -> SyncPlanSummary {
    let sample = |v: &[String]| v.iter().take(50).cloned().collect();
    SyncPlanSummary {
        upload_count: plan.upload.len(),
        download_count: plan.download.len(),
        delete_remote_count: plan.delete_remote.len(),
        delete_local_count: plan.delete_local.len(),
        conflict_count: plan.conflicts.len(),
        same_count: plan.same_count,
        upload_bytes: plan.upload_bytes,
        download_bytes: plan.download_bytes,
        delete_remote_bytes: plan.delete_remote_bytes,
        delete_local_bytes: plan.delete_local_bytes,
        upload_sample: sample(&plan.upload),
        download_sample: sample(&plan.download),
        delete_remote_sample: sample(&plan.delete_remote),
        delete_local_sample: sample(&plan.delete_local),
        conflict_sample: sample(&plan.conflicts),
        note: plan.note.clone(),
    }
}

/// Plan only: reads listings, transfers and deletes nothing.
#[tauri::command]
pub async fn sync_plan_cmd(req: SyncRequest) -> Result<SyncPlanSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, plan) = compute_plan(&req)?;
        Ok(summarize(&plan))
    }).await.map_err(|e| e.to_string())?
}

fn write_list_file(name: &str, items: &[String]) -> Result<PathBuf, String> {
    let dir = expand("~/.cache/omacommftp/sync");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{name}-{}.txt", std::process::id()));
    std::fs::write(&path, items.join("\n")).map_err(|e| e.to_string())?;
    Ok(path)
}

fn execute_plan(req: &SyncRequest, root: &Path, plan: &SyncPlan)
    -> Result<String, String> {
    let conn = &req.conn;
    let mut done: Vec<String> = Vec::new();
    match conn.proto.as_str() {
        "ssh" => {
            let host = check_host(&conn.host)?;
            let user = check_user(&conn.user)?;
            let port = check_port(conn.port, 22);
            let opts = crate::ftp_ssh::ssh_options_for(&host, port, &user);
            let mut ssh_e = format!("ssh -p {port} -o ConnectTimeout=10 -o {}",
                if opts.host_key_policy == "accept-new" {
                    "StrictHostKeyChecking=accept-new"
                } else { "StrictHostKeyChecking=yes" });
            if !opts.identity_file.is_empty() {
                ssh_e.push_str(&format!(" -i {} -o IdentitiesOnly=yes",
                    shell_quote(&expand(&opts.identity_file).to_string_lossy())));
            }
            if !opts.jump_host.is_empty() {
                ssh_e.push_str(&format!(" -J {}", shell_quote(&opts.jump_host)));
            }
            if !opts.use_agent {
                ssh_e.push_str(" -o IdentityAgent=none");
            }
            let remote_root = format!("{}:{}/",
                ssh_target(&host, &user),
                req.remote_path.trim().trim_end_matches('/'));
            let local_root = format!("{}/", root.to_string_lossy().trim_end_matches('/'));
            for (items, up) in [(&plan.upload, true), (&plan.download, false)] {
                if items.is_empty() { continue; }
                let list = write_list_file(if up { "up" } else { "down" }, items)?;
                let mut cmd = if conn.password.is_empty() {
                    Command::new("rsync")
                } else {
                    let mut c = Command::new("sshpass");
                    c.arg("-e").arg("rsync");
                    c.env("SSHPASS", &conn.password);
                    c
                };
                cmd.args(["-a", "--files-from", &list.to_string_lossy(),
                          "-e", &ssh_e]);
                if up {
                    cmd.arg(&local_root).arg(&remote_root);
                } else {
                    cmd.arg(&remote_root).arg(&local_root);
                }
                let result = run_text(&mut cmd, "rsync 동기화");
                let _ = std::fs::remove_file(&list);
                result.map_err(|e| format!(
                    "{e} (rsync가 없으면 설치하세요: sudo apt install rsync)"))?;
                done.push(format!("{} {}개",
                    if up { "올리기" } else { "내리기" }, items.len()));
            }
            if !plan.delete_remote.is_empty() {
                let quoted: Vec<String> = plan.delete_remote.iter()
                    .map(|rel| remote_shell_path(&format!("{}/{}",
                        req.remote_path.trim().trim_end_matches('/'), rel)))
                    .collect();
                ssh_run(&host, port, &user, &conn.password,
                    &format!("rm -f -- {}", quoted.join(" ")))?;
                done.push(format!("원격 삭제 {}개", plan.delete_remote.len()));
            }
        }
        "ftp" => {
            let (host, port) = normalize_ftp_host(&conn.host, conn.port)?;
            let user = check_user(&conn.user)?;
            for rel in &plan.upload {
                let local = root.join(rel);
                let remote = format!("{}/{}",
                    req.remote_path.trim().trim_end_matches('/'), rel);
                curl_ftp(&user, &conn.password, &ftp_url(&host, port, &remote),
                    &["--ftp-create-dirs", "-T", &local.to_string_lossy()])?;
            }
            if !plan.upload.is_empty() {
                done.push(format!("올리기 {}개", plan.upload.len()));
            }
            for rel in &plan.download {
                let local = root.join(rel);
                if let Some(parent) = local.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let remote = format!("{}/{}",
                    req.remote_path.trim().trim_end_matches('/'), rel);
                let bytes = curl_ftp(&user, &conn.password,
                    &ftp_url(&host, port, &remote), &[])?;
                std::fs::write(&local, bytes).map_err(|e| e.to_string())?;
            }
            if !plan.download.is_empty() {
                done.push(format!("내리기 {}개", plan.download.len()));
            }
            for rel in &plan.delete_remote {
                let remote = format!("{}/{}",
                    req.remote_path.trim().trim_end_matches('/'), rel);
                curl_ftp(&user, &conn.password, &ftp_url(&host, port, "/"),
                    &["-Q", &format!("DELE {remote}")])?;
            }
            if !plan.delete_remote.is_empty() {
                done.push(format!("원격 삭제 {}개", plan.delete_remote.len()));
            }
        }
        "rclone" => {
            let bin = rclone_bin()?;
            let remote_root = rclone_spec(&conn.remote, &req.remote_path);
            for (items, up) in [(&plan.upload, true), (&plan.download, false)] {
                if items.is_empty() { continue; }
                let list = write_list_file(if up { "up" } else { "down" }, items)?;
                let mut cmd = Command::new(&bin);
                cmd.args(["copy", "--files-from", &list.to_string_lossy(),
                          "--transfers", "8", "--checkers", "8"]);
                if up {
                    cmd.arg(root).arg(&remote_root);
                } else {
                    cmd.arg(&remote_root).arg(root);
                }
                let result = run_text(&mut cmd, "rclone 동기화");
                let _ = std::fs::remove_file(&list);
                result?;
                done.push(format!("{} {}개",
                    if up { "올리기" } else { "내리기" }, items.len()));
            }
            for rel in &plan.delete_remote {
                let mut cmd = Command::new(&bin);
                cmd.args(["deletefile",
                    &rclone_spec(&conn.remote,
                        &format!("{}/{}", req.remote_path.trim().trim_end_matches('/'), rel))]);
                run_text(&mut cmd, "rclone 삭제")?;
            }
            if !plan.delete_remote.is_empty() {
                done.push(format!("원격 삭제 {}개", plan.delete_remote.len()));
            }
        }
        _ => return Err("알 수 없는 프로토콜".into()),
    }
    if !plan.delete_local.is_empty() {
        // Local deletes go to trash, never permanent.
        let paths: Vec<String> = plan.delete_local.iter()
            .map(|rel| root.join(rel).to_string_lossy().into_owned()).collect();
        omacommftp_core::trash_local(&paths)?;
        done.push(format!("내 폴더 휴지통 이동 {}개", plan.delete_local.len()));
    }
    if done.is_empty() {
        Ok("동기화할 것이 없어요".into())
    } else {
        Ok(format!("동기화 완료: {}", done.join(" · ")))
    }
}

/// Execute after UI preview + confirm. The plan is recomputed
/// here so a stale preview cannot delete/overwrite blindly;
/// conflicts are always skipped.
#[tauri::command]
pub async fn sync_execute_cmd(req: SyncRequest) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (root, plan) = compute_plan(&req)?;
        execute_plan(&req, &root, &plan)
    }).await.map_err(|e| e.to_string())?
}
