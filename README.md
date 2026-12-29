# OMA-Commander v36 (0.36.0)

> v36: **큰 파일 업로드 확인 단계 멈춤 수정.** 선택한 파일은 목적지 재확인(--no-check-dest)을 건너뛰어 바로 전송을 시작하고, 연결/IO 타임아웃(--contimeout 30s --timeout 120s)을 넣어 멈춘 확인이 재시도·오류로 넘어가며, 하트비트에 rclone 마지막 메시지를 표시해요.
>
> v34: **버전 표시 통일 + 버전 수정사항 기록.** 하단 표시(`omacommftp-v35 · v0.35.0`), 정보(About) 화면, Cargo.toml, tauri.conf.json, studio json latest를 전부 v34 / 0.35.0으로 맞췄어요. 버전 수정사항을 이 README 맨 위와 앱 정보 화면에 적었어요. 기능 변경은 없어요.
>
> **버전 수정사항 요약** (자세한 내용은 아래 각 버전 항목과 studio json 참고)
> - v34: 버전 표시 통일, 수정사항을 README와 앱 정보 화면에 기록.
> - v33: SSH 키·에이전트·점프 호스트, 호스트키 지문 확인, 동기화 프로필, 원격 미리보기·편집·chmod, 비밀번호 키링, CSP 제한.
> - v32: 비교만 하기는 목록만 확인하고 파일은 전송하지 않음.
> - v31: 비교만 하기(전송 없음) 버튼 추가.
> - v30: 오류 확인과 오류 줄 전부 로그 표시 (코드 주석 기준, README 기록 없음).
> - v29: 재시도 후 성공하면 오류가 아니라 완료로 표시.
> - v28: 전송 중 추가하면 빈 동시 슬롯에 바로 들어감.
> - v27: 동시 개수를 파일 수로 세고 큰 파일 스트림·청크 적용.
> - v26: 폴더 두 번 열기·중복 목록 조회 제거.
> - v25: 예상 종료시간 everywhere, 동시 슬롯 전부 표시.
> - v24: 일괄 전송 안쪽 파일과 속도 표시.
> - v23: 평소 올리기가 동시 설정을 쓰고 1개씩 올리지 않음.
> - v22: 비교 올리기 프리셋(안전 동시 1개·1.5MB/s, 빠름 4개·무제한).
> - v21: 비교 메모리 절감(스트리밍), 준비 중 상태 표시.
> - v20: 거대한 폴더 비교 멈춤 수정, 요약만 반환.
> - v19: 비교해서 없는 것만 올리기.
> - v18: 선택 유지가 기본인 다중 선택.
> - v17: 원격 클릭 수정, 사이트 탭 최대 10개, 전체 선택 수정.
> - v16: 항목별 전송 행, 행별 취소, 하단 탭.
> - v15: 북마크 관리자, 대기열 표, 실제 취소, 로그 복사·저장.
> - v14: CommanderFTP와 CommanderRclone을 하나로 합침.
> - v13: OMA-CommanderFTP로 이름 변경.
> - v1~v12: 양쪽 창 FTP/SFTP, 북마크, 이어받기, 동시 전송, 파일별 진행상황 (studio json에 버전별 기록).

# OMA-Commander v33 (0.33.0)

> v33: **SSH 키·에이전트·점프 호스트, 호스트키 지문 확인, 동기화 프로필, 원격 편집·미리보기·chmod.** 접속 줄 아래 SSH 옵션에서 키 파일, 점프 호스트(user@bastion:22), SSH 에이전트 사용, 호스트키 정책을 정하고, [~/.ssh/config 불러오기]로 Host 항목을 채울 수 있어요(자동 접속 없음). 호스트키는 기본 "먼저 묻기"라 처음 보는 서버는 지문(SHA256)을 보여주고 수락한 뒤에만 known_hosts에 기록해요. 엄격 모드는 미기록 서버 접속을 막고, 새 키 자동 수락은 명시적으로 골랐을 때만 써요.
>
> **동기화 프로필**: 양방향/올리기만/내리기만, 제외 패턴, 한 방향일 때만 반대쪽 삭제(계획표에 먼저 표시, 내 폴더는 휴지통). 실행 전 계획표에서 올리기·내리기·삭제·충돌 개수·용량·목록을 보고 확인해야 실행돼요. 양방향에서는 한쪽에만 있는 파일을 지우지 않고 복사하고, 충돌 파일은 건너뛰어요. 자동 실행은 없어요.
>
> **원격 미리보기·편집·권한**: 우클릭/도구모음에서 텍스트 미리보기(256KB), 편집기로 열어 고친 뒤 다시 올리기(편집 중 원격이 바뀌면 충돌로 막고 강제 업로드는 확인 후), chmod 644/755(SSH 하위 폴더 포함, FTP SITE CHMOD, rclone은 미지원 표시).
>
> **비밀번호 키링 + CSP**: 북마크 비밀번호는 시스템 키링(secret-tool/libsecret)에 저장하고 파일에는 passwordRef만 남아요. 옛 평문은 불러올 때 키링으로 옮기고 파일과 .bak를 다시 써요. 키링이 없으면 평문으로 저장하지 않고 오류를 보여줘요. CSP 제한 정책 + withGlobalTauri 끄기 + 내부 IPC(ipc.js)로 바꿨어요. 버전 표시를 하단·About·Cargo·tauri.conf·studio latest 모두 v33으로 맞췄어요.
>
> **Build v33 only. v32 이하 빌드 금지.**

