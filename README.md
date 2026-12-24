# OMA-CommanderFTP v13 (0.13.0)

![OMA-Commander screenshot](docs/screenshot.png)

> v13 (0.13.0): renamed from OMA Commander FTP to OMA-CommanderFTP (OMA- = public distribution, Bufflo = internal). No feature change. Do not build v12 or older for distribution.


Total Commander-style two-pane FTP / SFTP for Linux — core only.
Part of OneMoreApp (OMA). Separate from OMA SCP (explorer style):
this one is the commander style, with an active pane and F-keys.

SSH/FTP code was brought from BuffloExplorer v29 / OMA SCP v1 and
packaged separately: FTP through system `curl`, SFTP through system
`sftp`/`scp`/`ssh` (`sshpass -e` for passwords), per-kind bookmarks.

## What's new in v12

- **Whole-transfer percent no longer starts at 100%** when several
  files transfer at once. v11 added per-file "item" events
  (running / failed / retrying) for the per-file rows, but the
  whole-batch progress treated every event that was not a byte
  update as a finished file: each file that merely started (up to
  16 in parallel) added its full size and count to the batch
  totals, so the overall percent began at - or jumped straight
  to - 100% completed while the per-file rows moved normally.
  Only a real completion event (`kind:"done"`) now tops an item
  up to its full size/count; running/failed/retrying events only
  update that file's own row. Use v12, do not build v11 or earlier.

## What's new in v11

- **Sort by size** (and name / modified): click the Name, Size or
  Modified header in either pane; click again to reverse. The first
  Size click shows biggest first. Folders stay first, files order by
  exact bytes. Each pane keeps its own sort, saved in settings.
- **Per-file progress**: showing each file separately was not hard -
  the backend already tracked bytes and completed inner files per
  selected item for the whole-transfer bar. It now also sends the
  item index, that item's own bytes/files, and running / done /
  failed / retrying, so every selected file gets its own live row
  (name, bar, %, transferred / total, status) under the one
  whole-transfer percent. Parallel items (up to 16) move
  independently. A selected folder is one row showing its inner
  completed-file count (e.g. 120/360 files) and bytes, because the
  folder transfers as one recursive job. Use v12, do not build
  v11 or earlier.

## What's new in v10

- Uploading one folder of 360 files (5.8GB) showed the remaining
  size falling while the remaining file count stayed at 360 until
  the whole folder finished: folder transfers reported in-flight
  bytes only, and the count moved only when a top-level item
  completed. Progress events now also carry completed real files
  inside the item. FTP folder upload/download count each finished
  entry exactly; SSH folder upload polls the remote folder against
  the local manifest and SSH folder download polls the local folder
  against the remote manifest (a file counts when its size matches
  the source, so the in-flight partial file is not counted early).
  The bottom window's transferred/remaining counts now fall file by
  file in real time. Use v10, do not build v9 or earlier.

## What's new in v9

- Compile fix only: v8 did not build
  (`src/ftp_ssh.rs:319: expected one of `.`, `;`, `?`, `}`, or an
  operator, found `{``). The recursive FTP folder-download call was
  missing its `match` keyword before the result arms. Added `match`;
  no behavior change from v8. Use v9, do not build v8 or earlier.

## What's new in v8

- A single big file (3.1GB) showed 0% for the whole upload and
  jumped straight to 100% at the end: progress events only fired
  when a whole item finished. The backend now polls the destination
  size while transferring (local file/folder for downloads, SSH
  `stat`/`du` and FTP `SIZE` for uploads, every 0.5-1s) and sends
  in-flight byte events, so the one whole-transfer percent, current
  transferred size, speed and ETA move continuously. Byte percent
  shows one decimal (12.3%). Resuming starts from the partial size;
  overwriting an existing file does not flash its old size as 100%.
  FTP servers without `SIZE` fall back to finished-item progress.

## What's new in v7

