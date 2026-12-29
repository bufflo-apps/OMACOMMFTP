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

#[test]
fn compare_v19_criterion_empty_dirs_case() {
    let e = |path: &str, size: i64, mtime: i64| CompareEntry {
        path: path.into(), size_bytes: size, modified_secs: mtime,
    };
    let local = vec![
        e("같은 크기.txt", 10, 5000),       // same size, mtime far off
        e("A.txt", 10, 1000),               // case differs from remote a.txt
        e("폴더/새 파일.txt", 20, 1000),    // only local (Korean + space)
    ];
    let remote = vec![e("같은 크기.txt", 10, 1000), e("a.txt", 10, 1000)];
    let local_dirs = vec!["빈 폴더".to_string(), "폴더".to_string(), "있는빈폴더".to_string()];
    let remote_dirs = vec!["있는빈폴더".to_string()];
    // size+time: mtime file is different
    let r = compare_entries_ex(&local, &remote, &local_dirs, &remote_dirs, false, false);
    assert_eq!(r.criterion, "size-time");
    assert_eq!(r.same_count, 0);
    assert_eq!(r.different.len(), 1);
    assert_eq!(r.different[0].reason, "modified");
    assert_eq!(r.only_local.len(), 2); // A.txt (case) + Korean file
    assert_eq!(r.only_remote.len(), 1); // a.txt
    assert_eq!(r.missing_empty_dirs, ["빈 폴더"]);
    // size only: same size = same even if mtime differs
    let r = compare_entries_ex(&local, &remote, &local_dirs, &remote_dirs, true, true);
    assert_eq!(r.criterion, "size");
    assert!(r.remote_missing);
    assert_eq!(r.same_count, 1);
    assert_eq!(r.different.len(), 0);
    assert_eq!(r.only_local.len(), 2);
}

#[test]
fn compare_v19_selected_scope_and_lsjson_dirs() {
    let base = std::env::temp_dir().join(format!("omacomm-cmp19-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("사진/2024")).unwrap();
    std::fs::create_dir_all(base.join("빈폴더")).unwrap();
    std::fs::write(base.join("사진/2024/a.jpg"), b"12345").unwrap();
    std::fs::write(base.join("사진/b.jpg"), b"123").unwrap();
    std::fs::write(base.join("메모.txt"), b"hi").unwrap();
    std::fs::write(base.join("선택안함.txt"), b"no").unwrap();
    // selected: one folder + one file; the rest is out of scope
    let (items, dirs, skipped) = local_compare_scope(
        &base.to_string_lossy(),
        &["사진".to_string(), "메모.txt".to_string()],
    ).unwrap();
    assert_eq!(skipped, 0);
    let paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, ["메모.txt", "사진/2024/a.jpg", "사진/b.jpg"]);
    assert!(dirs.contains(&"사진".to_string()));
    assert!(dirs.contains(&"사진/2024".to_string()));
    assert!(!dirs.contains(&"빈폴더".to_string()));
    // whole folder scope sees the empty folder too
    let (_items, dirs, _skipped) =
        local_recursive_entries_and_dirs(&base.to_string_lossy()).unwrap();
    assert!(dirs.contains(&"빈폴더".to_string()));
    let _ = std::fs::remove_dir_all(&base);

    let text = r#"[{"Path":"사진","Name":"사진","Size":-1,"IsDir":true},
    {"Path":"사진/새 파일.jpg","Name":"새 파일.jpg","Size":5,"ModTime":"2026-12-23T11:00:00.000Z","IsDir":false}]"#;
    let (items, dirs) = parse_lsjson_recursive_and_dirs(text).unwrap();
    assert_eq!(dirs, ["사진"]);
    assert_eq!(items[0].path, "사진/새 파일.jpg");
}

#[test]
fn rclone_v19_ignore_existing_flags_and_skipped_line() {
    let f = rclone_transfer_flags(true, true);
    assert!(f.contains(&"--ignore-existing".to_string()));
    assert!(!f.contains(&"--ignore-times".to_string()));
    let f = rclone_transfer_flags(false, false);
    assert!(f.contains(&"--ignore-times".to_string()));
    assert!(!f.contains(&"--ignore-existing".to_string()));
    let f = rclone_transfer_flags_conc(true, false, 4);
    assert!(!f.contains(&"--ignore-times".to_string()));
    assert!(is_rclone_skipped_line(
        "2026/12/25 11:00:00 INFO  : a.txt: Skipped copy as --ignore-existing is set"));
    assert!(!is_rclone_skipped_line("Transferred: 1 / 2, 50%"));
}

