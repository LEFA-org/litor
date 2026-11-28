# Litor 리디자인 구현 계획

근거: Figma `mypj_v2` › page `product` › section `litor` (11:2). 레인 00~08이 현재 디자인이고, 99 Archive는 옛 시안이다.
IA 문서(Litor IA V1.0, V1.1)의 결정과 "Calm rules"(컴포넌트 보드 289:57233)를 따른다.

## 지키는 원칙

- **Workspace는 넷이다.** BUILD · POSE · ANALYZE · PHOTO이고, 전환은 왼쪽 레일에서만 한다. INSTRUCTIONS는 P2에서 다섯 번째로 들어온다.
- **Save ≠ Sync ≠ Publish.** 저장은 이 Mac에만 쓴다.
- **Contact ≠ Connection ≠ Collision.**
- **색**
  - UI 크롬은 회색이다.
  - `theme::ACCENT`(Ultima 오렌지)는 "선택·현재 위치"에만 쓴다.
  - WARN·BAD는 조치가 필요할 때만 쓰고, 항상 아이콘이나 글자와 함께 쓴다.
  - 상시 초록·파랑은 쓰지 않는다.
- **요소**
  - 화면에 주 버튼은 하나다. Top Bar에는 주 버튼이 없다.
  - 하단 패널은 기본으로 닫는다. POSE의 Poses, ANALYZE의 Findings만 기본으로 연다.
  - 뷰포트에는 세로 툴 스트립 하나, 툴에 옵션이 있을 때만 나오는 옵션 바, 시점 컨트롤만 둔다.
  - 상태줄은 개수와 건강 상태 한 줄만 보여준다.
- **간격**
  - 독 좌우 여백은 16, 목록 행은 8이다.
  - 떠 있는 바는 반경 12, 세그먼트 8, 항목 6이다(동심원 규칙).
  - 글자가 앞에 오는 바는 왼쪽 여백 12, 컨트롤이 앞에 오면 4다.
  - UI 글자는 11px 이상이다.
- **기존 규칙(CLAUDE.md)**
  - 색은 `theme.rs`에서만 가져온다.
  - UI 문자열은 ASCII와 `·×°—…`만 쓴다.
  - UI 문자열에 "LEGO"라는 명사를 쓰지 않는다.

## 웨이브 1 — 셸과 BUILD (병렬 5개)

| # | 이름 | 디자인 프레임 (Figma id) | 맡는 코드 |
|---|---|---|---|
| A | Shell | W01 BUILD 289:58222 · 컴포넌트 보드 289:57233 | `top_bar`, `app_bar_actions`, `mark`, `document_chips`, `mode_rail`, `status_bar`, `status_line`, `ui()`의 패널 배치, 새 `app/shell.rs`, 하단 탭 패널 |
| B | BUILD 왼쪽 독 | 289:58222 · Structure 289:59050 | `left_dock*`, `parts_panel`, `search_box`, `colour_*`, `ui/build.rs`의 parts/structure 부분 |
| C | BUILD 오른쪽 독 | 289:58222 (In model) · 289:57515 (Selection) · 289:59050 (Connections) | `right_dock`, `inspector_panel`, `placement_section`, `actions_section`, 새 `ui/inspector.rs` |
| D | 뷰포트 크롬 | 289:58222 · 289:80292 | `floating_toolbar`, 뷰포트 오버레이 위젯, 새 `app/viewport_chrome.rs` |
| E | Home | G01 289:62027 · first launch 289:62399 · states 287:42121 | 새 `app/home.rs`, `ui/home.rs`, `storage.rs`(최근 파일) |

경계:
- Steps를 하단 패널로 옮기는 일은 A가 맡는다. C는 오른쪽 독에서 Steps 탭을 빼기만 한다.
- Feedback 드로어, LEFA 연동은 이번 범위가 아니다. 레일의 Feedback 버튼은 비활성으로 두고, 이유 툴팁을 단다.
- Connections 탭은 `litor_build`가 지금 아는 관계만 보여준다. 데이터가 없는 상태(Rejected 등)는 만들지 않고 보고서에 적는다.

## 웨이브 2 — 나머지 Workspace와 흐름

- POSE · ANALYZE · PHOTO 독을 정리한다(레인 03~05).
- 첫 진입 안내(O01/O02)와 커넥터 기준 회전(289:80292, 289:80803)을 넣는다.
- Import 미리보기와 누락 파트 다이얼로그(D01), 시스템 다이얼로그(D02)를 만든다.

## 웨이브 3 이후

- History 드로어(U02), Export center(U07), Preferences 재구성(U08), Command palette 정리(U09)
- INSTRUCTIONS(INS-04~10, P2)
- LEFA 연동(U04~U06, D03)

## 작업 방식

- **에이전트 작업:** 에이전트마다 git worktree에서 작업하고, 시작할 때 `cp -cR <repo>/target <worktree>/target`으로 빌드 산출물을 복제한다.
- **에이전트 검증:** `cargo c`, `cargo t`, 그리고 `apps/desktop/tests`(kittest)를 통과해야 한다. 지운 컨트롤을 찾는 테스트는 새 디자인에 맞게 고친다.
- **합치기:** 웨이브가 끝나면 main에 순서대로 합치고, `cargo tw`를 돌린 뒤 커밋한다. 커밋 메시지에는 Claude 서명을 넣지 않는다.
- **디자인 보기:**

  ```
  echo '{"id":"<frame id>","scale":1}' | ~/projects/figma-claude-bridge/send.py export_png - 90
  ```

  이 명령이 PNG 경로를 돌려준다.