# OMA-Commander v32 (0.32.0)

> v32: **[비교만 하기]는 파일을 받지 않습니다.** 비교가 원격에 실행하는 명령은 `rclone lsjson --recursive` 목록 조회(이름·크기·수정 시간)뿐이며, 파일 내용을 내리거나 올리거나 지우는 명령(copy/sync/move/delete, --download 등)은 코드로 고정해 단위 테스트로 막았습니다. v31까지 진행 표시가 "원격 목록 받는 중 (100,000개)"라 파일을 다운로드하는 것처럼 보였습니다. 이제 버튼·로그에 **"목록만 확인 중 (파일 전송 없음) · 원격 N개"**로 표시되고, 숫자는 받은 파일이 아니라 하위 폴더까지 확인한 목록 개수입니다. 시작할 때 로그에 그 사실을 한 줄로 남기고, 진행 중에는 15초마다 로그에 개수가 찍힙니다. 비교 범위는 그대로입니다: 선택 항목이 있으면 선택한 것만, 없으면 내 폴더 전체 ↔ 원격 폴더(하위 폴더 포함)라 목록 개수가 10만 개를 넘을 수 있습니다. 범위를 줄이려면 비교할 폴더를 선택한 뒤 누르세요. 취소는 버튼을 다시 누르면 됩니다.

# OMA-Commander v31 (0.31.0)

> v31: **[비교만 하기 (전송 없음)] 버튼 추가.** rclone 접속 줄과 우클릭 메뉴에 있습니다. 내 폴더(선택 항목이 있으면 선택한 것만)와 원격 폴더를 비교해 같음/없는 것(내 폴더에만 있음)/다른 것/원격에만 있는 것 개수·용량과 목록(종류마다 처음 50개, 개수는 정확)을 보여주고, 같은 목록을 로그에도 남깁니다. 올리기·내리기·삭제 버튼이 없어 전송은 전혀 하지 않습니다. 기존 [비교·없는 것만 올리기]는 그대로입니다.

# OMA-Commander v29 (0.29.0)

> v29: **완료인데 오류라고 표시하던 문구를 고쳤습니다.** rclone이 일시 오류를 재시도해 결국 성공하면 `완료 (재시도 N회 후 성공)`으로 녹색 표시되고, 진짜 실패만 `실패 (오류 N개)`로 빨갛게 표시됩니다. 전송 중에는 `전송 중 (재시도 N회)`입니다. 상태에 마우스를 올리면 설명이 나옵니다.
>
> v28: **전송 중에 추가하면 빈 슬롯에 바로 들어갑니다.** v27은 작업(선택 묶음) 단위 큐라 앞 작업이 끝나야 다음 작업이 시작됐습니다. 동시 4개로 2개 전송 중에 4개를 추가해도 빈 슬롯 2개가 놀고 있었습니다. 이제 모든 항목이 하나의 공유 풀에서 동시 개수를 나눠 씁니다: 추가 즉시 빈 슬롯만큼 시작(동시 4개면 2→4개, 동시 8개면 2→6개), 하나 끝나면 대기 항목이 바로 들어가고, 동시 개수를 올리면 그 자리에서 더 시작합니다. 항목마다 행·그래프·로그·취소는 그대로이고, rclone 폴더는 안쪽 파일 수만큼, 비교 일괄 올리기는 자기 동시 개수만큼 슬롯을 씁니다. 이동은 전부 성공했을 때만 원본을 지웁니다(하나라도 취소/실패면 유지). Build v28 only.