#[test]
fn compare_v20_summary_counts_samples_and_payload() {
    // The reported freeze: 371,176 only-local, 106,419
    // only-remote, 37,191 same, 56,424 missing empty folders.
    // The summary must carry counts + tiny samples only, so the
    // IPC payload stays small no matter how big the compare is.
    let e = |path: String, size: i64| CompareEntry {
        path, size_bytes: size, modified_secs: 1000,
    };
    let mut local: Vec<CompareEntry> = (0..371_176)
        .map(|i| e(format!("폴더{}/파일{i}.bin", i % 1000), 100))
        .collect();
    local.extend((0..37_191).map(|i| e(format!("same{i}.txt"), 10)));
    let mut remote: Vec<CompareEntry> = (0..106_419)
        .map(|i| e(format!("remote{i}.bin"), 50))
        .collect();
    remote.extend((0..37_191).map(|i| e(format!("same{i}.txt"), 10)));
    let local_dirs: Vec<String> = (0..56_424)
        .map(|i| format!("빈폴더{i}")).collect();
    let started = std::time::Instant::now();
    let r = compare_summary(&local, &remote, &local_dirs, &[], false, false);
    assert!(started.elapsed().as_secs() < 10,
        "summary of 500k entries must stay fast: {:?}", started.elapsed());
    assert_eq!(r.only_local_count, 371_176);
    assert_eq!(r.only_local_bytes, 371_176 * 100);
    assert_eq!(r.only_remote_count, 106_419);
    assert_eq!(r.same_count, 37_191);
    assert_eq!(r.different_count, 0);
    assert_eq!(r.upload_count, 371_176);
    assert_eq!(r.missing_empty_dir_count, 56_424);
    assert_eq!(r.only_local_sample.len(), COMPARE_SAMPLE_MAX);
    assert_eq!(r.only_remote_sample.len(), COMPARE_SAMPLE_MAX);
    assert_eq!(r.missing_empty_dirs_sample.len(),
        COMPARE_EMPTY_DIR_SAMPLE_MAX);
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.len() < 100_000,
        "summary JSON must stay under 100KB, was {}", json.len());
}

#[test]
fn compare_v20_summary_matches_full_compare() {
    let e = |path: &str, size: i64, mtime: i64| CompareEntry {
        path: path.into(), size_bytes: size, modified_secs: mtime,
    };
    let local = vec![e("a.txt", 10, 1000), e("b.txt", 20, 1000),
        e("c.txt", 30, 5000), e("d/e.txt", 40, 1000)];
    let remote = vec![e("a.txt", 10, 1000), e("b.txt", 99, 1000),
        e("c.txt", 30, 1000), e("f.txt", 50, 1000)];
    let dirs = vec!["빈폴더".to_string(), "d".to_string()];
    let full = compare_entries_ex(&local, &remote, &dirs, &[], false, false);
    let sum = compare_summary(&local, &remote, &dirs, &[], false, false);
    assert_eq!(sum.same_count, full.same_count);
    assert_eq!(sum.only_local_count, full.only_local.len() as u64);
    assert_eq!(sum.only_remote_count, full.only_remote.len() as u64);
    assert_eq!(sum.different_count, full.different.len() as u64);
    assert_eq!(sum.upload_count, full.upload_count);
    assert_eq!(sum.upload_bytes, full.upload_bytes);
    assert_eq!(sum.missing_empty_dir_count,
        full.missing_empty_dirs.len() as u64);
    assert_eq!(sum.different_sample[0].reason, "size");
    // size-only: c.txt (mtime only) becomes same
    let sum = compare_summary(&local, &remote, &dirs, &[], true, true);
    assert_eq!(sum.criterion, "size");
    assert!(sum.remote_missing);
    assert_eq!(sum.different_count, 1);
    assert_eq!(sum.same_count, 2);
}

