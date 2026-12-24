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

#[test]
fn rclone_remote_and_paths() {
    assert_eq!(check_remote("gdrive:").unwrap(), "gdrive");
    assert_eq!(check_remote("my drive").unwrap(), "my drive");
    assert!(check_remote("-flag").is_err());
    assert!(check_remote("a/b").is_err());
    assert!(check_remote("").is_err());
    assert_eq!(remote_spec("gdrive", ""), "gdrive:");
    assert_eq!(remote_spec("gdrive:", "/docs/"), "gdrive:docs");
    assert_eq!(remote_spec("gdrive", "~"), "gdrive:");
    assert_eq!(remote_join_path("", "a.txt"), "a.txt");
    assert_eq!(remote_join_path("docs", "a.txt"), "docs/a.txt");
    assert_eq!(remote_parent_path("docs/sub"), "docs");
    assert_eq!(remote_parent_path("docs"), "");
    assert_eq!(remote_parent_path(""), "");
}

#[test]
fn rclone_lsjson_and_size() {
    let text = r#"[{"Path":"docs","Name":"docs","Size":-1,"ModTime":"2026-12-23T10:00:00.000Z","IsDir":true},
    {"Path":"big.db","Name":"big.db","Size":3279171584,"ModTime":"2026-12-23T11:00:00.000Z","IsDir":false}]"#;
    let items = parse_lsjson(text).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].is_dir);
    assert_eq!(items[1].size_bytes, 3279171584);
    assert_eq!(items[1].modified, "2026-12-23 11:00");
    assert!(parse_lsjson("not json").is_err());
    assert_eq!(parse_size_json(r#"{"count":360,"bytes":5800000000}"#),
        Some((5800000000, 360)));
}

#[test]
fn rclone_progress_lines() {
    let b = parse_progress_line(
        "Transferred:   1.500 GiB / 3.000 GiB, 50%, 10 MiB/s, ETA 2m30s").unwrap();
    assert_eq!(b.bytes_done, Some(1610612736));
    assert_eq!(b.bytes_total, Some(3221225472));
    // v15: speed + ETA from the same stats line.
    assert_eq!(b.speed_bps, Some(10 * 1024 * 1024));
    assert_eq!(b.eta_secs, Some(150));
    let f = parse_progress_line("Transferred:            120 / 360, 33%").unwrap();
    assert_eq!(f.files_done, Some(120));
    assert_eq!(f.files_total, Some(360));
    assert!(parse_progress_line("Checks: 5 / 5, 100%").is_none());
    assert!(parse_progress_line(" * big.db:  45% /3.052Gi, 9Mi/s, 1m").is_none());
}

#[test]
fn rclone_path_normalize_v2() {
    // Bufflo v1 log: download/download, lsjson directory not found.
    assert_eq!(normalize_remote_path_for("download", "download:download"), "download");
    assert_eq!(normalize_remote_path_for("gdrive", "gdrive:docs/sub"), "docs/sub");
    assert_eq!(normalize_remote_path("~/download"), "download");
    assert_eq!(normalize_remote_path("./download"), "download");
    assert_eq!(normalize_remote_path("download//sub/"), "download/sub");
    assert_eq!(normalize_remote_path("download/./sub"), "download/sub");
    assert_eq!(normalize_remote_path("download/../x"), "x");
    assert_eq!(normalize_remote_path("../x"), "x");
    assert_eq!(normalize_remote_path("~"), "");
    assert_eq!(normalize_remote_path("/"), "");
    assert_eq!(remote_spec("download", "download:download"), "download:download");
    assert_eq!(remote_join_path("download", "sub"), "download/sub");
    assert!(is_not_found_error(
        "rclone 실패 (종료 코드 3): NOTICE: Failed to lsjson with 2 errors: last error was: error in ListJSON: directory not found"));
    assert!(!is_not_found_error("unknown flag: --no-mimetype"));
}

