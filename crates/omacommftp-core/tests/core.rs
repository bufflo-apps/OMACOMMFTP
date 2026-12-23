use omacommftp_core::*;

#[test]
fn parse_unix_ls() {
    let text = "total 8\ndrwxr-xr-x 2 user user 4096 Jan  2 10:00 docs\n-rw-r--r-- 1 user user 1234 Jan  2 10:01 a file.txt\nlrwxrwxrwx 1 user user 4 Jan  2 10:02 link -> docs\n";
    let items = parse_ls(text);
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].name, "docs");
    assert!(items[0].is_dir);
    assert_eq!(items[1].name, "a file.txt");
    assert_eq!(items[1].size, "1234");
    assert_eq!(items[2].name, "link");
}

#[test]
fn parse_mlsd_and_windows_and_nlst() {
    let mlsd = "type=dir;modify=20260101000000; folder\ntype=file;size=42;modify=20260101000000; f.txt\n";
    let items = parse_ls(mlsd);
    assert_eq!(items.len(), 2);
    assert!(items[0].is_dir);
    assert_eq!(items[1].size, "42");

    let win = "01-01-26  10:00AM       <DIR>          folder\n01-01-26  10:00AM              1234 file.txt\n";
    let items = parse_ls(win);
    assert_eq!(items.len(), 2);
    assert!(items[0].is_dir);
    assert_eq!(items[1].size, "1234");

    let items = parse_ls("one.txt\nsub/\n");
    assert_eq!(items.len(), 2);
    assert!(items[0].is_dir); // dirs first
}

#[test]
fn host_user_checks() {
    assert!(check_host("192.168.0.82").is_ok());
    assert!(check_host("server.local").is_ok());
    assert!(check_host("-oProxyCommand=x").is_err());
    assert!(check_host("a b").is_err());
    assert!(check_host("").is_err());
    assert!(check_user("z").is_ok());
    assert!(check_user("-bad").is_err());
    assert_eq!(check_port(0, 22), 22);
    assert_eq!(check_port(8022, 22), 8022);
}

#[test]
fn ftp_host_normalize() {
    assert_eq!(
        normalize_ftp_host("ftp://user@192.168.0.10:2121/pub", 21).unwrap(),
        ("192.168.0.10".into(), 2121)
    );
    assert_eq!(
        normalize_ftp_host("example.com", 0).unwrap(),
        ("example.com".into(), 21)
    );
    assert_eq!(ftp_url("h", 21, "/a b/한.txt"), "ftp://h:21/a%20b/%ED%95%9C.txt");
}

#[test]
fn remote_paths() {
    assert_eq!(remote_join("~", "a"), "~/a");
    assert_eq!(remote_join("/", "a"), "/a");
    assert_eq!(remote_join("/x/", "a"), "/x/a");
    assert_eq!(remote_parent("~/a"), "~");
    assert_eq!(remote_parent("/x/y"), "/x");
    assert_eq!(remote_parent("/x"), "/");
    assert_eq!(remote_parent("~"), "~");
    assert_eq!(remote_parent("/"), "/");
    assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    assert_eq!(clamp_concurrency(0), 1);
    assert_eq!(clamp_concurrency(99), 16);
}

#[test]
fn bookmark_sanitize_keeps_password_only_for_ssh_ftp() {
    let mut v = serde_json::json!([{"name":"a","password":"x","token":"y","secret":"z"}]);
    sanitize_bookmarks("ssh", &mut v);
    assert_eq!(v[0]["password"], "x");
    assert!(v[0].get("token").is_none());
    assert!(v[0].get("secret").is_none());

    let mut v = serde_json::json!([{"name":"a","password":"x"}]);
    sanitize_bookmarks("net", &mut v);
    assert!(v[0].get("password").is_none());
}

#[test]
fn settings_strip_secrets_recursive() {
    let mut v = serde_json::json!({"theme":"caramel","password":"x","nested":{"token":"y","lang":"en"}});
    strip_secrets(&mut v);
    assert_eq!(v["theme"], "caramel");
    assert!(v.get("password").is_none());
    assert!(v["nested"].get("token").is_none());
    assert_eq!(v["nested"]["lang"], "en");
}