# OMA-Commander v27 (0.27.0)

> v27: **동시 4개인데 1개만 전송되던 문제.** `--transfers`는 파일끼리만 병렬이라 큰 파일 1개는 1개 연결로 갔고, 헤더 "전송 중 1개"는 파일이 아니라 행(폴더 1개)을 셌습니다. 이제 헤더는 실제 전송 중인 파일 수를 세고, 큰 파일 내리기는 `--multi-thread-streams`(동시 개수, 64Mi부터), Drive 올리기는 청크 64M(일반 올리기도), 큰 파일부터 시작(`--order-by size,mixed,50`)해 마지막에 큰 파일 하나만 남지 않게 합니다. 동시 개수는 전체 합계로 나눠 씁니다(폴더 1개면 그 안에서 4개, 항목 4개면 1개씩). 로그에 실제 적용된 rclone 명령 전체가 찍히고, 남은 파일이 1개면 행에 이유가 표시됩니다. Build v27 only.


> v26: **폴더를 두 번 검사하지 않음.** 더블클릭 한 번이 mousedown(detail=2)과 dblclick 두 이벤트로 폴더 열기를 두 번 실행해 같은 폴더를 두 번 목록 조회했습니다("목록 가져오는 중…" x2, "mnt-date — 18" x2). 이제 같은 항목의 중복 열기는 무시하고(파일 더블클릭 전송 중복도 방지), 같은 탭+경로의 동시 목록 요청은 single-flight로 합쳐 백엔드 호출 1회·로그 1회만 나갑니다. 접속과 새로고침이 겹쳐도 같은 목록 호출을 공유하고, 전송/삭제 뒤 새로고침은 진행 중인 옛 목록에 합쳐지지 않고 새로 조회합니다. rclone 다운로드도 목록에서 아는 파일/폴더 여부를 전달해 항목마다 lsjson으로 다시 찌르지 않습니다. Build v26 only.

> v25: **ETA everywhere.** rclone's aggregate ETA was parsed in core but dropped in the backend emit, and the header only divided remaining bytes by a 5s byte speed — during the checking phase of a 387,892-file upload bytes do not move, so 예상 종료시간 was blank. Now the backend forwards item ETA + totals, the header/heartbeat combine backend ETA with 30s rolling byte/file/check rates (max, so small-file API limits count), checking shows 확인 완료 예상, per-file and active sub-rows show 남은 시간 + 예상 종료 시각 (Asia/Seoul, 오늘/내일/모레), and unknown ETA reads 계산 중… with the reason instead of blank. Build v25 only. Also: 동시 N개면 전송창에 N개 슬롯 행+그래프 전부 표시(16개면 16개, 확인 단계는 대기/확인 중 슬롯), 모든 전송 로그(파일 시작/완료, 토글 기본 켜짐, 대량 완료는 요약+최근 파일명, 로그 5,000줄 보관), 건너뜀 카운트 수정(rclone --ignore-existing은 파일별 줄이 없어 Checks로 계산), 일반 rclone 폴더 전송이 설정 동시 개수를 실제로 적용. 실전 테스트 결과는 TESTING.md.

> v24: **bulk transfers now show the files inside them.** A folder/compare upload is one rclone process with --transfers N inside, so the tab showed one aggregate row and no speed. Now the rclone stats block's per-file lines are parsed: 동시 4개 shows 4 file sub-rows (name/size/%/speed), the header/row speed is always shown (측정 중… until first sample, byte-delta speed for small files), and diagnostics run every 5s in the log — checked/transferred/skipped/errors/speed/last rclone message + active file names — with quota (403/429 rateLimitExceeded) and retry messages surfaced, and a stall warning after 30s without progress. FTP/SSH rows get delta speed too. Build v24 only.


