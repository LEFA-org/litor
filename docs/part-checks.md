# 웹 부품 점검 (part checks)

LEFA의 웹 쪽이 프로젝트의 한 리비전에 대해 부품마다 알아낸 것(살 수 있는지, 물량이 적은지, 대체 부품이
있는지)을 Litor가 읽어 부품 목록 창에 보여 주는 기능의 설계와 **응답 계약**이다. 사용자 설명은
`docs/user/workspaces.md`의 "웹 점검", 통합 계획은 `litor-lefa-integration-plan.md`의 ③이다.

한 줄 요약: **점검은 한 리비전의 것이다. Litor는 버튼을 눌렀을 때만, 동기화한 그 리비전만 묻고, 모델이 그
리비전과 같을 때만 줄에 붙인다. 엔진(`litor_build`)은 아무것도 받아 오지 않고 건네받은 데이터만 맞춘다.**

## 1. 응답 계약

`GET /api/litor/v1/projects/:id/part-checks[?revision=N]` (Bearer 토큰, 다른 Litor 라우트와 같다)

```json
{
  "revision": 12,
  "checked_at": "2026-12-04T03:12:00Z",
  "source": "bricklink",
  "lines": [
    {
      "part": "3001", "color": 4,
      "bl_part": "3001", "bl_color": 5,
      "quantity": 12,
      "status": "ok",
      "note": "",
      "substitute": { "part": "3002", "color": 4 }
    }
  ]
}
```

| 필드 | 뜻 | Litor가 읽는 방식 |
|---|---|---|
| `revision` | 이 점검이 **어느 리비전의 것인지**. Litor는 `?revision=N`으로 물어보고, 답의 `revision`이 N(= 동기화한 리비전)과 같을 때만 줄에 붙인다. | 숫자 또는 숫자 문자열. **없으면 어느 줄에도 붙이지 않는다**("어느 버전의 것인지 알려 주지 않아요"). |
| `checked_at` | 점검한 시각, ISO 8601. | 문자열 그대로. 화면에는 앞 10자(날짜)를 쓰고, 툴팁에는 그대로. 없으면 빈 문자열. |
| `source` | 누가 점검했는지(`bricklink` 등). | 문자열 그대로 화면에 쓴다. 없으면 빈 문자열. |
| `lines[].part` | LDraw 부품 번호(`.dat` 없이). `3001.dat`, 대문자도 받는다. | 줄 맞추기의 첫 열쇠. |
| `lines[].color` | LDraw 색 코드(0~65535). | 첫 열쇠의 나머지 절반. |
| `lines[].bl_part`, `bl_color` | 같은 줄의 BrickLink 부품 번호와 색 번호. | 둘째 열쇠. `bl_color`가 없고 `color`가 있으면 Litor의 색 표로 BrickLink 색을 구한다. |
| `lines[].quantity` | 그 리비전의 개수. | 읽기만 하고 줄 맞추기에 쓰지 않는다. |
| `lines[].status` | `ok` \| `scarce` \| `unavailable` \| `substitute` \| `unknown` | 대소문자 무시. **모르는 값(문자열이 아닌 값 포함)은 `unknown`**이고 오류가 아니다. |
| `lines[].note` | 짧은 설명 한 줄. | 목록의 줄 칸에 그대로 쓴다. 영어 등 LEFA가 쓴 언어 그대로(번역하지 않는다). |
| `lines[].substitute` | 대체 제안 `{part?, color?}`. 빠진 쪽은 "그 줄과 같음". | 둘 다 없으면 없는 것으로 읽는다. |

읽는 규칙(`crates/litor_lefa/src/part_checks.rs`가 시험한다, 같은 원칙이 `types.rs` 머리말에 있다):

- **모르는 필드는 무시하고, 빠진 필드는 기본값**(문자열은 비움, 숫자는 없음, `status`는 `unknown`).
- 숫자 자리에 숫자 문자열이 와도 읽는다. 이상한 값은 "없음"으로 읽고 오류로 만들지 않는다.
- `part`도 `bl_part`도 없는 줄, 객체가 아닌 줄은 건너뛰고 나머지를 읽는다.
- `lines`가 없거나 `null`이면 빈 목록이다.
- 본문이 JSON 객체가 아니면(HTML 등) 읽을 수 없는 답이다(`LefaError::Invalid`). 이것은 "점검 없음"이 아니라
  경고로 보인다.
- 객체를 `part_checks` 키로 한 번 감싸 보내도 읽는다(다른 라우트가 `wanted`, `feedback`으로 감싸듯이).
  계약의 모양은 **감싸지 않은** 것이다.

**404, 405, 501은 모두 "점검 없음"이다.** 아직 배포되지 않은 서버(라우트 없음), 이 프로젝트나 리비전에
점검이 없는 경우 모두 조용히 "LEFA에 v12의 부품 점검이 아직 없어요"로 보이고 오류 띠를 띄우지 않는다.
401은 토큰 문제로, 그 밖의 오류는 한 줄 경고로 보인다.

