"use strict";
/* OMA-Commander v18 frontend (CommanderFTP v13 + CommanderRclone v6 merged: SSH/FTP/Rclone in one app).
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
/* Files a compare sends up - only-local + different (never deletes). */
function compareUploadItems(result) {
  if (!result) return [];
  return [...(result.only_local || []), ...(result.different || [])];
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
  const terminal = ["done", "failed", "cancelled"];
  const next = { ...st };
  const bytes = Number(payload?.itemBytesDone);
  if (Number.isFinite(bytes) && bytes > 0)
    next.doneBytes = Math.max(next.doneBytes || 0, bytes);
  const files = Number(payload?.itemFilesDone);
  if (Number.isFinite(files) && files > 0)
    next.doneCount = Math.max(next.doneCount || 0,
      Math.min(next.totalCount || files, Math.trunc(files)));
  if (Number(payload?.itemSpeed) > 0) next.speed = Number(payload.itemSpeed);
  if (terminal.includes(st.status)) return next;
  const status = payload?.status
    || (payload?.kind === "done" ? "done" : "running");
  if (st.status === "cancelling" && status === "running") return next;
  next.status = status;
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
    localParent, baseName, parseSize, itemBytes, displaySize, fmtBytes, sortItems, fileProgressPercent, nextSelection, transferSummary, findConflicts, mergeBookmarks, defaultPort, defaultRemotePath, normalizeRemotePath, compareUploadItems, validNewName, bookmarkMatches, fmtClock,
    invertSelection, dragSelection, clampFontSize, stepConcurrency, reduceItemState,
    visibleItems, resolveClickedItem, selectAllNames, MAX_SITES,
    clampSiteCount, addSiteTab, closeSiteTab, siteDescriptor };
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
    hostPh: "Host (192.168.0.10)", userPh: "User", pwPh: "Password (saved in bookmark)",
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
    bmSaved: (n) => `Bookmark saved: ${n} (password saved in the bookmark file)`,
    bmDeleted: (n) => `Bookmark deleted: ${n}`,
    bmDeleteTitle: "Delete bookmark?",
    bmEditing: (n) => `Editing bookmark: ${n} — change it and press ★ Save bookmark.`,
    importTitle: "Import Explorer bookmarks?",
    importBody: (list) => `These SSH/FTP bookmarks will be copied from BuffloExplorer (passwords included, into this app's bookmark file):<ul>${list}</ul>`,
    importBtn: "Import", importNone: "No new Explorer bookmarks to import.",
    importDone: (n) => `Imported ${n} bookmark(s).`,
    uploading: (n, c) => `Uploading ${n} item(s), ${c} at a time…`,
    downloading: (n, c) => `Downloading ${n} item(s), ${c} at a time…`,
    progress: (d, t, name) => `${d} / ${t} — ${name}`,
    disconnected: "Disconnected.",
    about: "OMA-Commander v18 — Total Commander-style SSH / FTP / Rclone in one app.\nBookmarks, resume, up to 16 parallel transfers. Right-click: rename (Shift+F6), move, delete.\nNothing connects automatically. Delete and overwrite ask first.\nPasswords are saved only in the bookmark file (0600).",
    shortcuts: "Total Commander style: Tab switch pane · Insert select · F5 copy · F6 move · F7 new folder · F8 delete · Shift+F6 rename · F2 refresh · Ctrl+U swap panes\nDouble-click folder: open · Double-click file: transfer · Ctrl/Shift+click: multi-select",
    quit: "Quit", selectAllLocal: "Select all (My folder)", selectAllRemote: "Select all (Remote)",
    clearSel: "Clear selection", refresh: "Refresh both panes",
    language: "한국어", aboutMenu: "About", shortcutsMenu: "Shortcuts",
    themeMenu: "Theme", hiddenMenu: "Show hidden files", resume: "Resume", closeBtn: "Close", fkCopy: "Copy", fkMove: "Move", fkHint: "Right-click for menu · Tab: switch pane · F5 copy · F6 move · Shift+F6 rename · F7 new folder · F8 delete", doneTitle: "Done ✓", failedTitle: "Failed", queued: (n) => `${n} queued`, moveTitle: "Move (copy, then delete source)?", moveBody: (list) => `Copied first; the source is deleted only after success:<ul>${list}</ul>`, moveBtn: "Move", logTitle: "Log", tlHost: "Host", tlDest: "Destination", tlType: "Type", tlStatus: "Status", tlSource: "Source", tlEmpty: "No transfers yet", ctxUpload: "Upload", ctxDownload: "Download", ctxQueue: "Queue transfer", ctxSelectAll: "Select all", ctxRefresh: "Refresh", ctxClear: "Clear selection", ctxUp: "Up one folder", ctxHome: "Home", ctxSwap: "Swap panes", ctxConnect: "Connect", ctxDisconnect: "Disconnect", ctxBmSave: "★ Save bookmark", stQueued: "Queued", stRunning: "Running", stDone: "Done", stFailed: "Failed", bmWindow: "★ Bookmarks window", bmSearchPh: "Search bookmarks…", bmWindowHint: "Click to select/edit · double-click to connect in the current site tab.", siteHint: "Up to 10 sites — + adds a tab, × closes it", addSite: "Add site tab", closeSite: "Close site tab", siteMax: "Up to 10 site tabs", siteTab: (n) => `Site ${n}`, back: "Back", forward: "Forward", statTotal: "Total size / count", statCurrent: "Transferred size / count", statRemaining: "Remaining size / count", statValue: (bytes, count) => `${bytes} · ${count} item${count === 1 ? "" : "s"}`, speedLine: (speed, eta) => `Speed ${speed}${eta ? " · about " + eta + " left" : ""}`, bytesUnknown: (n) => `${n} item(s) could not be sized`, connectingTo: (h) => `Connecting to ${h}…`, connectSlow: (sec) => `Still connecting… ${sec}s (server is slow to answer)`, sortHint: "Click to sort · click again to reverse", fileProgress: "Per-file progress", stRetry: "Retrying", innerFiles: (d, t) => `${d}/${t} files`, rename: "Rename", renameTitle: "Rename", renameBtn: "Rename",
    renamePh: "New name", selectOne: "Select exactly one file/folder to rename.",
    renameExists: (n) => `Already exists: ${n}`, renamed: (a, b) => `Renamed: ${a} -> ${b}`,
    ctxOpen: "Open", ctxMove: "Move (copy, then delete source)",
    remotesBtn: "↻ Remotes", bmImportAll: "★ Find remotes & add bookmarks",
    hostPhRclone: "Remote (gdrive)",
    importNoRemotes: "No rclone remotes found. Make one first with `rclone config`, then press this again.",
    importAllDone: (n, total) => n > 0
      ? `Found remotes and added ${n} bookmark(s) at once. ${total} bookmark(s) in all.`
      : `All remotes are already bookmarked (${total} in all).`,
    compareBtn: "Compare folders", comparing: "Comparing both folders (including subfolders)…",
    compareTitle: "Compare result",
    cmpSame: "Same", cmpOnlyLocal: "Only in My folder", cmpOnlyRemote: "Only on remote",
    cmpDifferent: "Different",
    uploadDifferentBtn: (n, size) => `Upload only different (${n} · ${size})`,
    uploadingDifferent: (n, c) => `Uploading only the ${n} different file(s), ${c} at a time…`,
    compareNone: "No differences. Both folders match.",
    compareNote: "Compared by relative path + size + modified time (2 s window), subfolders and hidden files included; empty folders are not compared. Uploading sends only-local + different files and never deletes files that are only on the remote.",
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
    tabTransfer: "Transfers", cancelAll: "Cancel all", cancelItem: "Cancel",
    stCancelling: "Cancelling…", selAll: "Select all", selNone: "Select none",
    selInvert: "Invert", selSticky: "Keep selection",
    selHint: "Click files to select several · click again to deselect · Select none clears", fontSize: (n) => `Font ${n}px`,
    activeQueued: (a, q) => `${a} running · ${q} queued`,
    itemCancelledLog: (n) => `Cancelled: ${n}`,
    concHint: "Parallel transfers (applies to the next transfer)",
  },
  ko: {
    menuFile: "파일", menuEdit: "편집", menuTools: "도구", menuHelp: "도움말",
    theme: "테마", connect: "접속", test: "접속 테스트", disconnect: "접속 끊기",
    bmSave: "★ 북마크 저장", conc: "동시 전송", bookmarks: "★ 북마크",
    bmImport: "BuffloExplorer에서 가져오기", local: "내 폴더", remote: "원격",
    go: "이동", filterPh: "거르기…", hidden: "숨김 파일", mkdir: "새 폴더",
    del: "삭제", name: "이름", size: "크기", modified: "수정한 날짜",
    upload: "올리기 →", download: "← 내리기", cancel: "취소",
    hostPh: "주소 (192.168.0.10)", userPh: "계정", pwPh: "비밀번호 (북마크에 저장)",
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
    about: "OMA-Commander v18 — Total Commander 방식 SSH/FTP/Rclone 하나로 합쳤어요.\n북마크, 이어받기/이어올리기, 동시 최대 16개. 우클릭: 이름 바꾸기(Shift+F6), 이동, 삭제.\n자동 접속은 없어요. 삭제·덮어쓰기는 먼저 물어봐요.\n비밀번호는 북마크 파일(0600)에만 저장해요.",
    shortcuts: "Total Commander 방식: Tab 창 전환 · Insert 선택 · F5 복사 · F6 이동 · F7 새 폴더 · F8 삭제 · Shift+F6 이름 바꾸기 · F2 새로고침 · Ctrl+U 창 바꾸기\n폴더 더블클릭: 열기 · 파일 더블클릭: 전송 · Ctrl/Shift+클릭: 여러 개 선택",
    quit: "종료", selectAllLocal: "전부 선택 (내 폴더)", selectAllRemote: "전부 선택 (원격)",
    clearSel: "선택 해제", refresh: "양쪽 새로고침",
    language: "English", aboutMenu: "정보", shortcutsMenu: "단축키",
    themeMenu: "테마", hiddenMenu: "숨김 파일 보기", resume: "이어받기/이어올리기", closeBtn: "닫기", fkCopy: "복사", fkMove: "이동", fkHint: "우클릭 메뉴 · Tab: 창 전환 · F5 복사 · F6 이동 · Shift+F6 이름 바꾸기 · F7 새 폴더 · F8 삭제", doneTitle: "완료 ✓", failedTitle: "실패", queued: (n) => `대기 ${n}개`, moveTitle: "이동할까요? (복사 후 원본 삭제)", moveBody: (list) => `먼저 복사하고, 성공한 뒤에만 원본을 지워요:<ul>${list}</ul>`, moveBtn: "이동", logTitle: "로그", tlHost: "호스트", tlDest: "받는 곳", tlType: "종류", tlStatus: "상태", tlSource: "보내는 곳", tlEmpty: "아직 전송이 없어요", ctxUpload: "올리기", ctxDownload: "내리기", ctxQueue: "대기열에 넣기", ctxSelectAll: "전부 선택", ctxRefresh: "새로고침", ctxClear: "선택 해제", ctxUp: "위 폴더", ctxHome: "홈", ctxSwap: "창 바꾸기", ctxConnect: "접속", ctxDisconnect: "접속 끊기", ctxBmSave: "★ 북마크 저장", stQueued: "대기", stRunning: "전송 중", stDone: "완료", stFailed: "실패", bmWindow: "★ 북마크 창", bmSearchPh: "북마크 검색…", bmWindowHint: "누르면 선택/수정, 더블클릭하면 지금 사이트 탭에 접속해요.", siteHint: "사이트 최대 10개 — + 로 탭 추가, × 로 닫기", addSite: "사이트 탭 추가", closeSite: "사이트 탭 닫기", siteMax: "사이트 탭은 최대 10개예요", siteTab: (n) => `사이트 ${n}`, back: "이전", forward: "다음", statTotal: "전체 용량 / 개수", statCurrent: "현재 전송량 / 개수", statRemaining: "남은 용량 / 개수", statValue: (bytes, count) => `${bytes} · ${count}개`, speedLine: (speed, eta) => `속도 ${speed}${eta ? " · 약 " + eta + " 남음" : ""}`, bytesUnknown: (n) => `${n}개는 용량을 확인하지 못했어요`, connectingTo: (h) => `${h} 접속 중…`, connectSlow: (sec) => `아직 접속 중… ${sec}초 (서버 응답이 늦어요)`, sortHint: "눌러서 정렬 · 다시 누르면 반대 순서", fileProgress: "파일별 진행상황", stRetry: "다시 시도 중", innerFiles: (d, t) => `${d}/${t}개 파일`, rename: "이름 바꾸기", renameTitle: "이름 바꾸기", renameBtn: "바꾸기",
    renamePh: "새 이름", selectOne: "이름을 바꿀 파일/폴더를 하나만 고르세요.",
    renameExists: (n) => `이미 있어요: ${n}`, renamed: (a, b) => `이름 바꿨어요: ${a} -> ${b}`,
    ctxOpen: "열기", ctxMove: "이동 (복사 후 원본 삭제)",
    remotesBtn: "↻ remote 목록", bmImportAll: "★ remote 찾아 북마크 등록",
    hostPhRclone: "remote (gdrive)",
    importNoRemotes: "rclone remote가 없어요. `rclone config`로 먼저 만든 뒤 다시 눌러주세요.",
    importAllDone: (n, total) => n > 0
      ? `remote를 찾아 북마크 ${n}개를 한 번에 등록했어요. 전부 ${total}개예요.`
      : `remote가 전부 이미 북마크에 있어요 (전부 ${total}개).`,
    compareBtn: "폴더 비교", comparing: "양쪽 폴더 비교 중 (하위 폴더 포함)…",
    compareTitle: "비교 결과",
    cmpSame: "같음", cmpOnlyLocal: "내 폴더에만 있음", cmpOnlyRemote: "원격에만 있음",
    cmpDifferent: "다름",
    uploadDifferentBtn: (n, size) => `다른 것만 올리기 (${n}개 · ${size})`,
    uploadingDifferent: (n, c) => `다른 파일 ${n}개만 올리는 중 (동시 ${c}개)…`,
    compareNone: "차이가 없어요. 양쪽 폴더가 같아요.",
    compareNote: "상대 경로 + 크기 + 수정 시간(2초 차이까지 같음)으로 비교해요. 하위 폴더와 숨김 파일 포함, 빈 폴더는 비교하지 않아요. 올리기는 내 폴더에만 있는 것과 다른 것만 보내고, 원격에만 있는 파일은 지우지 않아요.",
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
    tabTransfer: "전송 상태", cancelAll: "전부 취소", cancelItem: "취소",
    stCancelling: "취소 중…", selAll: "전부 선택", selNone: "선택 해제",
    selInvert: "선택 반전", selSticky: "선택 유지",
    selHint: "파일을 눌러 여러 개 선택 · 다시 누르면 해제 · 선택 해제로 비우기", fontSize: (n) => `폰트 ${n}px`,
    activeQueued: (a, q) => `전송 중 ${a}개 · 대기 ${q}개`,
    itemCancelledLog: (n) => `취소했어요: ${n}`,
    concHint: "동시 전송 개수 (다음 전송부터 적용)",
  },
};