#[test]
fn rclone_v20_bulk_copy_flags() {
    let f = rclone_bulk_copy_flags("missing", "size-time", true, 16, 10, 0.0);
    assert!(f.contains(&"--ignore-existing".to_string()));
    assert!(f.contains(&"--create-empty-src-dirs".to_string()));
    assert!(f.windows(2).any(|w| w == ["--transfers", "16"]));
    assert!(f.windows(2).any(|w| w == ["--checkers", "16"]));
    assert!(f.windows(2).any(|w| w == ["--stats", "500ms"]));
    // v25: -v for per-file completion log; frontend summarises
    // bursts so the log does not flood. No overwrite flags.
    assert!(f.contains(&"-v".to_string()));
    assert!(!f.contains(&"--ignore-times".to_string()));
    let f = rclone_bulk_copy_flags("different", "size", true, 4, 10, 0.0);
    assert!(!f.contains(&"--ignore-existing".to_string()));
    assert!(f.contains(&"--size-only".to_string()));
    assert!(f.windows(2).any(|w| w == ["--transfers", "4"]));
    let f = rclone_bulk_copy_flags("different", "size-time", false, 99, 10, 0.0);
    assert!(f.contains(&"--ignore-times".to_string()));
    assert!(!f.contains(&"--size-only".to_string()));
    assert!(f.windows(2).any(|w| w == ["--transfers", "16"]));
}

#[test]
fn compare_v21_streaming_parser_chunks_and_escapes() {
    // Korean, spaces, escaped quote/backslash, nested-ish braces
    // inside strings; fed one byte at a time so every chunk
    // boundary (incl. mid-UTF-8) is exercised.
    let text = "[{\"Path\":\"사진/새 파일 \\\"1\\\".jpg\",\"Name\":\"x\",\"Size\":5,\"ModTime\":\"2026-12-23T11:00:00.000Z\",\"IsDir\":false},\n {\"Path\":\"빈 폴더\",\"Size\":-1,\"IsDir\":true},{\"Path\":\"a{b}c.txt\",\"Size\":7,\"IsDir\":false}]";
    let mut p = LsjsonStreamParser::new();
    let mut got = Vec::new();
    for b in text.as_bytes() {
        got.extend(p.feed(&[*b]).unwrap());
    }
    p.finish().unwrap();
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].path, "사진/새 파일 \"1\".jpg");
    assert_eq!(got[0].size_bytes, 5);
    assert!(got[1].is_dir);
    assert_eq!(got[1].path, "빈 폴더");
    assert_eq!(got[2].path, "a{b}c.txt");
    // empty array, whitespace, truncated, garbage
    let mut p = LsjsonStreamParser::new();
    assert!(p.feed(b" [ ] ").unwrap().is_empty());
    p.finish().unwrap();
    let mut p = LsjsonStreamParser::new();
    p.feed(b"[{\"Path\":\"a.txt\"").unwrap();
    assert!(p.finish().is_err());
    let mut p = LsjsonStreamParser::new();
    assert!(p.feed(b"not json").is_err());
    let mut p = LsjsonStreamParser::new();
    assert!(p.feed(b"[{\"Path\":}]").is_err());
}