- SFTP upload to a `~/...` folder failed with
  `dest open "/home/z/~/coreftp-test/ai_search.db": No such file or
  directory`. SFTP does not expand `~`, so the path was opened
  literally under the login home. Transfer paths are now normalized
  before put/reput/get/reget and scp: `~/coreftp-test/ai_search.db`
  becomes `coreftp-test/ai_search.db` (SFTP relative paths already
  start at the login home), `~` becomes `.`. Listing/stat still use
  the `~` form, where the remote shell expands it. Local `~` alone
  also expands to the home folder now.

## What's new in v6

- SSH folder double-click did not move into the folder. The first
  click re-rendered the pane (selection), replacing the row element,
  so the browser never delivered `dblclick` to it. The second
  mousedown (`detail === 2`) now opens the folder directly - same
  fix for FTP and the local pane. Enter also opens the selected
  folder.
- SSH listing uses `ls -laL`, so a symlink to a folder lists as a
  folder and can be entered (before it listed as a link/file).
- If entering a remote folder fails, the path box reverts to the
  previous folder instead of staying on the failed path.

## What's new in v5

- Large single file (2.7GB) failing: SSH keepalive was 5s x2, so a 10s
  stall (slow server disk) killed the connection - now 15s x8.
  FTP stall window 30s -> 120s.
- A dropped big file retries automatically with resume (FTP -C -,
  SFTP reget/reput) up to 4 attempts; the partial file is kept, and
  re-running the transfer resumes it. FTP download no longer treats
  a partial file as a folder and deletes it.
- SFTP reput/reget only when a smaller partial really exists
  (size checked first); an already-complete file is reported done.
- Failure reason is shown on screen: bottom transfer window, the
  transfer row, and the toast - with the curl/ssh exit code -
  not just "Failed".

## What's new in v4

- Transfer totals are the **real** totals now. Before a transfer the
  app counts every file inside selected folders (local walk, FTP
  recursive list, SSH `find` + `stat`), so the bottom window shows
  actual total / transferred / remaining size and count. A folder
  used to count as "1 item · 0 B" for the whole transfer.
- Multi-select fixed in both panes: Ctrl/Cmd-click and checkboxes
  toggle files and folders together, Shift-click selects a range,
  Ctrl+Shift adds a range, Ctrl+A selects all, Esc clears, and
  double-clicking one of several selected files transfers them all
  instead of resetting the selection to one.
- Size column always shows a unit (B / KB / MB / GB); remote
  listings arrived as bare byte numbers.

## What's new in v3

- The bottom transfer window now shows **one percent for the whole
  transfer** (running job + queued jobs together), not a separate
  progress per file, with three figures side by side:
  **total size / count · transferred size / count · remaining
  size / count**, plus speed and ETA. Percent is byte-based when
  every item size is known; folders (size unknown) switch it to a
  count-based percent and are noted as not included in the size
  total. The percent advances as items finish.

## What's new in v2

- Back / forward / up / home icons in both panes, mouse back/forward
  buttons work, Alt+←/→ too; right-click menu fixed (it could close
  instantly) and now includes navigation + bookmark window
- **3 site tabs**: connect up to 3 sites at once; each tab keeps its
  own connection, remote folder, list and history
- **Bookmark window**: separate window with search (★ Bookmarks
  window button); click connects in the current site tab
- Transfer window is now a long bar across the bottom: progress,
  transferred bytes, remaining bytes / total, speed and ETA
  (counted per finished file; folders show item count)
- Connect delay fixed: FTP no longer retries every failure a second
  way (only EPSV-looking errors), SSH reuses one connection per site
  (ControlMaster) with an 8s connect timeout; slow connects say so
  in the log every 5s instead of looking frozen

## Features (core only)

- Layout follows the classic commander composition (top menu + icon
  toolbar, log window, two file panes, transfer list at the bottom,
  right-click menu; most actions are in the right-click menu, few buttons) in pastel caramel — composition only, no copied design
- Two panes **My folder | Remote**, active pane highlighted;
  Tab switches pane, Insert selects, Ctrl+U swaps pane order;
  click Name / Size / Modified headers to sort (again = reverse)
- F5 Copy · F6 Move (copy, then delete source only after success,
  preview + confirm) · F7 New folder · F8 Delete · F2 Refresh
- Bookmarks (connect / edit / delete) + import from BuffloExplorer
  (preview + confirm). **Nothing connects automatically** — every
  connection and transfer starts from a button