> v23 (0.23.0): **normal uploads no longer run one at a time** (Bufflo: "ftp rclone으로 업로드 하는데, 왜 1개만 올려?"). Root cause: v22's `upload()` read the compare-upload setting (`compareTransfers`, default 1) instead of the transfer-header Parallel number (`settings.concurrency`, default 16) that downloads already used — so normal FTP/SSH/rclone uploads (and move, which calls upload) ran 1 by 1. Now upload/download/move all use the header number; compare upload alone uses its own modal setting (which also fixes compare upload reading the header number and an undefined variable). The compare-upload default is back to **4 transfers · no speed limit**: v22's 1 + 1.5 MB/s came from misreading a question about current behaviour as a change request — sorry. A saved 1 + 1.5 pair is migrated to 4 + unlimited once, with a log/toast notice; any other saved pair (or re-choosing the safe preset afterwards) is respected. The transfer header/log now show the applied concurrency ("적용: 동시 N개" / "N개 올리는 중 (동시 N개)"). Also fixed: remote path duplication ("mnt-date/mnt-date") — upload/compare destinations no longer append a selected folder name the destination already ends with, compare classifies prefix-free when the remote folder already is the selected folder, a stale listing can no longer be double-opened into a duplicated path, and the rclone path field is normalized (gdrive: prefix/slashes) on refresh/connect; the upload log shows the exact destination and rclone creates missing destination folders. Speed: huge sets were checker-starved (62 KB/s on 387,892 small files — per-file Drive API calls, not bandwidth; the displayed speed is a 5-second rolling average in bytes). Bulk caps are now 8 transfers / 8 checkers / 4Mi buffer (safe preset 1/1 still respected), Google Drive remotes get --drive-chunk-size 64M, normal rclone transfers use 8/16/4Mi, and the log shows the applied --transfers/--checkers/--buffer-size. Build v23 only.

## 한국어 (v23)

평소 올리기가 1개씩만 올라가던 문제를 고쳤어요. 원인은 v22 올리기가 전송 상태 위 **동시 전송** 숫자가 아니라 비교 올리기 설정(기본 1개)을 읽고 있었던 거예요. 이제 올리기·내리기·이동은 동시 전송 숫자를 쓰고, 비교 올리기만 자기 설정을 써요. 비교 올리기 기본값도 **동시 4개·속도 무제한**으로 되돌렸어요. v22에서 질문을 지시로 잘못 읽어 느린 기본값을 만든 거예요, 죄송합니다. 저장된 1개·1.5MB/s는 한 번만 4개·무제한으로 바꾸고 로그로 알려줘요. 안전 프리셋은 그대로 있어요. 전송 중에는 헤더와 로그에 적용된 동시 개수가 떠요. 원격 경로가 `mnt-date/mnt-date`처럼 겹치던 것도 고쳤어요: 이미 그 폴더 안에 있으면 선택한 폴더명을 다시 붙이지 않고, 비교도 같은 기준으로 맞춰요. 올릴 곳은 로그에 정확히 찍히고 없는 폴더는 rclone이 만들어요. 속도는 대량 작은 파일에서 확인 개수가 부족해 62KB/s까지 떨어지던 것을 동시 8·확인 8·버퍼 4Mi로 올렸고, Google Drive면 청크 64M를 써요. 작은 파일 수십만 개는 파일마다 API 호출이 필요해 대역폭보다 느릴 수밖에 없어요.

# OMA-Commander v22 (0.22.0)

> v22 (0.22.0): **compare upload = 1 transfer + 1.5 MB/s by default, with presets** (Bufflo: "비교해서 없는거 올리기 전송 연결 1개만 하고, 전송속도도 1.5mb/s 제한 하나?" — before v22 there was no speed limit at all, and huge sets capped transfers at 4). The compare-result modal now has preset buttons **[안전: 동시 1개 · 1.5MB/s]** (the default) and **[빠름: 동시 4개 · 속도 무제한]**, plus manual controls: simultaneous transfers 1/2/4/8 and speed limit MB/s (0 = unlimited), persisted in settings (`compareTransfers`, `compareBwlimitMBps`). Backend passes `--transfers <chosen>` (adaptive size caps remain an upper bound: picking 8 on a >50k set still caps at 4), `--checkers` never above the chosen transfers (1 transfer = 1 checker, lowest memory), `--bwlimit 1.5M` when limited, and the existing `--buffer-size` caps. The modal shows the applied values and a time estimate at the limit (e.g. 169 GB at 1.5 MB/s is roughly 32 hours — raise the limit or use the fast preset if that is too slow), and the log records `동시 전송 1개 · 속도 제한 1.5MB/s`. Overwriting everything is not faster: even [없는 것 + 다른 것] skips identical files in rclone, so the bytes sent are about the same; forcing every file to re-upload would send more. Speed is decided by simultaneous transfers and the speed limit. Compare uploads only — normal rclone upload/download are unchanged. Build v22 only.

## 한국어 (v22)