#[test]
fn local_list_trash_mkdir() {
    let base = std::env::temp_dir().join(format!("omacommftp-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("sub")).unwrap();
    std::fs::write(base.join("b.txt"), b"hello").unwrap();
    std::fs::write(base.join(".hidden"), b"x").unwrap();

    let items = list_local(&base.to_string_lossy(), false).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].is_dir);
    assert_eq!(items[1].name, "b.txt");
    assert_eq!(items[1].size, "5 B");
    assert_eq!(list_local(&base.to_string_lossy(), true).unwrap().len(), 3);

    let made = mkdir_local(&base.to_string_lossy(), "new folder").unwrap();
    assert!(std::path::Path::new(&made).is_dir());
    assert!(mkdir_local(&base.to_string_lossy(), "new folder").is_err());
    assert!(mkdir_local(&base.to_string_lossy(), "../evil").is_err());

    // trash moves (does not delete) under a temp HOME
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    let victim = base.join("b.txt");
    let done = trash_local(&[victim.to_string_lossy().into_owned()]).unwrap();
    assert!(!victim.exists());
    assert!(std::path::Path::new(&done[0]).exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn human_sizes() {
    assert_eq!(human_size(0), "0 B");
    assert_eq!(human_size(2048), "2.0 KB");
    assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
}

#[test]
fn conn_limit_detection() {
    assert!(is_conn_limit("FTP 실패: 421 Too many connections"));
    assert!(is_conn_limit("connection refused"));
    assert!(!is_conn_limit("550 No such file"));
    assert_eq!(clamp_concurrency(99), 16);
    assert_eq!(clamp_concurrency(0), 1);
}

#[test]
fn local_transfer_stats_expands_folders() {
    let dir = std::env::temp_dir().join(format!("omacommftp-stats-{}", std::process::id()));
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(dir.join("a.bin"), vec![0u8; 100]).unwrap();
    std::fs::write(sub.join("b.bin"), vec![0u8; 250]).unwrap();
    std::fs::write(sub.join("c.bin"), vec![0u8; 50]).unwrap();
    let stats = omacommftp_core::local_transfer_stats(&[dir.to_string_lossy().into_owned()]);
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].count, 3);
    assert_eq!(stats[0].bytes, 400);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_ls_ssh_and_ftp_dirs() {
    // SSH `ls -laL`: real folder and symlink-to-folder both list as 'd'.
    let ssh = "total 8\ndrwxr-xr-x 2 z z 4096 Dec 23 10:00 realdir\ndrwxr-xr-x 2 z z 4096 Dec 23 10:00 linkdir\n-rw-r--r-- 1 z z 123 Dec 23 10:00 file.txt\n";
    let items = omacommftp_core::parse_ls(ssh);
    assert!(items.iter().find(|i| i.name == "realdir").unwrap().is_dir);
    assert!(items.iter().find(|i| i.name == "linkdir").unwrap().is_dir);
    assert!(!items.iter().find(|i| i.name == "file.txt").unwrap().is_dir);
    // FTP MLSD + LIST folder forms.
    let mlsd = "type=dir;modify=20261223100000; folder\ntype=file;size=10; a.txt\n";
    let items = omacommftp_core::parse_ls(mlsd);
    assert!(items.iter().find(|i| i.name == "folder").unwrap().is_dir);
    let list = "drwxr-xr-x 2 ftp ftp 4096 Dec 23 10:00 folder\n";
    assert!(omacommftp_core::parse_ls(list)[0].is_dir);
}

#[test]
fn sftp_tilde_paths_normalize_to_home_relative() {
    // Bufflo v6 error: dest open "/home/z/~/coreftp-test/ai_search.db"
    assert_eq!(sftp_remote_path("~/coreftp-test/ai_search.db"), "coreftp-test/ai_search.db");
    assert_eq!(sftp_remote_path("~/a b/c.txt"), "a b/c.txt");
    assert_eq!(sftp_remote_path("~"), ".");
    assert_eq!(sftp_remote_path("~/"), ".");
    assert_eq!(sftp_remote_path(""), ".");
    assert_eq!(sftp_remote_path("/~/coreftp-test"), "coreftp-test");
    assert_eq!(sftp_remote_path("/home/z/coreftp-test"), "/home/z/coreftp-test");
    assert_eq!(sftp_remote_path("coreftp-test/ai_search.db"), "coreftp-test/ai_search.db");
    assert_eq!(sftp_remote_path("  ~/x  "), "x");
}