- **Resume**: FTP `curl -C -`, SFTP `reget`/`reput` for files
  (folders transfer recursively; resume applies per file inside
  the FTP path, SFTP folders use scp -r)
- **Parallel upload/download up to 16** (default 16, selectable
  1/2/4/8/12/16). If the server blocks extra connections
  (421 / too many / refused …), failed items retry automatically
  at half concurrency, down to 1
- Transfer queue: new transfers wait in line and join the same
  whole-transfer totals; the long bottom window shows one overall
  percent (real-time bytes while a big file transfers, one
  decimal), total / transferred / remaining size and count, current
  file and queue count, plus one live progress row per selected
  file/folder; completion/failure stays until you close it;
  Cancel stops files that have not started yet
- **Overwrite and delete preview + confirm**; local delete moves
  to the trash, remote delete warns there is no remote trash
- Pastel caramel two-pane icon, 10 themes (caramel default),
  English default / Korean saved, version in the bottom corner

## Passwords

A bookmark may save its SSH/FTP password — **only** in the bookmark
file (`~/.local/share/omacommftp/bookmarks-{ssh,ftp}.json`, mode
0600). Never in settings, logs, argv, or this zip. FTP credentials
go to curl via stdin config; SSH passwords via `SSHPASS` env.
Leave the password empty to use your SSH key/agent.

## Build & install

```sh
./build-appimage.sh --install-deps --install
```

Runtime tools: `ssh`, `scp`, `sftp`, `sshpass`, `curl`
(the deps step installs them). Xubuntu 24.04 KDE X11 first,
Arch (KVM) next; the build script has an Arch branch.

## 한국어

Total Commander 방식 양쪽 창 FTP/SFTP — 핵심만 담았어요.
OMA SCP(탐색기 방식)와 별개 프로그램이에요. 활성 창 표시,
Tab 창 전환, Insert 선택, Ctrl+U 창 바꾸기, F5 복사 · F6 이동
(복사 후 성공하면 원본 삭제, 미리보기+확인) · F7 새 폴더 ·
F8 삭제 · F2 새로고침.

- 북마크(접속/수정/삭제) + BuffloExplorer에서 가져오기(미리보기+확인).
  **자동 접속 없음** — 버튼을 눌러야 시작해요
- **이어받기/이어올리기**: FTP `curl -C -`, SFTP 파일 `reget`/`reput`
  (폴더는 재귀 전송, SFTP 폴더는 scp -r)
- **동시 업로드/다운로드 최대 16개**(기본 16, 1/2/4/8/12/16 선택).
  서버가 막으면(421·too many·거부 등) 실패한 것만 동시 개수를
  절반씩 줄여 자동 재시도해요 (최소 1개)
- 전송 대기열 + 하단 긴 전송창: 파일별이 아니라 전체 전송 기준
  하나의 진행율 %와 전체 용량/개수 · 현재 전송량/개수 · 남은
  용량/개수를 보여줘요. 완료/실패는 닫을 때까지 남아요.
  취소는 시작 안 한 파일만 멈춰요
- **덮어쓰기·삭제 미리보기+확인**, 내 폴더 삭제는 휴지통으로,
  원격 삭제는 휴지통 없음 경고
- 비밀번호는 북마크 파일(0600)에만 저장해요
- 파스텔 카라멜 아이콘, 테마 10종(카라멜 기본), 영어 기본/한국어 저장,
  하단 버전 표시

v3: 하단 전송창 전체 용량/개수 · 현재 전송량/개수 · 남은
용량/개수, 파일별이 아닌 전체 전송 기준 하나의 진행율 %.

v2: 이전/다음/위/홈 아이콘, 마우스 뒤로/앞으로 버튼, 우클릭 메뉴
수정, 사이트 탭 3개 동시 접속, 북마크 별도 창(검색), 하단 긴
전송창(전송량·남은 용량·속도), 접속 지연 수정(FTP 무조건 재시도
제거, SSH 연결 재사용, 8초 타임아웃).

빌드: `./build-appimage.sh --install-deps --install`