비교해서 올릴 때 기본값이 **동시 전송 1개 · 속도 제한 1.5MB/s**예요. 비교 결과 창에 **[안전: 동시 1개 · 1.5MB/s]**와 **[빠름: 동시 4개 · 속도 무제한]** 프리셋 버튼이 있고, 동시 전송(1/2/4/8개)과 속도 제한(MB/s, 0 = 무제한)을 직접 바꿀 수도 있어요. 바꾼 값은 저장돼요. 창에 적용값과 예상 시간이 떠요. 예를 들어 169GB를 1.5MB/s로 보내면 약 32시간 걸리니, 너무 느리면 빠름 프리셋을 누르세요. 전부 덮어쓰기가 더 빠른 건 아니에요. 같은 파일은 rclone이 건너뛰어 전송량은 비슷하고, 전부 강제로 다시 올리면 오히려 더 오래 걸려요. 이 제한은 비교 올리기에만 적용되고 평소 올리기/내리기는 그대로예요.

> v21 (0.21.0): **compare memory optimization + "전송 준비 중" state** (Bufflo: huge compare-upload, PC went down — does a huge file count/size hog memory?). Yes, it could: v20 still held the full recursive lsjson text, a serde_json::Value tree over it, local+remote entry Vecs with cloned paths, and HashMap/HashSet indexes, all at once, on top of rclone's own listing memory and a bulk copy running `--transfers 16 --checkers 16` (rclone's default --buffer-size is 16MiB per transfer). Measured at the reported scale (same 37,191 · only-local 371,176 · remote-only 106,419 · empty folders 56,424; core example `compare_bench`): **v20 compare peak RSS 204 MB in this process alone; v21 streaming 16.5 MB** (12x less). Now lsjson is parsed object-by-object off the pipe (only the current object buffered), remote files live in one compact sorted index, the local walk classifies on the fly and stores no file list, and hard caps (remote 2M / local 5M entries) error with "split the folder" advice instead of OOM. Bulk upload adapts to size: over 50k files `--transfers` caps at 4, `--checkers 4`, `--buffer-size 1Mi` (over 10k: 8/8/4Mi; small sets keep your concurrency), shown in the modal/log. Waiting is visible: compare shows **비교 준비 중… → 비교 중… 원격 목록 받는 중 (N개) → 내 폴더 확인 중 (N개)** on the button, and clicking upload immediately closes the modal, switches to the transfer tab and shows **전송 준비 중… → 원격 확인 중… → rclone 시작 중…** on the bulk row/log/status until the first real stats line; cancel works during preparation. Progress events throttle to ~5/s per item, transfer DOM rows cap at 2,000, log stays capped at 500 lines. **If the PC still struggles:** close other heavy apps, keep the compare scope to subfolders, and send the log (로그 저장) — do not raise parallel transfers for huge trees. Build v21 only.

## 한국어 (v21)

파일이 수십만 개면 메모리를 많이 잡을 수 있었어요. 실제로 같은 규모로 재 보니 비교할 때 이 앱만 **204MB**를 썼고, v21 스트리밍 방식은 **16.5MB**로 줄었어요. 이제 원격 목록을 한 번에 다 받지 않고 흘려보내며 분류하고, 내 폴더 파일 목록도 저장하지 않아요. 올릴 때도 5만 개가 넘으면 동시 전송 4개·확인 4개·버퍼 1Mi로 자동 제한해서 rclone이 메모리를 왕창 잡지 않게 해요. 기다리는 동안에는 **비교 준비 중… / 원격 목록 받는 중 (N개)**, 올리기 누른 뒤에는 **전송 준비 중… / 원격 확인 중… / rclone 시작 중…**이 전송 탭과 로그에 바로 떠요. 준비 중에도 취소할 수 있어요. 그래도 PC가 힘들어하면 다른 무거운 앱을 닫고, 폴더를 나눠 비교하고, 로그를 저장해 보내 주세요.

