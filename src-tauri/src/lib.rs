// OMA-Commander v33 (CommanderFTP v13 + CommanderRclone v6 merged) - WinSCP-style FTP / SSH (SFTP/SCP) file transfer.
// SSH/FTP code brought from BuffloExplorer v29 (ftp_ssh.rs, bookmarks.rs)
// and packaged separately per Bufflo instruction 2026-12-23.
// Nothing connects automatically: every connection/transfer starts
// from a button. Delete and overwrite ask first (preview + confirm).
mod bookmarks;
mod ftp_ssh;
mod rclone;
mod v33;

use serde_json::Value;

fn settings_path() -> std::path::PathBuf {
    omacommftp_core::home_dir().join(".local/share/omacommftp/settings.json")
}

#[tauri::command]
fn load_settings() -> Value {
    // Fall back to the .bak copy if the main file is corrupt (Explorer v28).
    let p = settings_path();
    for cand in [p.clone(), p.with_extension("json.bak")] {
        if let Some(v) = std::fs::read_to_string(&cand)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            return v;
        }
    }
    serde_json::json!({})
}

#[tauri::command]
fn save_settings(mut settings: Value) -> Result<(), String> {
    // Passwords live only in the system keyring, never in settings.
    omacommftp_core::strip_secrets(&mut settings);
    let p = settings_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    if p.exists() {
        let _ = std::fs::copy(&p, p.with_extension("json.bak"));
    }
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// Own process RSS in MB (Linux /proc), for the version-corner display.
#[tauri::command]
fn memory_usage() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

/// v15: save the log panel text to ~/Downloads/omacommftp-log.txt
/// (fixed path, no arbitrary file write from the frontend).
#[tauri::command]
fn save_log(text: String) -> Result<String, String> {
    let dir = omacommftp_core::home_dir().join("Downloads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("omacommftp-log.txt");
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
fn home() -> String {
    omacommftp_core::home_dir().to_string_lossy().into_owned()
}

#[tauri::command]
fn local_list(path: String, show_hidden: bool) -> Result<Vec<omacommftp_core::LocalEntry>, String> {
    omacommftp_core::list_local(&path, show_hidden)
}

#[tauri::command]
async fn local_transfer_stats(paths: Vec<String>) -> Result<Vec<omacommftp_core::TransferStats>, String> {
    tauri::async_runtime::spawn_blocking(move || omacommftp_core::local_transfer_stats(&paths))
        .await.map_err(|e| e.to_string())
}

#[tauri::command]
fn local_mkdir(parent: String, name: String) -> Result<String, String> {
    omacommftp_core::mkdir_local(&parent, &name)
}

#[tauri::command]
fn local_rename(path: String, new_name: String) -> Result<String, String> {
    omacommftp_core::rename_local(&path, &new_name)
}

/// Move to trash (never permanent delete). UI previews + confirms first.
#[tauri::command]
fn local_trash(paths: Vec<String>) -> Result<Vec<String>, String> {
    omacommftp_core::trash_local(&paths)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(ftp_ssh::RemoteJobs::default())
        .manage(std::sync::Arc::new(rclone::RemoteJobs::default()))
        .invoke_handler(tauri::generate_handler![
            load_settings,
            save_settings,
            memory_usage,
            save_log,
            home,
            local_list,
            local_transfer_stats,
            ftp_ssh::ftp_transfer_stats,
            ftp_ssh::ssh_transfer_stats,
            local_mkdir,
            local_rename,
            local_trash,
            ftp_ssh::ftp_list,
            ftp_ssh::ftp_download,
            ftp_ssh::ftp_upload,
            ftp_ssh::ssh_test,
            ftp_ssh::ssh_list,
            ftp_ssh::ssh_download,
            ftp_ssh::ssh_upload,
            ftp_ssh::ftp_download_many,
            ftp_ssh::ftp_upload_many,
            ftp_ssh::ssh_download_many,
            ftp_ssh::ssh_upload_many,
            ftp_ssh::ftp_download_many_job,
            ftp_ssh::ftp_upload_many_job,
            ftp_ssh::ssh_download_many_job,
            ftp_ssh::ssh_upload_many_job,
            ftp_ssh::remote_job_cancel,
            ftp_ssh::remote_item_cancel,
            ftp_ssh::ssh_mkdir,
            ftp_ssh::ftp_mkdir,
            ftp_ssh::ssh_delete,
            ftp_ssh::ftp_delete,
            ftp_ssh::ssh_rename,
            ftp_ssh::ftp_rename,
            rclone::rclone_remotes,
            rclone::rclone_test,
            rclone::rclone_list,
            rclone::rclone_transfer_stats,
            rclone::rclone_mkdir,
            rclone::rclone_delete,
            rclone::rclone_rename,
            rclone::rclone_upload_many_job,
            rclone::rclone_download_many_job,
            rclone::rclone_compare,
            rclone::rclone_upload_bulk_job,
            rclone::rclone_compare_cancel,
            rclone::rclone_job_cancel,
            rclone::rclone_item_cancel,
            rclone::rclone_verify,
            bookmarks::conn_bookmarks_load,
            bookmarks::conn_bookmarks_save,
            bookmarks::explorer_bookmarks_load,
            ftp_ssh::ssh_options_set,
            v33::ssh_config_hosts,
            v33::ssh_hostkey_check,
            v33::ssh_hostkey_accept,
            v33::remote_preview,
            v33::remote_edit_open,
            v33::remote_edit_upload,
            v33::remote_chmod,
            v33::sync_plan_cmd,
            v33::sync_execute_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running OMA-Commander");
}