## 2. 줄 맞추기

`litor_build::part_checks::Index`. 부품 목록의 줄마다:

1. **(LDraw 부품, LDraw 색)** 이 점검의 `(part, color)`와 같으면 그것. 부품 번호는 `.dat`, 폴더, 대소문자를
   떼고 비교한다.
2. 없으면 **(BrickLink 부품, BrickLink 색)**. 줄의 BrickLink 번호는 가격에 쓰는 것과 같은
   `cost::key_of`(= `litor_parts::bricklink`가 **확정한** 번호와 `bricklink_colours` 표)라서, 확정되지
   않은 번호로는 맞추지 않는다. 점검 쪽 열쇠는 `bl_part`+`bl_color`, 또는 `bl_part`+`color`의 BrickLink 색.
3. 같은 열쇠의 점검이 둘이면 **더 나쁜 소식**(`unavailable` > `substitute` > `scarce` > `ok` > `unknown`)을
   남긴다.
4. 못 찾으면 그 줄은 **"점검 안 됨"**이다. 괜찮다는 뜻이 아니다.

## 3. 점검과 모델

| 상태 | 줄에 보이는 것 |
|---|---|
| 모델 = 동기화한 리비전(변경 없음, 또는 서버에 더 새 리비전만 있음), 답의 `revision` = 그 리비전 | 맞춘 줄은 점검, 못 맞춘 줄은 "점검 안 됨" |
| 모델이 그 뒤로 바뀜(저장 안 한 변경 포함) | 모든 줄 "점검 안 됨" + 경고 한 줄 |
| 답의 `revision`이 동기화한 리비전과 다르거나 없음 | 모든 줄 "점검 안 됨" + 경고 한 줄 |
| 404 / 405 / 501 | 열이 없고 "아직 없어요" 한 줄 |

"동기화한 리비전"은 문서 링크의 `base_revision`이다. 버튼은 LEFA에 연결돼 있고, 이 프로젝트가 이 계정의
LEFA에 연결돼 있고, `base_revision`이 있을 때만 켜지며, **창을 열거나 모델을 바꿀 때 자동으로 묻지 않는다.**
답은 이번 실행 동안 메모리에만 두고 디스크에는 쓰지 않는다(가격처럼 7일 캐시를 두지 않은 것은 점검이 한
리비전의 것이라 오래 두면 오히려 틀어지기 때문이다). 문서를 바꾸거나 다른 프로젝트를 열면 그 답은 쓰이지
않는다.

## 4. 구매 목록(Wanted)

BrickLink XML 내보내기(`Kind::BrickLinkXml`)와 LEFA 부품 받기(`create_wanted`)는 만들기 전에, 점검이 모델에
맞을 때 그 목록의 줄 가운데 **`unavailable`이거나 대체 제안이 있는 줄**을 보여 주고 묻는다.

- `unavailable` 줄은 **목록에 그대로 두기 / 빼기**를 고른다(처음 값은 그대로 두기).
- 대체 부품은 "3002 in Red instead"처럼 **말로만** 보인다. 목록의 부품이나 색을 바꾸지 않는다.
- 답은 그 한 번의 내보내기에만 쓰이고(`Web::decided`), 다음 내보내기는 다시 묻는다.
- 엔진은 `litor_build::part_checks::{flags, without}`로 줄을 찾고 빼기만 한다. `to_bricklink_xml`과
  `create_wanted`는 바뀌지 않았고, 앱이 `Bom`/줄 목록을 걸러 넘긴다. 네트워크는 엔진에 없다.

## 5. 파일

| 파일 | 하는 일 |
|---|---|
| `crates/litor_lefa/src/part_checks.rs` | 응답 타입과 읽기, `means_no_checks`. `Client::part_checks`는 `client.rs`. |
| `crates/litor_lefa/tests/part_checks.rs` | 가짜 서버 계약 시험: 정상, 빠진 필드, 모르는 status, 404, 405, 501, 401, 읽을 수 없는 답. |
| `crates/litor_build/src/part_checks.rs` | 순수 데이터 `Checks`, 줄 맞추기 `Index`, `flags`, `without`. |
| `apps/desktop/src/app/part_checks.rs` | 상태(버튼, 답, 모델과의 관계), 묻는 창, 구매 목록 연결. |
| `apps/desktop/src/app/parts_list.rs`, `ui/parts_list.rs` | 열, 헤더 줄, **문제 있는 줄만**, 묻는 창의 그림. |
| `apps/desktop/tests/parts_list_web_ui.rs` | 가짜 LEFA(소켓)로 목록, 버튼, 필터, 구매 목록 시험. |

LEFA 쪽 계약 시험은 이 문서의 JSON을 `contracts/litor/`에 스냅샷으로 두면 `crates/litor_lefa/tests/contract.rs`가
읽는다(스냅샷 이름을 그 시험의 `match`에 가르쳐야 한다. 모르는 이름은 실패하는 것이 그 시험의 규칙이다).