> v20 (0.20.0): **compare freeze fix for huge trees** (Bufflo screenshot 2026-12-25: same 37,191 · only-local 371,176 files / 169 GB · remote-only 106,419 · missing empty folders 56,424, modal frozen). Root causes: (1) compare returned every classified entry to the frontend over IPC and JS mapped/reduced over ~534k entries to render a 100-row modal; (2) empty-folder detection scanned every local file for every local folder (~23 billion prefix checks); (3) upload would have run one rclone process per file (371,176) plus one sequential `rclone mkdir` per empty folder (56,424); (4) the modal's three 40vh lists pushed its buttons off the bottom. Now compare returns a **summary only** (counts/bytes per category + at most 50 sample paths each, 20 empty-folder samples; payload stays under 100 KB at any scale), empty-folder detection is linear, and compare upload is **one bulk transfer row**: one recursive `rclone copy` per selected root (whole folder = one copy) with `--transfers <concurrency> --checkers 16 --stats 1s --create-empty-src-dirs` (rclone creates the empty folders itself), `--ignore-existing` for **[없는 것만 올리기]** so existing remote files are never overwritten, plain copy (+`--size-only` when that was the criterion) for **[없는 것 + 다른 것 올리기]**. Progress %/bytes/speed/ETA and row ✕ cancel work on the bulk row; hidden files are included; symlinks keep rclone's default (skipped). The modal is wider (680px), summary cards show comma counts, sample lists are collapsed `<details>`, footer buttons are sticky/always visible, Esc/취소 closes instantly, huge sets show "대량이라 일괄 전송으로 올립니다", and while comparing the button becomes **[비교 취소]** (kills the backend recursive lsjson; late results are discarded). **Immediate guidance for the frozen v19 screen: do not click [없는 것만 올리기] in v19 with huge counts — nothing has transferred until that button is clicked, so just close the modal (or the app) and build v20 instead.** Build v20 only.

## 한국어 (v20)

비교 결과가 수십만 개일 때 멈추던 문제를 고쳤어요. 이제 비교 결과는 개수·용량 요약과 예시 몇 개만 화면으로 보내서, 37만 개가 나와도 창이 바로 떠요. **[없는 것만 올리기]**를 누르면 파일마다 따로 보내지 않고 폴더 단위 일괄 복사로 한 번에 올리며, 빈 폴더 5만 개도 rclone이 알아서 만들어요. 이미 있는 파일은 덮어쓰지 않고, 전송 중에는 진행률·속도·남은 시간이 한 줄에 나오고 ✕로 취소할 수 있어요. 비교 중에는 버튼이 **[비교 취소]**로 바뀌어요. 지금 v19 화면이 멈춰 있으면 올리기 버튼을 누르지 말고 창이나 앱을 닫으세요. 버튼을 누르기 전에는 아무것도 전송되지 않았어요.


> v19 (0.19.0): **rclone compare / upload missing only** (Bufflo: "기존 파일 있는거 제외하고, 없는것만 비교해서 올리는 기능이 있나?"). It existed in part — [폴더 비교] compared both pane folders and one button uploaded only-local + different together — but there was no missing-only choice. Now the compare result has separate buttons: **[없는 것만 올리기 (N개 · size)]** uploads only files missing on the remote and also passes `--ignore-existing`, so an existing remote file is never overwritten even if it differs or appeared after the compare; **[없는 것 + 다른 것 올리기]** keeps the old behavior; [취소] uploads nothing. Counts/sizes for 같음/내 폴더만/원격만/다름 with scrollable path lists. Scope: selected local items when any are selected, else the whole local folder, always against the remote pane folder (labelled in the modal/log); remote-only files are never deleted; a not-yet-existing remote folder compares as empty and is created on upload; missing empty folders are created. Compare criterion select next to the button: **크기+시간** (default, 2 s window) or **크기만** (same size = same). Normal rclone uploads also get a persisted **기존 파일 건너뛰기** toggle in the connection bar (`--ignore-existing`; skipped rows show 건너뜀 (이미 있음), move always transfers for real before trashing the source). Build v19 only.

## 한국어 (v19)

rclone에서 기존 파일은 제외하고 없는 것만 올릴 수 있어요. 접속 줄의 **[비교·없는 것만 올리기]** 버튼을 누르면 내 폴더(선택한 항목이 있으면 선택한 것만, 없으면 폴더 전체)와 원격 폴더를 비교해서 같음/내 폴더만/원격만/다름 개수와 목록을 보여줘요. **[없는 것만 올리기]**는 원격에 없는 파일만 보내고, 이미 있는 파일은 내용이 달라도 덮어쓰지 않아요. **[없는 것 + 다른 것 올리기]**는 예전처럼 다른 파일까지 올려요. 원격에만 있는 파일은 지우지 않고, 원격 폴더가 아직 없으면 올릴 때 새로 만들며, 없는 빈 폴더도 만들어요. 비교 기준은 버튼 옆에서 **크기+시간**(기본)이나 **크기만**으로 고를 수 있어요. 평소 올리기에도 접속 줄의 **기존 파일 건너뛰기**를 켜면 원격에 이미 있는 파일은 건너뛰고 행에 "건너뜀 (이미 있음)"으로 표시돼요.

