"use strict";
/* OMA-Commander v33 frontend (CommanderFTP v13 + CommanderRclone v6 merged: SSH/FTP/Rclone in one app).
   SSH/FTP connection, bookmarks and parallel transfers brought from
   BuffloExplorer v29 (remotePanel + ftp_ssh.rs + bookmarks.rs) and
   packaged as a commander-style two-pane app (separate from OMA SCP).
   Nothing connects automatically: Connect / bookmark click / transfer
   buttons start everything. Delete and overwrite preview + confirm.
   Passwords live only in the 0600 bookmark file; never logged here. */

const THEMES = ["black", "dark-green", "navy", "dark-gray", "caramel",
  "light-gray", "slate", "beige-pink", "lavender", "clean-white"];
const CONCURRENCIES = [1, 2, 4, 8, 12, 16];

/* ---------- pure helpers (node-tested) ---------- */
function escapeHtml(s) {
  return String(s ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;")
    .replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}
function remoteJoin(dir, name, protoName) {
  const d = String(dir || "").trim();
  if (!d) return name; // rclone root-relative (ssh/ftp dirs are ~ or /)
  if (d === "~") return "~/" + name;
  if (d === "/") return "/" + name;
  return d.replace(/\/+$/, "") + "/" + name;
}
function remoteParent(path) {
  const raw = String(path || "").trim();
  if (!raw) return ""; // rclone root
  if (raw === "/") return "/";
  const p = raw.replace(/\/+$/, "");
  if (!p || p === "~") return "~";
  const i = p.lastIndexOf("/");
  if (i < 0) return "~";
  if (i === 0) return "/";
  return p.slice(0, i);
}
function localParent(path) {
  const p = String(path || "").replace(/\/+$/, "");
  if (!p || p === "/") return "/";
  const i = p.lastIndexOf("/");
  return i <= 0 ? "/" : p.slice(0, i);
}
function baseName(path) {
  return String(path || "").replace(/\/+$/, "").split("/").pop() || "";
}
/* Parse a human size column ("1.2 MB", "123") back to bytes; 0 = unknown. */
function parseSize(s) {
  const m = String(s || "").trim().replace(/,/g, "")
    .match(/^([\d.]+)\s*([KMGT]I?B?|B)?$/i);
  if (!m) return 0;
  const unit = (m[2] || "").toUpperCase().replace("I", "");
  const mult = { "": 1, B: 1, K: 1024, KB: 1024, M: 1024 ** 2, MB: 1024 ** 2,
    G: 1024 ** 3, GB: 1024 ** 3, T: 1024 ** 4, TB: 1024 ** 4 };
  return Math.round(parseFloat(m[1]) * (mult[unit] || 1));
}
/* Exact byte count of a listing item (backend size_bytes, v4);
   falls back to parsing the size column. */
function itemBytes(item) {
  const exact = Number(item?.size_bytes);
  return Number.isFinite(exact) && exact > 0 ? exact : parseSize(item?.size);
}
/* Size column always with a unit (B/KB/MB/GB), never a bare number:
   remote listings arrive as raw bytes ("1234567"). */
function displaySize(item) {
  if (!item || item.is_dir) return "";
  const bytes = itemBytes(item);
  return bytes > 0 ? fmtBytes(bytes) : (item.size ? fmtBytes(parseSize(item.size)) : "0 B");
}
function fmtBytes(n) {
  if (!n) return "0 B";
  const u = ["B", "KB", "MB", "GB", "TB"]; let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n >= 100 ? Math.round(n) : n.toFixed(1)} ${u[i]}`;
}

/* v11: pane sorting. Click Name/Size/Modified header; click again
   reverses. Folders stay first (commander style) so navigation does
   not scatter; within folders/files the chosen key orders them.
   Size uses exact bytes (size_bytes), not the display string. */
function sortItems(items, key, dir) {
  const d = dir === -1 ? -1 : 1;
  const nameCmp = (a, b) => String(a.name || "").localeCompare(
    String(b.name || ""), undefined, { numeric: true, sensitivity: "base" });
  return [...items].sort((a, b) => {
    if (!!a.is_dir !== !!b.is_dir) return a.is_dir ? -1 : 1;
    let c = 0;
    if (key === "size") c = itemBytes(a) - itemBytes(b);
    else if (key === "modified") {
      const ta = Date.parse(a.modified || ""), tb = Date.parse(b.modified || "");
      c = Number.isFinite(ta) && Number.isFinite(tb) ? ta - tb
        : String(a.modified || "").localeCompare(String(b.modified || ""));
    } else c = nameCmp(a, b);
    return (c || nameCmp(a, b)) * d;
  });
}
/* v11: one row per selected file/folder in the transfer window.
   Percent is byte-based when the item size is known; a folder with
   unknown bytes falls back to completed inner-file count. */
function fileProgressPercent(totalBytes, doneBytes, totalCount, doneCount, unknown) {
  const tb = Math.max(0, Number(totalBytes) || 0);
  const db = Math.max(0, Number(doneBytes) || 0);
  const tc = Math.max(0, Math.trunc(Number(totalCount) || 0));
  const dc = Math.max(0, Math.trunc(Number(doneCount) || 0));
  if (tb > 0 && !unknown) return Math.min(100, Math.round(db / tb * 1000) / 10);
  if (tc > 0) return Math.min(100, Math.round(dc / tc * 100));
  return 0;
}
/* One aggregate progress for the whole transfer batch (active + queued),
   never a separate bar per file. Percent is byte-based when every item size
   is known; if folders make the byte total partial, count-based percent is
   the honest whole-batch figure. */
function transferSummary(totalBytes, totalCount, doneBytes, doneCount, unknownCount) {
  const tb = Math.max(0, Number(totalBytes) || 0);
  const tc = Math.max(0, Math.trunc(Number(totalCount) || 0));
  const db = Math.min(tb, Math.max(0, Number(doneBytes) || 0));
  const dc = Math.min(tc, Math.max(0, Math.trunc(Number(doneCount) || 0)));
  const unknown = Math.max(0, Math.trunc(Number(unknownCount) || 0));
  // v8: one decimal for byte percent, so a multi-GB file visibly
  // moves (12.3%) instead of sitting on whole numbers.
  const percent = tc === 0 ? 0
    : (tb > 0 && unknown === 0 ? Math.round(db / tb * 1000) / 10
      : Math.round(dc / tc * 100));
  return { totalBytes: tb, totalCount: tc, doneBytes: db, doneCount: dc,
    remainBytes: Math.max(0, tb - db), remainCount: Math.max(0, tc - dc),
    unknownCount: unknown, percent: Math.min(100, Math.max(0, percent)) };
}
/* Names that would be overwritten at the destination. */
function findConflicts(names, existingNames) {
  const existing = new Set(existingNames);
  return names.filter((n) => existing.has(n));
}
/* Merge imported bookmarks, skipping same kind/host/port/user/path. */
function mergeBookmarks(existing, imported) {
  const key = (b) => [b.host || "", b.remote || "", b.port || "", b.user || "", b.path || ""].join("|");
  const seen = new Set(existing.map(key));
  const added = [];
  for (const b of imported) {
    if (!b || (!b.host && !b.remote) || seen.has(key(b))) continue;
    seen.add(key(b));
    added.push(b);
  }
  return { merged: existing.concat(added), added };
}
/* Multi-select (v18 sticky selection, default ON): plain click
   ADDS the row to the existing selection; clicking an already
   selected row toggles only that one off. A then B then C = 3
   selected, nothing else is cleared. Checkbox/Ctrl+click toggle
   the same way, Shift+click ADDS the anchor range, right-click
   adds (or keeps) without clearing. With sticky OFF (toolbar
   '선택 유지' toggle) plain click is the classic single-select
   and Shift replaces with the range. Works on the visible
   (filtered) names so files and folders mix in both panes. */
function nextSelection(names, selected, anchorName, index, mods) {
  const sel = new Set(selected);
  const name = names[index];
  if (name === undefined) return { selected: sel, anchor: anchorName };
  const anchorIdx = names.indexOf(anchorName);
  if (mods.shift && anchorIdx >= 0) {
    if (!mods.ctrl && !mods.sticky) sel.clear();
    const [a, b] = [Math.min(anchorIdx, index), Math.max(anchorIdx, index)];
    for (let k = a; k <= b; k++) sel.add(names[k]);
    return { selected: sel, anchor: anchorName };
  }
  if (mods.right) { sel.add(name); return { selected: sel, anchor: name }; }
  if (mods.ctrl || mods.checkbox || mods.sticky) {
    sel.has(name) ? sel.delete(name) : sel.add(name);
    return { selected: sel, anchor: name };
  }
  return { selected: new Set([name]), anchor: name };
}
/* v18 drag-select: union of the selection captured BEFORE
   mousedown with the swept range (sticky/Ctrl); classic mode
   replaces with the range only. */
function dragSelection(names, base, startIdx, endIdx, additive) {
  const [a, b] = [Math.min(startIdx, endIdx), Math.max(startIdx, endIdx)];
  const range = names.slice(a, b + 1);
  return additive ? new Set([...base, ...range]) : new Set(range);
}
function defaultPort(proto) { return proto === "ftp" ? 21 : 22; }
function defaultRemotePath(proto) {
  return proto === "ftp" ? "/" : proto === "rclone" ? "" : "~";
}
/* rclone path normalize (from CommanderRclone v2): a pasted spec
   ("gdrive:download"), "~/download", "./download", "//" and ".."
   all fold to the plain root-relative path. */
function normalizeRemotePath(path, remote) {
  let p = String(path || "").trim().replace(/\\/g, "/");
  const r = String(remote || "").trim().replace(/:+$/, "");
  if (r && p.startsWith(r + ":")) p = p.slice(r.length + 1);
  const parts = [];
  for (const seg of p.split("/")) {
    if (!seg || seg === "." || seg === "~") continue;
    if (seg === "..") parts.pop(); else parts.push(seg);
  }
  return parts.join("/");
}
/* Upload destination for a selected item: dest already ending
   in the item's name does not get it appended again
   ("mnt-date" + "mnt-date" = "mnt-date", v23 duplicate-path
   fix; mirrors core remote_join_dedup). */
function uploadDestPath(dest, name) {
  const d = normalizeRemotePath(dest, "");
  const n = normalizeRemotePath(name, "");
  if (!d || !n) return d || n;
  const last = d.split("/").pop();
  const [first, ...rest] = n.split("/");
  if (last === first) return rest.length ? `${d}/${rest.join("/")}` : d;
  return `${d}/${n}`;
}
/* v20 compare summary model. The backend sends counts/bytes +
   small samples only (v19 sent all 371,176 only-local + 106,419
   only-remote + 56,424 empty-dir entries to JS, which then
   mapped/reduced over them and froze the modal). "missing" =
   only-local only, existing remote files are never overwritten
   even when different; "different" = only-local + different.
   Remote-only files are never deleted. */
function fmtCount(n) {
  return Math.max(0, Math.trunc(Number(n) || 0)).toLocaleString("en-US");
}
function compareModel(result) {
  const r = result || {};
  const num = (v) => Math.max(0, Number(v) || 0);
  const m = {
    sameCount: num(r.same_count), sameBytes: num(r.same_bytes),
    missingCount: num(r.only_local_count),
    missingBytes: num(r.only_local_bytes),
    differentCount: num(r.different_count),
    differentBytes: num(r.different_bytes),
    onlyRemoteCount: num(r.only_remote_count),
    onlyRemoteBytes: num(r.only_remote_bytes),
    emptyDirCount: num(r.missing_empty_dir_count),
    skipped: num(r.skipped),
  };
  m.uploadCount = num(r.upload_count) || m.missingCount + m.differentCount;
  m.uploadBytes = num(r.upload_bytes) || m.missingBytes + m.differentBytes;
  m.huge = m.uploadCount > 10000 || m.emptyDirCount > 10000;
  return m;
}
/* v21 adaptive bulk caps (mirrors core bulk_caps): huge
   compare uploads cap rclone transfers/checkers + buffer so
   rclone itself does not balloon; small sets keep user choice.
   v22: checkers never exceed the chosen transfers, so the
   compare default of 1 transfer also means 1 checker. */
function bulkCaps(userConcurrency, totalCount) {
  const user = Math.min(16, Math.max(1, Math.trunc(Number(userConcurrency) || 1)));
  const n = Math.max(0, Number(totalCount) || 0);
  if (n > 50000) { const tr = Math.min(user, 8);
    return { transfers: tr, checkers: user <= 1 ? 1 : 8,
      bufferSize: "4Mi", capped: true }; }
  if (n > 10000) { const tr = Math.min(user, 8);
    return { transfers: tr, checkers: Math.min(tr, 8),
      bufferSize: "4Mi", capped: true }; }
  return { transfers: user, checkers: Math.min(user, 16),
    bufferSize: null, capped: false };
}
/* Compare-upload controls (modal, persisted): simultaneous
   transfers 1/2/4/8 (default 4) and speed limit MB/s (default
   0 = unlimited). These apply to compare uploads ONLY — normal
   FTP/SSH/rclone upload/download use settings.concurrency.
   v22 wrongly defaulted to 1 + 1.5 MB/s (a question about the
   current behaviour was misread as a change request) and v22's
   upload() even read compareTransfers, so normal uploads ran
   one at a time. v23 fixes both. */
const COMPARE_TRANSFER_CHOICES = [1, 2, 4, 8];
function normalizeCompareTransfers(v) {
  const n = Math.trunc(Number(v));
  if (!Number.isFinite(n) || n < 1) return 4;
  let best = 1;
  for (const c of COMPARE_TRANSFER_CHOICES) if (n >= c) best = c;
  return best;
}
function normalizeCompareBwlimit(v) {
  if (v === 0 || v === "0") return 0;
  const n = Number(v);
  if (!Number.isFinite(n) || n < 0) return 0;
  if (n === 0) return 0;
  return Math.round(Math.min(1000, Math.max(0.1, n)) * 100) / 100;
}
/* Normalized compare settings from a (possibly old/partial)
   settings object — old settings files get the defaults. */
function compareSettings(s) {
  return {
    compareTransfers: normalizeCompareTransfers(s?.compareTransfers),
    compareBwlimitMBps: normalizeCompareBwlimit(s?.compareBwlimitMBps),
  };
}
/* v23 one-time migration: a saved 1 + 1.5 pair is the default
   v22 imposed, not a choice the user made, so move it to the
   fast default 4 + unlimited once. Any other saved pair is a
   user choice and is respected. compareMigratedV23 is set when
   the user picks values in the modal, so deliberately choosing
   the safe preset later is never migrated away again. */
function migrateCompareSettings(s) {
  const cs = compareSettings(s);
  const imposed = cs.compareTransfers === 1 &&
    cs.compareBwlimitMBps === 1.5 && !(s && s.compareMigratedV23);
  return imposed
    ? { compareTransfers: 4, compareBwlimitMBps: 0, migrated: true }
    : { ...cs, migrated: false };
}
/* Normal (non-compare) upload/download concurrency: the
   transfer-header stepper value, default 16. */
function normalConcurrency(s) {
  return CONCURRENCIES.includes(s?.concurrency) ? s.concurrency : 16;
}
/* Seconds at the speed limit (rclone --bwlimit 1.5M is
   1.5 MiB/s); 0 when unlimited or size unknown. */
function estimateUploadSeconds(bytes, mbps) {
  const b = Math.max(0, Number(bytes) || 0);
  const limit = normalizeCompareBwlimit(mbps);
  if (!b || !limit) return 0;
  return b / (limit * 1024 * 1024);
}
function fmtEstimateDuration(seconds, lang) {
  const sec = Math.max(0, Number(seconds) || 0);
  if (!sec) return "";
  const ko = lang === "ko";
  if (sec < 3600) {
    const min = Math.max(1, Math.round(sec / 60));
    return ko ? `약 ${min}분` : `about ${min} min`;
  }
  const hours = sec / 3600;
  const h = hours >= 100 ? String(Math.round(hours))
    : String(Math.round(hours * 10) / 10).replace(/\.0$/, "");
  if (hours < 48) return ko ? `약 ${h}시간` : `about ${h} hours`;
  const days = String(Math.round(hours / 24 * 10) / 10).replace(/\.0$/, "");
  return ko ? `약 ${h}시간 (${days}일)` : `about ${h} hours (${days} days)`;
}

/* v25 ETA: never blank while a transfer is active. v24 parsed
   rclone's aggregate "ETA 4h" in core but dropped it in the
   backend emit, and the header only did remainBytes / 5s byte
   speed — during the checking phase (387,892 files) bytes do
   not move, speed is ~0, so ETA vanished. Now: backend ETA +
   rolling byte/file/check rates, combined with max() so small
   files (API-bound, not bandwidth-bound) are not absurd. */
function fmtEtaDuration(seconds, lang) {
  const sec = Math.max(0, Math.ceil(Number(seconds) || 0));
  const ko = lang === "ko";
  if (sec < 60) return ko ? `${sec}초` : `${sec}s`;
  const min = Math.round(sec / 60);
  if (min < 60) return ko ? `${min}분` : `${min}m`;
  const h = Math.floor(min / 60), m = min % 60;
  if (h < 48) return ko ? `${h}시간${m ? " " + m + "분" : ""}`
    : `${h}h${m ? " " + m + "m" : ""}`;
  const d = Math.floor(h / 24), rh = h % 24;
  return ko ? `${d}일${rh ? " " + rh + "시간" : ""}`
    : `${d}d${rh ? " " + rh + "h" : ""}`;
}
function seoulParts(ms) {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Seoul", year: "numeric", month: "2-digit",
    day: "2-digit", hour: "2-digit", minute: "2-digit",
    hourCycle: "h23" }).formatToParts(new Date(ms));
  const o = {};
  for (const x of parts) o[x.type] = Number(x.value);
  return o;
}
/* Expected finish clock in Asia/Seoul: 오늘/내일/모레 HH:MM,
   further out "12월 28일 03:42". */
function fmtEtaClock(nowMs, etaSecs, lang) {
  const ko = lang === "ko";
  const end = Number(nowMs) + Math.max(0, Number(etaSecs) || 0) * 1000;
  const a = seoulParts(nowMs), b = seoulParts(end);
  const dayMs = 86400000;
  const diff = Math.round((Date.UTC(b.year, b.month - 1, b.day) -
    Date.UTC(a.year, a.month - 1, a.day)) / dayMs);
  const hh = String(b.hour).padStart(2, "0");
  const mm = String(b.minute).padStart(2, "0");
  if (diff <= 0) return ko ? `오늘 ${hh}:${mm}` : `today ${hh}:${mm}`;
  if (diff === 1) return ko ? `내일 ${hh}:${mm}` : `tomorrow ${hh}:${mm}`;
  if (diff === 2) return ko ? `모레 ${hh}:${mm}` : `in 2 days ${hh}:${mm}`;
  return ko ? `${b.month}월 ${b.day}일 ${hh}:${mm}`
    : `${b.month}/${b.day} ${hh}:${mm}`;
}
/* Rolling rates from [ms, bytes, files, checks] samples.
   Windowed (caller keeps ~30s) so the ETA does not jitter. */
function rollingRates(samples) {
  const xs = (samples || []).filter((x) => Array.isArray(x));
  if (xs.length < 2) return { bytesPerSec: 0, filesPerSec: 0, checksPerSec: 0 };
  const [t0, b0, f0, c0] = xs[0];
  const [t1, b1, f1, c1] = xs[xs.length - 1];
  const dt = (t1 - t0) / 1000;
  if (!(dt > 0)) return { bytesPerSec: 0, filesPerSec: 0, checksPerSec: 0 };
  const rate = (a, b) => Math.max(0, ((Number(b) || 0) - (Number(a) || 0)) / dt);
  return { bytesPerSec: rate(b0, b1), filesPerSec: rate(f0, f1),
    checksPerSec: rate(c0, c1) };
}
/* Combined ETA. Returns {secs|null, kind, reason} where kind is
   "transfer" | "checking" | "calculating". Checking and
   transferring overlap in rclone, so overall = max, not sum. */
function estimateEta(input) {
  const x = input || {};
  const num = (v) => Math.max(0, Number(v) || 0);
  const remainBytes = num(x.remainBytes), remainFiles = num(x.remainFiles);
  const checksDone = num(x.checksDone);
  const checksTotal = num(x.checksTotal) || num(x.totalFiles);
  const remainChecks = Math.max(0, checksTotal - checksDone);
  const candidates = [];
  if (remainBytes > 0 && num(x.bytesPerSec) > 0)
    candidates.push({ secs: remainBytes / num(x.bytesPerSec), kind: "transfer" });
  if (remainFiles > 0 && num(x.filesPerSec) > 0)
    candidates.push({ secs: remainFiles / num(x.filesPerSec), kind: "transfer" });
  if (remainChecks > 0 && num(x.checksPerSec) > 0)
    candidates.push({ secs: remainChecks / num(x.checksPerSec), kind: "checking" });
  if (num(x.backendEtaSecs) > 0 && (remainBytes > 0 || remainFiles > 0))
    candidates.push({ secs: num(x.backendEtaSecs), kind: "transfer" });
  const checkSecs = remainChecks > 0 && num(x.checksPerSec) > 0
    ? remainChecks / num(x.checksPerSec) : null;
  if (!candidates.length) {
    const reason = remainChecks > 0 && checksDone >= 0 && num(x.checksPerSec) <= 0
        && num(x.bytesPerSec) <= 0 && num(x.filesPerSec) <= 0
      ? "checking-rate" : "speed";
    return { secs: null, kind: "calculating", reason, checkSecs };
  }
  candidates.sort((a, b) => b.secs - a.secs);
  return { secs: candidates[0].secs, kind: candidates[0].kind,
    reason: "", checkSecs };
}
/* EMA smoothing so the displayed ETA glides instead of jumping
   every stats tick; a fresh estimate replaces a missing one. */
function smoothEta(prev, next, alpha = 0.25) {
  const n = Number(next);
  if (!Number.isFinite(n) || n < 0) return prev ?? null;
  const p = Number(prev);
  if (!Number.isFinite(p) || p <= 0) return n;
  return p + (n - p) * Math.min(1, Math.max(0, alpha));
}
/* v27: header "전송 중 N개" counts FILES actually moving,
   not item rows. One selected folder is one row but --transfers
   4 moves 4 files inside it; v26 counted rows, so it always
   said 1 while 적용: 동시 4개. Preparing items (no stats yet)
   count as 1 each so the header never says 0 while working. */
function activeFileCount(states) {
  let n = 0;
  for (const st of states || []) {
    if (!["running", "preparing", "retrying"].includes(st.status)) continue;
    const active = (st.activeFiles || []).length;
    n += active > 0 ? active : 1;
  }
  return n;
}
/* v27: slots shown = concurrency, capped by files remaining —
   one huge file must not show 3 fake waiting slots. */
function slotCount(concurrency, activeLen, remainingFiles) {
  const conc = Math.min(16, Math.max(0, Math.trunc(Number(concurrency) || 0)));
  const remain = Math.max(0, Math.trunc(Number(remainingFiles) || 0));
  return Math.min(16, Math.max(activeLen || 0,
    remain > 0 ? Math.min(conc, remain) : conc));
}
/* v28 shared dynamic pool. v27 queued whole JOBS: pumpQueue ran
   one job at a time (jobRunning), so 2 files transferring at
   동시 4개 + 4 more added waited for the first job to finish
   even though 2 slots were free ("2개 전송에 4개를 추가하면,
   4개로 왜 안늘어나지?"). Now every item is a pool task and
   the limit is shared across jobs: adding items while running
   fills free slots immediately, each completion (or raising
   the stepper) pumps the next queued item. A plain file weighs
   1; an rclone folder weighs up to its inner file count (its
   --transfers runs inside one process) but starts with however
   many slots are free; a compare bulk upload is one fixed-
   weight task (its own transfers setting) that may wait for
   enough free slots while smaller items behind it fill gaps,
   and always runs when the pool is empty even if its weight
   exceeds the normal limit. share = per-file stream share
   (rclone multi-thread / FTP-SSH retry headroom) split across
   the tasks that will be active after this pump. */
function poolWeightCap(task) {
  const cap = Math.trunc(Number(task?.weightCap) || 1);
  return Math.min(16, Math.max(1, cap));
}
function poolPlan(queue, activeWeight, activeTasks, limit) {
  const lim = Math.min(16, Math.max(1, Math.trunc(Number(limit) || 1)));
  let used = Math.max(0, Math.trunc(Number(activeWeight) || 0));
  let free = lim - used;
  if (free <= 0 || !queue?.length) return [];
  const planned = Math.max(1, (Math.trunc(Number(activeTasks) || 0)) +
    Math.min(queue.length, Math.max(1, free)));
  const share = Math.max(1, Math.floor(lim / planned));
  const out = [];
  for (let i = 0; i < queue.length && free > 0; i++) {
    const cap = poolWeightCap(queue[i]);
    // v30: a folder/bulk task must start with its FULL weight
    // (min(cap, limit)). Starting it with whatever slots happened
    // to be free pinned --transfers to 1 for the whole folder
    // (user: 동시 4개인데 왜 4개로 안 올려?). It waits for the
    // running items to finish; later items do not jump ahead of
    // it, or the slots would never all free up.
    const need = Math.min(cap, lim);
    if (cap > 1 && need > free && used > 0) break;
    const weight = cap > 1 ? need : 1;
    out.push({ index: i, weight, share });
    used += weight; free -= weight;
  }
  return out;
}
/* v26 single-flight: concurrent calls with the same key share
   ONE in-flight promise (one backend call, one set of log
   lines); the key frees when it settles, so a later intentional
   refresh really re-lists. v25 double-click fired openItem from
   BOTH mousedown(detail=2) and dblclick, so the same folder was
   listed twice ("목록 가져오는 중…" x2, "mnt-date — 18" x2). */
function createSingleFlight() {
  const pending = new Map();
  return {
    run(key, fn) {
      const hit = pending.get(key);
      if (hit) return hit;
      const promise = Promise.resolve().then(fn);
      pending.set(key, promise);
      const clear = () => { if (pending.get(key) === promise)
        pending.delete(key); };
      promise.then(clear, clear);
      return promise;
    },
    has(key) { return pending.has(key); },
    size() { return pending.size; },
  };
}
/* v26 double-open guard: the same item opened again within the
   window is the second half of one double-click (mousedown
   detail=2 + dblclick), not a new intent. Applies to folders
   (duplicate listing) and files (duplicate transfer). */
function isDuplicateOpen(last, key, now, windowMs = 700) {
  return !!last && last.key === key &&
    now - last.at >= 0 && now - last.at < windowMs;
}
/* Rename: one name only, no slash/dot segments (mirrors core check). */
function validNewName(name) {
  const n = String(name || "").trim();
  return !!n && n !== "." && n !== ".." && !n.includes("/") && !n.includes("\\");
}


/* v15: bookmark search matches name/host/remote/user/path; the
   manager keeps the ORIGINAL index so edit/delete/connect act on
   the right bookmark even while filtered. */
function bookmarkMatches(b, q) {
  const needle = String(q || "").trim().toLowerCase();
  if (!needle) return true;
  return [b?.name, b?.host, b?.remote, b?.user, b?.path]
    .some((v) => String(v || "").toLowerCase().includes(needle));
}
/* v16: invert selection over the visible names. */
function invertSelection(names, selected) {
  const sel = new Set(selected);
  const out = new Set();
  for (const n of names) if (!sel.has(n)) out.add(n);
  return out;
}
function clampFontSize(n) {
  const v = Math.round(Number(n) || 12);
  return Math.min(16, Math.max(10, v));
}
function stepConcurrency(cur, dir) {
  const list = [1, 2, 4, 8, 12, 16];
  let i = list.indexOf(cur);
  if (i < 0) i = list.findIndex((x) => x >= cur);
  if (i < 0) i = list.length - 1;
  return list[Math.min(list.length - 1, Math.max(0, i + (dir > 0 ? 1 : -1)))];
}
/* v16: pure per-item state reducer. Parallel events for different
   items must never overwrite each other; a terminal state
   (done/failed/cancelled) is never resurrected by a late event,
   and cancelling only resolves to cancelled/done. */
function reduceItemState(st, payload) {
  const terminal = ["done", "failed", "cancelled", "skipped"];
  const next = { ...st };
  const bytes = Number(payload?.itemBytesDone);
  if (Number.isFinite(bytes) && bytes > 0)
    next.doneBytes = Math.max(next.doneBytes || 0, bytes);
  const files = Number(payload?.itemFilesDone);
  if (Number.isFinite(files) && files > 0)
    next.doneCount = Math.max(next.doneCount || 0,
      Math.min(next.totalCount || files, Math.trunc(files)));
  if (Number(payload?.itemSpeed) > 0) next.speed = Number(payload.itemSpeed);
  // v25: rclone aggregate ETA (was parsed in core, dropped here).
  if (payload?.itemEtaSecs != null)
    next.etaSecs = Number(payload.itemEtaSecs) > 0
      ? Number(payload.itemEtaSecs) : null;
  if (Number(payload?.itemBytesTotal) > 0) {
    next.totalBytes = Math.max(next.totalBytes || 0,
      Number(payload.itemBytesTotal));
    next.unknown = 0;
  }
  if (Number(payload?.itemFilesTotal) > 0)
    next.totalCount = Math.max(next.totalCount || 0,
      Math.trunc(Number(payload.itemFilesTotal)));
  if (Number(payload?.skippedFiles) > 0)
    next.skippedFiles = Math.max(next.skippedFiles || 0,
      Math.trunc(Number(payload.skippedFiles)));
  if (typeof payload?.phase === "string") next.phase = payload.phase;
  if (Array.isArray(payload?.activeFiles))
    next.activeFiles = payload.activeFiles.slice(0, 16);
  if (Number(payload?.checksDone) >= 0 && payload?.checksDone != null)
    next.checksDone = Math.max(next.checksDone || 0,
      Math.trunc(Number(payload.checksDone)));
  if (Number(payload?.checksTotal) > 0)
    next.checksTotal = Math.trunc(Number(payload.checksTotal));
  if (Number(payload?.errorCount) >= 0 && payload?.errorCount != null)
    next.errorCount = Math.max(next.errorCount || 0,
      Math.trunc(Number(payload.errorCount)));
  if (Number(payload?.concurrency) > 0)
    next.concurrency = Math.min(16, Math.trunc(Number(payload.concurrency)));
  if (typeof payload?.appliedArgs === "string" && payload.appliedArgs)
    next.appliedArgs = payload.appliedArgs;
  if (Number(payload?.completedTotal) >= 0 && payload?.completedTotal != null)
    next.completedTotal = Math.max(next.completedTotal || 0,
      Math.trunc(Number(payload.completedTotal)));
  if (Array.isArray(payload?.completedRecent))
    next.completedRecent = payload.completedRecent.slice(-20);
  if (Number(payload?.errorTotal) >= 0 && payload?.errorTotal != null)
    next.errorTotal = Math.max(next.errorTotal || 0,
      Math.trunc(Number(payload.errorTotal)));
  if (Array.isArray(payload?.errorRecent))
    next.errorRecent = payload.errorRecent.slice(-100);
  if (payload?.lastMessage) {
    next.lastMessage = String(payload.lastMessage);
    next.messageKind = String(payload.messageKind || "");
  }
  if (terminal.includes(st.status)) return next;
  const status = payload?.status
    || (payload?.kind === "done" ? "done" : "running");
  if (st.status === "cancelling"
      && (status === "running" || status === "preparing")) return next;
  next.status = status;
  if (status === "running" || terminal.includes(status)) next.phase = "";
  if (status === "done") {
    if (next.totalBytes) next.doneBytes = next.totalBytes;
    next.doneCount = next.totalCount;
  }
  if (payload?.error) next.error = payload.error;
  return next;
}
/* v17: visible items = filter + sort (single source of truth for
   rendering, click resolution and select-all). */
function visibleItems(items, filter, sort) {
  const f = String(filter || "").toLowerCase();
  const key = sort?.key || "name", dir = sort?.dir === -1 ? -1 : 1;
  return sortItems((items || []).filter((item) =>
    !f || String(item.name || "").toLowerCase().includes(f)), key, dir);
}
/* v17: a clicked row resolves by its stable name, never by visual
   index, so sorting/filtering/hidden files cannot shift the target. */
function resolveClickedItem(items, name) {
  return (items || []).find((i) => i.name === name) || null;
}
function selectAllNames(items, filter, sort) {
  return visibleItems(items, filter, sort).map((i) => i.name);
}
const MAX_SITES = 10;
function clampSiteCount(n) {
  const v = Math.trunc(Number(n) || 0);
  return Math.min(MAX_SITES, Math.max(1, v));
}
/* v17 dynamic site tabs (pure): add up to MAX, close keeps >=1 and
   fixes the active index. Sites are plain descriptors here. */
function addSiteTab(sites) {
  if (sites.length >= MAX_SITES) return null;
  return [...sites, null]; // caller fills the blank site
}
function closeSiteTab(sites, active, index) {
  if (sites.length <= 1 || index < 0 || index >= sites.length)
    return { sites, active };
  const next = sites.filter((_, i) => i !== index);
  let a = active;
  if (index < active) a = active - 1;
  else if (index === active) a = Math.min(index, next.length - 1);
  return { sites: next, active: a };
}
/* Persisted site descriptors: connection form only, NO password
   (passwords stay in the 0600 bookmark file). */
function siteDescriptor(st) {
  return { proto: st.proto || "ssh", host: st.host || "",
    port: st.port || defaultPort(st.proto || "ssh"),
    portTouched: !!st.portTouched, user: st.user || "",
    identityFile: st.identityFile || "", jumpHost: st.jumpHost || "",
    useAgent: st.useAgent !== false,
    hostKeyPolicy: st.hostKeyPolicy || "ask",
    remotePath: st.remotePath || defaultRemotePath(st.proto || "ssh") };
}
function fmtClock(ts) {
  if (!ts) return "-";
  const d = new Date(ts);
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { THEMES, CONCURRENCIES, escapeHtml, remoteJoin, remoteParent,
    localParent, baseName, parseSize, itemBytes, displaySize, fmtBytes, sortItems, fileProgressPercent, nextSelection, transferSummary, findConflicts, mergeBookmarks, defaultPort, defaultRemotePath, normalizeRemotePath, uploadDestPath, fmtCount, compareModel, bulkCaps, COMPARE_TRANSFER_CHOICES, normalizeCompareTransfers, normalizeCompareBwlimit, compareSettings, migrateCompareSettings, normalConcurrency, estimateUploadSeconds, fmtEstimateDuration, validNewName, bookmarkMatches, fmtClock,
    invertSelection, dragSelection, clampFontSize, stepConcurrency, reduceItemState,
    visibleItems, resolveClickedItem, selectAllNames, MAX_SITES,
    clampSiteCount, addSiteTab, closeSiteTab, siteDescriptor,
    fmtEtaDuration, fmtEtaClock, rollingRates, estimateEta, smoothEta,
    createSingleFlight, isDuplicateOpen, activeFileCount, slotCount,
    poolWeightCap, poolPlan };
}

/* ---------- i18n ---------- */
const STR = {
  en: {
    menuFile: "File", menuEdit: "Edit", menuTools: "Tools", menuHelp: "Help",
    theme: "Theme", connect: "Connect", test: "Test", disconnect: "Disconnect",
    bmSave: "★ Save bookmark", conc: "Parallel", bookmarks: "★ Bookmarks",
    bmImport: "Import from BuffloExplorer", local: "My folder", remote: "Remote",
    go: "Go", filterPh: "Filter…", hidden: "Hidden", mkdir: "New folder",
    del: "Delete", name: "Name", size: "Size", modified: "Modified",
    upload: "Upload →", download: "← Download", cancel: "Cancel",
    hostPh: "Host (192.168.0.10)", userPh: "User", pwPh: "Password (system keyring)",
    notConnected: "Not connected. Fill in the server above and press Connect — nothing connects automatically.",
    noBookmarks: "No bookmarks yet. Connect once, then ★ Save bookmark.",
    items: (n, s) => `${n} items · ${s} selected`,
    connectedTo: (h) => `Connected: ${h}`,
    connecting: "Connecting…", listing: "Loading list…",
    needHost: "Enter the host first.", needConnect: "Connect first.",
    selectLocal: "Select files in My folder first.",
    selectRemote: "Select files in Remote first.",
    overwriteTitle: "Overwrite?",
    overwriteBody: (list) => `These already exist at the destination and will be overwritten:<ul>${list}</ul>`,
    overwriteBtn: "Overwrite", cancelBtn: "Cancel", okBtn: "OK",
    deleteLocalTitle: "Move to trash?",
    deleteLocalBody: (list) => `These move to the trash (not permanently deleted):<ul>${list}</ul>`,
    deleteRemoteTitle: "Delete on server?",
    deleteRemoteBody: (list) => `These are deleted on the server. There is no remote trash:<ul>${list}</ul>`,
    deleteBtn: "Delete", trashBtn: "Move to trash",
    mkdirTitle: "New folder", mkdirPh: "Folder name", createBtn: "Create",
    bmSaved: (n) => `Bookmark saved: ${n} (password in system keyring)`,
    bmDeleted: (n) => `Bookmark deleted: ${n}`,
    bmDeleteTitle: "Delete bookmark?",
    bmEditing: (n) => `Editing bookmark: ${n} — change it and press ★ Save bookmark.`,
    importTitle: "Import Explorer bookmarks?",
    importBody: (list) => `These SSH/FTP bookmarks will be copied from BuffloExplorer (passwords included, into the system keyring):<ul>${list}</ul>`,
    importBtn: "Import", importNone: "No new Explorer bookmarks to import.",
    importDone: (n) => `Imported ${n} bookmark(s).`,
    uploading: (n, c) => `Uploading ${n} item(s), ${c} at a time…`,
    downloading: (n, c) => `Downloading ${n} item(s), ${c} at a time…`,
    progress: (d, t, name) => `${d} / ${t} — ${name}`,
    disconnected: "Disconnected.",
    about: "OMA-Commander v36 — SSH / FTP / Rclone in one app.\nSSH key/agent/jump host, host-key fingerprint check, sync profiles with plan preview, remote preview/edit/chmod.\nNothing connects or syncs automatically. Delete and overwrite ask first.\nBookmark passwords live in the system keyring; the file keeps only a reference.\n\nVersion history\nv34: Version display unified everywhere; this history added to About and README.\nv33: SSH key/agent/jump host, host-key fingerprint, sync profiles, remote preview/edit/chmod, keyring passwords.\nv32: Compare-only lists files only, never transfers.\nv31: Compare-only (no transfer) button added.\nv30: Error check and every error line in the log (from code comments; README record missing).\nv29: Retry-then-success shown as done, not error.\nv28: New transfers fill empty parallel slots immediately.\nv27: Parallel count counts files; large-file streams and chunking.\nv26: Folder double-open / duplicate listing removed.\nv25: ETA everywhere; all parallel slots shown.\nv24: Files inside bulk transfers shown with speed.\nv23: Normal uploads use the parallel setting, not 1-by-1.\nv22: Compare-upload presets (safe 1 + 1.5MB/s, fast 4 + unlimited).\nv21: Compare memory cut (streaming); preparing state shown.\nv20: Huge-tree compare freeze fix; summary-only result.\nv19: Compare and upload missing only.\nv18: Sticky multi-select by default.\nv17: Remote click fix; up to 10 site tabs; select-all fix.\nv16: Per-item transfer rows, per-row cancel, bottom tabs.\nv15: Bookmark manager, queue table, real cancel, log copy/save.\nv14: CommanderFTP + CommanderRclone merged into one app.\nv13: Renamed to OMA-CommanderFTP.\nv1-v12: Two-pane FTP/SFTP, bookmarks, resume, parallel transfers, per-file progress (details in README/studio json).",
    sshOptions: "SSH options", identityPh: "Key file (~/.ssh/id_ed25519)", jumpPh: "Jump host (user@bastion:22)", useAgent: "SSH agent", hostKeyPolicy: "Host key", hostKeyAsk: "Ask first", hostKeyStrict: "Strict", hostKeyAcceptNew: "Accept new", sshConfigBtn: "Import ~/.ssh/config", hostKeyBtn: "Check host-key fingerprint", syncBtn: "Sync profiles", previewBtn: "Preview", remoteEditBtn: "Remote edit", chmodBtn: "Permissions (chmod)",
    shortcuts: "Total Commander style: Tab switch pane · Insert select · F5 copy · F6 move · F7 new folder · F8 delete · Shift+F6 rename · F2 refresh · Ctrl+U swap panes\nDouble-click folder: open · Double-click file: transfer · Ctrl/Shift+click: multi-select",
    quit: "Quit", selectAllLocal: "Select all (My folder)", selectAllRemote: "Select all (Remote)",
    clearSel: "Clear selection", refresh: "Refresh both panes",
    language: "한국어", aboutMenu: "About", shortcutsMenu: "Shortcuts",
    themeMenu: "Theme", hiddenMenu: "Show hidden files", resume: "Resume", closeBtn: "Close", fkCopy: "Copy", fkMove: "Move", fkHint: "Right-click for menu · Tab: switch pane · F5 copy · F6 move · Shift+F6 rename · F7 new folder · F8 delete", doneTitle: "Done ✓", failedTitle: "Failed", queued: (n) => `${n} queued`, moveTitle: "Move (copy, then delete source)?", moveBody: (list) => `Copied first; the source is deleted only after success:<ul>${list}</ul>`, moveBtn: "Move", logTitle: "Log", tlHost: "Host", tlDest: "Destination", tlType: "Type", tlStatus: "Status", tlSource: "Source", tlEmpty: "No transfers yet", ctxUpload: "Upload", ctxDownload: "Download", ctxQueue: "Queue transfer", ctxSelectAll: "Select all", ctxRefresh: "Refresh", ctxClear: "Clear selection", ctxUp: "Up one folder", ctxHome: "Home", ctxSwap: "Swap panes", ctxConnect: "Connect", ctxDisconnect: "Disconnect", ctxBmSave: "★ Save bookmark", stQueued: "Queued", stRunning: "Running", stDone: "Done", stFailed: "Failed", stDoneRetry: (n) => `Done (succeeded after ${n} ${n===1?"retry":"retries"})`, stFailedErrors: (n) => `Failed (${n} ${n===1?"error":"errors"})`, stRunningRetry: (n) => `Running (${n} ${n===1?"retry":"retries"} so far)`, retryExplain: "Temporary errors occurred during transfer and rclone retried automatically. Done means the file arrived successfully.", bmWindow: "★ Bookmarks window", bmSearchPh: "Search bookmarks…", bmWindowHint: "Click to select/edit · double-click to connect in the current site tab.", siteHint: "Up to 10 sites — + adds a tab, × closes it", addSite: "Add site tab", closeSite: "Close site tab", siteMax: "Up to 10 site tabs", siteTab: (n) => `Site ${n}`, back: "Back", forward: "Forward", statTotal: "Total size / count", statCurrent: "Transferred size / count", statRemaining: "Remaining size / count", statValue: (bytes, count) => `${bytes} · ${count} item${count === 1 ? "" : "s"}`, speedLine: (speed, eta) => `Speed ${speed}${eta ? " · about " + eta + " left" : ""}`, bytesUnknown: (n) => `${n} item(s) could not be sized`, connectingTo: (h) => `Connecting to ${h}…`, connectSlow: (sec) => `Still connecting… ${sec}s (server is slow to answer)`, sortHint: "Click to sort · click again to reverse", fileProgress: "Per-file progress", stRetry: "Retrying", innerFiles: (d, t) => `${d}/${t} files`, rename: "Rename", renameTitle: "Rename", renameBtn: "Rename",
    renamePh: "New name", selectOne: "Select exactly one file/folder to rename.",
    renameExists: (n) => `Already exists: ${n}`, renamed: (a, b) => `Renamed: ${a} -> ${b}`,
    ctxOpen: "Open", ctxMove: "Move (copy, then delete source)",
    remotesBtn: "↻ Remotes", bmImportAll: "★ Find remotes & add bookmarks",
    hostPhRclone: "Remote (gdrive)",
    importNoRemotes: "No rclone remotes found. Make one first with `rclone config`, then press this again.",
    importAllDone: (n, total) => n > 0
      ? `Found remotes and added ${n} bookmark(s) at once. ${total} bookmark(s) in all.`
      : `All remotes are already bookmarked (${total} in all).`,
    compareBtn: "Compare / upload missing", compareOnlyBtn: "Compare only (no transfer)", compareOnlyTitle: "Compare only — nothing was transferred", compareOnlyNote: "Compare only: no file contents were received, and nothing was uploaded or deleted. Only the remote list (name/size/time) was read. Lists show the first 50 of each kind; counts are exact.", compareOnlyStart: "[Compare only] Files are NOT uploaded or downloaded. Only the remote list (name/size/time) is read, subfolders included, so the count can be large. The number shown is list entries checked, not files received.", comparing: "Comparing (including subfolders)…",
    compareCancel: "Cancel compare", compareCancelled: "Compare cancelled.",
    cmpBulkNote: "Large set: this uploads as one bulk rclone copy per selected folder (empty folders included), not one process per file.",
    bulkRowMissing: "Bulk upload: missing only", bulkRowDifferent: "Bulk upload: missing + different",
    stPreparing: "Preparing transfer…", measuring: "measuring…", checking: (n) => `checking ${n}`, heartbeat: (c, d, sk, e, sp, msg, eta) => `checked ${c} · transferred ${d} · skipped ${sk} · retries ${e} · ${sp}${eta ? " · " + eta : ""}${msg ? " · last: " + msg : ""}`, stalled: (msg) => `Seems stalled (no progress for 30s). Last message: ${msg || "none"}`, quotaNote: "Drive quota/rate limit hit — rclone is retrying slowly", etaLeft: (d, clock) => `about ${d} left · finish ${clock}`, etaChecking: (d, clock) => `checking done in about ${d} · ${clock}`, etaCalc: "ETA calculating… (measuring speed)", etaCalcChecking: "ETA calculating… (measuring check rate)",
    comparePreparing: "Preparing compare (list only, no transfer)…",
    compareRemote: (n) => `Listing only (no file transfer) · remote ${n} entries`,
    compareLocal: (n) => `Checking My folder · ${n} entries (no transfer)`,
    cmpCapsNote: (tr, ch, buf) => `Memory-saving settings for this large set: ${tr} transfers · ${ch} checkers · buffer ${buf}.`,
    cmpTransfers: "Simultaneous transfers",
    cmpBwlimit: "Speed limit",
    cmpBwlimitHint: "MB/s (0 = unlimited, compare upload only)",
    cmpAppliedNote: (tr, ch, limit) => `Applied: ${tr} transfer(s) · ${ch} checker(s) · ${limit}`,
    cmpSpeedLimit: (v) => v > 0 ? `speed limit ${v} MB/s` : "no speed limit",
    cmpEstimate: (size, limit, dur) => `At ${limit} MB/s, ${size} takes ${dur}. Raise the limit (0 = unlimited) if that is too slow.`,
    cmpAppliedLog: (tr, limit) => `Compare upload settings: ${tr} simultaneous transfer(s) · ${limit}`,
    cmpPresetSafe: "Safe: 1 transfer · 1.5 MB/s",
    cmpMigrated: "Compare-upload default restored to 4 transfers · no speed limit (the v22 slow default was set by mistake). Normal uploads use the Parallel number in the transfer header.",
    appliedConc: (c) => `applied: ${c} at a time`,
    uploadDestLog: (d, note) => `Upload destination: ${d}${note ? " (" + note + ")" : ""}`,
    uploadDestCreate: "missing folders are created",
    cmpPresetFast: "Fast: 4 transfers · unlimited",
    cmpOverwriteNote: "Overwriting everything is not faster: even 'missing + different' skips identical files, so the bytes sent are about the same. Forcing every file to re-upload would send more, not less. Speed is decided by simultaneous transfers and the speed limit.",
    preparingLog: (n, size) => `Preparing transfer… ${n} file(s) · ${size} (waiting for rclone to check the remote list)`,
    compareTitle: "Compare result",
    cmpSame: "Same", cmpOnlyLocal: "Only in My folder (missing on remote)", cmpOnlyRemote: "Only on remote",
    cmpDifferent: "Different",
    uploadMissingBtn: (n, size) => `Upload missing only (${n} · ${size})`,
    uploadDifferentBtn: (n, size) => `Upload missing + different (${n} · ${size})`,
    uploadingMissing: (n, c) => `Uploading only the ${n} missing file(s), ${c} at a time…`,
    uploadingDifferent: (n, c) => `Uploading missing + different (${n} file(s)), ${c} at a time…`,
    compareNone: "No differences. Both folders match.",
    compareNote: "Subfolders and hidden files included. 'Upload missing only' never overwrites an existing remote file, even a different one. Remote-only files are never deleted. Missing empty folders are created.",
    cmpScopeAll: "Scope: whole My-folder ↔ remote folder",
    cmpScopeSel: (names) => `Scope: selected (${names}) ↔ remote folder`,
    cmpCriterion: (c) => c === "size" ? "Criterion: size only" : "Criterion: size + modified time (2 s window)",
    cmpRemoteMissing: "The remote folder does not exist yet — uploading creates it.",
    cmpEmptyDirs: (n) => `Missing empty folders: ${n} (created on upload)`,
    ignoreExisting: "Skip existing files",
    ignoreExistingHint: "rclone upload: skip anything already on the remote (--ignore-existing), never overwrite",
    ignoreExistingOn: "Skip-existing ON: rclone uploads will not overwrite files already on the remote.",
    compareCriterion: "Compare criterion",
    critSizeTime: "Size + time", critSize: "Size only",
    stSkipped: "Skipped (already exists)",
    skippedCount: (n) => `${n} skipped`,
    compareSummary: (up, same, diffSkipped, onlyRemote) =>
      `Compare upload done: uploaded ${up} · same excluded ${same} · different excluded ${diffSkipped} · remote-only kept ${onlyRemote}`,
    cmpSkipped: (n) => `${n} local symlink/unreadable item(s) were skipped.`,
    reasonSize: "size differs", reasonModified: "modified time differs",
    moreItems: (n) => `… and ${n} more`,
    compareLog: (same, onlyLocal, onlyRemote, different) =>
      `Compare: same ${same} · only local ${onlyLocal} · only remote ${onlyRemote} · different ${different}`,
    logToggle: "Log", logCopy: "Copy log", logSave: "Save log", logClear: "Clear",
    logCollapse: "Hide", logShow: "Show", transferQueue: "Transfer queue",
    retryBtn: "Retry failed", clearFinished: "Clear finished",
    tlFile: "File", tlDir: "Direction", tlSize: "Size", tlProgress: "Progress",
    tlTime: "Start / end", bmName: "Name", bmProto: "Protocol",
    bmHost: "Host / remote", bmPort: "Port", bmPassword: "Password",
    bmPath: "Remote folder", bmFormSave: "Save", bmNew: "New",
    bmDuplicate: "Duplicate", stCancelled: "Cancelled",
    cancelledLog: "Transfer cancelled (queued transfers cleared too).",
    logCopied: "Log copied.", logSaved: (p) => `Log saved: ${p}`,
    bmInvalid: "Enter a name and host/remote (port 1-65535).",
    bmSelectFirst: "Select a bookmark first.", dirUp: "Upload", dirDown: "Download",
    tabTransfer: "Transfers", cancelAll: "Cancel all", cancelItem: "Cancel", verifyBtn: "Verify errors", verifying: "Verifying…",
    stCancelling: "Cancelling…", selAll: "Select all", selNone: "Select none",
    selInvert: "Invert", selSticky: "Keep selection",
    selHint: "Click files to select several · click again to deselect · Select none clears", fontSize: (n) => `Font ${n}px`,
    activeQueued: (a, q) => `${a} running · ${q} queued`,
    itemCancelledLog: (n) => `Cancelled: ${n}`,
    concHint: "Parallel transfers (queued/added items fill free slots immediately)", logFileComplete: "File start/finish log", fileDoneLog: (n) => `Done: ${n}`, fileStartLog: (n) => `Start: ${n}`, fileDoneSummary: (n, names) => `Done ${n} file(s): ${names}`, slotWaiting: "waiting / checking", singleFileNote: (c) => `only 1 file left, so 1 transfer · multi-thread ${c} streams (download) / 64M chunk (Drive upload)`, appliedArgsLog: (a) => `Applied: ${a}`,
  },
  ko: {
    menuFile: "파일", menuEdit: "편집", menuTools: "도구", menuHelp: "도움말",
    theme: "테마", connect: "접속", test: "접속 테스트", disconnect: "접속 끊기",
    bmSave: "★ 북마크 저장", conc: "동시 전송", bookmarks: "★ 북마크",
    bmImport: "BuffloExplorer에서 가져오기", local: "내 폴더", remote: "원격",
    go: "이동", filterPh: "거르기…", hidden: "숨김 파일", mkdir: "새 폴더",
    del: "삭제", name: "이름", size: "크기", modified: "수정한 날짜",
    upload: "올리기 →", download: "← 내리기", cancel: "취소",
    hostPh: "주소 (192.168.0.10)", userPh: "계정", pwPh: "비밀번호 (시스템 키링)",
    notConnected: "아직 접속 안 했어요. 위에 서버를 넣고 접속 버튼을 누르세요. 자동으로 접속하지 않아요.",
    noBookmarks: "북마크가 없어요. 한 번 접속한 뒤 ★ 북마크 저장을 누르세요.",
    items: (n, s) => `${n}개 · ${s}개 선택`,
    connectedTo: (h) => `접속됨: ${h}`,
    connecting: "접속 중…", listing: "목록 가져오는 중…",
    needHost: "주소를 먼저 입력하세요.", needConnect: "먼저 접속하세요.",
    selectLocal: "내 폴더에서 파일을 먼저 고르세요.",
    selectRemote: "원격에서 파일을 먼저 고르세요.",
    overwriteTitle: "덮어쓸까요?",
    overwriteBody: (list) => `받는 쪽에 이미 있어 덮어쓰게 돼요:<ul>${list}</ul>`,
    overwriteBtn: "덮어쓰기", cancelBtn: "취소", okBtn: "확인",
    deleteLocalTitle: "휴지통으로 보낼까요?",
    deleteLocalBody: (list) => `휴지통으로 옮겨요 (바로 지우지 않아요):<ul>${list}</ul>`,
    deleteRemoteTitle: "서버에서 삭제할까요?",
    deleteRemoteBody: (list) => `서버에서 바로 삭제돼요. 원격 휴지통은 없어요:<ul>${list}</ul>`,
    deleteBtn: "삭제", trashBtn: "휴지통으로",
    mkdirTitle: "새 폴더", mkdirPh: "폴더 이름", createBtn: "만들기",
    bmSaved: (n) => `북마크 저장했어요: ${n} (비밀번호도 북마크 파일에 저장했어요)`,
    bmDeleted: (n) => `북마크 삭제했어요: ${n}`,
    bmDeleteTitle: "북마크를 삭제할까요?",
    bmEditing: (n) => `북마크 수정 중: ${n} — 고치고 ★ 북마크 저장을 누르세요.`,
    importTitle: "Explorer 북마크를 가져올까요?",
    importBody: (list) => `BuffloExplorer의 SSH/FTP 북마크를 복사해요 (비밀번호 포함, 이 앱 북마크 파일로):<ul>${list}</ul>`,
    importBtn: "가져오기", importNone: "가져올 새 Explorer 북마크가 없어요.",
    importDone: (n) => `북마크 ${n}개를 가져왔어요.`,
    uploading: (n, c) => `${n}개 올리는 중 (동시 ${c}개)…`,
    downloading: (n, c) => `${n}개 내리는 중 (동시 ${c}개)…`,
    progress: (d, t, name) => `${d} / ${t} — ${name}`,
    disconnected: "접속을 끊었어요.",
    about: "OMA-Commander v36 — SSH/FTP/Rclone 하나로 합쳤어요.\nSSH 키·에이전트·점프 호스트, 호스트키 지문 확인, 계획표 보고 실행하는 동기화 프로필, 원격 미리보기·편집·chmod.\n자동 접속·자동 동기화는 없어요. 삭제·덮어쓰기는 먼저 물어봐요.\n북마크 비밀번호는 시스템 키링에 저장하고 파일에는 참조만 남겨요.\n\n버전 수정사항\nv36: 선택한 파일 업로드/다운로드는 목적지 재확인(--no-check-dest)을 건너뛰어 바로 전송 시작, 연결/IO 타임아웃 추가, 하트비트에 rclone 마지막 메시지 표시.\nv35: 버전 수정사항 기록 채움, 버전 표시 일치.\nv34: 버전 표시를 전부 하나로 맞추고, 이 수정사항을 정보 화면과 README에 적었어요.\nv33: SSH 키·에이전트·점프 호스트, 호스트키 지문 확인, 동기화 프로필, 원격 미리보기·편집·chmod, 비밀번호 키링.\nv32: 비교만 하기는 목록만 확인하고 파일은 전송하지 않아요.\nv31: 비교만 하기(전송 없음) 버튼 추가.\nv30: 오류 확인과 오류 줄 전부 로그 표시 (코드 주석 기준, README 기록 없음).\nv29: 재시도 후 성공하면 오류가 아니라 완료로 표시.\nv28: 전송 중 추가하면 빈 동시 슬롯에 바로 들어감.\nv27: 동시 개수를 파일 수로 세고 큰 파일 스트림·청크 적용.\nv26: 폴더 두 번 열기·중복 목록 조회 제거.\nv25: 예상 종료시간 everywhere, 동시 슬롯 전부 표시.\nv24: 일괄 전송 안쪽 파일과 속도 표시.\nv23: 평소 올리기가 동시 설정을 쓰고 1개씩 올리지 않음.\nv22: 비교 올리기 프리셋(안전 동시 1개·1.5MB/s, 빠름 4개·무제한).\nv21: 비교 메모리 절감(스트리밍), 준비 중 상태 표시.\nv20: 거대한 폴더 비교 멈춤 수정, 요약만 반환.\nv19: 비교해서 없는 것만 올리기.\nv18: 선택 유지가 기본인 다중 선택.\nv17: 원격 클릭 수정, 사이트 탭 최대 10개, 전체 선택 수정.\nv16: 항목별 전송 행, 행별 취소, 하단 탭.\nv15: 북마크 관리자, 대기열 표, 실제 취소, 로그 복사·저장.\nv14: CommanderFTP와 CommanderRclone을 하나로 합침.\nv13: OMA-CommanderFTP로 이름 변경.\nv1~v12: 양쪽 창 FTP/SFTP, 북마크, 이어받기, 동시 전송, 파일별 진행상황 (자세한 내용은 README·studio json).",
    sshOptions: "SSH 옵션", identityPh: "키 파일 (~/.ssh/id_ed25519)", jumpPh: "점프 호스트 (user@bastion:22)", useAgent: "SSH 에이전트", hostKeyPolicy: "호스트키", hostKeyAsk: "먼저 묻기", hostKeyStrict: "엄격", hostKeyAcceptNew: "새 키 자동 수락", sshConfigBtn: "~/.ssh/config 불러오기", hostKeyBtn: "호스트키 지문 확인", syncBtn: "동기화 프로필", previewBtn: "미리보기", remoteEditBtn: "원격 편집", chmodBtn: "권한(chmod)",
    shortcuts: "Total Commander 방식: Tab 창 전환 · Insert 선택 · F5 복사 · F6 이동 · F7 새 폴더 · F8 삭제 · Shift+F6 이름 바꾸기 · F2 새로고침 · Ctrl+U 창 바꾸기\n폴더 더블클릭: 열기 · 파일 더블클릭: 전송 · Ctrl/Shift+클릭: 여러 개 선택",
    quit: "종료", selectAllLocal: "전부 선택 (내 폴더)", selectAllRemote: "전부 선택 (원격)",
    clearSel: "선택 해제", refresh: "양쪽 새로고침",
    language: "English", aboutMenu: "정보", shortcutsMenu: "단축키",
    themeMenu: "테마", hiddenMenu: "숨김 파일 보기", resume: "이어받기/이어올리기", closeBtn: "닫기", fkCopy: "복사", fkMove: "이동", fkHint: "우클릭 메뉴 · Tab: 창 전환 · F5 복사 · F6 이동 · Shift+F6 이름 바꾸기 · F7 새 폴더 · F8 삭제", doneTitle: "완료 ✓", failedTitle: "실패", queued: (n) => `대기 ${n}개`, moveTitle: "이동할까요? (복사 후 원본 삭제)", moveBody: (list) => `먼저 복사하고, 성공한 뒤에만 원본을 지워요:<ul>${list}</ul>`, moveBtn: "이동", logTitle: "로그", tlHost: "호스트", tlDest: "받는 곳", tlType: "종류", tlStatus: "상태", tlSource: "보내는 곳", tlEmpty: "아직 전송이 없어요", ctxUpload: "올리기", ctxDownload: "내리기", ctxQueue: "대기열에 넣기", ctxSelectAll: "전부 선택", ctxRefresh: "새로고침", ctxClear: "선택 해제", ctxUp: "위 폴더", ctxHome: "홈", ctxSwap: "창 바꾸기", ctxConnect: "접속", ctxDisconnect: "접속 끊기", ctxBmSave: "★ 북마크 저장", stQueued: "대기", stRunning: "전송 중", stDone: "완료", stFailed: "실패", stDoneRetry: (n) => `완료 (재시도 ${n}회 후 성공)`, stFailedErrors: (n) => `실패 (오류 ${n}개)`, stRunningRetry: (n) => `전송 중 (재시도 ${n}회)`, retryExplain: "전송 중 일시적인 오류가 있어 rclone이 자동으로 다시 시도했습니다. 완료로 표시되면 파일은 정상적으로 도착한 것입니다.", bmWindow: "★ 북마크 창", bmSearchPh: "북마크 검색…", bmWindowHint: "누르면 선택/수정, 더블클릭하면 지금 사이트 탭에 접속해요.", siteHint: "사이트 최대 10개 — + 로 탭 추가, × 로 닫기", addSite: "사이트 탭 추가", closeSite: "사이트 탭 닫기", siteMax: "사이트 탭은 최대 10개예요", siteTab: (n) => `사이트 ${n}`, back: "이전", forward: "다음", statTotal: "전체 용량 / 개수", statCurrent: "현재 전송량 / 개수", statRemaining: "남은 용량 / 개수", statValue: (bytes, count) => `${bytes} · ${count}개`, speedLine: (speed, eta) => `속도 ${speed}${eta ? " · 약 " + eta + " 남음" : ""}`, bytesUnknown: (n) => `${n}개는 용량을 확인하지 못했어요`, connectingTo: (h) => `${h} 접속 중…`, connectSlow: (sec) => `아직 접속 중… ${sec}초 (서버 응답이 늦어요)`, sortHint: "눌러서 정렬 · 다시 누르면 반대 순서", fileProgress: "파일별 진행상황", stRetry: "다시 시도 중", innerFiles: (d, t) => `${d}/${t}개 파일`, rename: "이름 바꾸기", renameTitle: "이름 바꾸기", renameBtn: "바꾸기",
    renamePh: "새 이름", selectOne: "이름을 바꿀 파일/폴더를 하나만 고르세요.",
    renameExists: (n) => `이미 있어요: ${n}`, renamed: (a, b) => `이름 바꿨어요: ${a} -> ${b}`,
    ctxOpen: "열기", ctxMove: "이동 (복사 후 원본 삭제)",
    remotesBtn: "↻ remote 목록", bmImportAll: "★ remote 찾아 북마크 등록",
    hostPhRclone: "remote (gdrive)",
    importNoRemotes: "rclone remote가 없어요. `rclone config`로 먼저 만든 뒤 다시 눌러주세요.",
    importAllDone: (n, total) => n > 0
      ? `remote를 찾아 북마크 ${n}개를 한 번에 등록했어요. 전부 ${total}개예요.`
      : `remote가 전부 이미 북마크에 있어요 (전부 ${total}개).`,
    compareBtn: "비교·없는 것만 올리기", compareOnlyBtn: "비교만 하기 (전송 없음)", compareOnlyTitle: "비교만 하기 — 전송한 것 없음", compareOnlyNote: "비교만 했어요. 파일 내용은 받지 않았고, 올리거나 지운 것도 없어요. 원격 목록(이름·크기·시간)만 읽었어요. 목록은 종류마다 처음 50개까지 보여주고, 개수는 정확해요.", compareOnlyStart: "[비교만] 파일은 올리거나 내리지 않아요. 원격 목록(이름·크기·시간)만 확인해요. 하위 폴더까지 세므로 개수가 많을 수 있고, 표시되는 숫자는 받은 파일이 아니라 확인한 목록 개수예요.", comparing: "비교 중 (하위 폴더 포함)…",
    compareCancel: "비교 취소", compareCancelled: "비교를 취소했어요.",
    cmpBulkNote: "대량이라 일괄 전송으로 올립니다. 파일마다 따로 보내지 않고 폴더 단위 rclone 복사로 한 번에 올려요 (빈 폴더 포함).",
    bulkRowMissing: "일괄 올리기: 없는 것만", bulkRowDifferent: "일괄 올리기: 없는 것 + 다른 것",
    stPreparing: "전송 준비 중…", measuring: "측정 중…", checking: (n) => `확인 중 ${n}개`, heartbeat: (c, d, sk, e, sp, msg, eta) => `확인 ${c}개 · 전송 ${d}개 · 건너뜀 ${sk}개 · 재시도 ${e}회 · ${sp}${eta ? " · " + eta : ""}${msg ? " · 마지막: " + msg : ""}`, stalled: (msg) => `멈춘 것 같아요 (30초째 진행 없음). 마지막 메시지: ${msg || "없음"}`, quotaNote: "Drive 쿼터/속도 제한에 걸렸어요 — rclone이 천천히 재시도 중", etaLeft: (d, clock) => `약 ${d} 남음 · 예상 종료 ${clock}`, etaChecking: (d, clock) => `확인 완료 예상 약 ${d} · ${clock}`, etaCalc: "예상 종료 계산 중… (속도 측정 중)", etaCalcChecking: "예상 종료 계산 중… (확인 속도 측정 중)",
    comparePreparing: "비교 준비 중 (목록만 확인, 전송 없음)…",
    compareRemote: (n) => `목록만 확인 중 (파일 전송 없음) · 원격 ${n}개`,
    compareLocal: (n) => `내 폴더 확인 중 · ${n}개 (전송 없음)`,
    cmpCapsNote: (tr, ch, buf) => `대량이라 메모리 절약 설정으로 보내요: 동시 ${tr}개 · 확인 ${ch}개 · 버퍼 ${buf}.`,
    cmpTransfers: "동시 전송",
    cmpBwlimit: "속도 제한",
    cmpBwlimitHint: "MB/s (0 = 무제한, 비교 올리기만 적용)",
    cmpAppliedNote: (tr, ch, limit) => `적용: 동시 전송 ${tr}개 · 확인 ${ch}개 · ${limit}`,
    cmpSpeedLimit: (v) => v > 0 ? `속도 제한 ${v}MB/s` : "속도 제한 없음",
    cmpEstimate: (size, limit, dur) => `${limit}MB/s로는 ${size}에 ${dur} 걸려요. 너무 느리면 속도 제한을 올리세요 (0 = 무제한).`,
    cmpAppliedLog: (tr, limit) => `동시 전송 ${tr}개 · ${limit}`,
    cmpPresetSafe: "안전: 동시 1개 · 1.5MB/s",
    cmpMigrated: "비교 올리기 기본값을 동시 4개·속도 무제한으로 되돌렸어요 (v22의 느린 기본값은 잘못 설정된 거예요). 평소 올리기는 전송 상태 위 동시 전송 숫자를 써요.",
    appliedConc: (c) => `적용: 동시 ${c}개`,
    uploadDestLog: (d, note) => `올릴 곳: ${d}${note ? " (" + note + ")" : ""}`,
    uploadDestCreate: "없는 폴더는 만들어요",
    cmpPresetFast: "빠름: 동시 4개 · 속도 무제한",
    cmpOverwriteNote: "전부 덮어쓰기가 더 빠른 건 아니에요. '없는 것 + 다른 것'도 같은 파일은 rclone이 건너뛰어 전송량은 비슷하고, 전부 강제로 다시 올리면 오히려 더 오래 걸려요. 속도는 동시 개수와 속도 제한이 결정해요.",
    preparingLog: (n, size) => `전송 준비 중… ${n}개 · ${size} (rclone이 원격 목록을 확인하는 동안 기다려 주세요)`,
    compareTitle: "비교 결과",
    cmpSame: "같음", cmpOnlyLocal: "내 폴더에만 있음 (원격에 없음)", cmpOnlyRemote: "원격에만 있음",
    cmpDifferent: "다름",
    uploadMissingBtn: (n, size) => `없는 것만 올리기 (${n}개 · ${size})`,
    uploadDifferentBtn: (n, size) => `없는 것 + 다른 것 올리기 (${n}개 · ${size})`,
    uploadingMissing: (n, c) => `없는 파일 ${n}개만 올리는 중 (동시 ${c}개)…`,
    uploadingDifferent: (n, c) => `없는 것 + 다른 것 ${n}개 올리는 중 (동시 ${c}개)…`,
    compareNone: "차이가 없어요. 양쪽 폴더가 같아요.",
    compareNote: "하위 폴더와 숨김 파일 포함이에요. '없는 것만 올리기'는 원격에 이미 있는 파일은 달라도 덮어쓰지 않아요. 원격에만 있는 파일은 지우지 않고, 없는 빈 폴더는 만들어요.",
    cmpScopeAll: "범위: 내 폴더 전체 ↔ 원격 폴더",
    cmpScopeSel: (names) => `범위: 선택한 항목 (${names}) ↔ 원격 폴더`,
    cmpCriterion: (c) => c === "size" ? "기준: 크기만" : "기준: 크기 + 수정 시간(2초 차이까지 같음)",
    cmpRemoteMissing: "원격 폴더가 아직 없어요 — 올리면 새로 만들어요.",
    cmpEmptyDirs: (n) => `없는 빈 폴더 ${n}개 (올릴 때 만들어요)`,
    ignoreExisting: "기존 파일 건너뛰기",
    ignoreExistingHint: "rclone 올리기: 원격에 이미 있는 파일은 건너뛰고 덮어쓰지 않아요 (--ignore-existing)",
    ignoreExistingOn: "기존 파일 건너뛰기 켜짐: rclone으로 올릴 때 원격에 이미 있는 파일은 덮어쓰지 않아요.",
    compareCriterion: "비교 기준",
    critSizeTime: "크기+시간", critSize: "크기만",
    stSkipped: "건너뜀 (이미 있음)",
    skippedCount: (n) => `${n}개 건너뜀`,
    compareSummary: (up, same, diffSkipped, onlyRemote) =>
      `비교 올리기 완료: 올림 ${up}개 · 같음 제외 ${same}개 · 다름 제외 ${diffSkipped}개 · 원격만 유지 ${onlyRemote}개`,
    cmpSkipped: (n) => `내 폴더 심볼릭 링크/못 읽은 항목 ${n}개는 건너뛰었어요.`,
    reasonSize: "크기 다름", reasonModified: "수정 시간 다름",
    moreItems: (n) => `… 외 ${n}개`,
    compareLog: (same, onlyLocal, onlyRemote, different) =>
      `비교: 같음 ${same}개 · 내 폴더만 ${onlyLocal}개 · 원격만 ${onlyRemote}개 · 다름 ${different}개`,
    logToggle: "로그", logCopy: "로그 복사", logSave: "로그 저장", logClear: "지우기",
    logCollapse: "숨기기", logShow: "보이기", transferQueue: "전송 대기열",
    retryBtn: "실패한 것 다시", clearFinished: "끝난 것 지우기",
    tlFile: "파일", tlDir: "방향", tlSize: "크기", tlProgress: "진행상황",
    tlTime: "시작 / 종료", bmName: "이름", bmProto: "종류",
    bmHost: "주소 / remote", bmPort: "포트", bmPassword: "비밀번호",
    bmPath: "원격 폴더", bmFormSave: "저장", bmNew: "새로 만들기",
    bmDuplicate: "복제", stCancelled: "취소됨",
    cancelledLog: "전송을 취소했어요 (대기 중이던 전송도 지웠어요).",
    logCopied: "로그를 복사했어요.", logSaved: (p) => `로그 저장했어요: ${p}`,
    bmInvalid: "이름과 주소/remote를 입력하세요 (포트 1-65535).",
    bmSelectFirst: "북마크를 먼저 고르세요.", dirUp: "올리기", dirDown: "내리기",
    tabTransfer: "전송 상태", cancelAll: "전부 취소", cancelItem: "취소", verifyBtn: "오류 확인", verifying: "확인 중…",
    stCancelling: "취소 중…", selAll: "전부 선택", selNone: "선택 해제",
    selInvert: "선택 반전", selSticky: "선택 유지",
    selHint: "파일을 눌러 여러 개 선택 · 다시 누르면 해제 · 선택 해제로 비우기", fontSize: (n) => `폰트 ${n}px`,
    activeQueued: (a, q) => `전송 중 ${a}개 · 대기 ${q}개`,
    itemCancelledLog: (n) => `취소했어요: ${n}`,
    concHint: "동시 전송 개수 (대기·추가 항목이 빈 슬롯에 바로 들어감)", logFileComplete: "파일 시작/완료 로그", fileDoneLog: (n) => `완료: ${n}`, fileStartLog: (n) => `시작: ${n}`, fileDoneSummary: (n, names) => `완료 ${n}개: ${names}`, slotWaiting: "대기/확인 중", singleFileNote: (c) => `파일 1개라 동시 전송은 1개 · 멀티스레드 ${c}개(내리기)/Drive 청크 64M(올리기)`, appliedArgsLog: (a) => `적용 옵션: ${a}`,
  },
};

/* ---------- app (browser only) ---------- */
if (typeof document !== "undefined") {
  const $ = (id) => document.getElementById(id);
  const rawInvoke = (cmd, args) => window.OMA_IPC.invoke(cmd, args || {});
  const invoke = async (cmd, args) => {
    // v33: apply SSH key/jump/agent/host-key options before SSH work.
    if (cmd.startsWith("ssh_") && cmd !== "ssh_options_set" &&
        cmd !== "ssh_config_hosts" && !cmd.startsWith("ssh_hostkey") &&
        args && args.host) {
      await rawInvoke("ssh_options_set", {
        host: args.host, port: args.port || 22, user: args.user || "",
        identityFile: $("identity-file")?.value.trim() || "",
        jumpHost: $("jump-host")?.value.trim() || "",
        useAgent: $("use-agent")?.checked !== false,
        hostKeyPolicy: $("hostkey-policy")?.value || "ask",
      });
    }
    return rawInvoke(cmd, args);
  };
  let settings = { theme: "caramel", lang: "en", localPath: "", showHidden: false,
    concurrency: 16, proto: "ssh", resume: true,
    fontSize: 12, stickySelection: true, bottomTab: "transfer", bottomHeight: 270,
    rcloneIgnoreExisting: false, compareCriterion: "size-time",
    compareTransfers: 4, compareBwlimitMBps: 0, compareMigratedV23: false, logFileComplete: true, syncProfiles: [],
    localSort: { key: "name", dir: 1 }, remoteSort: { key: "name", dir: 1 } };
  let localItems = [], remoteItems = [];
  let localSel = new Set(), remoteSel = new Set();
  let activePane = "local";
  // v28 shared dynamic pool: queued item tasks + active tasks.
  let poolQueue = []; let poolActive = new Set();
  let localAnchor = null, remoteAnchor = null; // anchor item name
  let connected = false, bmEdit = null; // {kind, index}
  // v2: back/forward history per pane; remote history lives per site tab
  let localHist = [], localHistIdx = -1;
  let remoteHist = [], remoteHistIdx = -1;
  let navigating = false; // true while back/forward moves (don't push history)
  let connecting = false;
  // v26: one in-flight listing per tab+path (see createSingleFlight).
  const remoteFlight = createSingleFlight();
  const localFlight = createSingleFlight();
  const fetchFlight = createSingleFlight();
  let remoteListSeq = 0; // newest refresh wins over a slow older one
  let localListSeq = 0;
  let lastOpen = null;   // {key, at} double-click guard
  // v17: dynamic site tabs (1..10, + adds, x closes), each keeps
  // its own connection form + remote state incl. selection, anchor,
  // filter and scroll. Globals mirror the active tab; save/load on
  // switch. Only form descriptors persist in settings (no password).
  const blankSite = () => ({ proto: "ssh", host: "", port: 22, portTouched: false,
    user: "", password: "", identityFile: "", jumpHost: "", useAgent: true,
    hostKeyPolicy: "ask", remotePath: "~", remoteItems: [], remoteSel: new Set(),
    connected: false, remoteState: "", remoteHist: [], remoteHistIdx: -1,
    remoteAnchor: null, remoteListedPath: null, remoteFilter: "",
    remoteScroll: 0 });
  let sites = [blankSite(), blankSite(), blankSite()];
  let activeSite = 0;
  let bookmarks = { ssh: [], ftp: [], rclone: [] };
  let bmSel = null; // {kind,index} selected in bookmark manager
  let lastFailedJob = null; // {cmd,args,label} for Retry button
  let paneVisible = { local: [], remote: [] }; // filtered+sorted names
  let dragSel = null;
  let localListedPath = null, remoteListedPath = null;
  let logUnread = 0;
  let lastAppliedConcurrency = null;

  const t = (k, ...a) => {
    const v = (STR[settings.lang] || STR.en)[k] ?? STR.en[k] ?? k;
    return typeof v === "function" ? v(...a) : v;
  };
  /* v15 log: timestamped, capped at 5000 lines, auto-scroll pauses
     while the user has scrolled up to read (resumes at bottom).
     Passwords are never passed here by callers. */
  let logStick = true;
  function log(msg) {
    const el = $("log"); if (!el) return;
    const stamp = `[${fmtClock(Date.now())}] `;
    const text = String(msg ?? "").split("\n")
      .map((l, i) => (i === 0 ? stamp + l : "           " + l)).join("\n");
    const lines = (el.textContent + text + "\n").split("\n").slice(-5000);
    el.textContent = lines.join("\n");
    if (logStick) el.scrollTop = el.scrollHeight;
    if (settings.bottomTab !== "log") { logUnread++; updateTabBadges(); }
  }
  function updateTabBadges() {
    const lb = $("tab-log-badge");
    if (lb) {
      lb.textContent = logUnread > 99 ? "99+" : String(logUnread);
      lb.classList.toggle("hidden", logUnread === 0);
    }
    const active = allFileStates.filter((st) =>
      ["running", "retrying", "cancelling", "preparing"].includes(st.status)).length;
    const tb = $("tab-transfer-badge");
    if (tb) {
      tb.textContent = String(active);
      tb.classList.toggle("hidden", active === 0);
    }
  }
  let toastTimer = null;
  function toast(msg) {
    const el = $("toast");
    el.textContent = msg; el.classList.remove("hidden");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.add("hidden"), 2600);
  }
  function saveSettings() { invoke("save_settings", { settings }).catch(() => {}); }

  /* modal: buttons = [{label, primary, danger, value}], resolves value (null = dismiss) */
  function modal(title, bodyHtml, buttons, inputPh, inputValue) {
    return new Promise((resolve) => {
      $("modal-title").textContent = title;
      $("modal-body").innerHTML = bodyHtml +
        (inputPh ? `<input id="modal-input" placeholder="${escapeHtml(inputPh)}">` : "");
      const btns = $("modal-btns"); btns.innerHTML = "";
      const onKey = (e) => { if (e.key === "Escape") done(null); };
      const done = (v) => { document.removeEventListener("keydown", onKey, true);
        $("modal").classList.add("hidden"); resolve(v); };
      document.addEventListener("keydown", onKey, true);
      for (const b of buttons) {
        const btn = document.createElement("button");
        btn.textContent = b.label;
        if (b.primary) btn.className = "primary";
        if (b.danger) btn.className = "danger";
        btn.onclick = () => done(inputPh && b.value !== null
          ? $("modal-input").value.trim() : b.value);
        btns.appendChild(btn);
      }
      $("modal").classList.remove("hidden");
      const input = $("modal-input");
      if (input) { if (inputValue) { input.value = inputValue;
          const dot = inputValue.lastIndexOf(".");
          input.setSelectionRange(0, dot > 0 ? dot : inputValue.length); }
        input.focus(); input.onkeydown = (e) => {
        if (e.key === "Enter") btns.querySelector(".primary")?.click();
        if (e.key === "Escape") done(null);
      }; }
      $("modal").onclick = (e) => { if (e.target === $("modal")) done(null); };
    });
  }
  const confirmModal = (title, body, okLabel, danger) =>
    modal(title, body, [{ label: t("cancelBtn"), value: null },
      { label: okLabel, value: true, primary: !danger, danger }])
      .then((v) => v === true);
  const listHtml = (names) =>
    names.map((n) => `<li>${escapeHtml(n)}</li>`).join("");

  /* ---------- connection form ---------- */
  const proto = () => $("proto").value;
  const isRclone = () => proto() === "rclone";
  const conn = () => isRclone()
    ? { remote: $("host").value.trim().replace(/:+$/, "") }
    : { host: $("host").value.trim(),
        port: +$("port").value || defaultPort(proto()),
        user: $("user").value.trim(), password: $("password").value };
  const connLabel = () => isRclone() ? conn().remote + ":"
    : `${conn().user ? conn().user + "@" : ""}${conn().host}:${conn().port} (${proto().toUpperCase()})`;
  function onProtoChange() {
    settings.proto = proto(); saveSettings();
    if (!$("port").dataset.touched) $("port").value = defaultPort(proto());
    if (!connected) $("remote-path").value = defaultRemotePath(proto());
    // Rclone needs no port/user/password (rclone.conf holds auth);
    // its extra buttons only show in rclone mode.
    for (const id of ["port", "user", "password"])
      $(id).classList.toggle("hidden", isRclone());
    document.querySelectorAll(".rclone-only").forEach((el) =>
      el.classList.toggle("hidden", !isRclone()));
    const sshbar = $("sshbar");
    if (sshbar) sshbar.classList.toggle("hidden", proto() !== "ssh");
    $("host").placeholder = isRclone() ? t("hostPhRclone") : t("hostPh");
    renderBookmarks();
  }
  /* Fill the remote datalist from `rclone listremotes` (button only). */
  async function loadRemotes() {
    try {
      const remotes = await invoke("rclone_remotes") || [];
      $("remotes-list").innerHTML = remotes.map((r) =>
        `<option value="${escapeHtml(r)}">`).join("");
      log(`rclone remote ${remotes.length}: ${remotes.join(", ") || "-"}`);
      return remotes;
    } catch (e) { log(e); return []; }
  }
  /* One click: find every rclone remote, register all as bookmarks. */
  async function importRemotes() {
    const remotes = await loadRemotes();
    if (!remotes.length) { log(t("importNoRemotes")); toast(t("importNoRemotes")); return; }
    const imported = remotes.map((r) => ({ name: r, remote: r, path: "" }));
    const { merged, added } = mergeBookmarks(bookmarks.rclone, imported);
    bookmarks.rclone = merged;
    try { await invoke("conn_bookmarks_save", { kind: "rclone", items: merged }); }
    catch (e) { log(e); toast(String(e)); return; }
    if (!$("host").value.trim()) $("host").value = remotes[0];
    const msg = t("importAllDone", added.length, merged.length);
    log(msg); toast(msg); renderBookmarks();
  }

  /* ---------- bookmarks ---------- */
  async function loadBookmarks() {
    for (const kind of ["ssh", "ftp", "rclone"]) {
      try { bookmarks[kind] = await invoke("conn_bookmarks_load", { kind }) || []; }
      catch (e) { bookmarks[kind] = []; log(e); }
    }
    renderBookmarks();
  }
  /* v15 bookmark manager: list left (protocol badge, search),
     edit form right. Selection keeps the ORIGINAL index, so
     edit/delete/connect/reorder act on the right bookmark even
     while the search filter hides others. v14 chips + edit filled
     the connection bar BEHIND the open window, and the delete
     confirm modal opened under the window (invisible). */
  function bmLabel(kind, b) { return b.name || b.host || b.remote || ""; }
  function bmSub(kind, b) {
    return kind === "rclone" ? `${b.remote || ""}:${b.path || ""}`
      : `${b.user ? b.user + "@" : ""}${b.host || ""}:${b.port || defaultPort(kind)} ${b.path || ""}`;
  }
  function renderBookmarks() {
    const list = $("bm-list"); if (!list) return;
    list.innerHTML = "";
    const q = $("bm-search")?.value || "";
    let any = false;
    for (const kind of ["ssh", "ftp", "rclone"]) {
      bookmarks[kind].forEach((b, i) => {
        if (!bookmarkMatches(b, q)) return;
        any = true;
        const row = document.createElement("button");
        row.type = "button";
        row.className = "bm-row" +
          (bmSel && bmSel.kind === kind && bmSel.index === i ? " sel" : "");
        row.innerHTML = `<span class="bm-badge">${kind.toUpperCase()}</span>` +
          `<span class="bm-row-main"><span class="bm-row-name">${escapeHtml(bmLabel(kind, b))}</span>` +
          `<div class="bm-row-sub">${escapeHtml(bmSub(kind, b))}</div></span>`;
        row.onclick = () => selectBookmark(kind, i);
        row.ondblclick = () => { selectBookmark(kind, i); connectBookmark(); };
        list.appendChild(row);
      });
    }
    if (!any) list.innerHTML = `<div class="bm-empty">${escapeHtml(t("noBookmarks"))}</div>`;
    updateBmButtons();
  }
  function selectBookmark(kind, i) {
    bmSel = { kind, index: i };
    const b = bookmarks[kind][i]; if (!b) return;
    $("bm-f-name").value = b.name || "";
    $("bm-f-proto").value = kind;
    $("bm-f-host").value = kind === "rclone" ? (b.remote || "") : (b.host || "");
    $("bm-f-port").value = b.port || defaultPort(kind);
    $("bm-f-user").value = b.user || "";
    $("bm-f-password").value = b.password || "";
    $("bm-f-path").value = b.path || defaultRemotePath(kind);
    $("bm-f-identity").value = b.identityFile || "";
    $("bm-f-jump").value = b.jumpHost || "";
    $("bm-f-agent").checked = b.useAgent !== false;
    $("bm-f-hostkey").value = b.hostKeyPolicy || "ask";
    onBmProtoChange();
    renderBookmarks();
  }
  function onBmProtoChange() {
    const rclone = $("bm-f-proto").value === "rclone";
    for (const id of ["bm-f-port", "bm-f-user", "bm-f-password-wrap"])
      $(id).classList.toggle("hidden", rclone);
    const ssh = $("bm-f-proto").value === "ssh";
    for (const id of ["bm-f-identity-wrap", "bm-f-jump-wrap", "bm-f-ssh-row"])
      if ($(id)) $(id).classList.toggle("hidden", !ssh);
    updateBmButtons();
  }
  function updateBmButtons() {
    const has = !!(bmSel && bookmarks[bmSel.kind]?.[bmSel.index]);
    for (const id of ["bm-dup-btn", "bm-up-btn", "bm-down-btn", "bm-form-delete"])
      if ($(id)) $(id).disabled = !has;
    if ($("bm-up-btn")) $("bm-up-btn").disabled = !has || bmSel.index === 0;
    if ($("bm-down-btn")) $("bm-down-btn").disabled =
      !has || bmSel.index >= bookmarks[bmSel.kind].length - 1;
  }
  async function persistBookmarks(kind) {
    await invoke("conn_bookmarks_save", { kind, items: bookmarks[kind] });
  }
  function bookmarkFromForm() {
    const kind = $("bm-f-proto").value;
    const host = $("bm-f-host").value.trim().replace(/:+$/, "");
    const name = $("bm-f-name").value.trim() || host;
    const port = +$("bm-f-port").value || defaultPort(kind);
    if (!host || !name || port < 1 || port > 65535) return null;
    if (kind === "rclone") {
      const path = normalizeRemotePath($("bm-f-path").value, host);
      return { kind, bm: { name, remote: host, path } };
    }
    const prev = bmSel && bookmarks[bmSel.kind]?.[bmSel.index];
    return { kind, bm: { name, host, port, user: $("bm-f-user").value.trim(),
      password: $("bm-f-password").value,
      passwordRef: prev?.passwordRef || "",
      identityFile: kind === "ssh" ? $("bm-f-identity").value.trim() : "",
      jumpHost: kind === "ssh" ? $("bm-f-jump").value.trim() : "",
      useAgent: $("bm-f-agent").checked,
      hostKeyPolicy: $("bm-f-hostkey").value || "ask",
      path: $("bm-f-path").value.trim() || defaultRemotePath(kind) } };
  }
  async function saveBookmarkForm() {
    const got = bookmarkFromForm();
    if (!got) { $("bm-form-msg").textContent = t("bmInvalid"); toast(t("bmInvalid")); return; }
    const { kind, bm } = got;
    try {
      if (bmSel && bookmarks[bmSel.kind]?.[bmSel.index]) {
        if (bmSel.kind === kind) {
          bookmarks[kind][bmSel.index] = bm;
        } else { // protocol changed: move the entry
          bookmarks[bmSel.kind].splice(bmSel.index, 1);
          bookmarks[kind].push(bm);
          await persistBookmarks(bmSel.kind);
          bmSel = { kind, index: bookmarks[kind].length - 1 };
        }
      } else {
        bookmarks[kind].push(bm);
        bmSel = { kind, index: bookmarks[kind].length - 1 };
      }
      await persistBookmarks(kind);
      $("bm-form-msg").textContent = t("bmSaved", bm.name);
      log(t("bmSaved", bm.name));
      renderBookmarks();
    } catch (e) { log(e); toast(String(e)); }
  }
  function newBookmarkForm() {
    bmSel = null;
    $("bm-f-name").value = ""; $("bm-f-host").value = "";
    $("bm-f-user").value = ""; $("bm-f-password").value = "";
    $("bm-f-identity").value = ""; $("bm-f-jump").value = "";
    $("bm-f-agent").checked = true; $("bm-f-hostkey").value = "ask";
    $("bm-f-proto").value = proto();
    $("bm-f-port").value = defaultPort(proto());
    $("bm-f-path").value = defaultRemotePath(proto());
    $("bm-form-msg").textContent = "";
    onBmProtoChange(); renderBookmarks();
    $("bm-f-name").focus();
  }
  async function duplicateBookmark() {
    if (!bmSel || !bookmarks[bmSel.kind]?.[bmSel.index]) { toast(t("bmSelectFirst")); return; }
    const copy = JSON.parse(JSON.stringify(bookmarks[bmSel.kind][bmSel.index]));
    copy.name = `${bmLabel(bmSel.kind, copy)} (2)`;
    delete copy.passwordRef; // keyring entry is per bookmark
    bookmarks[bmSel.kind].splice(bmSel.index + 1, 0, copy);
    bmSel = { kind: bmSel.kind, index: bmSel.index + 1 };
    try { await persistBookmarks(bmSel.kind); } catch (e) { log(e); }
    selectBookmark(bmSel.kind, bmSel.index);
  }
  async function moveBookmark(delta) {
    if (!bmSel) return;
    const arr = bookmarks[bmSel.kind];
    const j = bmSel.index + delta;
    if (j < 0 || j >= arr.length) return;
    [arr[bmSel.index], arr[j]] = [arr[j], arr[bmSel.index]];
    bmSel = { kind: bmSel.kind, index: j };
    try { await persistBookmarks(bmSel.kind); } catch (e) { log(e); }
    renderBookmarks();
  }
  async function deleteBookmarkForm() {
    if (!bmSel || !bookmarks[bmSel.kind]?.[bmSel.index]) { toast(t("bmSelectFirst")); return; }
    const { kind, index } = bmSel;
    const name = bmLabel(kind, bookmarks[kind][index]);
    if (!await confirmModal(t("bmDeleteTitle"),
      `<p>${escapeHtml(name)}</p>`, t("deleteBtn"), true)) return;
    bookmarks[kind].splice(index, 1);
    bmSel = bookmarks[kind].length
      ? { kind, index: Math.min(index, bookmarks[kind].length - 1) } : null;
    bmEdit = null;
    try {
      await persistBookmarks(kind);
      log(t("bmDeleted", name));
    } catch (e) { log(e); toast(String(e)); }
    if (bmSel) selectBookmark(bmSel.kind, bmSel.index); else renderBookmarks();
  }
  function connectBookmark() {
    // Connect what the form shows (edits included), in current tab.
    const got = bookmarkFromForm();
    if (!got) { toast(t("bmInvalid")); return; }
    $("bm-window").classList.add("hidden");
    fillBookmark(got.kind, got.bm);
    connect();
  }
  function fillBookmark(kind, b) {
    $("proto").value = kind;
    if (kind === "rclone") {
      $("host").value = b.remote || "";
      $("remote-path").value = normalizeRemotePath(b.path || "", b.remote || "");
      onProtoChange();
      return;
    }
    $("host").value = b.host || "";
    $("port").value = b.port || defaultPort(kind);
    $("port").dataset.touched = "1";
    $("user").value = b.user || "";
    $("password").value = b.password || "";
    $("identity-file").value = b.identityFile || "";
    $("jump-host").value = b.jumpHost || "";
    $("use-agent").checked = b.useAgent !== false;
    $("hostkey-policy").value = b.hostKeyPolicy || "ask";
    $("remote-path").value = b.path || defaultRemotePath(kind);
    onProtoChange();
  }
  async function saveBookmark() {
    const c = conn();
    if (isRclone()) {
      if (!c.remote) { log(t("needHost")); toast(t("needHost")); return; }
      const path = normalizeRemotePath($("remote-path").value, c.remote);
      $("remote-path").value = path;
      const bm = { name: path ? `${c.remote}:${path}` : c.remote, remote: c.remote, path };
      if (bmEdit && bmEdit.kind === "rclone" && bmEdit.index < bookmarks.rclone.length) {
        bm.name = bookmarks.rclone[bmEdit.index].name || bm.name;
        bookmarks.rclone[bmEdit.index] = bm;
      } else {
        const dup = bookmarks.rclone.findIndex((x) => x.remote === bm.remote && (x.path || "") === bm.path);
        if (dup >= 0) { bm.name = bookmarks.rclone[dup].name || bm.name; bookmarks.rclone[dup] = bm; }
        else bookmarks.rclone.push(bm);
      }
      bmEdit = null;
      try {
        await invoke("conn_bookmarks_save", { kind: "rclone", items: bookmarks.rclone });
        log(t("bmSaved", bm.name)); renderBookmarks();
      } catch (e) { log(e); }
      return;
    }
    if (!c.host) { log(t("needHost")); toast(t("needHost")); return; }
    const kind = proto();
    const bm = { name: c.host, host: c.host, port: c.port, user: c.user,
      path: $("remote-path").value.trim() || defaultRemotePath(kind),
      password: c.password,
      identityFile: kind === "ssh" ? $("identity-file").value.trim() : "",
      jumpHost: kind === "ssh" ? $("jump-host").value.trim() : "",
      useAgent: $("use-agent").checked,
      hostKeyPolicy: $("hostkey-policy").value || "ask" };
    if (bmEdit && bmEdit.kind === kind && bmEdit.index < bookmarks[kind].length) {
      bm.name = bookmarks[kind][bmEdit.index].name || bm.name;
      bookmarks[kind][bmEdit.index] = bm;
    } else {
      const dup = bookmarks[kind].findIndex((x) => x.host === bm.host &&
        (x.port || defaultPort(kind)) === bm.port && (x.user || "") === bm.user);
      if (dup >= 0) { bm.name = bookmarks[kind][dup].name || bm.name; bookmarks[kind][dup] = bm; }
      else bookmarks[kind].push(bm);
    }
    bmEdit = null;
    try {
      await invoke("conn_bookmarks_save", { kind, items: bookmarks[kind] });
      log(t("bmSaved", bm.name)); renderBookmarks();
    } catch (e) { log(e); }
  }
  async function importExplorerBookmarks() {
    const plan = [];
    for (const kind of ["ssh", "ftp"]) {
      let imported = [];
      try { imported = await invoke("explorer_bookmarks_load", { kind }) || []; }
      catch (e) { log(e); }
      const { merged, added } = mergeBookmarks(bookmarks[kind], imported);
      if (added.length) plan.push({ kind, merged, added });
    }
    const total = plan.reduce((n, p) => n + p.added.length, 0);
    if (!total) { log(t("importNone")); toast(t("importNone")); return; }
    const names = plan.flatMap((p) => p.added.map((b) =>
      `${p.kind.toUpperCase()} · ${b.name || b.host} (${b.user ? b.user + "@" : ""}${b.host}:${b.port || defaultPort(p.kind)})`));
    if (!await confirmModal(t("importTitle"), t("importBody", listHtml(names)), t("importBtn"))) return;
    for (const p of plan) {
      bookmarks[p.kind] = p.merged;
      await invoke("conn_bookmarks_save", { kind: p.kind, items: p.merged });
    }
    log(t("importDone", total)); renderBookmarks();
  }


  /* ---------- v33: SSH config / host key / preview / edit / chmod / sync ---------- */
  const hostKeyKnownCache = new Set();
  async function checkHostKey(manual = false) {
    if (proto() !== "ssh") { if (manual) toast("SSH에서만 호스트키를 확인해요"); return true; }
    const c = conn();
    if (!c.host) { toast(t("needHost")); return false; }
    const cacheKey = `${c.host}:${c.port}`;
    if (!manual && hostKeyKnownCache.has(cacheKey)) return true;
    let info;
    try { info = await invoke("ssh_hostkey_check", { host: c.host, port: c.port }); }
    catch (e) { log(e); toast(String(e)); return false; }
    const lines = (info.keys || []).map((k) =>
      `${escapeHtml(k.key_type)} · ${escapeHtml(k.fingerprint)}`).join("<br>");
    if (info.known) {
      hostKeyKnownCache.add(cacheKey);
      if (manual) await modal(t("hostKeyBtn"),
        `<p>${escapeHtml(c.host)}:${c.port} — 이미 기록된 호스트키예요.</p><p>${lines}</p>`,
        [{ label: t("okBtn"), value: true, primary: true }]);
      return true;
    }
    if ($("hostkey-policy").value === "accept-new" && !manual) return true;
    if ($("hostkey-policy").value === "strict" && !manual) {
      log(`호스트키가 기록돼 있지 않아 엄격 모드에서 접속을 막았어요: ${c.host}:${c.port}`);
      toast("호스트키 미기록 — 엄격 모드라 접속하지 않았어요");
      return false;
    }
    const ok = await confirmModal(t("hostKeyBtn"),
      `<p>처음 접속하는 서버예요. 지문이 서버 관리자가 알려준 값과 같은지 확인하세요.</p>` +
      `<p><strong>${escapeHtml(c.host)}:${c.port}</strong><br>${lines}</p>` +
      `<p class="muted">수락하면 ~/.ssh/known_hosts에 기록해요. 다르면 취소하세요.</p>`,
      "지문 확인하고 기록");
    if (!ok) return false;
    try {
      const first = (info.keys || [])[0];
      log(await invoke("ssh_hostkey_accept",
        { host: c.host, port: c.port, fingerprint: first?.fingerprint || "" }));
      hostKeyKnownCache.add(cacheKey);
      return true;
    } catch (e) { log(e); toast(String(e)); return false; }
  }

  async function importSshConfig() {
    let hosts;
    try { hosts = await invoke("ssh_config_hosts"); }
    catch (e) { log(e); toast(String(e)); return; }
    if (!hosts.length) { toast("~/.ssh/config에 Host 항목이 없어요"); return; }
    const body = `<p>~/.ssh/config에서 ${hosts.length}개를 찾았어요. 누르면 접속 칸을 채워요. 자동 접속은 하지 않아요.</p>` +
      hosts.map((h, i) =>
        `<p><button type="button" data-sshcfg="${i}">${escapeHtml(h.alias)}</button> ` +
        `${escapeHtml(h.user ? h.user + "@" : "")}${escapeHtml(h.host_name)}:${h.port}` +
        `${h.identity_file ? " · 키 " + escapeHtml(h.identity_file) : ""}` +
        `${h.proxy_jump ? " · 점프 " + escapeHtml(h.proxy_jump) : ""}</p>`).join("");
    const promise = modal(t("sshConfigBtn"), body,
      [{ label: t("closeBtn"), value: null }]);
    document.querySelectorAll("[data-sshcfg]").forEach((btn) => {
      btn.onclick = () => {
        const h = hosts[Number(btn.dataset.sshcfg)];
        $("proto").value = "ssh";
        $("host").value = h.host_name;
        $("port").value = h.port || 22;
        $("port").dataset.touched = "1";
        $("user").value = h.user || "";
        $("identity-file").value = h.identity_file || "";
        $("jump-host").value = h.proxy_jump || "";
        onProtoChange();
        $("modal").classList.add("hidden");
        log(`ssh config 불러옴: ${h.alias} → ${h.host_name}:${h.port} (접속은 [연결] 버튼)`);
      };
    });
    await promise;
  }

  function remoteConnArg() {
    const c = conn();
    return isRclone()
      ? { proto: "rclone", remote: c.remote }
      : { proto: proto(), host: c.host, port: c.port,
          user: c.user, password: c.password };
  }
  function selectedRemoteItem() {
    return remoteItems.find((i) => i.name === remoteAnchor) ||
      remoteItems.find((i) => remoteSel.has(i.name)) || null;
  }
  function remoteItemPath(item) {
    return remoteJoin($("remote-path").value.trim() ||
      defaultRemotePath(proto()), item.name, proto());
  }

  async function remotePreview() {
    const item = selectedRemoteItem();
    if (!connected || !item || item.is_dir) {
      toast("원격 파일 하나를 먼저 고르세요"); return;
    }
    const path = remoteItemPath(item);
    try {
      const r = await invoke("remote_preview",
        { conn: remoteConnArg(), path });
      $("modal-box").classList.add("wide");
      await modal(`${t("previewBtn")} — ${item.name}`,
        `<pre class="preview-pre">${escapeHtml(r.text)}</pre>` +
        (r.truncated ? `<p class="muted">처음 256KB만 보여줘요.</p>` : ""),
        [{ label: t("closeBtn"), value: true, primary: true }]);
      $("modal-box").classList.remove("wide");
    } catch (e) { log(e); toast(String(e)); }
  }

  async function remoteEdit() {
    const item = selectedRemoteItem();
    if (!connected || !item || item.is_dir) {
      toast("원격 파일 하나를 먼저 고르세요"); return;
    }
    const path = remoteItemPath(item);
    let opened;
    try {
      opened = await invoke("remote_edit_open",
        { conn: remoteConnArg(), path });
    } catch (e) { log(e); toast(String(e)); return; }
    log(`원격 편집 열림: ${path} → ${opened.local_path}`);
    const choice = await modal(t("remoteEditBtn"),
      `<p>${escapeHtml(path)}를 편집기로 열었어요.</p>` +
      `<p class="muted">고친 뒤 저장하고 아래 버튼을 누르면 다시 올려요. ` +
      `편집 중에 원격 파일이 바뀌었으면 덮어쓰지 않고 알려줘요.</p>` +
      `<p class="muted">${escapeHtml(opened.local_path)}</p>`,
      [{ label: t("closeBtn"), value: null },
       { label: "저장한 내용 다시 올리기", value: "upload", primary: true }]);
    if (choice !== "upload") return;
    try {
      log(await invoke("remote_edit_upload",
        { conn: remoteConnArg(), path,
          localPath: opened.local_path, force: false }));
      refreshRemote(true);
    } catch (e) {
      if (String(e).startsWith("CONFLICT:")) {
        const force = await confirmModal("원격 파일이 바뀌었어요",
          `<p>${escapeHtml(String(e).slice(9).trim())}</p>`,
          "그래도 덮어쓰기", true);
        if (!force) return;
        try {
          log(await invoke("remote_edit_upload",
            { conn: remoteConnArg(), path,
              localPath: opened.local_path, force: true }));
          refreshRemote(true);
        } catch (e2) { log(e2); toast(String(e2)); }
      } else { log(e); toast(String(e)); }
    }
  }

  async function remoteChmod() {
    const item = selectedRemoteItem();
    if (!connected || !item) { toast("원격 항목 하나를 먼저 고르세요"); return; }
    const path = remoteItemPath(item);
    let recursive = false;
    const promise = modal(t("chmodBtn"),
      `<p>${escapeHtml(path)}</p>` +
      `<label><input type="checkbox" id="chmod-recursive"> 하위 폴더까지 (SSH만)</label>`,
      [{ label: t("cancelBtn"), value: null },
       { label: "권한 바꾸기", value: true, primary: true }],
      "644 / 755 / 4755", item.is_dir ? "755" : "644");
    const box = $("chmod-recursive");
    if (box) box.onchange = () => { recursive = box.checked; };
    const mode = await promise;
    if (!mode) return;
    try {
      log(await invoke("remote_chmod",
        { conn: remoteConnArg(), path, mode: String(mode), recursive }));
      refreshRemote(true);
    } catch (e) { log(e); toast(String(e)); }
  }

  function syncProfiles() {
    if (!Array.isArray(settings.syncProfiles)) settings.syncProfiles = [];
    return settings.syncProfiles;
  }
  function syncRequestFromForm() {
    const excludes = $("sync-excludes").value.split(",")
      .map((x) => x.trim()).filter(Boolean);
    return {
      conn: remoteConnArg(),
      localPath: $("sync-local").value.trim(),
      remotePath: $("sync-remote").value.trim(),
      direction: $("sync-direction").value,
      deleteExtra: $("sync-delete").checked,
      excludes,
    };
  }
  function syncProfileFromForm() {
    const c = conn();
    return {
      name: $("sync-name").value.trim() || "동기화",
      proto: proto(),
      host: c.host || "", remote: c.remote || "",
      port: c.port || defaultPort(proto()), user: c.user || "",
      identityFile: $("identity-file").value.trim(),
      jumpHost: $("jump-host").value.trim(),
      useAgent: $("use-agent").checked,
      hostKeyPolicy: $("hostkey-policy").value,
      localPath: $("sync-local").value.trim(),
      remotePath: $("sync-remote").value.trim(),
      direction: $("sync-direction").value,
      deleteExtra: $("sync-delete").checked,
      excludes: $("sync-excludes").value.trim(),
      autoRun: false,
    };
  }
  function fillSyncProfile(p) {
    if (!p) return;
    $("proto").value = p.proto || "ssh";
    $("host").value = p.proto === "rclone" ? (p.remote || "") : (p.host || "");
    $("port").value = p.port || defaultPort(p.proto || "ssh");
    $("user").value = p.user || "";
    $("identity-file").value = p.identityFile || "";
    $("jump-host").value = p.jumpHost || "";
    $("use-agent").checked = p.useAgent !== false;
    $("hostkey-policy").value = p.hostKeyPolicy || "ask";
    const bm = (bookmarks[p.proto] || []).find((b) =>
      p.proto === "rclone" ? b.remote === p.remote
        : b.host === p.host && (b.user || "") === (p.user || ""));
    $("password").value = bm?.password || $("password").value;
    onProtoChange();
    $("sync-name").value = p.name || "";
    $("sync-local").value = p.localPath || $("local-path").value;
    $("sync-remote").value = p.remotePath || $("remote-path").value;
    $("sync-direction").value = p.direction || "bidirectional";
    $("sync-delete").checked = !!p.deleteExtra;
    $("sync-excludes").value = p.excludes || "";
  }

  async function openSyncProfiles() {
    const profiles = syncProfiles();
    const options = profiles.map((p, i) =>
      `<option value="${i}">${escapeHtml(p.name)}</option>`).join("");
    const body =
      `<p class="muted">자동 실행은 없어요. 계획표를 먼저 보고, 확인한 뒤에만 실행해요. ` +
      `양방향에서는 한쪽에만 있는 파일을 지우지 않고 복사하며, 충돌 파일은 건너뛰어요.</p>` +
      `<div class="sync-form">` +
      `<label>저장된 프로필<select id="sync-profile"><option value="-1">(새 프로필)</option>${options}</select></label>` +
      `<label>이름<input id="sync-name" value="동기화"></label>` +
      `<label>내 폴더<input id="sync-local" value="${escapeHtml($("local-path").value)}"></label>` +
      `<label>원격 폴더<input id="sync-remote" value="${escapeHtml($("remote-path").value)}"></label>` +
      `<label>방향<select id="sync-direction">` +
      `<option value="bidirectional">양방향 (새 파일·최신 파일)</option>` +
      `<option value="upload">올리기만 (내 폴더 → 원격)</option>` +
      `<option value="download">내리기만 (원격 → 내 폴더)</option></select></label>` +
      `<label>제외 패턴 (쉼표)<input id="sync-excludes" placeholder="*.tmp, .git, node_modules"></label>` +
      `<label class="full"><span><input type="checkbox" id="sync-delete"> ` +
      `한 방향 동기화에서 반대쪽에만 있는 파일 삭제 (계획표에 먼저 표시 · 내 폴더는 휴지통)</span></label>` +
      `</div>`;
    $("modal-box").classList.add("wide");
    const promise = modal(t("syncBtn"), body, [
      { label: t("closeBtn"), value: null },
      { label: "프로필 저장", value: "save" },
      { label: "계획표 보기", value: "plan", primary: true },
    ]);
    const sel = $("sync-profile");
    if (sel) sel.onchange = () => {
      const p = profiles[Number(sel.value)];
      if (p) fillSyncProfile(p);
    };
    if (profiles.length && sel) { sel.value = "0"; fillSyncProfile(profiles[0]); }
    const choice = await promise;
    $("modal-box").classList.remove("wide");
    if (!choice) return;
    if (choice === "save") {
      const p = syncProfileFromForm();
      const idx = profiles.findIndex((x) => x.name === p.name);
      if (idx >= 0) profiles[idx] = p; else profiles.push(p);
      settings.syncProfiles = profiles;
      saveSettings();
      log(`동기화 프로필 저장: ${p.name} (자동 실행 꺼짐)`);
      toast(`프로필 저장: ${p.name}`);
      return;
    }
    await showSyncPlan(syncRequestFromForm());
  }

  async function showSyncPlan(req) {
    if (!req.localPath || !req.remotePath) {
      toast("내 폴더와 원격 폴더를 입력하세요"); return;
    }
    if (req.conn.proto === "ssh" && !(await checkHostKey(false))) return;
    let plan;
    try {
      log("동기화 계획표 만드는 중 (목록만 확인, 전송·삭제 없음)…");
      plan = await invoke("sync_plan_cmd", { req });
    } catch (e) { log(e); toast(String(e)); return; }
    const section = (title, count, bytes, sample) =>
      `<details class="sync-plan"${count ? " open" : ""}><summary>${title}: ` +
      `${fmtCount(count)}개 · ${fmtBytes(bytes)}</summary>` +
      (sample.length ? `<ul>${listHtml(sample)}</ul>` +
        (count > sample.length
          ? `<p class="muted">처음 ${sample.length}개만 표시, 개수는 정확해요.</p>` : "")
        : "") + `</details>`;
    const deletes = plan.delete_remote_count + plan.delete_local_count;
    const body =
      `<p>같음 ${fmtCount(plan.same_count)}개 · 충돌 ${fmtCount(plan.conflict_count)}개 (건너뜀)</p>` +
      section("올리기", plan.upload_count, plan.upload_bytes, plan.upload_sample) +
      section("내리기", plan.download_count, plan.download_bytes, plan.download_sample) +
      section("원격 삭제", plan.delete_remote_count,
        plan.delete_remote_bytes, plan.delete_remote_sample) +
      section("내 폴더 휴지통 이동", plan.delete_local_count,
        plan.delete_local_bytes, plan.delete_local_sample) +
      section("충돌 (실행 안 함)", plan.conflict_count, 0, plan.conflict_sample) +
      (plan.note ? `<p class="muted">${escapeHtml(plan.note)}</p>` : "") +
      `<p class="muted">아직 아무것도 전송·삭제하지 않았어요.</p>`;
    $("modal-box").classList.add("wide");
    const ok = await modal("동기화 계획표", body, [
      { label: t("cancelBtn"), value: null },
      { label: deletes ? `삭제 ${deletes}개 포함해 실행` : "이 계획대로 실행",
        value: true, primary: !deletes, danger: !!deletes },
    ]);
    $("modal-box").classList.remove("wide");
    if (!ok) { log("동기화 취소 — 전송·삭제 없음"); return; }
    try {
      log(await invoke("sync_execute_cmd", { req }));
      refreshLocal(true);
      if (connected) refreshRemote(true);
    } catch (e) { log(e); toast(String(e)); }
  }

  function showCtxMenu(which, x, y) {
    const menu = $("ctxmenu");
    const sel = which === "local" ? localSel : remoteSel;
    const anchor = which === "local" ? localAnchor : remoteAnchor;
    const items0 = which === "local" ? localItems : remoteItems;
    const cur = items0.find((i) => i.name === anchor) ||
      items0.find((i) => sel.has(i.name));
    const items = [
      [t("ctxOpen"), () => cur && openItem(which, cur), !cur],
      [t("rename") + "  (Shift+F6)", () => renameItem(which), sel.size !== 1],
      null,
      [`← ${t("back")}`, () => goBack(which)],
      [`→ ${t("forward")}`, () => goForward(which)],
      [`↑ ${t("ctxUp")}`, () => goUp(which)],
      [`⌂ ${t("ctxHome")}`, () => goHome(which)],
      null,
      [which === "local" ? t("ctxUpload") : t("ctxDownload"),
        () => which === "local" ? upload() : download()],
      [t("ctxQueue"), () => which === "local" ? upload() : download()],
      [t("ctxMove"), () => { setActivePane(which); moveActive(); }, sel.size === 0],
      null,
      [t("ctxSelectAll"), () => selectAllVisible(which)],
      [t("ctxClear"), () => clearSelection(which)],
      [t("selInvert"), () => invertVisible(which)],
      [t("ctxRefresh"), () => which === "local" ? refreshLocal() : refreshRemote()],
      null,
      ...(which === "remote" ? [
        [t("previewBtn"), () => remotePreview(), !cur || cur.is_dir],
        [t("remoteEditBtn"), () => remoteEdit(), !cur || cur.is_dir],
        [t("chmodBtn"), () => remoteChmod(), !cur],
      ] : []),
      [t("syncBtn"), () => openSyncProfiles()],
      [t("mkdir"), () => mkdir(which)],
      [t("del"), () => which === "local" ? deleteLocal() : deleteRemote(), sel.size === 0],
      null,
      ...(isRclone() ? [[t("compareOnlyBtn"), () => comparePanes(true)], [t("compareBtn"), () => comparePanes()]] : []),
      [t("bmWindow"), () => openBmWindow()],
      [which === "remote" && connected ? t("ctxDisconnect") : t("ctxConnect"),
        () => which === "remote" && connected ? disconnect() : connect()],
    ];
    menu.innerHTML = "";
    items.forEach((it) => {
      if (!it) { const d = document.createElement("div"); d.className = "ctx-sep"; menu.appendChild(d); return; }
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = it[0];
      b.disabled = !!it[2];
      b.onclick = () => { menu.classList.add("hidden"); it[1](); };
      menu.appendChild(b);
    });
    menu.classList.remove("hidden");
    // Clamp inside the window (menu scrolls if taller than screen).
    menu.style.left = Math.max(4, Math.min(x, innerWidth - menu.offsetWidth - 6)) + "px";
    menu.style.top = Math.max(4, Math.min(y, innerHeight - menu.offsetHeight - 6)) + "px";
  }
  /* ---------- panes ---------- */
  function rowHtml(item, sel) {
    const icon = item.is_dir ? "📁" : "📄";
    return `<input type="checkbox" ${sel ? "checked" : ""} tabindex="-1">` +
      `<span class="fname">${icon} ${escapeHtml(item.name)}</span>` +
      `<span class="fsize">${escapeHtml(displaySize(item))}</span>` +
      `<span class="fdate">${escapeHtml(item.modified || "")}</span>`;
  }

  function renderSortHeads() {
    document.querySelectorAll("[data-sort-pane]").forEach((btn) => {
      const sort = settings[btn.dataset.sortPane + "Sort"] || { key: "name", dir: 1 };
      const active = sort.key === btn.dataset.sortKey;
      btn.textContent = t(btn.dataset.sortKey === "modified" ? "modified" : btn.dataset.sortKey)
        + (active ? (sort.dir === 1 ? " ▲" : " ▼") : "");
      btn.title = t("sortHint");
      btn.classList.toggle("sort-active", active);
    });
  }
  function toggleSort(which, key) {
    const cur = settings[which + "Sort"] || { key: "name", dir: 1 };
    // First Size click: biggest first (the usual reason to sort by
    // size); first Name/Modified click: ascending. Again: reverse.
    settings[which + "Sort"] = cur.key === key
      ? { key, dir: cur.dir === 1 ? -1 : 1 }
      : { key, dir: key === "size" ? -1 : 1 };
    saveSettings();
    setActivePane(which);
    renderPane(which);
  }
  function paneItems(which) { return which === "local" ? localItems : remoteItems; }
  function paneSel(which) { return which === "local" ? localSel : remoteSel; }
  function paneAnchor(which) { return which === "local" ? localAnchor : remoteAnchor; }
  function setPaneSel(which, sel, anchor) {
    if (which === "local") { localSel = sel; localAnchor = anchor; }
    else { remoteSel = sel; remoteAnchor = anchor; }
  }
  function currentVisible(which) {
    return visibleItems(paneItems(which), $(which + "-filter").value,
      settings[which + "Sort"] || { key: "name", dir: 1 });
  }
  function updatePaneStatus(which) {
    const items = paneItems(which), sel = paneSel(which);
    const selBytes = items.filter((i) => sel.has(i.name))
      .reduce((n, i) => n + itemBytes(i), 0);
    $(which + "-status").textContent =
      t("items", items.length, sel.size) +
      (sel.size ? ` · ${fmtBytes(selBytes)}` : "");
    updateStatusBar(); updateTransferButtons();
  }
  /* v17: selection changes update row classes/checkboxes IN PLACE.
     v16 re-rendered the whole pane on every click and read
     scrollTop AFTER clearing innerHTML (always 0), so the list
     jumped to the top and the second click of a double-click
     landed on a different folder ("다른데가 계속 클릭됨"). */
  function updateSelectionUI(which) {
    const sel = paneSel(which), anchor = paneAnchor(which);
    $(which + "-list").querySelectorAll(".file-row").forEach((row) => {
      const on = sel.has(row.dataset.name);
      row.classList.toggle("sel", on);
      row.classList.toggle("cursor", row.dataset.name === anchor);
      const cb = row.querySelector("input[type=checkbox]");
      if (cb) cb.checked = on;
    });
    updatePaneStatus(which);
  }
  function scrollCursorIntoView(which) {
    const anchor = paneAnchor(which);
    if (!anchor) return;
    const row = $(which + "-list").querySelector(
      `.file-row[data-name="${CSS.escape(anchor)}"]`);
    row?.scrollIntoView({ block: "nearest" });
  }
  function renderPane(which) {
    const isLocal = which === "local";
    const items = paneItems(which);
    const sel = paneSel(which);
    const el = $(which + "-list");
    const scrollTop = el.scrollTop; // capture BEFORE clearing
    el.innerHTML = "";
    if (!isLocal && !connected) {
      el.innerHTML = `<div class="empty-note">${escapeHtml(t("notConnected"))}</div>`;
    }
    const visible = currentVisible(which);
    paneVisible[which] = visible.map((x) => x.name);
    renderSortHeads();
    visible.forEach((item, i) => {
      const row = document.createElement("div");
      row.className = "file-row" + (sel.has(item.name) ? " sel" : "") +
        (paneAnchor(which) === item.name ? " cursor" : "");
      row.dataset.name = item.name;
      row.dataset.path = item.path || item.name;
      row.dataset.index = String(i);
      row.innerHTML = rowHtml(item, sel.has(item.name));
      row.onmousedown = (e) => {
        if (e.button !== 0) return;
        // Resolve by stable name from the row itself, not by a
        // captured visual index that sorting/filtering can shift.
        const target = resolveClickedItem(paneItems(which), row.dataset.name);
        if (!target) return;
        const idx = paneVisible[which].indexOf(target.name);
        if (e.detail === 2 && !e.ctrlKey && !e.metaKey && !e.shiftKey &&
            e.target.type !== "checkbox") {
          e.preventDefault();
          setActivePane(which);
          openItem(which, target);
          return;
        }
        if (e.ctrlKey || e.metaKey || e.shiftKey ||
            e.target.type === "checkbox") e.preventDefault();
        setActivePane(which);
        el.focus({ preventScroll: true });
        // v18: capture the selection BEFORE this click; the drag
        // sweep unions with it instead of the post-click set.
        const baseBefore = new Set(paneSel(which));
        selectRow(which, idx, e);
        // Drag-select only after real movement (>5px), never from
        // the checkbox, and never via re-render (which used to
        // cascade mouseenter onto rows under the cursor).
        dragSel = e.target.type === "checkbox" ? null
          : { which, start: idx, startX: e.clientX, startY: e.clientY,
              active: false,
              additive: !!(e.ctrlKey || e.metaKey) ||
                settings.stickySelection !== false,
              base: baseBefore };
      };
      row.onmouseenter = (e) => {
        if (!dragSel || dragSel.which !== which || !(e.buttons & 1)) return;
        if (!dragSel.active) {
          if (Math.hypot(e.clientX - dragSel.startX,
              e.clientY - dragSel.startY) <= 5) return;
          dragSel.active = true;
        }
        const idx = paneVisible[which].indexOf(row.dataset.name);
        if (idx < 0) return;
        const names = paneVisible[which];
        const next = dragSelection(names, dragSel.base,
          dragSel.start, idx, dragSel.additive);
        setPaneSel(which, next, names[dragSel.start]);
        updateSelectionUI(which);
      };
      row.ondblclick = (e) => {
        if (e.target.type === "checkbox") return;
        const target = resolveClickedItem(paneItems(which), row.dataset.name);
        if (target) openItem(which, target);
      };
      row.oncontextmenu = (e) => { e.preventDefault(); setActivePane(which);
        // v18: right-click adds this row (or keeps it) and never
        // clears the rest of the selection.
        const idx = paneVisible[which].indexOf(row.dataset.name);
        if (idx >= 0) selectRow(which, idx, e);
        showCtxMenu(which, e.clientX, e.clientY); };
      el.appendChild(row);
    });
    el.scrollTop = scrollTop;
    updatePaneStatus(which);
  }
  function selectRow(which, i, e) {
    const names = paneVisible[which];
    const next = nextSelection(names, paneSel(which), paneAnchor(which), i, {
      ctrl: !!(e.ctrlKey || e.metaKey), shift: !!e.shiftKey,
      checkbox: e.target?.type === "checkbox",
      right: e.type === "contextmenu" || e.button === 2,
      sticky: settings.stickySelection !== false });
    setPaneSel(which, next.selected, next.anchor);
    updateSelectionUI(which);
  }
  function openItem(which, item) {
    // v26: mousedown(detail=2) and dblclick both land here for
    // one double-click; the second call used to list the same
    // folder again (or start the same file transfer twice).
    const openKey = which + "|" + (item.path || item.name) +
      "|" + (item.is_dir ? "d" : "f");
    const now = Date.now();
    if (isDuplicateOpen(lastOpen, openKey, now)) return;
    lastOpen = { key: openKey, at: now };
    if (item.is_dir) {
      if (which === "local") { $("local-path").value = item.path; refreshLocal(); }
      else {
        const prev = $("remote-path").value;
        // Stale listing (field already moved, refresh in flight):
        // joining again is how "mnt-date/mnt-date" happened.
        if (remoteListedPath !== null &&
            normalizeRemotePath(prev, conn().remote) !==
              normalizeRemotePath(remoteListedPath, conn().remote)) {
          refreshRemote(); return;
        }
        $("remote-path").value =
          remoteJoin(prev, item.name, proto());
        refreshRemote().then((ok) => {
          if (!ok) $("remote-path").value = prev;
        });
      }
    } else if (which === "local") {
      // v18: double-click transfers the selected set when this
      // file is in it, else just this file — selection untouched.
      localAnchor = item.name; updateSelectionUI("local");
      upload(localSel.has(item.name) ? null : item);
    } else {
      remoteAnchor = item.name; updateSelectionUI("remote");
      download(remoteSel.has(item.name) ? null : item);
    }
  }

  function refreshLocal(force = false) {
    const path = $("local-path").value.trim() || "~";
    const key = path + "|" + (settings.showHidden ? "h" : "");
    if (localFlight.has(key)) {
      const pending = localFlight.run(key, () => true);
      // force (after a mutation): fresh listing once it settles.
      return force ? pending.then(() => refreshLocal()) : pending;
    }
    const seq = ++localListSeq;
    return localFlight.run(key, async () => {
    try {
      const items = await invoke("local_list", { path, showHidden: settings.showHidden });
      if (seq !== localListSeq) return true; // newer refresh won
      localItems = items;
      if (!navigating && localHist[localHistIdx] !== path) {
        localHist = localHist.slice(0, localHistIdx + 1); localHist.push(path);
        localHistIdx = localHist.length - 1;
      }
      // v16: refreshing the same folder keeps the selection
      // (names that still exist); navigating elsewhere clears it.
      if (localListedPath === path) {
        const names = new Set(localItems.map((i) => i.name));
        localSel = new Set([...localSel].filter((n) => names.has(n)));
      } else { localSel.clear(); localAnchor = null; }
      localListedPath = path;
      updateNav();
      settings.localPath = path; saveSettings();
      renderPane("local");
      return true;
    } catch (e) { if (seq === localListSeq) log(e); return false; }
    });
  }
  /* v26: backend listing fetch shared by connect() and
     refreshRemote() — same tab+connection+path in flight means
     one rclone/FTP/SSH call, whoever asked first. */
  function remoteListKey(c, rp) {
    return [activeSite, proto(), c.remote || c.host || "",
      c.user || "", c.port || "", rp].join("|");
  }
  function fetchRemoteItems(c, rp) {
    return fetchFlight.run(remoteListKey(c, rp),
      () => invoke(proto() + "_list", { ...c, path: rp }));
  }
  function refreshRemote(force = false) {
    if (!connected) { renderPane("remote"); return Promise.resolve(false); }
    let rp = $("remote-path").value.trim() || defaultRemotePath(proto());
    if (isRclone()) { rp = normalizeRemotePath(rp, conn().remote);
      $("remote-path").value = rp; }
    const c = conn();
    const key = remoteListKey(c, rp);
    // Join the in-flight refresh: no second backend call and no
    // duplicate "목록 가져오는 중…" / result log lines.
    if (remoteFlight.has(key)) {
      const pending = remoteFlight.run(key, () => true);
      return force ? pending.then(() => refreshRemote()) : pending;
    }
    const seq = ++remoteListSeq;
    const site = activeSite;
    return remoteFlight.run(key, async () => {
    log(t("listing"));
    try {
      const items = await fetchRemoteItems(c, rp);
      if (seq !== remoteListSeq || site !== activeSite)
        return true; // newer refresh / other tab won
      remoteItems = items;
      if (!navigating && remoteHist[remoteHistIdx] !== rp) {
        remoteHist = remoteHist.slice(0, remoteHistIdx + 1); remoteHist.push(rp);
        remoteHistIdx = remoteHist.length - 1;
      }
      if (remoteListedPath === rp) {
        const names = new Set(remoteItems.map((i) => i.name));
        remoteSel = new Set([...remoteSel].filter((n) => names.has(n)));
      } else { remoteSel = new Set(); remoteAnchor = null; }
      remoteListedPath = rp;
      updateNav();
      renderPane("remote");
      log(`${rp} — ${remoteItems.length}`);
      return true;
    } catch (e) { if (seq === remoteListSeq) log(e); return false; }
    });
  }

  async function connect() {
    if (connecting) return;
    const c = conn();
    if (!(c.host || c.remote)) { log(t("needHost")); toast(t("needHost")); return; }
    if (proto() === "ssh" && !(await checkHostKey(false))) return;
    connecting = true; $("connect-btn").disabled = true;
    const started = Date.now();
    log(t("connectingTo", connLabel()));
    const slow = setInterval(() =>
      log(t("connectSlow", Math.round((Date.now() - started) / 1000))), 5000);
    try {
      let rp = $("remote-path").value.trim() || defaultRemotePath(proto());
      if (isRclone()) { rp = normalizeRemotePath(rp, c.remote);
        $("remote-path").value = rp; }
      remoteItems = await fetchRemoteItems(c, rp);
      connected = true; remoteSel = new Set(); remoteListedPath = rp;
      if (remoteHist[remoteHistIdx] !== rp) {
        remoteHist = remoteHist.slice(0, remoteHistIdx + 1); remoteHist.push(rp);
        remoteHistIdx = remoteHist.length - 1;
      }
      updateNav();
      $("remote-state").textContent = t("connectedTo", connLabel());
      renderPane("remote"); renderSiteTabs();
      log(t("connectedTo", connLabel()) + ` — ${remoteItems.length} (${((Date.now() - started) / 1000).toFixed(1)}s)`);
    } catch (e) { connected = false; log(e); renderPane("remote"); renderSiteTabs(); }
    finally { clearInterval(slow); connecting = false; $("connect-btn").disabled = false; }
  }
  function disconnect() {
    remoteListSeq++; // in-flight listing must not resurrect items
    connected = false; remoteItems = []; remoteSel = new Set();
    $("remote-state").textContent = "";
    renderPane("remote"); renderSiteTabs(); log(t("disconnected"));
  }

  /* ---------- v2: site tabs / navigation / bookmark window ---------- */
  function saveSite() {
    sites[activeSite] = { proto: proto(), host: $("host").value,
      port: +$("port").value || defaultPort(proto()),
      portTouched: !!$("port").dataset.touched, user: $("user").value,
      password: $("password").value,
      identityFile: $("identity-file").value, jumpHost: $("jump-host").value,
      useAgent: $("use-agent").checked,
      hostKeyPolicy: $("hostkey-policy").value,
      remotePath: $("remote-path").value,
      remoteItems: remoteItems.slice(), remoteSel: new Set(remoteSel),
      connected, remoteState: $("remote-state").textContent,
      remoteHist: remoteHist.slice(), remoteHistIdx,
      remoteAnchor, remoteListedPath,
      remoteFilter: $("remote-filter").value,
      remoteScroll: $("remote-list").scrollTop };
  }
  function persistSites() {
    settings.sites = sites.map(siteDescriptor);
    settings.activeSite = activeSite;
    saveSettings();
  }
  function loadSite(i) {
    const st = sites[i]; if (!st) return;
    $("proto").value = st.proto; $("host").value = st.host;
    $("port").value = st.port;
    if (st.portTouched) $("port").dataset.touched = "1"; else delete $("port").dataset.touched;
    $("user").value = st.user; $("password").value = st.password || "";
    $("identity-file").value = st.identityFile || "";
    $("jump-host").value = st.jumpHost || "";
    $("use-agent").checked = st.useAgent !== false;
    $("hostkey-policy").value = st.hostKeyPolicy || "ask";
    $("remote-path").value = st.remotePath;
    remoteItems = (st.remoteItems || []).slice();
    remoteSel = new Set(st.remoteSel || []);
    connected = st.connected;
    remoteHist = (st.remoteHist || []).slice(); remoteHistIdx = st.remoteHistIdx;
    remoteAnchor = st.remoteAnchor ?? null;
    remoteListedPath = st.remoteListedPath ?? null;
    $("remote-filter").value = st.remoteFilter || "";
    $("remote-state").textContent = st.remoteState || "";
    onProtoChange();
    renderPane("remote");
    $("remote-list").scrollTop = st.remoteScroll || 0;
    updateNav(); renderSiteTabs();
  }
  function renderSiteTabs() {
    const bar = $("site-tabs"); if (!bar) return;
    saveSite();
    bar.innerHTML = "";
    sites.forEach((st, i) => {
      const tab = document.createElement("div");
      tab.className = "site-tab" + (i === activeSite ? " active" : "");
      tab.setAttribute("role", "tab");
      const label = st.host ? (st.proto === "rclone" ? `${st.host}:` : `${st.proto.toUpperCase()} ${st.host}`) : t("siteTab", i + 1);
      tab.title = label;
      const name = document.createElement("span");
      name.className = "site-tab-name";
      name.innerHTML = `${st.connected ? '<span class="dot">●</span> ' : ""}${escapeHtml(label)}`;
      name.onclick = () => { if (i === activeSite) return; saveSite(); activeSite = i; loadSite(i); persistSites(); };
      tab.appendChild(name);
      if (sites.length > 1) {
        const x = document.createElement("button");
        x.type = "button"; x.className = "site-close"; x.textContent = "×";
        x.title = t("closeSite");
        x.onclick = (e) => { e.stopPropagation(); closeSite(i); };
        tab.appendChild(x);
      }
      bar.appendChild(tab);
    });
    const add = $("site-add");
    if (add) { add.disabled = sites.length >= MAX_SITES; add.title = t("addSite"); }
  }
  function addSite() {
    if (sites.length >= MAX_SITES) { toast(t("siteMax")); return; }
    saveSite();
    sites.push(blankSite());
    activeSite = sites.length - 1;
    loadSite(activeSite); persistSites();
    $("host").focus();
  }
  function closeSite(i) {
    if (sites.length <= 1) return;
    saveSite();
    const r = closeSiteTab(sites, activeSite, i);
    sites = r.sites; activeSite = r.active;
    loadSite(activeSite); persistSites();
  }
  function updateNav() {
    const set = (id, off) => { const el = $(id); if (el) el.disabled = !!off; };
    set("local-back", localHistIdx <= 0);
    set("local-forward", localHistIdx >= localHist.length - 1);
    set("remote-back", remoteHistIdx <= 0);
    set("remote-forward", remoteHistIdx >= remoteHist.length - 1);
  }
  async function goBack(which) {
    if (which === "local") {
      if (localHistIdx <= 0) return;
      localHistIdx--; navigating = true;
      $("local-path").value = localHist[localHistIdx];
      await refreshLocal(); navigating = false; updateNav();
    } else {
      if (remoteHistIdx <= 0) return;
      remoteHistIdx--; navigating = true;
      $("remote-path").value = remoteHist[remoteHistIdx];
      await refreshRemote(); navigating = false; updateNav();
    }
  }
  async function goForward(which) {
    if (which === "local") {
      if (localHistIdx >= localHist.length - 1) return;
      localHistIdx++; navigating = true;
      $("local-path").value = localHist[localHistIdx];
      await refreshLocal(); navigating = false; updateNav();
    } else {
      if (remoteHistIdx >= remoteHist.length - 1) return;
      remoteHistIdx++; navigating = true;
      $("remote-path").value = remoteHist[remoteHistIdx];
      await refreshRemote(); navigating = false; updateNav();
    }
  }
  function goUp(which) {
    if (which === "local") {
      $("local-path").value = localParent($("local-path").value.trim() || "/");
      refreshLocal();
    } else {
      $("remote-path").value = remoteParent($("remote-path").value);
      if (connected) refreshRemote();
    }
  }
  async function goHome(which) {
    if (which === "local") {
      $("local-path").value = await invoke("home").catch(() => "~");
      refreshLocal();
    } else {
      $("remote-path").value = defaultRemotePath(proto());
      if (connected) refreshRemote();
    }
  }
  function openBmWindow() {
    if (!bmSel) {
      for (const kind of ["ssh", "ftp", "rclone"])
        if (bookmarks[kind].length) { bmSel = { kind, index: 0 }; break; }
      if (bmSel) selectBookmark(bmSel.kind, 0);
    }
    renderBookmarks();
    $("bm-window").classList.remove("hidden");
    $("bm-search").focus();
  }

  /* ---------- transfers v16: one row per selected item ----------
     v15 root causes (user: parallel transfers not visible, cancel
     impossible): the queue table had ONE row per job (all names
     joined), per-file rows lived in a separate list buried under
     the aggregate card inside a 40vh scrolling box, progress
     events were dropped unless they matched the single currentJob,
     and cancel was one job-level button. Now every selected
     file/folder gets its own row in the transfer tab BEFORE the
     job starts (queued), parallel items update in place by
     (jobId, itemIndex), each row has its own cancel button, and
     the backend kills only that item's process group. */
  let batchJobs = [];        // jobs in the current aggregate batch
  let batchTimer = null;
  let batchSamples = [];
  let batchSpeed = 0;
  let batchEta = null;      // smoothed {secs, kind} | calculating
  let batchEtaText = "";
  let allFileStates = [];    // every item row ever shown (until cleared)
  let allJobs = new Map();   // jobId -> job (event routing)
  const TERMINAL = ["done", "failed", "cancelled", "skipped"];

  function batchTotals() {
    let totalBytes = 0, doneBytes = 0, totalCount = 0, doneCount = 0, unknown = 0;
    for (const job of batchJobs) {
      for (const st of job.fileStates) {
        const done = Math.min(st.doneBytes, st.totalBytes || st.doneBytes);
        // A cancelled item only counts what actually moved, so the
        // aggregate can still reach 100% for the rest.
        totalBytes += ["cancelled", "skipped"].includes(st.status)
          ? done : (st.totalBytes || done);
        doneBytes += done;
        totalCount += ["cancelled", "skipped"].includes(st.status)
          ? Math.min(st.doneCount, st.totalCount) : st.totalCount;
        doneCount += Math.min(st.doneCount, st.totalCount);
        unknown += st.unknown || 0;
      }
    }
    return transferSummary(totalBytes, totalCount, doneBytes, doneCount, unknown);
  }
  function renderTransferStats() {
    const sum = batchTotals();
    const pct = $("progress-percent");
    if (pct) pct.textContent =
      `${Number.isInteger(sum.percent) ? sum.percent : sum.percent.toFixed(1)}%`;
    const fill = $("progress-fill");
    if (fill) fill.style.width = `${sum.percent}%`;
    const now = Date.now();
    const activeStates = batchJobs.flatMap((j) => j.fileStates)
      .filter((st) => !TERMINAL.includes(st.status));
    const checksDone = activeStates.reduce((n, st) =>
      n + (st.checksDone || 0), 0);
    const checksTotal = activeStates.reduce((n, st) =>
      n + (st.checksTotal || 0), 0);
    const skipped = activeStates.reduce((n, st) =>
      n + (st.skippedFiles || 0), 0);
    const backendEtaSecs = Math.max(0, ...activeStates.map((st) =>
      Number(st.etaSecs) || 0));
    // v25: 30s rolling window over bytes + files + checks.
    // v24 sampled bytes over 5s only, so the checking phase
    // (bytes static) had speed 0 and ETA was blank.
    batchSamples = batchSamples.filter((x) => now - x[0] <= 30000);
    batchSamples.push([now, sum.doneBytes,
      sum.doneCount + skipped, checksDone]);
    const rates = rollingRates(batchSamples);
    batchSpeed = rates.bytesPerSec;
    const est = estimateEta({
      remainBytes: sum.unknownCount > 0 ? 0 : sum.remainBytes,
      remainFiles: sum.remainCount,
      totalFiles: sum.totalCount,
      checksDone, checksTotal,
      bytesPerSec: rates.bytesPerSec,
      filesPerSec: rates.filesPerSec,
      checksPerSec: rates.checksPerSec,
      backendEtaSecs,
    });
    if (est.secs != null) {
      const secs = smoothEta(batchEta?.secs, est.secs);
      batchEta = { secs, kind: est.kind };
    } else if (!activeStates.length) {
      batchEta = null;
    }
    batchEtaText = !activeStates.length ? ""
      : batchEta?.secs != null
        ? t(batchEta.kind === "checking" ? "etaChecking" : "etaLeft",
            fmtEtaDuration(batchEta.secs, settings.lang),
            fmtEtaClock(now, batchEta.secs, settings.lang))
        : t(est.reason === "checking-rate" ? "etaCalcChecking" : "etaCalc");
    if (batchEta?.kind === "transfer" && est.checkSecs != null)
      batchEtaText += " · " + t("etaChecking",
        fmtEtaDuration(est.checkSecs, settings.lang),
        fmtEtaClock(now, est.checkSecs, settings.lang));
    const el = $("progress-bytes");
    if (el) el.textContent = batchJobs.length
      ? `${fmtBytes(sum.doneBytes)} / ${fmtBytes(sum.totalBytes)} · ` +
        `${sum.doneCount}/${sum.totalCount} · ` +
        t("speedLine", batchSpeed > 0
          ? `${fmtBytes(batchSpeed)}/s` : t("measuring"), "") +
        (batchEtaText ? ` · ${batchEtaText}` : "") +
        (sum.unknownCount > 0 ? ` · ${t("bytesUnknown", sum.unknownCount)}` : "")
      : "";
    const running = activeFileCount(allFileStates);
    const queued = allFileStates.filter((st) => st.status === "queued").length;
    const counts = $("transfer-counts");
    if (counts) counts.textContent = (running || queued)
      ? t("activeQueued", running, queued) +
        (lastAppliedConcurrency
          ? ` · ${t("appliedConc", lastAppliedConcurrency)}` : "")
      : "";
    const ts = $("transfer-summary");
    if (ts) ts.textContent = (running || queued)
      ? `${t("activeQueued", running, queued)} · ${sum.percent}% · ${fmtBytes(batchSpeed)}/s` +
        (batchEtaText ? ` · ${batchEtaText}` : "")
      : "";
    updateStatusBar();
    updateTransferButtons();
    updateTabBadges();
    heartbeat(sum);
  }
  /* v24 diagnostics: every 5s while running, log checked /
     transferred / skipped / errors / speed / last rclone
     message; warn once when nothing moves for 30s. */
  let lastHeartbeat = 0;
  function heartbeat(sum) {
    const running = allFileStates.filter((st) =>
      ["running", "preparing", "retrying"].includes(st.status));
    if (!running.length) return;
    const now = Date.now();
    for (const st of running) {
      const key = [st.doneBytes, st.doneCount, st.checksDone,
        st.skippedFiles || 0].join("/");
      if (key !== st.lastProgressKey) {
        st.lastProgressKey = key;
        st.lastProgressAt = now;
        st.stallWarned = false;
      } else if (now - st.lastProgressAt > 30000 && !st.stallWarned) {
        st.stallWarned = true;
        log(t("stalled", st.lastMessage));
      }
    }
    if (now - lastHeartbeat < 5000) return;
    lastHeartbeat = now;
    const checks = running.reduce((n, st) => n + (st.checksDone || 0), 0);
    const skipped = running.reduce((n, st) => n + (st.skippedFiles || 0), 0);
    const errors = running.reduce((n, st) => n + (st.errorCount || 0), 0);
    const last = running.map((st) => st.lastMessage).filter(Boolean).pop() || "";
    const active = running.flatMap((st) => st.activeFiles || [])
      .map((f) => f.name).slice(0, 4).join(", ");
    log(t("heartbeat", fmtCount(checks), fmtCount(sum.doneCount),
      fmtCount(skipped), errors,
      batchSpeed > 0 ? `${fmtBytes(batchSpeed)}/s` : t("measuring"),
      last, batchEtaText) + (active ? ` · ${active}` : ""));
  }
  function updateStatusBar() {
    const c = $("status-conn"), sel = $("status-sel"), tr = $("status-transfer");
    if (!c) return;
    c.textContent = connected ? t("connectedTo", connLabel()) : t("disconnected");
    const selBytes = (items, set) => items.filter((i) => set.has(i.name))
      .reduce((n, i) => n + itemBytes(i), 0);
    sel.textContent = `${t("local")}: ${localSel.size} (${fmtBytes(selBytes(localItems, localSel))}) · ` +
      `${t("remote")}: ${remoteSel.size} (${fmtBytes(selBytes(remoteItems, remoteSel))})`;
    const running = activeFileCount(allFileStates);
    const queued = allFileStates.filter((st) => st.status === "queued").length;
    tr.textContent = (running || queued)
      ? `${t("activeQueued", running, queued)} · ${fmtBytes(batchSpeed)}/s` : "";
  }
  function updateTransferButtons() {
    const active = allFileStates.some((st) => !TERMINAL.includes(st.status));
    if ($("cancel-btn")) $("cancel-btn").disabled = !active;
    if ($("retry-btn")) $("retry-btn").disabled = !lastFailedJob;
    if ($("clear-finished-btn"))
      $("clear-finished-btn").disabled =
        !allFileStates.some((st) => TERMINAL.includes(st.status));
    if ($("tool-upload")) $("tool-upload").disabled = !connected || localSel.size === 0;
    if ($("tool-download")) $("tool-download").disabled = !connected || remoteSel.size === 0;
    if ($("tool-rename")) $("tool-rename").disabled =
      (activePane === "local" ? localSel : remoteSel).size !== 1;
    if ($("tool-delete")) $("tool-delete").disabled =
      (activePane === "local" ? localSel : remoteSel).size === 0;
    if ($("disconnect-btn")) $("disconnect-btn").disabled = !connected;
    const cv = $("conc-value");
    if (cv) cv.textContent = String(settings.concurrency);
  }

  function statusLabel(st) {
    const retries = st.errorCount || 0;
    return st.status === "skipped" ? t("stSkipped")
      : st.status === "done" ? (retries ? t("stDoneRetry", retries) : t("stDone"))
      : st.status === "failed" ? (retries ? t("stFailedErrors", retries) : t("stFailed"))
      : st.status === "cancelled" ? t("stCancelled")
      : st.status === "cancelling" ? t("stCancelling")
      : st.status === "retrying" ? t("stRetry")
      : st.status === "running" ? (retries ? t("stRunningRetry", retries) : t("stRunning"))
      : st.status === "preparing" ? (st.phase || t("stPreparing"))
      : t("stQueued");
  }
  function renderItemRow(st) {
    if (!st.rowEl) return;
    const job = st.job;
    const pct = st.status === "done" ? 100
      : fileProgressPercent(st.totalBytes, st.doneBytes,
          st.totalCount, st.doneCount, st.unknown);
    const pctText = `${Number.isInteger(pct) ? pct : pct.toFixed(1)}%`;
    const countText = st.totalCount > 1 || st.isDir
      ? ` · ${t("innerFiles", Math.min(st.doneCount, st.totalCount), st.totalCount)}` : "";
    st.rowEl.className = "transfer-row st-" + st.status;
    st.rowEl.querySelector(".tr-name").textContent =
      `${st.isDir ? "📁" : "📄"} ${st.name}`;
    st.rowEl.querySelector(".tr-name").title = st.name;
    st.rowEl.querySelector(".tr-dir").textContent =
      `${job.up ? "⬆ " + t("dirUp") : "⬇ " + t("dirDown")} ${job.protoLabel}`;
    st.rowEl.querySelector(".tr-size").textContent =
      `${fmtBytes(Math.min(st.doneBytes, st.totalBytes || st.doneBytes))} / ` +
      `${st.totalBytes ? fmtBytes(st.totalBytes) : "?"}${countText}`;
    st.rowEl.querySelector(".tr-fill").style.width = pct + "%";
    st.rowEl.querySelector(".tr-pct").textContent = pctText;
    st.rowEl.querySelector(".tr-src").textContent = job.srcLabel;
    st.rowEl.querySelector(".tr-src").title = job.srcLabel;
    st.rowEl.querySelector(".tr-dst").textContent = job.destLabel;
    st.rowEl.querySelector(".tr-dst").title = job.destLabel;
    const stEl = st.rowEl.querySelector(".st");
    // v25 per-item ETA: backend rclone ETA, else remaining
    // bytes/files/checks over this item's rates; never blank
    // while running/preparing.
    let itemEtaText = "";
    if (["running", "preparing", "retrying"].includes(st.status)) {
      const elapsed = st.startedAt
        ? Math.max(1, (Date.now() - st.startedAt) / 1000) : 0;
      const est = estimateEta({
        remainBytes: st.unknown ? 0
          : Math.max(0, (st.totalBytes || 0) - st.doneBytes),
        remainFiles: Math.max(0, st.totalCount - st.doneCount -
          (st.skippedFiles || 0)),
        totalFiles: st.totalCount,
        checksDone: st.checksDone || 0,
        checksTotal: st.checksTotal || 0,
        bytesPerSec: st.speed || 0,
        filesPerSec: elapsed ? (st.doneCount + (st.skippedFiles || 0)) / elapsed : 0,
        checksPerSec: elapsed ? (st.checksDone || 0) / elapsed : 0,
        backendEtaSecs: st.etaSecs || 0,
      });
      if (est.secs != null) {
        st.etaSmooth = smoothEta(st.etaSmooth, est.secs);
        itemEtaText = t(est.kind === "checking" ? "etaChecking" : "etaLeft",
          fmtEtaDuration(st.etaSmooth, settings.lang),
          fmtEtaClock(Date.now(), st.etaSmooth, settings.lang));
        if (est.kind === "transfer" && est.checkSecs != null)
          itemEtaText += " · " + t("etaChecking",
            fmtEtaDuration(est.checkSecs, settings.lang),
            fmtEtaClock(Date.now(), est.checkSecs, settings.lang));
      } else {
        itemEtaText = t(est.reason === "checking-rate"
          ? "etaCalcChecking" : "etaCalc");
      }
    }
    stEl.textContent = statusLabel(st) +
      (st.checksDone ? ` · ${t("checking", fmtCount(st.checksDone))}` : "") +
      (st.status === "done" && st.skippedFiles
        ? ` · ${t("skippedCount", st.skippedFiles)}` : "") +
      (st.status === "running"
        ? ` · ${st.speed ? fmtBytes(st.speed) + "/s" : t("measuring")}` : "") +
      (itemEtaText ? ` · ${itemEtaText}` : "") +
      (st.status === "running" && (st.concurrency || 0) > 1 &&
        Math.max(0, (st.totalCount || 1) - (st.doneCount || 0) -
          (st.skippedFiles || 0)) <= 1
        ? ` · ${t("singleFileNote", st.concurrency)}` : "") +
      (st.messageKind === "quota" && st.status === "running"
        ? ` · ${t("quotaNote")}` : "") +
      (st.status === "failed" && st.error ? `: ${st.error}` : "");
    renderActiveRows(st);
    stEl.title = [st.error, st.errorCount ? t("retryExplain") : ""].filter(Boolean).join("\n");
    stEl.className = "st st-" + st.status;
    st.rowEl.querySelector(".tr-time").textContent =
      `${fmtClock(st.startedAt)} / ${st.endedAt ? fmtClock(st.endedAt) : "-"}`;
    const btn = st.rowEl.querySelector(".tr-cancel");
    btn.disabled = TERMINAL.includes(st.status) || st.status === "cancelling";
    btn.textContent = st.status === "cancelling" ? "…" : "✕ " + t("cancelItem");
    const vbtn = st.rowEl.querySelector(".tr-verify");
    if (vbtn) {
      const show = TERMINAL.includes(st.status) &&
        job.cmd.startsWith("rclone_") && st.status !== "cancelled";
      vbtn.classList.toggle("hidden", !show);
      vbtn.disabled = !!st.verifying;
      vbtn.textContent = st.verifying ? t("verifying") : t("verifyBtn");
    }
  }
  /* v24: files transferring inside one bulk item (rclone
     --transfers N in one process) as sub-rows under the item,
     so 동시 4개 shows 4 file rows, each with speed. Bounded:
     at most 16, stale ones removed on the next event. */
  function renderActiveRows(st) {
    if (!st.rowEl) return;
    const active = st.status === "running" ? (st.activeFiles || []) : [];
    // v25: 동시 N개면 N개 슬롯 행+그래프 전부 표시. Files not
    // yet in a stats block (checking phase) get a labelled
    // waiting slot so 16 means 16 visible rows, never folded.
    const remaining = Math.max(0, (st.totalCount || 1) -
      (st.doneCount || 0) - (st.skippedFiles || 0));
    const slots = st.status === "running"
      ? slotCount(st.concurrency || 0, active.length, remaining) : 0;
    const files = active.slice(0, 16);
    for (let i = files.length; i < slots; i++)
      files.push({ name: `__slot_${i}`, slot: true, percent: 0,
        sizeBytes: 0, doneBytes: 0, speedBps: 0, etaSecs: null });
    const seen = new Set();
    let anchor = st.rowEl;
    for (const f of files.slice(0, 16)) {
      seen.add(f.name);
      let el = st.activeEls.get(f.name);
      if (!el) {
        el = document.createElement("div");
        el.className = "transfer-subrow";
        el.innerHTML =
          `<span class="tr-name"></span><span></span>` +
          `<span class="tr-size"></span>` +
          `<span class="tr-prog"><span class="tr-bar">` +
          `<span class="tr-fill"></span></span>` +
          `<span class="tr-pct"></span></span>` +
          `<span></span><span></span><span class="st"></span>` +
          `<span></span><span></span>`;
        st.activeEls.set(f.name, el);
      }
      anchor.after(el);
      anchor = el;
      el.querySelector(".tr-name").textContent = f.slot
        ? `↳ ${t("slotWaiting")}` : "↳ " + f.name;
      el.querySelector(".tr-name").title = f.slot ? "" : f.name;
      el.querySelector(".tr-size").textContent =
        `${fmtBytes(f.doneBytes || 0)} / ${fmtBytes(f.sizeBytes || 0)}`;
      el.querySelector(".tr-fill").style.width =
        Math.min(100, f.percent || 0) + "%";
      el.querySelector(".tr-pct").textContent = (f.percent || 0) + "%";
      const remain = Math.max(0, (f.sizeBytes || 0) - (f.doneBytes || 0));
      const fEta = Number(f.etaSecs) > 0 ? Number(f.etaSecs)
        : (f.speedBps > 0 && remain > 0 ? remain / f.speedBps : null);
      el.querySelector(".st").textContent =
        (f.speedBps ? `${fmtBytes(f.speedBps)}/s` : t("measuring")) +
        " · " + (fEta != null
          ? t("etaLeft", fmtEtaDuration(fEta, settings.lang),
              fmtEtaClock(Date.now(), fEta, settings.lang))
          : t("etaCalc"));
    }
    for (const [name, el] of st.activeEls) {
      if (!seen.has(name)) { el.remove(); st.activeEls.delete(name); }
    }
  }
  function createItemRows(job) {
    const rows = $("transfer-rows");
    const empty = rows.querySelector(".empty-note");
    if (empty) empty.remove();
    const items = job.args._items?.length ? job.args._items
      : (job.args.localPaths || job.args.remotePaths || job.args.relPaths || [])
          .map((x) => ({ name: baseName(x), bytes: 0, count: 1, unknown: 1, isDir: false }));
    job.fileStates = items.map((it, idx) => {
      const st = { job, idx, name: it.name,
        totalBytes: Number(it.bytes) || 0,
        totalCount: Math.max(1, Math.trunc(Number(it.count) || 1)),
        unknown: Number(it.unknown) || 0, isDir: !!it.isDir,
        doneBytes: 0, doneCount: 0,
        status: job.args._preparing ? "preparing" : "queued",
        phase: job.args._preparing ? t("stPreparing") : "",
        error: "", speed: 0, startedAt: null, endedAt: null, rowEl: null,
        activeFiles: [], activeEls: new Map(), checksDone: 0,
        checksTotal: 0, errorCount: 0, lastMessage: "", messageKind: "",
        etaSecs: null, etaSmooth: null, concurrency: 0,
        completedTotal: 0, completedRecent: [], loggedCompleted: 0,
        errorTotal: 0, errorRecent: [], loggedErrors: 0,
        seenActive: new Set(),
        lastProgressAt: Date.now(), lastProgressKey: "", stallWarned: false };
      // v21: cap rendered rows — a 100k-item selection must not
      // build 100k DOM rows. States still track every item;
      // renderItemRow no-ops without rowEl.
      if (idx >= 2000) { allFileStates.push(st); return st; }
      const row = document.createElement("div");
      row.innerHTML =
        `<span class="tr-name"></span><span class="tr-dir"></span>` +
        `<span class="tr-size"></span>` +
        `<span class="tr-prog"><span class="tr-bar"><span class="tr-fill"></span></span>` +
        `<span class="tr-pct">0%</span></span>` +
        `<span class="tr-src"></span><span class="tr-dst"></span>` +
        `<span class="st"></span><span class="tr-time">-</span>` +
        `<span><button type="button" class="tr-verify hidden" ` +
        `data-verify-job="${job.id}" data-verify-idx="${idx}"></button>` +
        `<button type="button" class="tr-cancel" ` +
        `data-cancel-job="${job.id}" data-cancel-idx="${idx}"></button></span>`;
      st.rowEl = row;
      rows.appendChild(row);
      renderItemRow(st);
      allFileStates.push(st);
      return st;
    });
  }
  function updateFileProgress(job, payload) {
    if (!job?.fileStates || !payload) return;
    const backendIdx = Number(payload.itemIndex);
    if (!Number.isInteger(backendIdx)) return;
    const idx = job.indexMap ? job.indexMap[backendIdx] : backendIdx;
    const st = job.fileStates[idx];
    if (!st) return;
    const prev = st.status;
    const next = reduceItemState(st, payload);
    Object.assign(st, next);
    if (st.appliedArgs && st.appliedArgs !== st.loggedArgs) {
      st.loggedArgs = st.appliedArgs;
      log(t("appliedArgsLog", st.appliedArgs));
    }
    if (st.status === "running" && !st.startedAt) st.startedAt = Date.now();
    if (TERMINAL.includes(st.status) && !st.endedAt) st.endedAt = Date.now();
    // v25 all-transfer log: file starts (new active names) and
    // completions, summarised when a burst lands at once.
    // v30: EVERY error line (file + reason) into the log.
    const newErrors = (st.errorTotal || 0) - (st.loggedErrors || 0);
    if (newErrors > 0) {
      const lines = (st.errorRecent || []).slice(-Math.min(newErrors, 100));
      if (newErrors > lines.length)
        log(`오류 ${fmtCount(newErrors - lines.length)}건 (앞부분 생략)`);
      for (const line of lines) log(`오류: ${line}`);
      st.loggedErrors = st.errorTotal;
    }
    if (settings.logFileComplete !== false) {
      for (const f of st.activeFiles || []) {
        if (!st.seenActive.has(f.name)) {
          st.seenActive.add(f.name);
          if (st.seenActive.size > 64) {
            const first = st.seenActive.values().next().value;
            st.seenActive.delete(first);
          }
          log(t("fileStartLog", f.name));
        }
      }
      const newDone = (st.completedTotal || 0) - (st.loggedCompleted || 0);
      if (newDone > 0) {
        const names = (st.completedRecent || []).slice(-Math.min(newDone, 5));
        if (newDone <= 5) for (const n of names) log(t("fileDoneLog", n));
        else log(t("fileDoneSummary", fmtCount(newDone), names.join(", ")));
        st.loggedCompleted = st.completedTotal;
      }
    }
    if (st.status !== prev && TERMINAL.includes(st.status))
      log(`${st.name}: ${statusLabel(st)}${st.error && st.status === "failed" ? " — " + st.error : ""}`);
    renderItemRow(st);
    renderTransferStats();
  }
  /* v28: a job is a batch of pool tasks (one per item; compare
     bulk = one fixed-weight task). Each task runs as its own
     backend invocation (sub-job id, itemIndex 0) so jobs added
     while others run start as soon as a slot is free instead
     of waiting for a whole earlier job. Rows/graphs/logs stay
     per item; cancelling one item kills only its process. */
  function poolActiveWeight() {
    let n = 0;
    for (const task of poolActive) n += task.weight || 1;
    return n;
  }
  function finishJobIfDone(job) {
    if (job.finished) return;
    if (!job.fileStates.every((st) => TERMINAL.includes(st.status))) return;
    job.finished = true;
    job.endedAt = Date.now();
    const failed = job.fileStates.filter((st) => st.status === "failed");
    const cancelled = job.fileStates.filter((st) =>
      st.status === "cancelled");
    // ok only when EVERY item landed: move() trashes/deletes the
    // source on ok, so one cancelled/failed item must veto it
    // (v27 backend summary said Ok when some items cancelled).
    const ok = !failed.length && !cancelled.length;
    job.status = ok ? "done" : cancelled.length && !failed.length
      ? "cancelled" : "failed";
    if (failed.length) {
      // Retry re-runs only the failed items, not the whole batch.
      const idxs = failed.map((st) => st.idx);
      const args = { ...job.args };
      for (const key of ["localPaths", "remotePaths", "relPaths"])
        if (Array.isArray(args[key]))
          args[key] = idxs.map((i) => args[key][i]);
      if (Array.isArray(args._items)) {
        args._items = idxs.map((i) => args._items[i]);
        args._totalBytes = args._items.reduce((n, x) =>
          n + (Number(x.bytes) || 0), 0);
        args._totalCount = args._items.reduce((n, x) =>
          n + (Number(x.count) || 0), 0);
      }
      lastFailedJob = { cmd: job.cmd, args, label: job.label };
    } else if (ok && lastFailedJob?.cmd === job.cmd) {
      lastFailedJob = null;
    }
    const idle = poolActive.size === 0 && poolQueue.length === 0;
    if (idle) {
      $("progress-text").textContent = job.status === "cancelled"
        ? t("stCancelled")
        : ok ? t("doneTitle")
        : t("failedTitle") + (job.failReason
            ? " — " + job.failReason : "");
      if (batchTimer) { clearInterval(batchTimer); batchTimer = null; }
    }
    toast(job.status === "cancelled" ? t("stCancelled")
      : ok ? t("doneTitle")
      : t("failedTitle") + (job.failReason
          ? ": " + job.failReason.slice(0, 120) : ""));
    renderTransferStats();
    job.resolve(ok);
  }
  /* v30: [오류 확인] — rclone check (size) of this item only.
     Answers "오류 42개 해결한거 어떻게 확인해?" without counting
     908 files by eye: differing/missing counts + sample names
     go to the log, summary replaces the button label. */
  async function verifyItem(job, st) {
    if (!job || !st || st.verifying) return;
    st.verifying = true; renderItemRow(st);
    try {
      const a = job.args;
      const localPath = job.up ? (a.localPaths?.[st.idx] || "")
        : `${String(a.dest || "~").replace(/\/$/, "")}/${st.name}`;
      const remotePath = job.up
        ? uploadDestPath(a.dest || "", st.name)
        : (a.remotePaths?.[st.idx] || st.name);
      const result = await invoke("rclone_verify", {
        remote: a.remote, localPath, remotePath,
        up: !!job.up, isDir: !!st.isDir });
      log(`${st.name}: ${result}`);
      toast(result.slice(0, 160));
    } catch (e) { log(e); toast(String(e).slice(0, 160)); }
    st.verifying = false; renderItemRow(st);
  }
  async function cancelItem(job, st) {
    if (!job || !st || TERMINAL.includes(st.status)
        || st.status === "cancelling") return;
    log(t("itemCancelledLog", st.name));
    const task = st.task;
    if (!task || !poolActive.has(task)) {
      // Still queued in the pool: drop the task, never starts.
      poolQueue = poolQueue.filter((q) => q !== task);
      st.status = "cancelled"; st.endedAt = Date.now();
      renderItemRow(st); renderTransferStats();
      finishJobIfDone(job);
      pumpPool(); // a waiting bulk task may fit now
      return;
    }
    st.status = "cancelling";
    renderItemRow(st); renderTransferStats();
    const results = await Promise.allSettled([
      invoke("remote_item_cancel", { jobId: task.subId, itemIndex: 0 }),
      invoke("rclone_item_cancel", { jobId: task.subId, itemIndex: 0 })]);
    for (const r of results)
      if (r.status === "rejected") log(r.reason);
    // Backend emits the cancelled event immediately; the task's
    // slot frees when its backend call actually returns.
    if (st.status === "cancelling") {
      st.status = "cancelled"; st.endedAt = Date.now();
      renderItemRow(st); renderTransferStats();
    }
  }
  async function cancelAll() {
    const queued = poolQueue.splice(0);
    const jobs = new Set();
    for (const task of queued) {
      jobs.add(task.job);
      task.job.cancelling = true;
      const st = task.job.fileStates[task.idx];
      if (st && !TERMINAL.includes(st.status)) {
        st.status = "cancelled"; st.endedAt = Date.now();
        renderItemRow(st);
      }
    }
    const active = [...poolActive];
    for (const task of active) {
      jobs.add(task.job);
      task.job.cancelling = true;
      const st = task.job.fileStates[task.idx];
      if (st && !TERMINAL.includes(st.status)) {
        st.status = "cancelling"; renderItemRow(st);
      }
    }
    if (queued.length || active.length) log(t("cancelledLog"));
    const calls = [];
    for (const task of active) {
      calls.push(invoke("remote_job_cancel", { jobId: task.subId }));
      calls.push(invoke("rclone_job_cancel", { jobId: task.subId }));
    }
    for (const r of await Promise.allSettled(calls))
      if (r.status === "rejected") log(r.reason);
    for (const job of jobs) finishJobIfDone(job);
    renderTransferStats();
  }
  async function runJob(cmd, args, label) {
    return new Promise((resolve) => {
      if (poolActive.size === 0 && poolQueue.length === 0) {
        batchJobs = []; batchSamples = []; batchSpeed = 0;
        batchEta = null; batchEtaText = "";
        if (batchTimer) clearInterval(batchTimer);
        batchTimer = setInterval(renderTransferStats, 1000);
      }
      const up = cmd.includes("upload");
      const job = { id: "job-" + Date.now() + "-" +
          Math.random().toString(36).slice(2, 8),
        cmd, args, label, resolve, status: "queued",
        startedAt: null, endedAt: null, fileStates: [],
        cancelledItems: new Set(), indexMap: null, cancelling: false,
        finished: false, failReason: "",
        up, protoLabel: proto().toUpperCase(),
        srcLabel: up ? ($("local-path").value || "") : connLabel(),
        destLabel: args.dest || "" };
      allJobs.set(job.id, job);
      batchJobs.push(job);
      createItemRows(job);
      // One pool task per item. Compare bulk stays one task:
      // splitting it would lose the single recursive rclone
      // copy (empty dirs, checker sharing) it exists for.
      const bulk = cmd === "rclone_upload_bulk_job";
      const isRcloneCmd = cmd.startsWith("rclone_");
      job.fileStates.forEach((st) => {
        const task = { job, idx: st.idx, weight: 1, subId: null,
          fixed: bulk,
          weightCap: bulk
            ? bulkCaps(args.concurrency, args._totalCount).transfers
            : isRcloneCmd && st.isDir
              ? (st.unknown ? 16
                  : Math.min(16, Math.max(1, st.totalCount))) : 1 };
        st.task = task;
        poolQueue.push(task);
      });
      $("progress-wrap").classList.remove("hidden");
      $("progress-text").textContent = label;
      log(label);
      setBottomTab("transfer", false);
      renderTransferStats();
      pumpPool();
    });
  }
  function pumpPool() {
    const limit = normalConcurrency(settings);
    const plan = poolPlan(poolQueue, poolActiveWeight(),
      poolActive.size, limit);
    if (!plan.length) return;
    const chosen = new Set(plan.map((x) => x.index));
    const tasks = plan.map((x) => ({ task: poolQueue[x.index],
      weight: x.weight, share: x.share }));
    poolQueue = poolQueue.filter((_, i) => !chosen.has(i));
    for (const { task, weight, share } of tasks) {
      task.weight = weight;
      poolActive.add(task);
      runTask(task, share); // not awaited: tasks run in parallel
    }
    renderTransferStats();
  }
  async function runTask(task, share) {
    const job = task.job;
    const st = job.fileStates[task.idx];
    task.subId = job.id + "-" + task.idx;
    // Progress events route by sub-job id, itemIndex 0 -> the
    // parent job's row for this item.
    allJobs.set(task.subId, { fileStates: job.fileStates,
      indexMap: [task.idx] });
    job.status = "running";
    job.startedAt = job.startedAt || Date.now();
    if (st.status === "queued") {
      st.status = "preparing"; st.phase = t("stPreparing");
      renderItemRow(st);
    }
    renderTransferStats();
    let ok = true;
    try {
      const { _totalBytes, _sizes, _counts, _totalCount, _unknownCount,
        _items, _preparing, ...cleanArgs } = job.args;
      for (const key of ["localPaths", "remotePaths", "relPaths"])
        if (Array.isArray(cleanArgs[key]))
          cleanArgs[key] = [cleanArgs[key][task.idx]];
      if (job.cmd.startsWith("rclone_")) {
        cleanArgs.itemBytes = [Number(_items?.[task.idx]?.bytes) || 0];
        cleanArgs.itemCounts = [Math.max(1,
          Number(_items?.[task.idx]?.count) || 1)];
        if (job.cmd === "rclone_download_many_job")
          cleanArgs.itemIsDir = [!!_items?.[task.idx]?.isDir];
      }
      // Folder/bulk: weight = transfers inside the one process.
      // Plain file: share = stream share split across active
      // tasks (single file alone gets the full limit, v27).
      if (job.cmd !== "rclone_upload_bulk_job")
        cleanArgs.concurrency = task.weightCap > 1
          ? task.weight : share;
      const result = await invoke(job.cmd,
        { ...cleanArgs, jobId: task.subId });
      log(result);
    } catch (e) {
      ok = false; log(e);
      const reason = String(e).split("\n")
        .map((x) => x.trim())
        .filter((x) => x && !/^동시 \d+개로/.test(x))
        .map((x) => x.replace(/^실패:\s*/, ""))
        .join(" · ");
      if (reason && !/취소했어요/.test(reason))
        job.failReason = job.failReason
          ? job.failReason + " · " + reason : reason;
      if (!st.error && reason && !/취소했어요/.test(reason))
        st.error = reason;
    }
    poolActive.delete(task);
    allJobs.delete(task.subId);
    if (!TERMINAL.includes(st.status)) {
      if (job.cancelling || st.status === "cancelling") {
        st.status = "cancelled";
      } else if (ok) {
        st.status = "done";
        if (st.totalBytes) st.doneBytes = st.totalBytes;
        st.doneCount = st.totalCount;
      } else {
        st.status = "failed";
      }
      st.endedAt = st.endedAt || Date.now();
    }
    renderItemRow(st);
    // Free slot first, then settle the job: items added while
    // this ran (or queued behind it) start immediately.
    pumpPool();
    finishJobIfDone(job);
    renderTransferStats();
  }
  /* v4: ask the backend for the real totals first. A selected folder
     expands to every file inside it (count + bytes); before this a
     folder transfer showed "1 item · 0 B" the whole time. If the
     stats call fails, fall back to the listing figures. */
  async function transferTotals(chosen, remoteDir) {
    let stats = null;
    try {
      stats = remoteDir === null
        ? await invoke("local_transfer_stats", { paths: chosen.map((i) => i.path) })
        : await invoke(proto() + "_transfer_stats", { ...conn(),
            items: chosen.map((i) => ({ path: remoteJoin(remoteDir, i.name),
              isDir: !!i.is_dir, sizeBytes: itemBytes(i) })) });
    } catch (e) { log(e); }
    if (!Array.isArray(stats) || stats.length !== chosen.length) {
      stats = chosen.map((i) => ({ name: i.name,
        bytes: i.is_dir ? 0 : itemBytes(i), count: 1,
        unknown: i.is_dir ? 1 : 0 }));
    }
    return {
      _totalBytes: stats.reduce((n, x) => n + (Number(x.bytes) || 0), 0),
      _totalCount: stats.reduce((n, x) => n + (Number(x.count) || 0), 0),
      _unknownCount: stats.reduce((n, x) => n + (Number(x.unknown) || 0), 0),
      _sizes: Object.fromEntries(stats.map((x, i) => [chosen[i].name, Number(x.bytes) || 0])),
      _counts: Object.fromEntries(stats.map((x, i) => [chosen[i].name, Number(x.count) || 0])),
      _items: stats.map((x, i) => ({ name: chosen[i].name,
        bytes: Number(x.bytes) || 0, count: Number(x.count) || 0,
        unknown: Number(x.unknown) || 0, isDir: !!chosen[i].is_dir })),
    };
  }
  async function upload(onlyItem, opts = {}) {
    if (!connected) { log(t("needConnect")); toast(t("needConnect")); return false; }
    const chosen = onlyItem ? [onlyItem]
      : localItems.filter((i) => localSel.has(i.name));
    if (!chosen.length) { log(t("selectLocal")); toast(t("selectLocal")); return false; }
    // v19: rclone "기존 파일 건너뛰기" — existing remote files are
    // skipped (--ignore-existing), so no overwrite prompt. Move
    // passes ignoreExisting:false explicitly (a skipped file must
    // never have its source trashed).
    const ignoreExisting = isRclone() &&
      (opts.ignoreExisting ?? settings.rcloneIgnoreExisting === true);
    const conflicts = ignoreExisting ? []
      : findConflicts(chosen.map((i) => i.name), remoteItems.map((i) => i.name));
    if (conflicts.length && !await confirmModal(t("overwriteTitle"),
      t("overwriteBody", listHtml(conflicts)), t("overwriteBtn"), true)) return false;
    if (ignoreExisting) log(t("ignoreExistingOn"));
    { const dest = $("remote-path").value.trim() || defaultRemotePath(proto());
      const shown = chosen.slice(0, 3).map((i) => isRclone()
        ? `${conn().remote}:${uploadDestPath(dest, i.name)}`
        : remoteJoin(dest, i.name, proto())).join(", ");
      log(t("uploadDestLog", shown + (chosen.length > 3 ? ` … +${chosen.length - 3}` : ""),
        isRclone() ? t("uploadDestCreate") : "")); }
    // Normal upload: header stepper concurrency, never the
    // compare-upload setting (v22 leak made uploads run 1 by 1).
    const c = normalConcurrency(settings);
    lastAppliedConcurrency = c;
    const totals = await transferTotals(chosen, null);
    const ok = await runJob(proto() + "_upload_many_job",
      { ...conn(), localPaths: chosen.map((i) => i.path),
        dest: $("remote-path").value.trim() || defaultRemotePath(proto()), concurrency: c, resume: $("resume").checked,
        ...(isRclone() ? { ignoreExisting } : {}),
        ...totals },
      t("uploading", totals._totalCount, c));
    refreshRemote(true);
    return ok;
  }
  async function download(onlyItem) {
    if (!connected) { log(t("needConnect")); toast(t("needConnect")); return; }
    const chosen = onlyItem ? [onlyItem]
      : remoteItems.filter((i) => remoteSel.has(i.name));
    if (!chosen.length) { log(t("selectRemote")); toast(t("selectRemote")); return; }
    const conflicts = findConflicts(chosen.map((i) => i.name), localItems.map((i) => i.name));
    if (conflicts.length && !await confirmModal(t("overwriteTitle"),
      t("overwriteBody", listHtml(conflicts)), t("overwriteBtn"), true)) return;
    const c = normalConcurrency(settings);
    lastAppliedConcurrency = c;
    const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
    const totals = await transferTotals(chosen, dir);
    await runJob(proto() + "_download_many_job",
      { ...conn(), remotePaths: chosen.map((i) => remoteJoin(dir, i.name)),
        dest: $("local-path").value.trim() || "~", concurrency: c, resume: $("resume").checked,
        ...totals },
      t("downloading", totals._totalCount, c));
    refreshLocal(true);
  }

  async function moveActive() {
    const fromLocal = activePane === "local";
    const chosen = (fromLocal ? localItems : remoteItems)
      .filter((i) => (fromLocal ? localSel : remoteSel).has(i.name));
    if (!chosen.length) { toast(t(fromLocal ? "selectLocal" : "selectRemote")); return; }
    if (!await confirmModal(t("moveTitle"), t("moveBody", listHtml(chosen.map((i) => i.name))), t("moveBtn"), true)) return;
    if (fromLocal) {
      // Move must really transfer: ignore-existing off, and the
      // source is trashed only when the upload succeeded.
      const ok = await upload(null, { ignoreExisting: false });
      if (ok) {
        try { await invoke("local_trash", { paths: chosen.map((i) => i.path) }); } catch (e) { log(e); }
      }
      refreshLocal(true);
    } else {
      await download();
      const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
      try {
        if (proto() === "ssh") await invoke("ssh_delete", { ...conn(), paths: chosen.map((i) => remoteJoin(dir, i.name)) });
        else await invoke(proto() + "_delete", { ...conn(), items: chosen.map((i) => ({ path: remoteJoin(dir, i.name), isDir: i.is_dir, sizeBytes: itemBytes(i) })) });
      } catch (e) { log(e); }
      refreshRemote(true);
    }
  }
  function setActivePane(which) {
    activePane = which;
    const sa = $("tool-sel-all");
    if (sa) {
      sa.textContent = t(which === "local" ? "selectAllLocal" : "selectAllRemote");
      sa.title = sa.textContent + " (Ctrl+A)";
    }
    updateTransferButtons();
    $("local-pane").classList.toggle("active-pane", which === "local");
    $("remote-pane").classList.toggle("active-pane", which === "remote");
  }

  /* ---------- delete / mkdir (preview + confirm) ---------- */
  async function deleteLocal() {
    const chosen = localItems.filter((i) => localSel.has(i.name));
    if (!chosen.length) { log(t("selectLocal")); return; }
    if (!await confirmModal(t("deleteLocalTitle"),
      t("deleteLocalBody", listHtml(chosen.map((i) => i.name))), t("trashBtn"), true)) return;
    try {
      await invoke("local_trash", { paths: chosen.map((i) => i.path) });
      log(`${chosen.length} → trash`);
      refreshLocal(true);
    } catch (e) { log(e); }
  }
  async function deleteRemote() {
    if (!connected) { log(t("needConnect")); return; }
    const chosen = remoteItems.filter((i) => remoteSel.has(i.name));
    if (!chosen.length) { log(t("selectRemote")); return; }
    if (!await confirmModal(t("deleteRemoteTitle"),
      t("deleteRemoteBody", listHtml(chosen.map((i) => i.name))), t("deleteBtn"), true)) return;
    const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
    try {
      const msg = proto() === "ssh"
        ? await invoke("ssh_delete", { ...conn(),
            paths: chosen.map((i) => remoteJoin(dir, i.name)) })
        : await invoke(proto() + "_delete", { ...conn(),
            items: chosen.map((i) => ({ path: remoteJoin(dir, i.name), isDir: i.is_dir, sizeBytes: itemBytes(i) })) });
      log(msg); refreshRemote(true);
    } catch (e) { log(e); }
  }
  async function mkdir(which) {
    const name = await modal(t("mkdirTitle"), "", [
      { label: t("cancelBtn"), value: null },
      { label: t("createBtn"), value: true, primary: true }], t("mkdirPh"));
    if (!name) return;
    try {
      if (which === "local") {
        log(await invoke("local_mkdir",
          { parent: $("local-path").value.trim() || "~", name }));
        refreshLocal(true);
      } else {
        if (!connected) { log(t("needConnect")); return; }
        const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
        log(await invoke(proto() + "_mkdir",
          { ...conn(), path: remoteJoin(dir, name) }));
        refreshRemote(true);
      }
    } catch (e) { log(e); }
  }


  /* ---------- rename (v14): local / SSH / FTP / Rclone ---------- */
  async function renameItem(which) {
    const items = which === "local" ? localItems : remoteItems;
    const sel = which === "local" ? localSel : remoteSel;
    const anchor = which === "local" ? localAnchor : remoteAnchor;
    const chosen = items.filter((i) => sel.has(i.name));
    const item = chosen.length === 1 ? chosen[0]
      : items.find((i) => i.name === anchor && sel.has(i.name));
    if (!item || chosen.length !== 1) {
      log(t("selectOne")); toast(t("selectOne")); return;
    }
    if (which === "remote" && !connected) { log(t("needConnect")); return; }
    const name = await modal(t("renameTitle"),
      `<p>${escapeHtml(item.name)}</p>`,
      [{ label: t("cancelBtn"), value: null },
       { label: t("renameBtn"), value: true, primary: true }],
      t("renamePh"), item.name);
    if (!name || name === item.name) return;
    if (!validNewName(name)) { log(t("renameExists", name)); toast(t("renameExists", name)); return; }
    if (items.some((i) => i.name === name)) {
      log(t("renameExists", name)); toast(t("renameExists", name)); return;
    }
    try {
      let msg;
      if (which === "local") {
        msg = await invoke("local_rename", { path: item.path, newName: name });
        log(t("renamed", item.name, name) + ` — ${msg}`);
        await refreshLocal(true);
      } else {
        const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
        msg = await invoke(proto() + "_rename", { ...conn(),
          path: remoteJoin(dir, item.name), newPath: remoteJoin(dir, name) });
        log(msg);
        await refreshRemote(true);
      }
      toast(t("renamed", item.name, name));
    } catch (e) { log(e); toast(String(e)); }
  }

  /* ---------- rclone compare: bulk upload missing / different ----------
     v20 freeze fix. Scope: selected local items when any are
     selected, else the whole local pane folder; always against
     the remote pane folder. Compare returns a summary (counts,
     bytes, <=50 samples per category) — v19 shipped 371,176
     only-local + 106,419 only-remote + 56,424 empty-dir entries
     to JS and froze. Upload is ONE bulk row: one recursive
     rclone copy per selected root, --ignore-existing for
     "없는 것만" (existing remote files never overwritten),
     --create-empty-src-dirs for empty folders. Remote-only
     files are reported, never deleted. While comparing, the
     button becomes [비교 취소] and kills the backend lsjson. */
  let comparing = false;
  let activeCompareId = null;
  let compareCancelWanted = false;
  let comparePhaseText = ""; // v21 backend phase (remote/local count)
  let compareStartedAt = 0;
  let compareLastProgressLogAt = 0; // v32 log heartbeat (15s)
  async function comparePanes(compareOnly = false) {
    if (!isRclone()) return;
    if (comparing) {
      // Second click while comparing = cancel.
      compareCancelWanted = true;
      log(t("compareCancelled"));
      if (activeCompareId)
        invoke("rclone_compare_cancel", { compareId: activeCompareId })
          .catch((e) => log(e));
      return;
    }
    if (!connected) { log(t("needConnect")); toast(t("needConnect")); return; }
    comparing = true;
    compareCancelWanted = false;
    const compareId = "cmp-" + Date.now() + "-" +
      Math.random().toString(36).slice(2, 8);
    activeCompareId = compareId;
    const btn = $(compareOnly ? "compare-only-btn" : "compare-btn");
    const btnLabel = t(compareOnly ? "compareOnlyBtn" : "compareBtn");
    const startedAt = Date.now();
    compareStartedAt = startedAt;
    comparePhaseText = t("comparePreparing");
    const tick = () => {
      if (btn) btn.textContent = (comparePhaseText || t("comparing")) +
        ` · ${t("compareCancel")} (${Math.round((Date.now() - startedAt) / 1000)}s)`;
    };
    tick();
    const timer = setInterval(tick, 1000);
    const localRoot = $("local-path").value.trim() || "~";
    const remotePath = normalizeRemotePath($("remote-path").value, conn().remote);
    const selectedNames = localItems
      .filter((i) => localSel.has(i.name)).map((i) => i.name);
    const criterion = settings.compareCriterion === "size" ? "size" : "size-time";
    const scopeLabel = selectedNames.length
      ? t("cmpScopeSel", selectedNames.join(", "))
      : t("cmpScopeAll");
    compareLastProgressLogAt = startedAt;
    if (compareOnly) log(t("compareOnlyStart"));
    log(t("comparePreparing") + " · " + scopeLabel + " · " + t("cmpCriterion", criterion));
    let result;
    try {
      result = await invoke("rclone_compare",
        { ...conn(), compareId, localPath: localRoot, remotePath,
          selectedNames, criterion });
    } catch (e) {
      if (!compareCancelWanted) { log(e); toast(String(e)); }
      return;
    } finally {
      comparing = false;
      activeCompareId = null;
      clearInterval(timer);
      if (btn) btn.textContent = btnLabel;
      const other = $(compareOnly ? "compare-btn" : "compare-only-btn");
      if (other) other.textContent = t(compareOnly ? "compareBtn" : "compareOnlyBtn");
    }
    if (compareCancelWanted) return; // late result after cancel: discard
    const m = compareModel(result);
    log(t("compareLog", fmtCount(m.sameCount), fmtCount(m.missingCount),
      fmtCount(m.onlyRemoteCount), fmtCount(m.differentCount)) +
      ` · ${Math.round((Date.now() - startedAt) / 1000)}s`);
    if (compareOnly) {
      const dump = (label, sample, fmt) => {
        for (const i of (sample || []).slice(0, 50)) log(label + " " + fmt(i));
      };
      dump("[없는 것]", result.only_local_sample, (i) => i.path);
      dump("[다른 것]", result.different_sample, (i) => i.path);
      dump("[원격에만 있음]", result.only_remote_sample, (i) => i.path);
      log(t("compareOnlyNote"));
    }
    const section = (title, count, sample, fmt) => {
      if (!count) return "";
      const shown = (sample || []).slice(0, 50)
        .map((i) => `<li>${escapeHtml(fmt(i))}</li>`).join("");
      const more = count > (sample || []).length
        ? `<li>${escapeHtml(t("moreItems", fmtCount(count - (sample || []).length)))}</li>` : "";
      return `<details class="cmp-details"${compareOnly ? " open" : ""}><summary>${escapeHtml(title)} ` +
        `(${fmtCount(count)})</summary><ul>${shown}${more}</ul></details>`;
    };
    const stat = (label, count, bytes) =>
      `<div class="cmp-stat"><span>${escapeHtml(label)}</span>` +
      `<strong>${fmtCount(count)} · ${escapeHtml(fmtBytes(bytes || 0))}</strong></div>`;
    const emptySample = result.missing_empty_dirs_sample || [];
    const body =
      `<div class="cmp-paths">${escapeHtml(localRoot)} ↔ ` +
      `${escapeHtml(conn().remote + ":" + remotePath)}</div>` +
      `<div class="cmp-paths">${escapeHtml(scopeLabel)} · ` +
      `${escapeHtml(t("cmpCriterion", result.criterion || criterion))}</div>` +
      (result.remote_missing
        ? `<p>${escapeHtml(t("cmpRemoteMissing"))}</p>` : "") +
      `<div class="cmp-summary">` +
      stat(t("cmpSame"), m.sameCount, m.sameBytes) +
      stat(t("cmpOnlyLocal"), m.missingCount, m.missingBytes) +
      stat(t("cmpDifferent"), m.differentCount, m.differentBytes) +
      stat(t("cmpOnlyRemote"), m.onlyRemoteCount, m.onlyRemoteBytes) +
      `</div>` +
      (m.huge ? `<p class="cmp-bulk-note">${escapeHtml(t("cmpBulkNote"))}</p>` : "") +
      (compareOnly ? "" : (() => { const cs = compareSettings(settings);
        const opts = COMPARE_TRANSFER_CHOICES.map((n) =>
          `<option value="${n}"${n === cs.compareTransfers ? " selected" : ""}>${n}</option>`).join("");
        return `<div class="cmp-controls">` +
          `<div class="cmp-presets">` +
          `<button type="button" id="cmp-preset-safe">${escapeHtml(t("cmpPresetSafe"))}</button>` +
          `<button type="button" id="cmp-preset-fast">${escapeHtml(t("cmpPresetFast"))}</button></div>` +
          `<label>${escapeHtml(t("cmpTransfers"))} ` +
          `<select id="cmp-transfers">${opts}</select></label>` +
          `<label>${escapeHtml(t("cmpBwlimit"))} ` +
          `<input id="cmp-bwlimit" type="number" min="0" max="1000" step="0.1" ` +
          `value="${cs.compareBwlimitMBps}"> ` +
          `${escapeHtml(t("cmpBwlimitHint"))}</label>` +
          `<p class="cmp-bulk-note" id="cmp-applied-note"></p>` +
          `<p class="cmp-bulk-note" id="cmp-estimate"></p>` +
          `<p class="muted">${escapeHtml(t("cmpOverwriteNote"))}</p></div>`; })()) +
      (m.uploadCount === 0 && m.onlyRemoteCount === 0 && !m.emptyDirCount
        ? `<p>${escapeHtml(t("compareNone"))}</p>` : "") +
      section(t("cmpOnlyLocal"), m.missingCount, result.only_local_sample,
        (i) => `${i.path} (${fmtBytes(Math.max(0, i.local_size || 0))})`) +
      section(t("cmpDifferent"), m.differentCount, result.different_sample,
        (i) => `${i.path} (${fmtBytes(Math.max(0, i.local_size || 0))} ↔ ` +
          `${i.remote_size < 0 ? "?" : fmtBytes(i.remote_size)}, ` +
          `${t(i.reason === "modified" ? "reasonModified" : "reasonSize")})`) +
      section(t("cmpOnlyRemote"), m.onlyRemoteCount, result.only_remote_sample,
        (i) => `${i.path} (${i.remote_size < 0 ? "?" : fmtBytes(i.remote_size)})`) +
      (m.emptyDirCount
        ? `<details class="cmp-details"><summary>${escapeHtml(t("cmpEmptyDirs", fmtCount(m.emptyDirCount)))}</summary>` +
          `<ul>${emptySample.map((d) => `<li>${escapeHtml(d)}</li>`).join("")}` +
          (m.emptyDirCount > emptySample.length
            ? `<li>${escapeHtml(t("moreItems", fmtCount(m.emptyDirCount - emptySample.length)))}</li>` : "") +
          `</ul></details>`
        : "") +
      (m.skipped ? `<p>${escapeHtml(t("cmpSkipped", fmtCount(m.skipped)))}</p>` : "") +
      `<p class="muted">${escapeHtml(t(compareOnly ? "compareOnlyNote" : "compareNote"))}</p>`;
    const buttons = [{ label: t(compareOnly ? "closeBtn" : "cancelBtn"), value: null }];
    if (!compareOnly && (m.missingCount || m.emptyDirCount)) {
      buttons.push({ label: t("uploadMissingBtn", fmtCount(m.missingCount),
        fmtBytes(m.missingBytes)), value: "missing", primary: true });
    }
    if (!compareOnly && m.differentCount) {
      buttons.push({ label: t("uploadDifferentBtn", fmtCount(m.uploadCount),
        fmtBytes(m.uploadBytes)), value: "different" });
    }
    const choicePromise = modal(t(compareOnly ? "compareOnlyTitle" : "compareTitle"), body, buttons);
    // v22 controls: presets + transfers/bwlimit, persisted on
    // change; applied note + time estimate update live.
    const updateCmpControls = () => {
      const cs = compareSettings(settings);
      const caps = bulkCaps(cs.compareTransfers, m.uploadCount);
      const note = $("cmp-applied-note");
      if (note) note.textContent = t("cmpAppliedNote", caps.transfers,
        caps.checkers, t("cmpSpeedLimit", cs.compareBwlimitMBps)) +
        (caps.capped ? " · " + t("cmpCapsNote", caps.transfers,
          caps.checkers, caps.bufferSize) : "");
      const est = $("cmp-estimate");
      if (est) {
        const bytes = m.missingBytes || m.uploadBytes;
        const sec = estimateUploadSeconds(bytes, cs.compareBwlimitMBps);
        est.textContent = sec
          ? t("cmpEstimate", fmtBytes(bytes), cs.compareBwlimitMBps,
              fmtEstimateDuration(sec, settings.lang))
          : "";
        est.classList.toggle("hidden", !sec);
      }
      const sel = $("cmp-transfers");
      if (sel) sel.value = String(cs.compareTransfers);
      const inp = $("cmp-bwlimit");
      if (inp && document.activeElement !== inp)
        inp.value = String(cs.compareBwlimitMBps);
    };
    const applyCmpSettings = (transfers, bwlimit) => {
      settings.compareTransfers = normalizeCompareTransfers(transfers);
      settings.compareBwlimitMBps = normalizeCompareBwlimit(bwlimit);
      settings.compareMigratedV23 = true; // explicit user choice
      saveSettings();
      updateCmpControls();
    };
    $("cmp-preset-safe")?.addEventListener("click",
      () => applyCmpSettings(1, 1.5));
    $("cmp-preset-fast")?.addEventListener("click",
      () => applyCmpSettings(4, 0));
    $("cmp-transfers")?.addEventListener("change", (e) =>
      applyCmpSettings(e.target.value, settings.compareBwlimitMBps));
    $("cmp-bwlimit")?.addEventListener("change", (e) =>
      applyCmpSettings(settings.compareTransfers, e.target.value));
    $("cmp-bwlimit")?.addEventListener("input", (e) => {
      // Live estimate while typing; persist on change/blur.
      const v = normalizeCompareBwlimit(e.target.value);
      const est = $("cmp-estimate");
      const bytes = m.missingBytes || m.uploadBytes;
      const sec = estimateUploadSeconds(bytes, v);
      if (est) {
        est.textContent = sec
          ? t("cmpEstimate", fmtBytes(bytes), v,
              fmtEstimateDuration(sec, settings.lang)) : "";
        est.classList.toggle("hidden", !sec);
      }
    });
    updateCmpControls();
    const choice = await choicePromise;
    if (choice === "missing" || choice === "different") {
      await uploadCompared(localRoot, remotePath, selectedNames,
        result, choice, criterion);
    }
  }
  async function uploadCompared(localRoot, remotePath, selectedNames,
      result, mode, criterion) {
    const m = compareModel(result);
    const count = mode === "missing" ? m.missingCount : m.uploadCount;
    const bytes = mode === "missing" ? m.missingBytes : m.uploadBytes;
    const cs = compareSettings(settings);
    const c = cs.compareTransfers;
    const rowName = (mode === "missing"
      ? t("bulkRowMissing") : t("bulkRowDifferent")) +
      (selectedNames.length ? ` (${selectedNames.join(", ")})` : "");
    // v21: modal is already closed; show 전송 준비 중 at once
    // (row + log + transfer tab) while rclone lists/checks.
    const caps = bulkCaps(c, count);
    lastAppliedConcurrency = caps.transfers;
    log(t("preparingLog", fmtCount(count), fmtBytes(bytes)));
    log(t("cmpAppliedLog", caps.transfers,
      t("cmpSpeedLimit", cs.compareBwlimitMBps)));
    if (caps.capped)
      log(t("cmpCapsNote", caps.transfers, caps.checkers, caps.bufferSize));
    const totals = {
      _preparing: true,
      _totalBytes: bytes,
      _totalCount: count,
      _unknownCount: 0,
      _sizes: { [rowName]: bytes },
      _counts: { [rowName]: count },
      _items: [{ name: rowName, bytes, count: Math.max(1, count),
        unknown: 0, isDir: true }],
    };
    const ok = await runJob("rclone_upload_bulk_job",
      { ...conn(), localRoot, dest: remotePath, selectedNames,
        mode, criterion, concurrency: c,
        bwlimitMbps: cs.compareBwlimitMBps,
        resume: $("resume").checked,
        ...totals },
      t("stPreparing") + " " + (mode === "missing"
        ? t("uploadingMissing", fmtCount(count), caps.transfers)
        : t("uploadingDifferent", fmtCount(count), caps.transfers)));
    if (ok) {
      log(t("compareSummary", fmtCount(count), fmtCount(m.sameCount),
        fmtCount(mode === "missing" ? m.differentCount : 0),
        fmtCount(m.onlyRemoteCount)));
    }
    await refreshRemote(true);
  }

  /* ---------- v16 bottom tabs / font / selection buttons ---------- */
  function setBottomTab(tab, save = true) {
    settings.bottomTab = tab === "log" ? "log" : "transfer";
    $("tab-transfer").classList.toggle("active", settings.bottomTab === "transfer");
    $("tab-log").classList.toggle("active", settings.bottomTab === "log");
    $("panel-transfer").classList.toggle("hidden", settings.bottomTab !== "transfer");
    $("panel-log").classList.toggle("hidden", settings.bottomTab !== "log");
    if (settings.bottomTab === "log") {
      logUnread = 0;
      const el = $("log");
      if (el && logStick) el.scrollTop = el.scrollHeight;
    }
    updateTabBadges();
    if (save) saveSettings();
  }
  function applyStickyBtn() {
    const on = settings.stickySelection !== false;
    const b = $("tool-sel-sticky");
    if (b) { b.classList.toggle("toggle-on", on);
      b.setAttribute("aria-pressed", String(on)); b.title = t("selHint"); }
  }
  function applyFont() {
    settings.fontSize = clampFontSize(settings.fontSize);
    document.documentElement.style.setProperty("--fs", settings.fontSize + "px");
    const label = $("font-size-label");
    if (label) label.textContent = settings.fontSize + "px";
    $("font-minus").title = t("fontSize", settings.fontSize) + " (A-)";
    $("font-plus").title = t("fontSize", settings.fontSize) + " (A+)";
  }
  function applyBottomHeight() {
    const h = Math.min(Math.round(innerHeight * 0.55),
      Math.max(150, Math.round(Number(settings.bottomHeight) || 270)));
    settings.bottomHeight = h;
    $("bottom-panel").style.height = h + "px";
  }
  /* v17: select-all recomputes the visible list from items+filter
     +sort instead of trusting a possibly stale paneVisible, acts
     on the pane it was pressed in, and updates rows in place so
     scroll/selection cannot be wiped by a re-render. */
  function selectAllVisible(which) {
    setActivePane(which);
    const names = selectAllNames(paneItems(which),
      $(which + "-filter").value, settings[which + "Sort"]);
    paneVisible[which] = names;
    setPaneSel(which, new Set(names), names[0] ?? paneAnchor(which));
    updateSelectionUI(which);
  }
  function clearSelection(which) {
    setActivePane(which);
    setPaneSel(which, new Set(), paneAnchor(which));
    updateSelectionUI(which);
  }
  function invertVisible(which) {
    setActivePane(which);
    const names = selectAllNames(paneItems(which),
      $(which + "-filter").value, settings[which + "Sort"]);
    paneVisible[which] = names;
    setPaneSel(which, invertSelection(names, paneSel(which)),
      paneAnchor(which));
    updateSelectionUI(which);
  }

  /* ---------- menus / language / theme ---------- */
  function applyLang() {
    document.documentElement.lang = settings.lang;
    document.querySelectorAll("[data-i18n]").forEach((el) => {
      el.textContent = t(el.dataset.i18n);
    });
    document.querySelectorAll("[data-i18n-ph]").forEach((el) => {
      el.placeholder = t(el.dataset.i18nPh);
    });
    $("lang-btn").textContent = t("language");
    onProtoChange(); renderPane("local"); renderPane("remote"); renderSiteTabs(); updateNav(); renderTransferStats(); allFileStates.forEach(renderItemRow);
    renderBookmarks(); updateStatusBar(); updateTransferButtons();
    setActivePane(activePane);
    applyFont(); applyStickyBtn();
    const ie = $("ignore-existing");
    if (ie) ie.title = t("ignoreExistingHint");
    const cc = $("compare-criterion");
    if (cc) cc.title = t("compareCriterion");
  }
  function menuItems(name) {
    if (name === "file") return [
      [t("connect"), connect], [t("disconnect"), disconnect], null,
      [t("bmSave"), saveBookmark], [t("bmImport"), importExplorerBookmarks], null,
      [t("quit"), () => window.OMA_IPC.closeWindow()],
    ];
    if (name === "edit") return [
      [t("rename") + "  (Shift+F6)", () => renameItem(activePane)],
      [t("selectAllLocal"), () => selectAllVisible("local")],
      [t("selectAllRemote"), () => selectAllVisible("remote")],
      [t("clearSel"), () => { clearSelection("local"); clearSelection("remote"); }],
    ];
    if (name === "tools") return [
      [t("refresh") + "  (F2)", () => { refreshLocal(); refreshRemote(); }],
      [(settings.showHidden ? "✓ " : "") + t("hiddenMenu"), () => {
        settings.showHidden = !settings.showHidden;
        $("show-hidden").checked = settings.showHidden; saveSettings(); refreshLocal();
      }], null,
      ...THEMES.map((th) => [(settings.theme === th ? "✓ " : "　") + t("themeMenu") + ": " + th,
        () => { settings.theme = th; $("theme-sel").value = th;
          document.documentElement.dataset.theme = th; saveSettings(); }]),
    ];
    return [
      [t("aboutMenu"), () => modal(t("aboutMenu"),
        `<p>${escapeHtml(t("about")).replace(/\n/g, "<br>")}</p>`,
        [{ label: t("okBtn"), value: true, primary: true }])],
      [t("shortcutsMenu"), () => modal(t("shortcutsMenu"),
        `<p>${escapeHtml(t("shortcuts")).replace(/\n/g, "<br>")}</p>`,
        [{ label: t("okBtn"), value: true, primary: true }])],
    ];
  }
  document.querySelectorAll(".menu").forEach((menu) => {
    const btn = menu.querySelector(".menu-btn");
    const pop = menu.querySelector(".menu-pop");
    btn.onclick = (e) => {
      e.stopPropagation();
      const wasHidden = pop.classList.contains("hidden");
      document.querySelectorAll(".menu-pop").forEach((p) => p.classList.add("hidden"));
      if (!wasHidden) return;
      pop.innerHTML = "";
      for (const item of menuItems(menu.dataset.menu)) {
        if (!item) { const s = document.createElement("div"); s.className = "sep"; pop.appendChild(s); continue; }
        const b = document.createElement("button");
        b.textContent = item[0];
        b.onclick = () => { pop.classList.add("hidden"); item[1](); };
        pop.appendChild(b);
      }
      pop.classList.remove("hidden");
    };
  });
  document.addEventListener("click", () =>
    document.querySelectorAll(".menu-pop").forEach((p) => p.classList.add("hidden")));

  /* ---------- wiring ---------- */
  async function init() {
    let cmpMigrated = false;
    try { settings = { ...settings, ...(await invoke("load_settings")) }; } catch (e) {}
    { const mig = migrateCompareSettings(settings);
      cmpMigrated = mig.migrated;
      settings.compareTransfers = mig.compareTransfers;
      settings.compareBwlimitMBps = mig.compareBwlimitMBps;
      if (cmpMigrated) settings.compareMigratedV23 = true; }
    Object.assign(settings, compareSettings(settings));
    if (!THEMES.includes(settings.theme)) settings.theme = "caramel";
    settings.fontSize = clampFontSize(settings.fontSize ?? 12);
    if (!["transfer", "log"].includes(settings.bottomTab))
      settings.bottomTab = "transfer";
    if (!CONCURRENCIES.includes(settings.concurrency))
      settings.concurrency = 16;
    if (!["en", "ko"].includes(settings.lang)) settings.lang = "en";
    settings.rcloneIgnoreExisting = settings.rcloneIgnoreExisting === true;
    if (!["size-time", "size"].includes(settings.compareCriterion))
      settings.compareCriterion = "size-time";
    for (const k of ["localSort", "remoteSort"]) {
      const v = settings[k];
      if (!v || !["name", "size", "modified"].includes(v.key))
        settings[k] = { key: "name", dir: 1 };
      else settings[k] = { key: v.key, dir: v.dir === -1 ? -1 : 1 };
    }
    document.documentElement.dataset.theme = settings.theme;
    const themeSel = $("theme-sel");
    themeSel.innerHTML = THEMES.map((th) => `<option>${th}</option>`).join("");
    themeSel.value = settings.theme;
    themeSel.onchange = () => {
      settings.theme = themeSel.value;
      document.documentElement.dataset.theme = settings.theme; saveSettings();
    };
    $("lang-btn").onclick = () => {
      settings.lang = settings.lang === "en" ? "ko" : "en";
      saveSettings(); applyLang();
    };
    $("conc-minus").onclick = () => {
      settings.concurrency = stepConcurrency(settings.concurrency, -1);
      saveSettings(); updateTransferButtons();
      lastAppliedConcurrency = settings.concurrency; pumpPool();
    };
    $("conc-plus").onclick = () => {
      settings.concurrency = stepConcurrency(settings.concurrency, 1);
      saveSettings(); updateTransferButtons();
      lastAppliedConcurrency = settings.concurrency; pumpPool();
    };
    $("conc-minus").title = t("concHint");
    $("conc-plus").title = t("concHint");

    $("proto").value = ["ftp", "rclone"].includes(settings.proto) ? settings.proto : "ssh";
    $("proto").onchange = onProtoChange;
    $("port").oninput = () => { $("port").dataset.touched = "1"; };
    $("connect-btn").onclick = connect;
    $("disconnect-btn").onclick = disconnect;
    $("test-btn").onclick = async () => {
      const c = conn();
      if (!(c.host || c.remote)) { log(t("needHost")); return; }
      if (proto() === "ssh" && !(await checkHostKey(false))) return;
      log(t("connecting"));
      try {
        if (isRclone()) log(await invoke("rclone_test", c));
        else if (proto() === "ssh") log(await invoke("ssh_test", c));
        else {
          const items = await invoke("ftp_list", { ...c, path: "/" });
          log(t("connectedTo", connLabel()) + ` — ${items.length}`);
        }
      } catch (e) { log(e); }
    };
    $("remotes-btn").onclick = loadRemotes;
    $("bm-import-all-btn").onclick = importRemotes;
    $("compare-btn").onclick = () => comparePanes(false);
    $("compare-only-btn").onclick = () => comparePanes(true);
    $("bm-save-btn").onclick = saveBookmark;
    $("ssh-config-btn").onclick = importSshConfig;
    $("hostkey-btn").onclick = () => checkHostKey(true);
    $("sync-btn").onclick = openSyncProfiles;
    $("tool-sync").onclick = openSyncProfiles;
    $("tool-preview").onclick = remotePreview;
    $("tool-edit").onclick = remoteEdit;
    $("tool-chmod").onclick = remoteChmod;
    $("bm-import-btn").onclick = importExplorerBookmarks;
    $("bm-window-btn").onclick = openBmWindow;
    $("bm-window-close").onclick = () => $("bm-window").classList.add("hidden");
    $("bm-window").onclick = (e) => { if (e.target === $("bm-window")) $("bm-window").classList.add("hidden"); };
    $("bm-search").oninput = renderBookmarks;
    $("local-back").onclick = () => goBack("local");
    $("local-forward").onclick = () => goForward("local");
    $("local-up").onclick = () => goUp("local");
    $("local-home").onclick = () => goHome("local");
    $("remote-back").onclick = () => goBack("remote");
    $("remote-forward").onclick = () => goForward("remote");
    $("remote-up").onclick = () => goUp("remote");
    $("remote-home").onclick = () => goHome("remote");
    /* v16: cancel-all button (sticky in the transfer tab toolbar,
       always visible) + per-row cancel via delegation. */
    $("cancel-btn").onclick = cancelAll;
    $("transfer-rows").addEventListener("click", (e) => {
      const vbtn = e.target.closest("[data-verify-job]");
      if (vbtn && !vbtn.disabled) {
        const job = allJobs.get(vbtn.dataset.verifyJob);
        const st = job?.fileStates[Number(vbtn.dataset.verifyIdx)];
        if (job && st) verifyItem(job, st);
        return;
      }
      const btn = e.target.closest("[data-cancel-job]");
      if (!btn || btn.disabled) return;
      const job = allJobs.get(btn.dataset.cancelJob);
      const st = job?.fileStates[Number(btn.dataset.cancelIdx)];
      if (job && st) cancelItem(job, st);
    });
    $("retry-btn").onclick = () => {
      if (!lastFailedJob) return;
      const { cmd, args, label } = lastFailedJob;
      lastFailedJob = null; updateTransferButtons();
      runJob(cmd, args, label);
    };
    $("clear-finished-btn").onclick = () => {
      for (const st of allFileStates)
        if (TERMINAL.includes(st.status)) { st.rowEl?.remove();
          for (const el of st.activeEls?.values() || []) el.remove(); }
      allFileStates = allFileStates.filter((st) => !TERMINAL.includes(st.status));
      batchJobs = batchJobs.filter((j) =>
        j.fileStates.some((st) => !TERMINAL.includes(st.status)));
      if (!allFileStates.length) {
        $("transfer-rows").innerHTML =
          `<div class="empty-note">${escapeHtml(t("tlEmpty"))}</div>`;
        $("progress-wrap").classList.add("hidden");
        lastFailedJob = null;
      }
      renderTransferStats();
    };
    /* toolbar + log + bookmark-manager wiring (v15) */
    $("tool-upload").onclick = () => upload();
    $("tool-download").onclick = () => download();
    $("tool-refresh").onclick = () => { refreshLocal(); refreshRemote(); };
    $("tool-mkdir").onclick = () => mkdir(activePane);
    $("tool-rename").onclick = () => renameItem(activePane);
    $("tool-delete").onclick = () => activePane === "local" ? deleteLocal() : deleteRemote();
    $("tool-bookmarks").onclick = openBmWindow;
    $("tool-log").onclick = () => setBottomTab("log");
    $("tool-sel-all").onclick = () => selectAllVisible(activePane);
    $("site-add").onclick = addSite;
    $("local-sel-all").onclick = () => selectAllVisible("local");
    $("local-sel-none").onclick = () => clearSelection("local");
    $("remote-sel-all").onclick = () => selectAllVisible("remote");
    $("remote-sel-none").onclick = () => clearSelection("remote");
    $("tool-sel-none").onclick = () => clearSelection(activePane);
    $("tool-sel-invert").onclick = () => invertVisible(activePane);
    $("tool-sel-sticky").onclick = () => {
      settings.stickySelection = settings.stickySelection === false;
      applyStickyBtn(); saveSettings();
    };
    $("font-minus").onclick = () => {
      settings.fontSize = clampFontSize(settings.fontSize - 1);
      applyFont(); saveSettings();
    };
    $("font-plus").onclick = () => {
      settings.fontSize = clampFontSize(settings.fontSize + 1);
      applyFont(); saveSettings();
    };
    $("tab-transfer").onclick = () => setBottomTab("transfer");
    $("tab-log").onclick = () => setBottomTab("log");
    // Drag the top edge of the bottom panel to resize it.
    $("bottom-resize").addEventListener("mousedown", (e) => {
      e.preventDefault();
      const startY = e.clientY;
      const startH = $("bottom-panel").offsetHeight;
      const move = (ev) => {
        settings.bottomHeight = startH + (startY - ev.clientY);
        applyBottomHeight();
      };
      const up = () => {
        document.removeEventListener("mousemove", move);
        document.removeEventListener("mouseup", up);
        saveSettings();
      };
      document.addEventListener("mousemove", move);
      document.addEventListener("mouseup", up);
    });
    document.addEventListener("mouseup", () => { dragSel = null; });
    $("log-clear").onclick = () => {
      $("log").textContent = ""; logUnread = 0; updateTabBadges();
    };
    const lfc = $("log-file-complete");
    if (lfc) {
      lfc.checked = settings.logFileComplete !== false;
      lfc.onchange = () => {
        settings.logFileComplete = lfc.checked; saveSettings();
      };
    }
    $("log-copy").onclick = async () => {
      try { await navigator.clipboard.writeText($("log").textContent); toast(t("logCopied")); }
      catch (e) { log(e); }
    };
    $("log-save").onclick = async () => {
      try { log(t("logSaved", await invoke("save_log", { text: $("log").textContent }))); }
      catch (e) { log(e); toast(String(e)); }
    };
    $("log").addEventListener("scroll", () => {
      const el = $("log");
      logStick = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
    });
    $("bm-f-proto").onchange = onBmProtoChange;
    $("bm-form-save").onclick = saveBookmarkForm;
    $("bm-new-btn").onclick = newBookmarkForm;
    $("bm-dup-btn").onclick = duplicateBookmark;
    $("bm-up-btn").onclick = () => moveBookmark(-1);
    $("bm-down-btn").onclick = () => moveBookmark(1);
    $("bm-form-delete").onclick = deleteBookmarkForm;
    $("bm-connect-btn").onclick = connectBookmark;
    $("bm-form").addEventListener("submit", (e) => { e.preventDefault(); saveBookmarkForm(); });
    $("local-path").onkeydown = (e) => { if (e.key === "Enter") refreshLocal(); };
    $("remote-path").onkeydown = (e) => { if (e.key === "Enter") connected ? refreshRemote() : connect(); };
    $("host").onkeydown = (e) => { if (e.key === "Enter") connect(); };
    document.querySelectorAll("[data-sort-pane]").forEach((btn) => {
      btn.onclick = () => toggleSort(btn.dataset.sortPane, btn.dataset.sortKey);
    });
    $("local-filter").oninput = () => renderPane("local");
    $("remote-filter").oninput = () => renderPane("remote");
    $("show-hidden").checked = !!settings.showHidden;
    $("show-hidden").onchange = () => {
      settings.showHidden = $("show-hidden").checked; saveSettings(); refreshLocal();
    };
    document.addEventListener("click", (e) => {
      if (!e.target.closest("#ctxmenu")) $("ctxmenu").classList.add("hidden");
    });
    $("ctxmenu").addEventListener("mousedown", (e) => e.stopPropagation());
    $("ctxmenu").addEventListener("contextmenu", (e) => e.preventDefault());
    window.addEventListener("resize", () => $("ctxmenu").classList.add("hidden"));
    $("resume").checked = settings.resume !== false;
    $("resume").onchange = () => { settings.resume = $("resume").checked; saveSettings(); };
    $("ignore-existing").checked = settings.rcloneIgnoreExisting === true;
    $("ignore-existing").onchange = () => {
      settings.rcloneIgnoreExisting = $("ignore-existing").checked;
      saveSettings();
      if (settings.rcloneIgnoreExisting) log(t("ignoreExistingOn"));
    };
    $("compare-criterion").value = settings.compareCriterion;
    $("compare-criterion").onchange = () => {
      settings.compareCriterion = $("compare-criterion").value;
      saveSettings();
    };
    $("local-pane").addEventListener("mousedown", () => setActivePane("local"));
    ["local", "remote"].forEach((which) => {
      $(which + "-pane").addEventListener("mousedown", (e) => {
        if (e.button === 3) { e.preventDefault(); setActivePane(which); goBack(which); }
        else if (e.button === 4) { e.preventDefault(); setActivePane(which); goForward(which); }
      });
      $(which + "-pane").addEventListener("auxclick", (e) => {
        if (e.button === 3 || e.button === 4) e.preventDefault();
      });
    });
    ["local", "remote"].forEach((which) => {
      $(which + "-pane").addEventListener("contextmenu", (e) => {
        if (e.target.closest(".file-row")) return;
        e.preventDefault(); setActivePane(which);
        showCtxMenu(which, e.clientX, e.clientY);
      });
    });
    $("remote-pane").addEventListener("mousedown", () => setActivePane("remote"));
    function fkey(k) {
      if (k === "F5") activePane === "local" ? upload() : download();
      else if (k === "F6") moveActive();
      else if (k === "F7") mkdir(activePane);
      else if (k === "F8") activePane === "local" ? deleteLocal() : deleteRemote();
      else if (k === "F2") { refreshLocal(); refreshRemote(); }
    }
    document.addEventListener("keydown", (e) => {
      const tag = (e.target.tagName || "").toLowerCase();
      if (tag === "input" || tag === "select" || tag === "textarea") return;
      if (e.altKey && e.key === "ArrowLeft") { e.preventDefault(); goBack(activePane); }
      else if (e.altKey && e.key === "ArrowRight") { e.preventDefault(); goForward(activePane); }
      else if (e.key === "Tab") { e.preventDefault(); setActivePane(activePane === "local" ? "remote" : "local"); }
      else if (e.key === "F6" && e.shiftKey) { e.preventDefault(); renameItem(activePane); }
      else if (["F5", "F6", "F7", "F8", "F2"].includes(e.key)) { e.preventDefault(); fkey(e.key); }
      else if (e.ctrlKey && e.key.toLowerCase() === "u") { e.preventDefault(); $("panes").classList.toggle("swapped"); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        selectAllVisible(activePane);
      }
      else if (e.key === "Escape") {
        $("ctxmenu").classList.add("hidden");
        clearSelection(activePane);
      }
      else if (e.key === "Enter") {
        // Enter opens the selected folder (same as double-click).
        const items = activePane === "local" ? localItems : remoteItems;
        const sel = activePane === "local" ? localSel : remoteSel;
        const anchor = activePane === "local" ? localAnchor : remoteAnchor;
        const item = items.find((x) => x.name === anchor) ||
          items.find((x) => sel.has(x.name));
        if (item && item.is_dir) { e.preventDefault(); openItem(activePane, item); }
      }
      else if (e.key === "Insert" || e.key === " ") {
        e.preventDefault();
        const names = paneVisible[activePane];
        const sel = activePane === "local" ? localSel : remoteSel;
        const anchor = activePane === "local" ? localAnchor : remoteAnchor;
        let i = names.indexOf(anchor);
        if (i < 0) i = 0;
        const name = names[i];
        if (name) {
          sel.has(name) ? sel.delete(name) : sel.add(name);
          const next = names[Math.min(names.length - 1, i + 1)];
          if (activePane === "local") localAnchor = next;
          else remoteAnchor = next;
          updateSelectionUI(activePane);
          scrollCursorIntoView(activePane);
        }
      }
      else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const names = paneVisible[activePane];
        if (!names.length) return;
        const anchor = activePane === "local" ? localAnchor : remoteAnchor;
        let i = names.indexOf(anchor);
        i = i < 0 ? 0 : Math.min(names.length - 1,
          Math.max(0, i + (e.key === "ArrowDown" ? 1 : -1)));
        if (e.shiftKey) {
          // Shift+arrow ADDS the swept range, never clears.
          const next = nextSelection(names,
            activePane === "local" ? localSel : remoteSel,
            anchor, i, { ctrl: true, shift: true, checkbox: false,
              sticky: true });
          setPaneSel(activePane, next.selected, names[i]);
        } else {
          // v18: plain arrows move the cursor only; the existing
          // selection is left exactly as it was.
          setPaneSel(activePane,
            activePane === "local" ? localSel : remoteSel, names[i]);
        }
        updateSelectionUI(activePane);
        scrollCursorIntoView(activePane);
      }
    });

    if (window.OMA_IPC?.listen) {
      window.OMA_IPC.listen("job-progress", (ev) => {
        const p = ev.payload || {};
        const job = allJobs.get(p.jobId);
        if (job) updateFileProgress(job, p);
      });
      window.OMA_IPC.listen("compare-progress", (ev) => {
        const p = ev.payload || {};
        if (!comparing || p.compareId !== activeCompareId) return;
        const next = p.phase === "remote"
          ? t("compareRemote", fmtCount(p.count))
          : p.phase === "local"
            ? t("compareLocal", fmtCount(p.count))
            : p.phase === "preparing" ? t("comparePreparing") : "";
        if (next && next !== comparePhaseText) {
          // v32: log phase changes, plus a 15s heartbeat with the
          // entry count — the button alone was easy to miss, and
          // "목록 받는 중 (100,000개)" read as downloading files.
          const phaseChanged = comparePhaseText
            && next.replace(/[0-9,]+/g, "")
              !== comparePhaseText.replace(/[0-9,]+/g, "");
          if (phaseChanged
              || Date.now() - compareLastProgressLogAt >= 15000) {
            compareLastProgressLogAt = Date.now();
            log(next + ` (${Math.round((Date.now() - compareStartedAt) / 1000)}s)`);
          }
          comparePhaseText = next;
          for (const id of ["compare-btn", "compare-only-btn"]) {
            const btn = $(id);
            if (btn) btn.textContent = next + ` · ${t("compareCancel")} ` +
              `(${Math.round((Date.now() - compareStartedAt) / 1000)}s)`;
          }
        }
      });
    }

    // v17: restore site tabs (form descriptors only, no passwords,
    // nothing auto-connects). Old settings have none -> keep 3.
    if (Array.isArray(settings.sites) && settings.sites.length) {
      sites = settings.sites.slice(0, MAX_SITES).map((d) =>
        ({ ...blankSite(), ...siteDescriptor(d || {}) }));
      activeSite = Math.min(sites.length - 1,
        Math.max(0, Math.trunc(Number(settings.activeSite) || 0)));
      const st = sites[activeSite];
      $("proto").value = st.proto; $("host").value = st.host;
      $("port").value = st.port;
      if (st.portTouched) $("port").dataset.touched = "1";
      $("user").value = st.user; $("remote-path").value = st.remotePath;
      $("identity-file").value = st.identityFile || "";
      $("jump-host").value = st.jumpHost || "";
      $("use-agent").checked = st.useAgent !== false;
      $("hostkey-policy").value = st.hostKeyPolicy || "ask";
    }
    $("local-path").value = settings.localPath || await invoke("home").catch(() => "~");
    onProtoChange();
    renderSiteTabs(); updateNav();
    applyFont(); applyBottomHeight(); setBottomTab(settings.bottomTab, false);
    applyLang();
    if (cmpMigrated) { saveSettings(); log(t("cmpMigrated")); toast(t("cmpMigrated")); }
    await loadBookmarks();
    await refreshLocal();      // local listing only; no auto-connect
    renderPane("remote");
    updateMemory(); setInterval(updateMemory, 15000);
  }
  async function updateMemory() {
    if (document.hidden) return;
    try {
      const mb = await invoke("memory_usage");
      $("version").textContent = `omacommftp-v36 · v0.36.0 · ${mb}MB`;
    } catch (e) {}
  }
  init();
}