#[test]
fn compare_v21_streaming_matches_old_compare() {
    // Deterministic pseudo-random small sets; streaming result
    // must equal compare_summary on the same data (dirs fed
    // before files, as the walk does).
    let mut seed = 0x1234_5678u64;
    let mut rnd = move || {
        seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
        seed
    };
    for round in 0..30 {
        let size_only = round % 2 == 0;
        let n_local = (rnd() % 60) as usize;
        let n_remote = (rnd() % 60) as usize;
        let mk = |i: usize, r: u64| CompareEntry {
            path: format!("폴더{}/파일{}.bin", i % 7, i),
            size_bytes: (r % 5) as i64 * 10 - if r % 11 == 0 { 1 } else { 0 },
            modified_secs: 1000 + (r % 4) as i64 * 100,
        };
        let local: Vec<CompareEntry> =
            (0..n_local).map(|i| mk(i, rnd())).collect();
        let remote: Vec<CompareEntry> =
            (0..n_remote).map(|i| mk(i, rnd())).collect();
        let local_dirs: Vec<String> = (0..7)
            .map(|i| format!("폴더{i}"))
            .chain(["빈폴더".to_string(), "있는빈폴더".to_string()])
            .collect();
        let remote_dirs = vec!["있는빈폴더".to_string()];
        let want = compare_summary(&local, &remote, &local_dirs,
            &remote_dirs, size_only, false);
        let mut cmp = StreamingCompare::new(size_only);
        for d in &remote_dirs {
            cmp.add_remote(LsjsonEntry { path: d.clone(), is_dir: true,
                size_bytes: -1, modified_secs: 0 }).unwrap();
        }
        for e in &remote {
            cmp.add_remote(LsjsonEntry { path: e.path.clone(),
                is_dir: false, size_bytes: e.size_bytes,
                modified_secs: e.modified_secs }).unwrap();
        }
        cmp.finish_remote();
        for d in &local_dirs { cmp.add_local_dir(d); }
        for e in &local {
            cmp.add_local_file(&e.path, e.size_bytes, e.modified_secs)
                .unwrap();
        }
        let got = cmp.finish(0, false);
        assert_eq!(got.same_count, want.same_count, "round {round}");
        assert_eq!(got.only_local_count, want.only_local_count);
        assert_eq!(got.only_remote_count, want.only_remote_count);
        assert_eq!(got.different_count, want.different_count);
        assert_eq!(got.upload_bytes, want.upload_bytes);
        assert_eq!(got.missing_empty_dir_count,
            want.missing_empty_dir_count);
        assert!(got.only_local_sample.len() <= COMPARE_SAMPLE_MAX);
    }
}

