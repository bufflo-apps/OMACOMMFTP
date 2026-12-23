// SSH / FTP bookmarks, brought from BuffloExplorer v29 bookmarks.rs
// (conn_bookmarks_load/save) into OMA Commander FTP v1.
// Stored per kind under ~/.local/share/omacommftp/bookmarks-<kind>.json.
// SSH/FTP passwords are stored in the bookmark file only (mode 0600),
// per Bufflo instruction 2026-12-22; never in settings, logs, or the zip.
// Explorer's network-drive / unified feature bookmarks are not brought
// over (separate app, core only); Explorer SSH/FTP bookmarks can be
// imported with an explicit button (explorer_bookmarks_load, read-only).
use omacommftp_core::{expand, sanitize_bookmarks};
use std::path::PathBuf;

fn kind_ok(kind: &str) -> Result<&str, String> {
    match kind {
        "ssh" | "ftp" => Ok(kind),
        _ => Err(format!("알 수 없는 북마크 종류: {kind}")),
    }
}

fn bookmarks_path(kind: &str) -> PathBuf {
    expand(&format!("~/.local/share/omacommftp/bookmarks-{kind}.json"))
}

fn read_array(p: &PathBuf) -> serde_json::Value {
    if let Ok(s) = std::fs::read_to_string(p) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if v.is_array() {
                return v;
            }
        }
    }
    serde_json::json!([])
}

#[tauri::command]
pub fn conn_bookmarks_load(kind: String) -> Result<serde_json::Value, String> {
    let kind = kind_ok(&kind)?;
    Ok(read_array(&bookmarks_path(kind)))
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

#[tauri::command]
pub fn conn_bookmarks_save(kind: String, mut items: serde_json::Value) -> Result<(), String> {
    let kind = kind_ok(&kind)?;
    if !items.is_array() {
        return Err("북마크 목록 형식이 잘못됐어요".into());
    }
    sanitize_bookmarks(kind, &mut items);
    let p = bookmarks_path(kind);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Atomic save (tmp + rename), like Explorer settings v28.
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&items).unwrap())
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    Ok(())
}