/* ---------- app (browser only) ---------- */
if (typeof document !== "undefined") {
  const $ = (id) => document.getElementById(id);
  const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {});
  let settings = { theme: "caramel", lang: "en", localPath: "", showHidden: false,
    concurrency: 16, proto: "ssh", resume: true,
    fontSize: 12, stickySelection: true, bottomTab: "transfer", bottomHeight: 270,
    localSort: { key: "name", dir: 1 }, remoteSort: { key: "name", dir: 1 } };
  let localItems = [], remoteItems = [];
  let localSel = new Set(), remoteSel = new Set();
  let activePane = "local"; let jobQueue = []; let jobRunning = false;
  let localAnchor = null, remoteAnchor = null; // anchor item name
  let connected = false, bmEdit = null; // {kind, index}
  // v2: back/forward history per pane; remote history lives per site tab
  let localHist = [], localHistIdx = -1;
  let remoteHist = [], remoteHistIdx = -1;
  let navigating = false; // true while back/forward moves (don't push history)
  let connecting = false;
  // v17: dynamic site tabs (1..10, + adds, x closes), each keeps
  // its own connection form + remote state incl. selection, anchor,
  // filter and scroll. Globals mirror the active tab; save/load on
  // switch. Only form descriptors persist in settings (no password).
  const blankSite = () => ({ proto: "ssh", host: "", port: 22, portTouched: false,
    user: "", password: "", remotePath: "~", remoteItems: [], remoteSel: new Set(),
    connected: false, remoteState: "", remoteHist: [], remoteHistIdx: -1,
    remoteAnchor: null, remoteListedPath: null, remoteFilter: "",
    remoteScroll: 0 });
  let sites = [blankSite(), blankSite(), blankSite()];
  let activeSite = 0;
  let bookmarks = { ssh: [], ftp: [], rclone: [] };
  let currentJob = null;
  let bmSel = null; // {kind,index} selected in bookmark manager
  let lastFailedJob = null; // {cmd,args,label} for Retry button
  let paneVisible = { local: [], remote: [] }; // filtered+sorted names
  let dragSel = null;
  let localListedPath = null, remoteListedPath = null;
  let logUnread = 0;

  const t = (k, ...a) => {
    const v = (STR[settings.lang] || STR.en)[k] ?? STR.en[k] ?? k;
    return typeof v === "function" ? v(...a) : v;
  };
  /* v15 log: timestamped, capped at 500 lines, auto-scroll pauses
     while the user has scrolled up to read (resumes at bottom).
     Passwords are never passed here by callers. */
  let logStick = true;
  function log(msg) {
    const el = $("log"); if (!el) return;
    const stamp = `[${fmtClock(Date.now())}] `;
    const text = String(msg ?? "").split("\n")
      .map((l, i) => (i === 0 ? stamp + l : "           " + l)).join("\n");
    const lines = (el.textContent + text + "\n").split("\n").slice(-500);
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
      ["running", "retrying", "cancelling"].includes(st.status)).length;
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
      const done = (v) => { $("modal").classList.add("hidden"); resolve(v); };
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
    onBmProtoChange();
    renderBookmarks();
  }
  function onBmProtoChange() {
    const rclone = $("bm-f-proto").value === "rclone";
    for (const id of ["bm-f-port", "bm-f-user", "bm-f-password-wrap"])
      $(id).classList.toggle("hidden", rclone);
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
    return { kind, bm: { name, host, port, user: $("bm-f-user").value.trim(),
      password: $("bm-f-password").value,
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
      password: c.password };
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
      [t("mkdir"), () => mkdir(which)],
      [t("del"), () => which === "local" ? deleteLocal() : deleteRemote(), sel.size === 0],
      null,
      ...(isRclone() ? [[t("compareBtn"), () => comparePanes()]] : []),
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
    if (item.is_dir) {
      if (which === "local") { $("local-path").value = item.path; refreshLocal(); }
      else {
        const prev = $("remote-path").value;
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

  async function refreshLocal() {
    const path = $("local-path").value.trim() || "~";
    try {
      localItems = await invoke("local_list", { path, showHidden: settings.showHidden });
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
    } catch (e) { log(e); }
  }
  async function refreshRemote() {
    if (!connected) { renderPane("remote"); return false; }
    log(t("listing"));
    try {
      const rp = $("remote-path").value.trim() || defaultRemotePath(proto());
      remoteItems = await invoke(proto() + "_list", { ...conn(), path: rp });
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
      log(`${$("remote-path").value} — ${remoteItems.length}`);
      return true;
    } catch (e) { log(e); return false; }
  }

  async function connect() {
    if (connecting) return;
    const c = conn();
    if (!(c.host || c.remote)) { log(t("needHost")); toast(t("needHost")); return; }
    connecting = true; $("connect-btn").disabled = true;
    const started = Date.now();
    log(t("connectingTo", connLabel()));
    const slow = setInterval(() =>
      log(t("connectSlow", Math.round((Date.now() - started) / 1000))), 5000);
    try {
      const rp = $("remote-path").value.trim() || defaultRemotePath(proto());
      remoteItems = await invoke(proto() + "_list", { ...c, path: rp });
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
    connected = false; remoteItems = []; remoteSel = new Set();
    $("remote-state").textContent = "";
    renderPane("remote"); renderSiteTabs(); log(t("disconnected"));
  }

  /* ---------- v2: site tabs / navigation / bookmark window ---------- */
  function saveSite() {
    sites[activeSite] = { proto: proto(), host: $("host").value,
      port: +$("port").value || defaultPort(proto()),
      portTouched: !!$("port").dataset.touched, user: $("user").value,
      password: $("password").value, remotePath: $("remote-path").value,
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
  let allFileStates = [];    // every item row ever shown (until cleared)
  let allJobs = new Map();   // jobId -> job (event routing)
  const TERMINAL = ["done", "failed", "cancelled"];

  function batchTotals() {
    let totalBytes = 0, doneBytes = 0, totalCount = 0, doneCount = 0, unknown = 0;
    for (const job of batchJobs) {
      for (const st of job.fileStates) {
        const done = Math.min(st.doneBytes, st.totalBytes || st.doneBytes);
        // A cancelled item only counts what actually moved, so the
        // aggregate can still reach 100% for the rest.
        totalBytes += st.status === "cancelled" ? done : (st.totalBytes || done);
        doneBytes += done;
        totalCount += st.status === "cancelled"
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
    batchSamples = batchSamples.filter((x) => now - x[0] <= 5000);
    batchSamples.push([now, sum.doneBytes]);
    const [t0, b0] = batchSamples[0];
    batchSpeed = now > t0
      ? Math.max(0, (sum.doneBytes - b0) / ((now - t0) / 1000)) : 0;
    const eta = batchSpeed > 0 && sum.remainBytes > 0
      ? (sum.remainBytes / batchSpeed >= 60
        ? `${Math.ceil(sum.remainBytes / batchSpeed / 60)}m`
        : `${Math.ceil(sum.remainBytes / batchSpeed)}s`) : "";
    const el = $("progress-bytes");
    if (el) el.textContent = batchJobs.length
      ? `${fmtBytes(sum.doneBytes)} / ${fmtBytes(sum.totalBytes)} · ` +
        `${sum.doneCount}/${sum.totalCount} · ` +
        t("speedLine", `${fmtBytes(batchSpeed)}/s`, eta) +
        (sum.unknownCount > 0 ? ` · ${t("bytesUnknown", sum.unknownCount)}` : "")
      : "";
    const running = allFileStates.filter((st) =>
      ["running", "retrying", "cancelling"].includes(st.status)).length;
    const queued = allFileStates.filter((st) => st.status === "queued").length;
    const counts = $("transfer-counts");
    if (counts) counts.textContent =
      (running || queued) ? t("activeQueued", running, queued) : "";
    const ts = $("transfer-summary");
    if (ts) ts.textContent = (running || queued)
      ? `${t("activeQueued", running, queued)} · ${sum.percent}% · ${fmtBytes(batchSpeed)}/s`
      : "";
    updateStatusBar();
    updateTransferButtons();
    updateTabBadges();
  }
  function updateStatusBar() {
    const c = $("status-conn"), sel = $("status-sel"), tr = $("status-transfer");
    if (!c) return;
    c.textContent = connected ? t("connectedTo", connLabel()) : t("disconnected");
    const selBytes = (items, set) => items.filter((i) => set.has(i.name))
      .reduce((n, i) => n + itemBytes(i), 0);
    sel.textContent = `${t("local")}: ${localSel.size} (${fmtBytes(selBytes(localItems, localSel))}) · ` +
      `${t("remote")}: ${remoteSel.size} (${fmtBytes(selBytes(remoteItems, remoteSel))})`;
    const running = allFileStates.filter((st) =>
      ["running", "retrying", "cancelling"].includes(st.status)).length;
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
    return st.status === "done" ? t("stDone")
      : st.status === "failed" ? t("stFailed")
      : st.status === "cancelled" ? t("stCancelled")
      : st.status === "cancelling" ? t("stCancelling")
      : st.status === "retrying" ? t("stRetry")
      : st.status === "running" ? t("stRunning") : t("stQueued");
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
    stEl.textContent = statusLabel(st) +
      (st.status === "running" && st.speed ? ` · ${fmtBytes(st.speed)}/s` : "") +
      (st.status === "failed" && st.error ? `: ${st.error}` : "");
    stEl.title = st.error || "";
    stEl.className = "st st-" + st.status;
    st.rowEl.querySelector(".tr-time").textContent =
      `${fmtClock(st.startedAt)} / ${st.endedAt ? fmtClock(st.endedAt) : "-"}`;
    const btn = st.rowEl.querySelector(".tr-cancel");
    btn.disabled = TERMINAL.includes(st.status) || st.status === "cancelling";
    btn.textContent = st.status === "cancelling" ? "…" : "✕ " + t("cancelItem");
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
        doneBytes: 0, doneCount: 0, status: "queued", error: "",
        speed: 0, startedAt: null, endedAt: null, rowEl: null };
      const row = document.createElement("div");
      row.innerHTML =
        `<span class="tr-name"></span><span class="tr-dir"></span>` +
        `<span class="tr-size"></span>` +
        `<span class="tr-prog"><span class="tr-bar"><span class="tr-fill"></span></span>` +
        `<span class="tr-pct">0%</span></span>` +
        `<span class="tr-src"></span><span class="tr-dst"></span>` +
        `<span class="st"></span><span class="tr-time">-</span>` +
        `<span><button type="button" class="tr-cancel" ` +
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
    if (st.status === "running" && !st.startedAt) st.startedAt = Date.now();
    if (TERMINAL.includes(st.status) && !st.endedAt) st.endedAt = Date.now();
    if (st.status !== prev && TERMINAL.includes(st.status))
      log(`${st.name}: ${statusLabel(st)}${st.error && st.status === "failed" ? " — " + st.error : ""}`);
    renderItemRow(st);
    renderTransferStats();
  }
  async function cancelItem(job, st) {
    if (!job || !st || TERMINAL.includes(st.status)
        || st.status === "cancelling") return;
    st.status = "cancelling";
    renderItemRow(st); renderTransferStats();
    log(t("itemCancelledLog", st.name));
    if (job.status === "queued") {
      // Not started: mark cancelled; pumpQueue filters it out of
      // the backend call (or skips the job if all are cancelled).
      st.status = "cancelled"; st.endedAt = Date.now();
      job.cancelledItems.add(st.idx);
      renderItemRow(st); renderTransferStats();
      if (job.fileStates.every((x) => TERMINAL.includes(x.status))) {
        jobQueue = jobQueue.filter((q) => q !== job);
        job.status = "cancelled"; job.resolve(false);
        renderTransferStats();
      }
      return;
    }
    const backendIdx = job.indexMap ? job.indexMap.indexOf(st.idx) : st.idx;
    const results = await Promise.allSettled([
      invoke("remote_item_cancel", { jobId: job.id, itemIndex: backendIdx }),
      invoke("rclone_item_cancel", { jobId: job.id, itemIndex: backendIdx })]);
    for (const r of results)
      if (r.status === "rejected") log(r.reason);
    // Backend emits the cancelled event immediately; if the item
    // was running, its process group is being TERM/KILLed and the
    // job-end reconciliation also marks it cancelled.
    if (st.status === "cancelling") {
      st.status = "cancelled"; st.endedAt = Date.now();
      renderItemRow(st); renderTransferStats();
    }
  }
  async function cancelAll() {
    const queued = jobQueue.splice(0);
    for (const q of queued) {
      q.status = "cancelled";
      for (const st of q.fileStates) {
        if (!TERMINAL.includes(st.status)) {
          st.status = "cancelled"; st.endedAt = Date.now();
          q.cancelledItems.add(st.idx);
        }
        renderItemRow(st);
      }
      q.resolve(false);
    }
    const running = [...allJobs.values()].find((j) => j.status === "running");
    if (running) {
      running.cancelling = true;
      for (const st of running.fileStates) {
        if (!TERMINAL.includes(st.status)) st.status = "cancelling";
        renderItemRow(st);
      }
      log(t("cancelledLog"));
      const results = await Promise.allSettled([
        invoke("remote_job_cancel", { jobId: running.id }),
        invoke("rclone_job_cancel", { jobId: running.id })]);
      for (const r of results)
        if (r.status === "rejected") log(r.reason);
    } else if (queued.length) {
      log(t("cancelledLog"));
    }
    renderTransferStats();
  }
  async function runJob(cmd, args, label) {
    return new Promise((resolve) => {
      if (!jobRunning && jobQueue.length === 0) {
        batchJobs = []; batchSamples = []; batchSpeed = 0;
        if (batchTimer) clearInterval(batchTimer);
        batchTimer = setInterval(renderTransferStats, 1000);
      }
      const up = cmd.includes("upload");
      const job = { id: "job-" + Date.now() + "-" +
          Math.random().toString(36).slice(2, 8),
        cmd, args, label, resolve, status: "queued",
        startedAt: null, endedAt: null, fileStates: [],
        cancelledItems: new Set(), indexMap: null, cancelling: false,
        up, protoLabel: proto().toUpperCase(),
        srcLabel: up ? ($("local-path").value || "") : connLabel(),
        destLabel: args.dest || "" };
      allJobs.set(job.id, job);
      batchJobs.push(job);
      createItemRows(job);
      jobQueue.push(job);
      $("progress-wrap").classList.remove("hidden");
      setBottomTab("transfer", false);
      renderTransferStats();
      pumpQueue();
    });
  }
  async function pumpQueue() {
    if (jobRunning) return;
    const job = jobQueue.shift();
    if (!job) return;
    // Drop items cancelled while queued; remap backend indices.
    const kept = job.fileStates
      .filter((st) => !job.cancelledItems.has(st.idx))
      .map((st) => st.idx);
    if (!kept.length) {
      job.status = "cancelled"; job.resolve(false);
      renderTransferStats();
      return pumpQueue();
    }
    job.indexMap = kept;
    jobRunning = true;
    job.status = "running"; job.startedAt = Date.now();
    currentJob = job.id;
    $("progress-wrap").classList.remove("hidden");
    $("progress-text").textContent = job.label;
    log(job.label);
    renderTransferStats();
    let ok = true;
    let failReason = "";
    try {
      const { _totalBytes, _sizes, _counts, _totalCount, _unknownCount,
        _items, ...cleanArgs } = job.args;
      for (const key of ["localPaths", "remotePaths", "relPaths"])
        if (Array.isArray(cleanArgs[key]))
          cleanArgs[key] = kept.map((i) => cleanArgs[key][i]);
      if (job.cmd.startsWith("rclone_")) {
        cleanArgs.itemBytes = kept.map((i) => Number(_items?.[i]?.bytes) || 0);
        cleanArgs.itemCounts = kept.map((i) =>
          Math.max(1, Number(_items?.[i]?.count) || 1));
      }
      const result = await invoke(job.cmd, { ...cleanArgs, jobId: job.id });
      log(result);
    } catch (e) {
      ok = false; log(e);
      failReason = String(e).split("\n")
        .map((x) => x.trim())
        .filter((x) => x && !/^동시 \d+개로/.test(x))
        .map((x) => x.replace(/^실패:\s*/, ""))
        .join(" · ");
    }
    currentJob = null; jobRunning = false;
    job.endedAt = Date.now();
    const anyDone = job.fileStates.some((st) => st.status === "done");
    job.status = job.cancelling ? "cancelled" : ok ? "done" : "failed";
    if (!ok && !job.cancelling && !anyDone)
      lastFailedJob = { cmd: job.cmd, args: job.args, label: job.label };
    if (ok && lastFailedJob?.cmd === job.cmd) lastFailedJob = null;
    for (const st of job.fileStates) {
      if (TERMINAL.includes(st.status)) { renderItemRow(st); continue; }
      if (job.cancelling || st.status === "cancelling") {
        st.status = "cancelled";
      } else if (ok) {
        st.status = "done";
        if (st.totalBytes) st.doneBytes = st.totalBytes;
        st.doneCount = st.totalCount;
      } else {
        st.status = "failed";
        if (!st.error) st.error = failReason;
      }
      st.endedAt = st.endedAt || Date.now();
      renderItemRow(st);
    }
    $("progress-text").textContent = job.cancelling ? t("stCancelled")
      : ok ? t("doneTitle")
      : t("failedTitle") + (failReason ? " — " + failReason : "");
    toast(job.cancelling ? t("stCancelled")
      : ok ? t("doneTitle")
      : t("failedTitle") + (failReason ? ": " + failReason.slice(0, 120) : ""));
    renderTransferStats();
    job.resolve(ok);
    if (jobQueue.length) pumpQueue();
    else if (batchTimer) {
      clearInterval(batchTimer); batchTimer = null;
      renderTransferStats();
    }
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
  async function upload(onlyItem) {
    if (!connected) { log(t("needConnect")); toast(t("needConnect")); return; }
    const chosen = onlyItem ? [onlyItem]
      : localItems.filter((i) => localSel.has(i.name));
    if (!chosen.length) { log(t("selectLocal")); toast(t("selectLocal")); return; }
    const conflicts = findConflicts(chosen.map((i) => i.name), remoteItems.map((i) => i.name));
    if (conflicts.length && !await confirmModal(t("overwriteTitle"),
      t("overwriteBody", listHtml(conflicts)), t("overwriteBtn"), true)) return;
    const c = settings.concurrency || 16;
    const totals = await transferTotals(chosen, null);
    await runJob(proto() + "_upload_many_job",
      { ...conn(), localPaths: chosen.map((i) => i.path),
        dest: $("remote-path").value.trim() || defaultRemotePath(proto()), concurrency: c, resume: $("resume").checked,
        ...totals },
      t("uploading", totals._totalCount, c));
    refreshRemote();
  }
  async function download(onlyItem) {
    if (!connected) { log(t("needConnect")); toast(t("needConnect")); return; }
    const chosen = onlyItem ? [onlyItem]
      : remoteItems.filter((i) => remoteSel.has(i.name));
    if (!chosen.length) { log(t("selectRemote")); toast(t("selectRemote")); return; }
    const conflicts = findConflicts(chosen.map((i) => i.name), localItems.map((i) => i.name));
    if (conflicts.length && !await confirmModal(t("overwriteTitle"),
      t("overwriteBody", listHtml(conflicts)), t("overwriteBtn"), true)) return;
    const c = settings.concurrency || 16;
    const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
    const totals = await transferTotals(chosen, dir);
    await runJob(proto() + "_download_many_job",
      { ...conn(), remotePaths: chosen.map((i) => remoteJoin(dir, i.name)),
        dest: $("local-path").value.trim() || "~", concurrency: c, resume: $("resume").checked,
        ...totals },
      t("downloading", totals._totalCount, c));
    refreshLocal();
  }

  async function moveActive() {
    const fromLocal = activePane === "local";
    const chosen = (fromLocal ? localItems : remoteItems)
      .filter((i) => (fromLocal ? localSel : remoteSel).has(i.name));
    if (!chosen.length) { toast(t(fromLocal ? "selectLocal" : "selectRemote")); return; }
    if (!await confirmModal(t("moveTitle"), t("moveBody", listHtml(chosen.map((i) => i.name))), t("moveBtn"), true)) return;
    if (fromLocal) {
      await upload();
      try { await invoke("local_trash", { paths: chosen.map((i) => i.path) }); } catch (e) { log(e); }
      refreshLocal();
    } else {
      await download();
      const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
      try {
        if (proto() === "ssh") await invoke("ssh_delete", { ...conn(), paths: chosen.map((i) => remoteJoin(dir, i.name)) });
        else await invoke(proto() + "_delete", { ...conn(), items: chosen.map((i) => ({ path: remoteJoin(dir, i.name), isDir: i.is_dir, sizeBytes: itemBytes(i) })) });
      } catch (e) { log(e); }
      refreshRemote();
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
      refreshLocal();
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
      log(msg); refreshRemote();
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
        refreshLocal();
      } else {
        if (!connected) { log(t("needConnect")); return; }
        const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
        log(await invoke(proto() + "_mkdir",
          { ...conn(), path: remoteJoin(dir, name) }));
        refreshRemote();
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
        await refreshLocal();
      } else {
        const dir = $("remote-path").value.trim() || defaultRemotePath(proto());
        msg = await invoke(proto() + "_rename", { ...conn(),
          path: remoteJoin(dir, item.name), newPath: remoteJoin(dir, name) });
        log(msg);
        await refreshRemote();
      }
      toast(t("renamed", item.name, name));
    } catch (e) { log(e); toast(String(e)); }
  }

  /* ---------- rclone compare (from CommanderRclone v5) ---------- */
  let comparing = false;
  async function comparePanes() {
    if (!isRclone()) return;
    if (!connected) { log(t("needConnect")); toast(t("needConnect")); return; }
    if (comparing) return;
    comparing = true;
    const btn = $("compare-btn"); if (btn) btn.disabled = true;
    const localRoot = $("local-path").value.trim() || "~";
    const remotePath = normalizeRemotePath($("remote-path").value, conn().remote);
    log(t("comparing"));
    let result;
    try {
      result = await invoke("rclone_compare",
        { ...conn(), localPath: localRoot, remotePath });
    } catch (e) { log(e); toast(String(e)); return; }
    finally { comparing = false; if (btn) btn.disabled = false; }
    const onlyLocal = result.only_local || [];
    const onlyRemote = result.only_remote || [];
    const different = result.different || [];
    const uploadItems = compareUploadItems(result);
    log(t("compareLog", result.same_count || 0, onlyLocal.length,
      onlyRemote.length, different.length));
    const section = (title, items, fmt) => {
      if (!items.length) return "";
      const shown = items.slice(0, 100)
        .map((i) => `<li>${escapeHtml(fmt(i))}</li>`).join("");
      const more = items.length > 100
        ? `<li>${escapeHtml(t("moreItems", items.length - 100))}</li>` : "";
      return `<h4>${escapeHtml(title)} (${items.length})</h4><ul>${shown}${more}</ul>`;
    };
    const stat = (label, count, bytes) =>
      `<div class="cmp-stat"><span>${escapeHtml(label)}</span>` +
      `<strong>${count} · ${escapeHtml(fmtBytes(bytes || 0))}</strong></div>`;
    const body =
      `<div class="cmp-paths">${escapeHtml(localRoot)} ↔ ` +
      `${escapeHtml(conn().remote + ":" + remotePath)}</div>` +
      `<div class="cmp-summary">` +
      stat(t("cmpSame"), result.same_count || 0, result.same_bytes) +
      stat(t("cmpOnlyLocal"), onlyLocal.length,
        onlyLocal.reduce((n, i) => n + Math.max(0, i.local_size || 0), 0)) +
      stat(t("cmpDifferent"), different.length,
        different.reduce((n, i) => n + Math.max(0, i.local_size || 0), 0)) +
      stat(t("cmpOnlyRemote"), onlyRemote.length,
        onlyRemote.reduce((n, i) => n + Math.max(0, i.remote_size || 0), 0)) +
      `</div>` +
      (uploadItems.length === 0 && onlyRemote.length === 0
        ? `<p>${escapeHtml(t("compareNone"))}</p>` : "") +
      section(t("cmpOnlyLocal"), onlyLocal,
        (i) => `${i.path} (${fmtBytes(Math.max(0, i.local_size || 0))})`) +
      section(t("cmpDifferent"), different,
        (i) => `${i.path} (${fmtBytes(Math.max(0, i.local_size || 0))} ↔ ` +
          `${i.remote_size < 0 ? "?" : fmtBytes(i.remote_size)}, ` +
          `${t(i.reason === "modified" ? "reasonModified" : "reasonSize")})`) +
      section(t("cmpOnlyRemote"), onlyRemote,
        (i) => `${i.path} (${i.remote_size < 0 ? "?" : fmtBytes(i.remote_size)})`) +
      (result.skipped ? `<p>${escapeHtml(t("cmpSkipped", result.skipped))}</p>` : "") +
      `<p class="muted">${escapeHtml(t("compareNote"))}</p>`;
    const buttons = [{ label: t("closeBtn"), value: null }];
    if (uploadItems.length) {
      buttons.push({ label: t("uploadDifferentBtn", uploadItems.length,
        fmtBytes(result.upload_bytes || 0)), value: "upload", primary: true });
    }
    const choice = await modal(t("compareTitle"), body, buttons);
    if (choice === "upload") {
      await uploadDifferent(localRoot, remotePath, uploadItems);
    }
  }
  async function uploadDifferent(localRoot, remotePath, items) {
    const c = settings.concurrency || 4;
    const totals = {
      _totalBytes: items.reduce((n, i) => n + Math.max(0, i.local_size || 0), 0),
      _totalCount: items.length,
      _unknownCount: 0,
      _sizes: Object.fromEntries(items.map((i) =>
        [i.path, Math.max(0, i.local_size || 0)])),
      _counts: Object.fromEntries(items.map((i) => [i.path, 1])),
      _items: items.map((i) => ({ name: i.path,
        bytes: Math.max(0, i.local_size || 0), count: 1,
        unknown: 0, isDir: false })),
    };
    await runJob("rclone_upload_files_job",
      { ...conn(), localRoot, dest: remotePath,
        relPaths: items.map((i) => i.path),
        concurrency: c, resume: $("resume").checked, ...totals },
      t("uploadingDifferent", items.length, c));
    refreshRemote();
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
  }
  function menuItems(name) {
    if (name === "file") return [
      [t("connect"), connect], [t("disconnect"), disconnect], null,
      [t("bmSave"), saveBookmark], [t("bmImport"), importExplorerBookmarks], null,
      [t("quit"), () => window.__TAURI__.window.getCurrentWindow().close()],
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
    try { settings = { ...settings, ...(await invoke("load_settings")) }; } catch (e) {}
    if (!THEMES.includes(settings.theme)) settings.theme = "caramel";
    settings.fontSize = clampFontSize(settings.fontSize ?? 12);
    if (!["transfer", "log"].includes(settings.bottomTab))
      settings.bottomTab = "transfer";
    if (!CONCURRENCIES.includes(settings.concurrency))
      settings.concurrency = 16;
    if (!["en", "ko"].includes(settings.lang)) settings.lang = "en";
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
    };
    $("conc-plus").onclick = () => {
      settings.concurrency = stepConcurrency(settings.concurrency, 1);
      saveSettings(); updateTransferButtons();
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
    $("compare-btn").onclick = comparePanes;
    $("bm-save-btn").onclick = saveBookmark;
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
        if (TERMINAL.includes(st.status)) st.rowEl?.remove();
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

    if (window.__TAURI__?.event?.listen) {
      window.__TAURI__.event.listen("job-progress", (ev) => {
        const p = ev.payload || {};
        const job = allJobs.get(p.jobId);
        if (job) updateFileProgress(job, p);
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
    }
    $("local-path").value = settings.localPath || await invoke("home").catch(() => "~");
    onProtoChange();
    renderSiteTabs(); updateNav();
    applyFont(); applyBottomHeight(); setBottomTab(settings.bottomTab, false);
    applyLang();
    await loadBookmarks();
    await refreshLocal();      // local listing only; no auto-connect
    renderPane("remote");
    updateMemory(); setInterval(updateMemory, 15000);
  }
  async function updateMemory() {
    if (document.hidden) return;
    try {
      const mb = await invoke("memory_usage");
      $("version").textContent = `omacommftp-v18 · v0.18.0 · ${mb}MB`;
    } catch (e) {}
  }
  init();
}