#[test]
fn compare_v21_stream_local_walk_scope_and_cancel() {
    let base = std::env::temp_dir()
        .join(format!("omacomm-cmp21-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("사진/2024")).unwrap();
    std::fs::create_dir_all(base.join("빈폴더")).unwrap();
    std::fs::write(base.join("사진/2024/a.jpg"), b"12345").unwrap();
    std::fs::write(base.join(".hidden"), b"x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(base.join(".hidden"),
        base.join("link.txt")).unwrap();
    let mut cmp = StreamingCompare::new(false);
    cmp.finish_remote();
    let mut progress = Vec::new();
    // overlapping selection (folder + file inside it + duplicate)
    // must not double-count
    let skipped = stream_local_compare(&base.to_string_lossy(),
        &["사진".into(), "사진/2024/a.jpg".into(), "사진".into(),
          ".hidden".into()],
        &mut cmp, &|| false, &mut |n| progress.push(n)).unwrap();
    assert_eq!(skipped, 0);
    let r = cmp.finish(skipped, true);
    assert_eq!(r.only_local_count, 2);
    assert_eq!(r.missing_empty_dir_count, 0); // 빈폴더 out of scope
    assert!(r.remote_missing);
    // whole folder: empty dir found, symlink skipped+counted
    let mut cmp = StreamingCompare::new(true);
    cmp.finish_remote();
    let skipped = stream_local_compare(&base.to_string_lossy(), &[],
        &mut cmp, &|| false, &mut |_| {}).unwrap();
    #[cfg(unix)]
    assert_eq!(skipped, 1);
    let r = cmp.finish(skipped, false);
    assert_eq!(r.only_local_count, 2);
    assert_eq!(r.missing_empty_dir_count, 1);
    assert_eq!(r.missing_empty_dirs_sample, ["빈폴더"]);
    // cancel before walking
    let mut cmp = StreamingCompare::new(false);
    cmp.finish_remote();
    // (cancel is polled every 1024 entries; a tiny tree finishes
    // first — just ensure no panic either way)
    let _ = stream_local_compare(&base.to_string_lossy(), &[],
        &mut cmp, &|| true, &mut |_| {});
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn rclone_v21_bulk_caps() {
    // small: user concurrency untouched, no buffer override
    let c = bulk_caps(16, 100);
    assert_eq!((c.transfers, c.checkers, c.capped), (16, 16, false));
    assert!(c.buffer_size.is_none());
    // >10k: moderate cap
    let c = bulk_caps(16, 20_000);
    assert_eq!((c.transfers, c.checkers), (8, 8));
    assert_eq!(c.buffer_size, Some("4Mi"));
    // reported scale: v23 cap 8/8/4Mi, never raise user's choice
    let c = bulk_caps(16, 371_176);
    assert_eq!((c.transfers, c.checkers), (8, 8));
    assert_eq!(c.buffer_size, Some("4Mi"));
    assert!(c.capped);
    assert_eq!(bulk_caps(2, 371_176).transfers, 2);
    assert_eq!(bulk_caps(4, 387_892).checkers, 8);
    let f = rclone_bulk_copy_flags("missing", "size-time", true, 16, 371_176, 0.0);
    assert!(f.windows(2).any(|w| w == ["--transfers", "8"]));
    assert!(f.windows(2).any(|w| w == ["--checkers", "8"]));
    assert!(f.windows(2).any(|w| w == ["--buffer-size", "4Mi"]));
    assert!(f.contains(&"--ignore-existing".to_string()));
    let f = rclone_bulk_copy_flags("missing", "size-time", true, 16, 10, 0.0);
    assert!(f.windows(2).any(|w| w == ["--transfers", "16"]));
    assert!(!f.contains(&"--buffer-size".to_string()));
    assert!(!f.contains(&"--bwlimit".to_string()));
}

#[test]
fn rclone_v22_compare_one_transfer_and_bwlimit() {
    // User request: compare upload = 1 connection, 1.5 MB/s.
    // Formatting/validation of the rclone --bwlimit value.
    assert_eq!(format_bwlimit_mbps(1.5).as_deref(), Some("1.5M"));
    assert_eq!(format_bwlimit_mbps(2.0).as_deref(), Some("2M"));
    assert_eq!(format_bwlimit_mbps(0.1).as_deref(), Some("0.1M"));
    assert_eq!(format_bwlimit_mbps(12.25).as_deref(), Some("12.25M"));
    assert_eq!(format_bwlimit_mbps(0.0), None); // unlimited
    assert_eq!(format_bwlimit_mbps(-3.0), None);
    assert_eq!(format_bwlimit_mbps(f64::NAN), None);
    assert_eq!(format_bwlimit_mbps(0.01).as_deref(), Some("0.1M"));
    assert_eq!(format_bwlimit_mbps(5000.0).as_deref(), Some("1000M"));
    assert_eq!(sanitize_bwlimit_mbps(1.5), 1.5);
    // 1 chosen transfer wins even on the huge reported set,
    // and checkers drop to 1 with it (low memory).
    let c = bulk_caps(1, 371_176);
    assert_eq!((c.transfers, c.checkers), (1, 1));
    assert_eq!(c.buffer_size, Some("4Mi"));
    // Picking 8 on a huge set is allowed (v23 cap), checkers 8.
    let c = bulk_caps(8, 371_176);
    assert_eq!((c.transfers, c.checkers), (8, 8));
    // Small set: chosen transfers, checkers follow, no buffer cap.
    let c = bulk_caps(2, 100);
    assert_eq!((c.transfers, c.checkers, c.capped), (2, 2, false));
    let f = rclone_bulk_copy_flags(
        "missing", "size-time", true, 1, 371_176, 1.5);
    assert!(f.windows(2).any(|w| w == ["--transfers", "1"]));
    assert!(f.windows(2).any(|w| w == ["--checkers", "1"]));
    assert!(f.windows(2).any(|w| w == ["--bwlimit", "1.5M"]));
    assert!(f.windows(2).any(|w| w == ["--buffer-size", "4Mi"]));
    assert!(f.contains(&"--ignore-existing".to_string()));
    // Unlimited: no --bwlimit flag at all.
    let f = rclone_bulk_copy_flags(
        "different", "size-time", true, 1, 10, 0.0);
    assert!(!f.contains(&"--bwlimit".to_string()));
}

#[test]
fn v23_remote_path_dedup_and_drive_flags() {
    // The reported duplicate: already inside mnt-date, selected
    // folder also mnt-date.
    assert_eq!(remote_join_dedup("mnt-date", "mnt-date"), "mnt-date");
    assert_eq!(remote_join_dedup("gdrive:mnt-date/", "mnt-date"), "mnt-date");
    assert_eq!(remote_join_dedup("a/mnt-date", "mnt-date/sub"), "a/mnt-date/sub");
    assert_eq!(remote_join_dedup("mnt-date", "other"), "mnt-date/other");
    assert_eq!(remote_join_dedup("", "mnt-date"), "mnt-date");
    assert_eq!(remote_join_dedup("mnt-date", ""), "mnt-date");
    assert!(compare_strip_prefix("mnt-date", &["mnt-date".into()]));
    assert!(compare_strip_prefix("a/mnt-date", &["mnt-date".into()]));
    assert!(!compare_strip_prefix("mnt-date",
        &["mnt-date".into(), "x".into()]));
    assert!(!compare_strip_prefix("other", &["mnt-date".into()]));
    // 387,892 files, chosen 4: transfers stay 4 (displayed),
    // checkers 8, buffer 4Mi, no bwlimit, drive chunk on drive.
    let f = rclone_bulk_copy_flags_ex(
        "missing", "size-time", true, 4, 387_892, 0.0, true);
    assert!(f.windows(2).any(|w| w == ["--transfers", "4"]));
    assert!(f.windows(2).any(|w| w == ["--checkers", "8"]));
    assert!(f.windows(2).any(|w| w == ["--buffer-size", "4Mi"]));
    assert!(f.windows(2).any(|w| w == ["--drive-chunk-size", "64M"]));
    assert!(!f.contains(&"--bwlimit".to_string()));
    let f = rclone_bulk_copy_flags_ex(
        "missing", "size-time", true, 4, 387_892, 0.0, false);
    assert!(!f.contains(&"--drive-chunk-size".to_string()));
}

#[test]
fn rclone_v24_active_files_and_diagnostics() {
    // Simulated stats block: 4 concurrent files inside one bulk
    // process must parse into 4 active rows with speeds.
    let block = [
        "Transferred:   1.500 MiB / 900 MiB, 0%, 62 KiB/s, ETA 4h",
        "Transferred:            120 / 387892, 0%",
        "Checks:            5000 / 387892, 1%",
        "Transferring:",
        " * a/one.db:  45% /3.052Gi, 9Mi/s, 1m",
        " * b/two: file.txt:  10% /20Mi, 62Ki/s, 5m",
        "2026/12/25 21:15:00 NOTICE:  * c/three.bin:  99% /1Mi, 3Ki/s, 1s",
        " * d/four.dat:   0% /0, 0/s, -",
        "Errors:                 2",
    ];
    let active: Vec<_> = block.iter()
        .filter_map(|l| parse_transferring_line(l)).collect();
    assert_eq!(active.len(), 4);
    assert_eq!(active[0].name, "a/one.db");
    assert_eq!(active[0].speed_bps, 9 * 1024 * 1024);
    assert_eq!(active[1].name, "b/two: file.txt");
    assert_eq!(active[1].speed_bps, 62 * 1024);
    assert_eq!(active[2].speed_bps, 3 * 1024);
    assert_eq!(parse_checks_line(block[2]), Some((5000, 387892)));
    assert_eq!(parse_errors_line(block[8]), Some(2));
    assert_eq!(classify_rclone_message(
        "ERROR : file: Failed to copy: googleapi: Error 403: rateLimitExceeded"),
        Some("quota"));
    assert_eq!(classify_rclone_message("NOTICE: Retrying in 5s"), Some("retry"));
    assert_eq!(classify_rclone_message(block[4]), None);
    // Flags: no --progress static block, stats carry file lines.
    let f = rclone_transfer_flags_conc(true, false, 4);
    assert!(!f.contains(&"--progress".to_string()));
    assert!(f.windows(2).any(|w| w == ["--stats", "500ms"]));
}

#[test]
fn rclone_v25_eta_checking_phase() {
    // User case: 387,892 files, checking phase — byte line ETA
    // must survive parsing (v24 dropped it in the backend emit)
    // and day-scale ETAs parse too.
    let b = parse_progress_line(
        "Transferred:   1.500 MiB / 900 MiB, 0%, 3 KiB/s, ETA 1d2h3m").unwrap();
    assert_eq!(b.eta_secs, Some(86400 + 2 * 3600 + 3 * 60));
    assert_eq!(b.bytes_total, Some(900 * 1024 * 1024));
    let f = parse_progress_line(
        "Transferred:            120 / 387892, 0%").unwrap();
    assert_eq!(f.files_total, Some(387892));
    assert_eq!(parse_checks_line("Checks: 5000 / 387892, 1%"),
        Some((5000, 387892)));
    let a = parse_transferring_line(
        " * a/one.db:  45% /3.052Gi, 9Mi/s, 1m").unwrap();
    assert_eq!(a.eta_secs, Some(60));
    let none = parse_progress_line(
        "Transferred:   0 B / 900 MiB, 0%, 0 B/s, ETA -").unwrap();
    assert_eq!(none.eta_secs, None);
}

#[test]
fn v25_normal_rclone_flags_honour_concurrency() {
    let f = rclone_transfer_flags_conc(true, false, 4);
    assert!(f.windows(2).any(|w| w == ["--transfers", "4"]));
    assert!(f.windows(2).any(|w| w == ["--checkers", "8"]));
    let f = rclone_transfer_flags_conc(true, true, 1);
    assert!(f.windows(2).any(|w| w == ["--transfers", "1"]));
    assert!(f.contains(&"--ignore-existing".to_string()));
}

#[test]
fn v25_copied_line_and_verbose_flags() {
    assert_eq!(parse_copied_line(
        "2026/12/25 21:15:00 INFO  : 하위 01/파일 0001.bin: Copied (new)"),
        Some("하위 01/파일 0001.bin".to_string()));
    assert_eq!(parse_copied_line(
        "INFO  : a/b: c.txt: Copied (replaced existing)"),
        Some("a/b: c.txt".to_string()));
    assert!(parse_copied_line("Transferred: 1 / 1, 100%").is_none());
    assert!(rclone_transfer_flags_conc(true, false, 16)
        .contains(&"-v".to_string()));
    let f = rclone_bulk_copy_flags_ex("missing", "size-time",
        true, 16, 387_892, 0.0, true);
    assert!(f.windows(2).any(|w| w == ["--transfers", "8"])); // bulk cap
    assert!(f.contains(&"-v".to_string()));
}

#[test]
fn v27_single_huge_file_and_share() {
    // 동시 4: transfers/checkers/multi-thread/order-by/drive chunk.
    let f = rclone_transfer_flags_conc_ex(true, false, 4, true);
    assert!(f.windows(2).any(|w| w == ["--transfers", "4"]));
    assert!(f.windows(2).any(|w| w == ["--checkers", "8"]));
    assert!(f.windows(2).any(|w| w == ["--multi-thread-streams", "4"]));
    assert!(f.windows(2).any(|w| w == ["--multi-thread-cutoff", "64Mi"]));
    assert!(f.windows(2).any(|w| w == ["--order-by", "size,mixed,50"]));
    assert!(f.windows(2).any(|w| w == ["--drive-chunk-size", "64M"]));
    // Non-drive: no drive flag (other backends reject it).
    let f = rclone_transfer_flags_conc_ex(true, false, 4, false);
    assert!(!f.contains(&"--drive-chunk-size".to_string()));
    // Bulk compare upload gets the same treatment.
    let f = rclone_bulk_copy_flags_ex("missing", "size-time",
        true, 4, 387_892, 0.0, true);
    assert!(f.windows(2).any(|w| w == ["--multi-thread-streams", "4"]));
    assert!(f.windows(2).any(|w| w == ["--order-by", "size,mixed,50"]));
    // Share split: 4 items at 동시 4 -> 1 each; 2 items -> 2 each;
    // checkers never drop below transfers.
    let base = rclone_transfer_flags_conc_ex(true, false, 4, true);
    let one = rclone_flags_for_share(&base, 1);
    assert!(one.windows(2).any(|w| w == ["--transfers", "1"]));
    assert!(one.windows(2).any(|w| w == ["--multi-thread-streams", "1"]));
    let two = rclone_flags_for_share(&base, 2);
    assert!(two.windows(2).any(|w| w == ["--transfers", "2"]));
    assert!(two.windows(2).any(|w| w == ["--checkers", "8"]));
    // Exact argv log line, spaces quoted.
    let line = format_rclone_args(&["rclone".into(), "copy".into(),
        "/mnt/my files".into(), "gdrive:a".into(),
        "--transfers".into(), "4".into()]);
    assert_eq!(line,
        "rclone copy \"/mnt/my files\" gdrive:a --transfers 4");
}

#[test]
fn compare_v32_listing_only_never_transfers() {
    // "비교만 하기" must only list remote metadata: the compare
    // command is lsjson and contains no transfer verb or
    // content-download flag, in both flag variants.
    for no_mimetype in [true, false] {
        let args = compare_lsjson_args("gdrive:mnt-date", no_mimetype);
        assert_eq!(args[0], "lsjson");
        assert!(args.contains(&"--recursive".to_string()));
        assert_eq!(args.last().unwrap(), "gdrive:mnt-date");
        for banned in ["copy", "sync", "move", "copyto", "moveto",
                       "delete", "purge", "mkdir", "check",
                       "--download", "--hash", "--transfers"] {
            assert!(!args.iter().any(|a| a == banned),
                "compare args must not contain {banned}: {args:?}");
        }
    }
    assert!(compare_lsjson_args("gdrive:x", true)
        .contains(&"--no-mimetype".to_string()));
    assert!(!compare_lsjson_args("gdrive:x", false)
        .contains(&"--no-mimetype".to_string()));
}

#[test]
fn v33_ssh_config_and_validation() {
    let hosts = parse_ssh_config("Host web prod\n HostName 192.168.0.82\n User z\n Port 2222\n IdentityFile ~/.ssh/id_ed25519\n ProxyJump bastion\nHost *\n User nobody\nHost db\n HostName db.local\n");
    assert_eq!(hosts.len(), 3);
    assert_eq!(hosts[0].alias, "web");
    assert_eq!(hosts[0].port, 2222);
    assert_eq!(hosts[0].proxy_jump, "bastion");
    assert_eq!(hosts[2].host_name, "db.local");
    assert!(check_jump_host("z@bastion:22,relay").is_ok());
    assert!(check_jump_host("-oProxyCommand=x").is_err());
    assert!(check_identity_file("-bad").is_err());
    assert_eq!(check_chmod_mode("755").unwrap(), "755");
    assert!(check_chmod_mode("999").is_err());
    assert!(check_chmod_mode("rwxr-xr-x").is_err());
}

#[test]
fn v33_sync_plan_bidirectional_conflicts_and_deletes() {
    let e = |p: &str, s: i64, m: i64| CompareEntry { path: p.into(), size_bytes: s, modified_secs: m };
    let local = vec![e("new.txt", 3, 100), e("both.txt", 5, 200), e("conflict.txt", 5, 100), e("skip.tmp", 1, 100)];
    let remote = vec![e("old.txt", 4, 100), e("both.txt", 4, 100), e("conflict.txt", 9, 101)];
    let plan = sync_plan(&local, &remote, "bidirectional", true, &["*.tmp".into()]);
    assert_eq!(plan.upload, vec!["both.txt", "new.txt"]);
    assert_eq!(plan.download, vec!["old.txt"]);
    assert_eq!(plan.conflicts, vec!["conflict.txt"]);
    assert!(plan.delete_remote.is_empty() && plan.delete_local.is_empty());
    let up = sync_plan(&local, &remote, "upload", true, &[]);
    assert_eq!(up.delete_remote, vec!["old.txt"]);
    let down = sync_plan(&local, &remote, "download", true, &[]);
    assert!(down.delete_local.contains(&"new.txt".to_string()));
}

#[test]
fn v36_selected_files_skip_dest_check_and_timeouts() {
    let base = rclone_transfer_flags_conc_ex(true, false, 4, true);
    assert!(base.windows(2).any(|w| w == ["--contimeout", "30s"]));
    assert!(base.windows(2).any(|w| w == ["--timeout", "120s"]));
    let f = rclone_flags_no_check_dest(base.clone(), true, false);
    assert!(f.contains(&"--no-check-dest".to_string()));
    assert!(!rclone_flags_no_check_dest(base.clone(), false, false)
        .contains(&"--no-check-dest".to_string()));
    assert!(!rclone_flags_no_check_dest(base, true, true)
        .contains(&"--no-check-dest".to_string()));
    let bulk = rclone_bulk_copy_flags_ex("different", "time", true, 4, 10, 0.0, true);
    assert!(bulk.windows(2).any(|w| w == ["--timeout", "120s"]));
}
