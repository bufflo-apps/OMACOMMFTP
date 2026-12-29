// Memory bench for the reported compare scale:
// same 37,191 · only-local 371,176 · remote-only 106,419 ·
// missing empty folders 56,424 (local 408,367 files,
// remote 143,610 files).
//   compare_bench old   -> v20 path: full lsjson text +
//                          serde_json::Value tree + local/remote
//                          Vecs + HashMap/HashSet indexes
//   compare_bench new   -> v21 streaming parser + sorted remote
//                          index + on-the-fly local classify
// Run under /usr/bin/time -v and compare Maximum resident set.
use omacommftp_core::*;

const SAME: usize = 37_191;
const ONLY_LOCAL: usize = 371_176;
const ONLY_REMOTE: usize = 106_419;
const EMPTY_DIRS: usize = 56_424;

fn local_path(i: usize) -> String {
    format!("폴더{}/하위{}/파일{i}.bin", i % 5000, i % 97)
}
fn remote_only_path(i: usize) -> String {
    format!("원격폴더{}/파일{i}.bin", i % 3000)
}

fn old() {
    // local Vec (v20 local_compare_scope)
    let mut local: Vec<CompareEntry> = (0..ONLY_LOCAL)
        .map(|i| CompareEntry { path: local_path(i),
            size_bytes: 100, modified_secs: 1000 })
        .collect();
    local.extend((0..SAME).map(|i| CompareEntry {
        path: format!("same{i}.txt"), size_bytes: 10,
        modified_secs: 1000 }));
    let local_dirs: Vec<String> =
        (0..EMPTY_DIRS).map(|i| format!("빈폴더{i}")).collect();
    // full lsjson text (v20 run_capture_cancellable)
    let mut text = String::with_capacity(20_000_000);
    text.push('[');
    for i in 0..ONLY_REMOTE {
        text.push_str(&format!(
            "{{\"Path\":\"{}\",\"Name\":\"파일{i}.bin\",\"Size\":50,\"ModTime\":\"2026-12-23T11:00:00.000Z\",\"IsDir\":false}},",
            remote_only_path(i)));
    }
    for i in 0..SAME {
        text.push_str(&format!(
            "{{\"Path\":\"same{i}.txt\",\"Name\":\"same{i}.txt\",\"Size\":10,\"ModTime\":\"2026-12-23T11:00:00.000Z\",\"IsDir\":false}},"));
    }
    text.pop();
    text.push(']');
    println!("lsjson text: {} MB", text.len() / 1_000_000);
    // Value tree + remote Vec (v20 parse_lsjson_recursive_and_dirs)
    let (remote, remote_dirs) =
        parse_lsjson_recursive_and_dirs(&text).unwrap();
    let r = compare_summary(&local, &remote, &local_dirs,
        &remote_dirs, true, false);
    println!("old: same={} only_local={} only_remote={} empty={}",
        r.same_count, r.only_local_count, r.only_remote_count,
        r.missing_empty_dir_count);
    // keep everything alive until after the print, like v20 did
    std::hint::black_box((&text, &local, &remote));
}

fn new() {
    let mut cmp = StreamingCompare::new(true);
    // stream generated lsjson in ~64KB chunks, never holding it
    let mut parser = LsjsonStreamParser::new();
    let mut chunk = String::with_capacity(70_000);
    chunk.push('[');
    let mut feed = |cmp: &mut StreamingCompare,
                    parser: &mut LsjsonStreamParser,
                    chunk: &mut String| {
        for e in parser.feed(chunk.as_bytes()).unwrap() {
            cmp.add_remote(e).unwrap();
        }
        chunk.clear();
    };
    for i in 0..ONLY_REMOTE {
        chunk.push_str(&format!(
            "{{\"Path\":\"{}\",\"Name\":\"파일{i}.bin\",\"Size\":50,\"ModTime\":\"2026-12-23T11:00:00.000Z\",\"IsDir\":false}},",
            remote_only_path(i)));
        if chunk.len() > 65_536 { feed(&mut cmp, &mut parser, &mut chunk); }
    }
    for i in 0..SAME {
        chunk.push_str(&format!(
            "{{\"Path\":\"same{i}.txt\",\"Name\":\"same{i}.txt\",\"Size\":10,\"ModTime\":\"2026-12-23T11:00:00.000Z\",\"IsDir\":false}},"));
        if chunk.len() > 65_536 { feed(&mut cmp, &mut parser, &mut chunk); }
    }
    chunk.pop();
    chunk.push(']');
    feed(&mut cmp, &mut parser, &mut chunk);
    parser.finish().unwrap();
    cmp.finish_remote();
    for i in 0..EMPTY_DIRS {
        cmp.add_local_dir(&format!("빈폴더{i}"));
    }
    for i in 0..ONLY_LOCAL {
        cmp.add_local_file(&local_path(i), 100, 1000).unwrap();
    }
    for i in 0..SAME {
        cmp.add_local_file(&format!("same{i}.txt"), 10, 1000).unwrap();
    }
    let r = cmp.finish(0, false);
    println!("new: same={} only_local={} only_remote={} empty={}",
        r.same_count, r.only_local_count, r.only_remote_count,
        r.missing_empty_dir_count);
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("old") => old(),
        _ => new(),
    }
}
