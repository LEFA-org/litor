# Korean glossary

One English term, one Korean term, everywhere. Check here before you write a
translation, and add a row when you settle a new term that more than one area
will meet. `shell.toml` is the worked example.

## Style

- **Labels, buttons, menu items, tabs, column heads:** noun phrases, no
  sentence ending. `Save pose` = `포즈 저장`, `Show collisions` = `충돌 표시`,
  `Toggle inspector` = `인스펙터 켜기/끄기`.
- **Hints, tooltips, empty states, status messages:** short sentences in
  해요체. Statements end in `~해요 / ~했어요 / ~예요 / ~없어요`:
  `Moved.` = `옮겼어요.`, `Nothing to paste.` = `붙여 넣을 부품이 없어요.`
  Instructions to the reader end in `~하세요`: `Save a shot first` =
  `먼저 샷을 저장하세요`. Never `~합니다`, never `~하십시오`, never `~함`.
- Keep the English sentence's punctuation: a full stop where it has one, none
  where it has none, `—` and `·` where it has them, `…` on a menu item that
  opens a window (`History…` = `기록…`).
- **Do not translate:** Litor, LEFA, LDraw, Studio, BrickLink, part numbers
  (`3001`, `#P-0040`), file extensions (`.io`, `.ldr`, `.mpd`, `.litor`),
  units (`LDU`, `mm`, `st`, `pl`, `g`, `kg`, `°`), axis names (`X`, `Y`, `Z`),
  and keyboard text (`Cmd+K`, `Shift+Cmd+Z`, `Esc`, `Del`, `F1`, `Alt-click`
  is `Alt-클릭`).
- **Counts** go after the noun with a counter: `{n} parts` = `부품 {n}개`,
  `{n} joints` = `관절 {n}개`. Steps count as `{n}단계`. Korean has no
  plural: both English forms get the same Korean.
- **Particles after a value:** write both forms, `{name}을(를)`,
  `{name}이(가)`, `{name}은(는)`, `{name}과(와)`, `{name}(으)로`; `tf` picks the
  right one when the value ends in Hangul or a digit, and leaves both when it
  cannot tell (a Latin name). Put the particle straight after the `}` — after
  a quote it is not recognised.
- Brick colours keep their LDraw names in English (they are data, not UI).

## Status messages and how loud they are

`status.rs` decides whether a status-bar message is an error, a warning or
news by the words in it. In Korean a message is an **error** if it contains
any of: `할 수 없어요`, `열기 실패`, `내보내기 실패`, `못했어요`, `수 없어요`,
` 실패`, `누락됐어요`, `팔레트 파일이 아니에요`, `저장하지 못했어요 —`,
`파일을 무시했어요`; a **warning** if it contains: `없어요`, `저장하지 않았어요`,
`아직 `, `카메라가 잠겨 있어요`, `그 부품은 어느 조각에도 속하지 않아요`,
`할 일이 없어요`, `빠졌어요`, `충돌`. So:

- `Blocked — {e}` is `할 수 없어요 — {e}`; a failure says `… 실패` or
  `…하지 못했어요`; `Could not …` / `Cannot …` end `…지 못했어요` /
  `… 수 없어요`.
- `Nothing to …` ends `…이(가) 없어요`. `Still …` starts `아직 …`.
- A plain success must avoid those words.

## Terms

| English | 한국어 | Note |
|---|---|---|
| Build (workspace) | 빌드 | |
| Pose (workspace) | 포즈 | also a saved pose |
| Analyze (workspace) | 분석 | |
| Photo (workspace) | 사진 | |
| Instructions, Manual (workspace) | 설명서 | the rail says Manual |
| workspace | 작업 공간 | |
| Home | 홈 | |
| model | 모델 | |
| part | 부품 | |
| brick / plate / tile / stud | 브릭 / 플레이트 / 타일 / 스터드 | |
| colour | 색상 (label), 색 (in a sentence) | `Same colour` = `같은 색상` |
| connector | 커넥터 | |
| connection, connected | 연결, 연결된 | `Connections` tab = `연결` |
| contact | 접촉 | parts touching without a joint |
| collision, colliding | 충돌, 충돌하는 | |
| placeholder | 자리 표시 | a part the library lacks, drawn as a marker |
| support, unsupported | 받침, 받침 없음 | |
| centre of mass | 무게중심 | |
| balance / stability | 균형 / 안정성 | |
| step (build step) | 단계 | `Step 3 of 19` = `19단계 중 3단계` |
| submodel | 서브모델 | |
| assembly | 어셈블리 | what the UI calls a submodel you make |
| group, ungroup | 그룹, 그룹 해제 | Cmd+G; not "separate groups" in Analyze, which is `덩어리` |
| selection, select, deselect | 선택, 선택, 선택 해제 | |
| hide, hidden, show all | 숨기기, 숨김, 모두 보기 | |
| isolate | 선택만 보기 | |
| mirror | 대칭 | `Mirror X` = `X축 대칭 복사` |
| replace | 교체 | |
| snap | 스냅 | |
| grid | 그리드 | |
| edges / outline | 윤곽선 / 윤곽 | |
| ghost (preview) | 고스트 | the half-clear placement preview |
| inspector | 인스펙터 | the right dock |
| context panel | 왼쪽 패널 | the left dock |
| bottom panel | 아래쪽 패널 | |
| rig | 리그 | |
| auto rig | 자동 리그 | |
| joint | 관절 | |
| piece (rigid body) | 조각 | `{n} pieces` = `조각 {n}개` |
| rigid body | 강체 | |
| weld | 용접 | |
| hold, lock | 고정, 잠금 | |
| effector | 이펙터 | |
| review (rig review) | 검토 | |
| shot | 샷 | |
| render, rendering, render queue | 렌더링, 렌더링 중, 렌더링 대기열 | |
| camera / light / lens | 카메라 / 조명 / 렌즈 | |
| take photo | 사진 찍기 | |
| revision | 리비전 | `r12` stays as is |
| checkpoint | 체크포인트 | |
| history | 기록 | the History drawer |
| save / save as | 저장 / 다른 이름으로 저장 | |
| sync | 동기화 | |
| publish | 게시 | |
| share | 공유 | |
| export / import | 내보내기 / 가져오기 | |
| open / close / new | 열기 / 닫기 / 새로 만들기 | |
| undo / redo | 실행 취소 / 다시 실행 | |
| cut / copy / paste / duplicate / delete | 잘라내기 / 복사 / 붙여넣기 / 복제 / 삭제 | |
| Preferences | 환경설정 | the window, Cmd+, |
| Settings | 설정 | the rail button and "Settings ›" in text |
| command palette | 명령 팔레트 | |
| colour palette | 팔레트 | |
| favourites / recent | 즐겨찾기 / 최근 | |
| tips, concepts | 팁, 개념 | |
| diagnostics | 진단 | |
| findings | 검사 결과 | Analyze's list |
| validation | 검증 | the manual's checks |
| logs | 로그 | |
| page / block / callout (manual) | 페이지 / 블록 / 콜아웃 | |
| sample model | 샘플 모델 | |
| Untitled | 제목 없음 | |
| library (LDraw) | 부품 라이브러리 | |