> v18 (0.18.0): **sticky multi-select** (Bufflo feedback on v17: selecting 2-3 files kept clearing the existing selection). Root cause: plain click was classic single-select (`new Set([name])`), drag-select captured its base AFTER that clearing click, Shift range cleared unless Ctrl, right-click plain-selected, arrows replaced the selection. Now **'Keep selection' (선택 유지) is ON by default**: plain click ADDS a file (A, B, C = 3 selected), clicking a selected file toggles only that one off, checkbox/Ctrl+click toggle, Shift+click adds the range, drag-select unions with the pre-mousedown selection, right-click adds/keeps without clearing, arrows move the cursor only (Shift+arrow adds), double-click transfers the selected set or just that file without wiping the selection. Selection survives sort/filter/refresh/tab switch; only Select-none, folder navigation, or toggling a file off removes it. Toolbar toggle turns sticky off for classic single-click behavior (saved in settings). Build v18 only.

## 한국어 (v18)

파일 2,3개 고를 때 기존 선택이 풀리던 문제를 고쳤어요. 이제 **선택 유지**가 기본 켜짐이라 파일을 하나씩 누르면 선택이 쌓이고(A, B, C = 3개), 선택된 파일을 다시 누르면 그 파일만 해제돼요. Shift 클릭·드래그·우클릭도 기존 선택을 지우지 않고 더해요. 비우려면 [선택 해제]를 누르세요. 도구모음 [선택 유지] 버튼을 끄면 예전 방식(한 번 누르면 하나만 선택)으로 돌아갑니다.

> v17 (0.17.0): **remote click fix + up to 10 site tabs + select-all fix** (Bufflo feedback on v16: clicking a remote folder kept clicking something else, must sites be only 3, does select-all not work). Root cause of the click bug: every click re-rendered the pane and read scrollTop AFTER clearing the list (always 0), so the list jumped to the top and the second click landed on a different folder; drag-select also re-rendered on mouseenter, cascading onto rows under the cursor. Now rows resolve by stable name (data-name), selection updates in place (no re-render, scroll preserved), drag-select needs >5px movement and never starts from the checkbox, and the cursor row is outlined. Sites: no, not only 3 — **+ adds a tab, × closes it, 1..10 tabs**, each with its own connection/selection/filter/scroll; tab forms persist in settings (passwords never do; bookmarks only), old 3-tab state migrates. Select-all: per-pane [Select all][Select none] buttons in both pane headers, toolbar button now labels its target pane (Select all (Remote)/(My folder)), Ctrl/Cmd+A works after clicking a pane, and select-all recomputes the visible (filtered+sorted) list instead of trusting stale state. Build v17 only.

## 한국어 (v17)

원격 폴더를 눌렀는데 다른 게 클릭되던 문제를 고쳤어요. 원인은 클릭할 때마다 목록을 다시 그리면서 스크롤 위치를 지운 뒤에 읽어(항상 0) 목록이 맨 위로 튀었고, 그래서 두 번째 클릭이 다른 폴더에 떨어진 거예요. 이제 클릭한 행을 이름으로 정확히 찾고, 선택만 그 자리에서 바꿔 스크롤이 유지돼요. 사이트는 3개만 되는 게 아니에요. **+ 버튼으로 탭을 추가하고 × 로 닫으며 최대 10개**까지 돼요. 탭마다 접속·선택·스크롤이 따로예요. 전체 선택은 양쪽 창 머리말에 [전부 선택][선택 해제] 버튼을 넣었고, 도구모음 버튼도 어느 창인지 표시해요. Ctrl+A도 돼요.

> v16 (0.16.0): **parallel rows visible + per-row cancel + bottom tabs + multi-select buttons + smaller font** (Bufflo feedback on v15: simultaneous transfers not visible, cancel impossible, log as a bottom tab, multiple file selection, smaller font, doable with buttons). Root causes in v15: the queue table had ONE row per job (all file names joined), per-file rows were a separate list buried under the aggregate card inside a capped scrolling box, progress events were dropped unless they matched the single current job, cancel was one job-level button, the log window sat above the panes, toolbar buttons inherited a 17px font, and refreshing a folder wiped the selection. Fixes: every selected file/folder gets its own row in the transfer tab before starting (queued -> running -> done/failed/cancelled, own progress bar/%/bytes/speed/source/destination/start-end), header shows running/queued counts with a - N + parallel stepper (1/2/4/8/12/16, next transfer), each row has a ✕ Cancel button that kills only that item's curl/scp/sftp/rclone process group (queued items are skipped, retry loops never resurrect cancelled items, other parallel items keep running), sticky Cancel-all button; bottom panel tabs [Transfers][Log] with badges, remembered tab, drag-to-resize height; multi-select via checkbox/Ctrl/Shift/drag-sweep/Ctrl+A/Space/Insert/arrows plus Select all/none/invert buttons, selection kept across refresh of the same folder, selected count+size in pane footer/status bar; default font 12px with A-/A+ buttons (10-16px, saved). Build v16 only.