#[test]
fn rclone_progress_v4_pipe_newlines_and_prefixes() {
    // Regression: piped rclone ends stats lines with \n only; the old
    // read_until(b'\r') delivered nothing until exit (all zeros).
    let mut sp = ProgressSplitter::new();
    let lines = sp.push(b"Transferred:   1.500 GiB / 3.000 GiB, 50%, 10 MiB/s, ETA 2m30s\nTransferred:            120 / 360, 33%\n");
    assert_eq!(lines.len(), 2);
    assert_eq!(parse_progress_line(&lines[0]).unwrap().bytes_done, Some(1610612736));
    assert_eq!(parse_progress_line(&lines[1]).unwrap().files_done, Some(120));
    // Chunk split mid-line + \r terminator (terminal redraw).
    assert!(sp.push(b"Transferred:   2.000 Gi").is_empty());
    let lines = sp.push(b"B / 3.000 GiB, 66%\r");
    assert_eq!(parse_progress_line(&lines[0]).unwrap().bytes_done, Some(2147483648));
    // Log prefix, JSON-log wrapper, ANSI, thousands separators.
    let p = parse_progress_line("2026/12/23 14:39:00 NOTICE: Transferred: 1,234 / 5,678, 22%").unwrap();
    assert_eq!(p.files_done, Some(1234));
    assert_eq!(p.files_total, Some(5678));
    let p = parse_progress_line(r#"{"level":"notice","msg":"Transferred: 12 MiB / 24 MiB, 50%"}"#).unwrap();
    assert_eq!(p.bytes_done, Some(12 * 1024 * 1024));
    let p = parse_progress_line("\u{1b}[32mTransferred: 512 KiB / 1 MiB, 50%\u{1b}[0m").unwrap();
    assert_eq!(p.bytes_done, Some(512 * 1024));
    assert_eq!(sp.finish().len(), 0);
}

#[test]
fn compare_v5_same_only_different() {
    let e = |path: &str, size: i64, mtime: i64| CompareEntry {
        path: path.into(), size_bytes: size, modified_secs: mtime,
    };
    let local = vec![
        e("same.txt", 10, 1000),
        e("sub/only-local.txt", 20, 1000),
        e("size.txt", 30, 1000),
        e("mtime.txt", 40, 2000),
        e("unknown.txt", 50, 1000),
    ];
    let remote = vec![
        e("same.txt", 10, 1001), // within 2 s window
        e("only-remote.txt", 60, 1000),
        e("size.txt", 31, 1000),
        e("mtime.txt", 40, 1000),
        e("unknown.txt", -1, 0),
    ];
    let r = compare_entries(&local, &remote);
    assert_eq!(r.same_count, 1);
    assert_eq!(r.same_bytes, 10);
    assert_eq!(r.only_local.len(), 1);
    assert_eq!(r.only_local[0].path, "sub/only-local.txt");
    assert_eq!(r.only_remote.len(), 1);
    assert_eq!(r.different.len(), 3);
    assert_eq!(r.different[0].reason, "size");
    assert_eq!(r.different[1].reason, "modified");
    assert_eq!(r.upload_count, 4); // only-local + different, never only-remote
    assert_eq!(r.upload_bytes, 20 + 30 + 40 + 50);
}

#[test]
fn compare_v5_lsjson_recursive_and_rfc3339() {
    let text = r#"[{"Path":"docs","Name":"docs","Size":-1,"ModTime":"2026-12-23T10:00:00.000Z","IsDir":true},
    {"Path":"docs/a.txt","Name":"a.txt","Size":5,"ModTime":"2026-12-23T11:00:00.000Z","IsDir":false},
    {"Path":"b.txt","Name":"b.txt","Size":-1,"ModTime":"2026-12-23T20:00:00+09:00","IsDir":false}]"#;
    let items = parse_lsjson_recursive(text).unwrap();
    assert_eq!(items.len(), 2); // folder itself not compared
    assert_eq!(items[0].path, "b.txt");
    assert_eq!(items[0].size_bytes, -1);
    assert_eq!(items[1].path, "docs/a.txt");
    // 20:00+09:00 == 11:00Z
    assert_eq!(items[0].modified_secs, items[1].modified_secs);
    assert_eq!(parse_rfc3339_secs("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_rfc3339_secs("1970-01-02T09:00:00+09:00"), Some(86400));
    assert!(parse_rfc3339_secs("not a date").is_none());
}

#[test]
fn compare_v5_local_recursive_and_rel_path() {
    let base = std::env::temp_dir().join(format!("omacommrclone-cmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("sub/deep")).unwrap();
    std::fs::write(base.join("a.txt"), b"hello").unwrap();
    std::fs::write(base.join(".hidden"), b"x").unwrap();
    std::fs::write(base.join("sub/deep/b.txt"), b"world!").unwrap();
    let (items, skipped) = local_recursive_entries(&base.to_string_lossy()).unwrap();
    assert_eq!(skipped, 0);
    let paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, [".hidden", "a.txt", "sub/deep/b.txt"]);
    assert_eq!(items[1].size_bytes, 5);
    assert!(items[1].modified_secs > 0);
    assert!(local_recursive_entries(&base.join("a.txt").to_string_lossy()).is_err());
    let _ = std::fs::remove_dir_all(&base);

    assert_eq!(check_rel_path("sub/a.txt").unwrap(), "sub/a.txt");
    assert_eq!(check_rel_path("./sub//a.txt").unwrap(), "sub/a.txt");
    assert!(check_rel_path("../evil").is_err());
    assert!(check_rel_path("sub/../../evil").is_err());
    assert!(check_rel_path("/abs").is_err());
    assert!(check_rel_path("").is_err());
}

#[test]
fn rename_local_v14() {
    assert!(check_new_name("새 폴더").is_ok());
    assert!(check_new_name("a/b").is_err());
    assert!(check_new_name("..").is_err());
    assert!(check_new_name("  ").is_err());
    let dir = std::env::temp_dir().join(format!("omacomm-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("old dir")).unwrap();
    std::fs::write(dir.join("taken.txt"), b"x").unwrap();
    let out = rename_local(dir.join("old dir").to_str().unwrap(), "new dir").unwrap();
    assert!(std::path::Path::new(&out).is_dir());
    // refuses overwrite
    std::fs::write(dir.join("a.txt"), b"y").unwrap();
    assert!(rename_local(dir.join("a.txt").to_str().unwrap(), "taken.txt").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
