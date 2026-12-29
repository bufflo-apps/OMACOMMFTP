# OMA-Commander v28 실전 테스트 (2026-12-26)

## v28 전송 중 추가하면 동시 개수가 안 늘어남
- 원인: 작업 단위 직렬 큐(jobRunning) — 앞 묶음이 끝나야
  다음 묶음 시작, 빈 슬롯이 있어도 대기. 동시 개수는 작업
  시작 시점에 고정 분배됨
- 수정: 항목 단위 공유 동적 풀. 추가/완료/동시 개수 올리기
  때마다 빈 슬롯을 즉시 채움. 파일=1슬롯, rclone 폴더=
  안쪽 파일 수까지(빈 슬롯만큼 시작), 비교 일괄=자기 동시
  개수만큼 고정 슬롯(작은 항목이 빈틈을 먼저 채울 수 있음).
  항목별 행·그래프·로그·취소 유지, 설정 그대로
- JS 풀 테스트 14그룹: 동시4에서 2실행+4추가→2개 즉시 시작
  (총 4), 동시16이면 4개 전부(총 6), 완료 시 다음 시작,
  스테퍼 올리면 즉시 추가 시작, 폴더/일괄 가중치, 단일 파일
  멀티스레드 공유 유지
- 실제 rclone v1.76.1 로컬 copyto, 24MiB×6, --bwlimit 2M,
  앱과 같은 플래그/풀 코드: 동시4 — 2개 시작, t=2.1s에
  4개 추가하자마자 활성 2→4(대기 2), 완료마다 다음 시작,
  최대 활성 4, SHA-256 전부 일치. 동시8 — 추가 즉시
  활성 2→6, 최대 6, 해시 일치
- core cargo test 39개, Tauri cargo check --tests 통과
  (시스템 라이브러리 스텁), node --check 통과
- GUI 최종 빌드와 실제 서버/Drive 확인은 사용자 PC 몫

# OMA-Commander v27 실전 테스트 (2026-12-26)

## v27 동시 4개인데 1개만 전송
- 원인: --transfers는 파일 단위 병렬이라 큰 파일 1개는 1연결,
  헤더 개수는 파일이 아닌 행(폴더 1개)을 셈. 일반 Drive
  올리기는 청크 기본 8Mi, 멀티스레드/순서 지정 없음
- 수정: 헤더=실제 활성 파일 수, --multi-thread-streams=동시
  개수+cutoff 64Mi(내리기), Drive 청크 64M(일반+비교),
  --order-by size,mixed,50, 동시 개수를 항목 전체 합계로 분배,
  로그에 적용 rclone argv 전체, 남은 파일 1개면 행에 이유 표시,
  가짜 대기 슬롯 제거
- 실제 rclone v1.76.1: 32MiB x4, 동시 4, bwlimit 8M ->
  stats 최대 활성 파일 4개, 내용 일치. 128MiB 단일 파일
  copyto 멀티스레드 4 -> 완료, 내용 일치
- core cargo test 39개, JS activeFileCount/slotCount 테스트,
  Tauri cargo check --tests 통과(시스템 라이브러리 스텁)
- 실제 gdrive 큰 파일 속도와 GUI 빌드는 사용자 PC 확인

# OMA-Commander v26 실전 테스트 (2026-12-25)

## v26 중복 목록 조회
- 원인 재현: 더블클릭 = mousedown(detail=2) openItem + dblclick
  openItem, 두 번째 호출이 같은 폴더를 다시 목록 조회
- JS 테스트: 같은 항목 700ms 내 재열기 무시(폴더·파일), 이후
  의도적 재열기와 다른 폴더는 정상
- 실제 rclone v1.76.1 + 호출 기록 shim, mnt-date 18개 폴더:
  동시 새로고침 2회 → lsjson 1회, 로그 "목록 가져오는 중…"과
  "mnt-date — 18" 각 1줄. 완료 후 새로고침은 다시 조회,
  force(전송/삭제 뒤)는 진행 중 목록 뒤 새 조회까지 2회
- core cargo test 38개 통과, Tauri cargo check --tests 통과
  (시스템 라이브러리 스텁), node --check 통과
- GUI 최종 빌드와 실제 gdrive 확인은 사용자 PC 몫


실제 rclone v1.76.1 바이너리 + 로컬 FTP 서버(pyftpdlib)로 앱과
같은 플래그/명령을 실행해 검증했다. GUI 최종 빌드와 실제
Google Drive 전송은 사용자 PC 확인이 남아 있다.

## rclone (작은 파일 5,000개 + 16MiB 큰 파일 4개, 한국어/공백 경로)
- 업로드: 5,004개, 3.8초, 동시 4개 행 전부 stats에 표시
  (max active 4), ETA 줄 8개, 속도 26.9MiB/s 표시
- 없는 것만(--ignore-existing) 재실행: 0.1초, Checks 5004/5004,
  건너뜀 카운트 = Checks로 표시 (rclone은 파일별 skipped 줄을
  내지 않음을 실측 → v25에서 수정)
- 다운로드: 5,004개, 1.1초, max active 4, ETA 줄 3개
- 왕복 SHA-256 일치 (한국어/공백 파일명)
- 취소: SIGTERM rc 143 → 재실행 완료 64MiB
- 오류: 목적지 부모가 파일 → rc 1, 오류 문구 표시 경로 확인

## rclone 동시 16개 (8MiB×16, --bwlimit 4M)
- stats 블록 최대 동시 행 16개 전부 표시
- ETA 줄 64개, Copied 완료 줄 16개 (파일 완료 로그 원본)

## FTP (pyftpdlib 로컬 서버, curl 앱 동일 방식)
- 8MiB×4 병렬 업로드 rc 0, 0.2초, 크기 전부 일치
- 부분 파일 이어받기(-C -) 후 SHA-256 일치
- 다운로드 rc 0, 잘못된 비밀번호 rc 67 오류 표시
- 한국어/공백 경로는 앱 ftp_url 퍼센트 인코딩 사용 확인

## 자동 테스트
- core cargo test 38개 통과 (ETA 확인 단계, Copied 줄 파싱,
  동시 개수 플래그, 경로 중복 방지 포함)
- Tauri cargo check --tests 통과 (시스템 라이브러리 스텁)
- JS 순수 테스트: ETA 결합 추정/확인 단계/종료 시각(Asia/Seoul)/
  동시 16 슬롯 상태/비교 기본값 4