## 한국어 (v16)

동시에 보내는 파일이 각각 한 줄씩 보여요. 파일마다 진행바·%·용량·속도·상태가 따로 나오고, 줄마다 ✕ 취소 버튼이 있어 그 파일만 멈출 수 있어요 (나머지는 계속 전송). 전부 취소 버튼은 전송 탭 위에 항상 보여요. 아래쪽은 [전송 상태][로그] 탭으로 바뀌었고 높이는 끌어서 조절할 수 있어요. 여러 개 선택은 체크박스·Ctrl/Shift 클릭·드래그·전부 선택/선택 해제/선택 반전 버튼으로 돼요. 폰트는 기본 12px로 작아졌고 A-/A+ 버튼으로 조절해요.

> v15 (0.15.0): **transfer status / buttons / log / bookmark manager fix** (Bufflo 2026-12-24, CuteFTP-style queue). Bugs found in v14: bookmark delete/import confirm opened UNDER the bookmark window (invisible, z-index), bookmark edit filled the connection bar behind the open window so Save was unreachable, Cancel only flagged the current FTP/SSH item (in-flight curl/scp kept running, queued transfers started next, errors swallowed), rclone progress events always said kind:"bytes" even for done/failed, speed was averaged from batch creation including queue time, transfer rows never updated and had no size/progress/time, log was 48px with no timestamp/copy/save/clear, no toolbar/F-key buttons on screen, Tools>Refresh was labelled F5 (F5 is copy). Fixes: bookmark manager = list left (SSH/FTP/RCLONE badges, search) + edit form right (name/protocol/host/port/user/password/folder, Connect/Save/New/Duplicate/↑↓/Delete, double-click connects, filtered edit/delete act on the original index, corrupt file falls back to .bak, save keeps .bak); CuteFTP-style queue table (file/direction/size/progress/source/destination/status/start-end, live per job + per file with rclone speed), rolling 5s speed/ETA, status bar (connection/selection/active speed); Cancel stops in-flight curl/scp/sftp/rclone process groups and clears the queue, Retry-failed and Clear-finished buttons; visible toolbar (upload/download/refresh/mkdir/rename/delete/bookmarks/log) with correct disabled states; log timestamped, 500 lines, copy/save (~/Downloads/omacommftp-log.txt)/clear/hide, auto-scroll pauses while reading. Build v15 only.

## 한국어 (v15)

전송 상태·버튼·로그·북마크 관리자 수정이에요. v14 버그: 북마크 삭제/가져오기 확인창이 북마크 창 아래에 떠서 안 보였고, 북마크 수정은 창 뒤의 접속 칸을 채워서 저장 버튼을 누를 수 없었어요. 취소는 진행 중인 curl/scp를 멈추지 못하고 대기열 다음 전송이 바로 시작됐어요. rclone 완료/실패 이벤트가 항상 bytes로 왔고, 속도는 대기 시간까지 평균냈어요. 전송 행은 시작 후 갱신이 없었고 크기/진행/시간 칸이 없었으며, 로그는 48px에 시간 표시·복사·저장·지우기가 없었어요.

v15: 북마크 관리자(왼쪽 목록+종류 배지+검색, 오른쪽 수정 폼, 접속/저장/새로/복제/순서/삭제, 더블클릭 접속, 검색 중에도 원래 북마크에 동작, 깨진 파일은 .bak 복구), CuteFTP식 전송 대기열 표(파일/방향/크기/진행바/보내는 곳/받는 곳/상태/시작·종료, 파일별 속도), 최근 5초 속도·남은 시간, 상태 표시줄, 취소가 진행 중 전송과 대기열을 모두 멈춤, 실패 재시도·끝난 것 지우기 버튼, 보이는 도구모음 버튼, 시간 찍힌 로그(복사/저장/지우기/숨기기, 읽는 중 자동 스크롤 멈춤).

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
- **Site tabs (up to 10)**: + adds a tab, × closes it; each tab keeps its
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

## 버전 수정사항

[CHANGELOG.md](CHANGELOG.md)를 보세요.
