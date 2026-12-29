// SSH / FTP bookmarks, brought from BuffloExplorer v29 bookmarks.rs
// (conn_bookmarks_load/save) into OMA-CommanderFTP v1.
// Stored per kind under ~/.local/share/omacommftp/bookmarks-<kind>.json.
// v33: SSH/FTP passwords live in the system keyring (secret-tool /
// libsecret); the bookmark file (0600) keeps only a passwordRef.
// Old plaintext passwords are migrated on load when the keyring is
// available, and the file is rewritten without them. Never in
// settings, logs, or the zip.
// Explorer's network-drive / unified feature bookmarks are not brought
// over (separate app, core only); Explorer SSH/FTP bookmarks can be
// imported with an explicit button (explorer_bookmarks_load, read-only).
use omacommftp_core::{expand, sanitize_bookmarks};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn keyring_ref(kind: &str, item: &serde_json::Value) -> String {
    if let Some(r) = item["passwordRef"].as_str().filter(|r| !r.is_empty()) {
        return r.to_string();
    }
    format!("{}:{}:{}@{}:{}",
        kind,
        item["name"].as_str().unwrap_or(""),
        item["user"].as_str().unwrap_or(""),
        item["host"].as_str().unwrap_or(""),
        item["port"].as_u64().unwrap_or(0))
}
fn keyring_store(reference: &str, password: &str) -> Result<(), String> {
    let mut child = Command::new("secret-tool")
        .args(["store", "--label=OMA-Commander bookmark",
               "service", "omacommftp", "account", reference])
        .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped())
        .spawn().map_err(|_| "시스템 키링(secret-tool)을 찾을 수 없어요. libsecret-tools를 설치하세요. 비밀번호를 평문으로 저장하지 않았어요.".to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(password.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else {
        Err(format!("키링 저장 실패: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}
fn keyring_lookup(reference: &str) -> Option<String> {
    let out = Command::new("secret-tool")
        .args(["lookup", "service", "omacommftp", "account", reference])
        .output().ok()?;
    if out.status.success() {
        let v = String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string();
        if v.is_empty() { None } else { Some(v) }
    } else { None }
}
/// Move plaintext passwords to the keyring, replacing them with a
/// reference. Returns true when anything changed.
fn migrate_passwords(kind: &str, items: &mut serde_json::Value) -> Result<bool, String> {
    let mut changed = false;
    if let Some(arr) = items.as_array_mut() {
        for item in arr.iter_mut() {
            let pw = item["password"].as_str().unwrap_or("").to_string();
            if pw.is_empty() { continue; }
            let reference = keyring_ref(kind, item);
            keyring_store(&reference, &pw)?;
            if let Some(obj) = item.as_object_mut() {
                obj.remove("password");
                obj.insert("passwordRef".into(), serde_json::json!(reference));
            }
            changed = true;
        }
    }
    Ok(changed)
}
fn inject_passwords(items: &mut serde_json::Value) {
    if let Some(arr) = items.as_array_mut() {
        for item in arr.iter_mut() {
            if item["password"].as_str().map(|p| !p.is_empty()).unwrap_or(false) { continue; }
            if let Some(reference) = item["passwordRef"].as_str().filter(|r| !r.is_empty()) {
                if let Some(pw) = keyring_lookup(reference) {
                    if let Some(obj) = item.as_object_mut() {
                        obj.insert("password".into(), serde_json::json!(pw));
                    }
                }
            }
        }
    }
}

fn kind_ok(kind: &str) -> Result<&str, String> {
    match kind {
        "ssh" | "ftp" | "rclone" => Ok(kind),
        _ => Err(format!("알 수 없는 북마크 종류: {kind}")),
    }
}

fn bookmarks_path(kind: &str) -> PathBuf {
    expand(&format!("~/.local/share/omacommftp/bookmarks-{kind}.json"))
}

fn read_array(p: &PathBuf) -> serde_json::Value {
    // v15: a corrupt main file falls back to the .bak copy instead
    // of silently showing zero bookmarks (and the next save then
    // overwriting the only copy).
    for cand in [p.clone(), p.with_extension("json.bak")] {
        if let Ok(s) = std::fs::read_to_string(&cand) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                if v.is_array() {
                    return v;
                }
            }
        }
    }
    serde_json::json!([])
}

#[tauri::command]
pub fn conn_bookmarks_load(kind: String) -> Result<serde_json::Value, String> {
    let kind = kind_ok(&kind)?;
    let mut items = read_array(&bookmarks_path(kind));
    // v14 merge: rclone bookmarks saved by the old separate
    // OMA-CommanderRclone app are read in (not copied/deleted there)
    // so nothing is lost when the two apps become one.
    if kind == "rclone" {
        let old = read_array(&expand(
            "~/.local/share/omacommrclone/bookmarks-rclone.json",
        ));
        if let (Some(dst), Some(src)) = (items.as_array_mut(), old.as_array()) {
            for b in src {
                let key = |x: &serde_json::Value| {
                    format!("{}|{}", x["remote"].as_str().unwrap_or(""),
                        x["path"].as_str().unwrap_or(""))
                };
                if !dst.iter().any(|x| key(x) == key(b)) {
                    dst.push(b.clone());
                }
            }
        }
    }
    // v33 migration: old plaintext -> keyring, rewrite file clean.
    if kind != "rclone" {
        let mut clean = items.clone();
        if migrate_passwords(kind, &mut clean).unwrap_or(false) {
            let _ = write_bookmarks(kind, &clean);
            items = clean;
        }
        inject_passwords(&mut items);
    }
    Ok(items)
}

/// Read BuffloExplorer's SSH/FTP bookmarks (read-only) so the UI can
/// offer an explicit import. Nothing is copied until the user confirms.
#[tauri::command]
pub fn explorer_bookmarks_load(kind: String) -> Result<serde_json::Value, String> {
    let kind = kind_ok(&kind)?;
    Ok(read_array(&expand(&format!(
        "~/.local/share/buffloexplorer/bookmarks-{kind}.json"
    ))))
}

fn write_bookmarks(kind: &str, items: &serde_json::Value) -> Result<(), String> {
    let p = bookmarks_path(kind);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Atomic save (tmp + rename), like Explorer settings v28.
    // v15: keep the previous file as .bak first.
    if p.exists() {
        let _ = std::fs::copy(&p, p.with_extension("json.bak"));
    }
    let tmp = p.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    // v33: never leave an old plaintext password behind in .bak.
    let _ = std::fs::copy(&p, p.with_extension("json.bak"));
    Ok(())
}

#[tauri::command]
pub fn conn_bookmarks_save(kind: String, mut items: serde_json::Value) -> Result<(), String> {
    let kind = kind_ok(&kind)?;
    if !items.is_array() {
        return Err("북마크 목록 형식이 잘못됐어요".into());
    }
    sanitize_bookmarks(kind, &mut items);
    if kind != "rclone" {
        // Passwords go to the keyring; only passwordRef is written.
        // If the keyring is unavailable this errors instead of
        // falling back to plaintext.
        migrate_passwords(kind, &mut items)?;
    }
    write_bookmarks(kind, &items)
}
