# 부품 가격과 비용 최적화

체크리스트 12-13(인터랙티브 부품 목록 + 가격 견적)과 09-15(비용 최적화 제안)의 설계. 사용자 설명은 `docs/user/workspaces.md`의 "부품 목록과 가격"과 "어시스턴트"다.

한 줄 요약: **가격은 로컬 BrickLink 모방 서버(`bricklink_turn_api`, 기본 `127.0.0.1:4150`)에서, 사용자가 버튼을 눌렀을 때만, 한 번에 하나씩 받아 오고, 받은 것은 저장한다. 엔진(`litor_build`)은 가격을 받아 오지 않고 건네받기만 한다.**

## 1. 원칙

- **가격은 지어내지 않는다.** 가격이 없는 줄은 "가격 없음"과 이유로 보이고, 가격 없는 후보 부품은 제안하지 않는다. 일부 줄만 더한 합계는 "합계"라고 부르지 않고 "N줄 중 M줄"과 경고를 붙인다.
- **모든 가격에 출처가 붙는다.** "BrickLink, stock average, new" + 통화 + 받은 날짜. 견적이 아니고, 재고는 BrickLink가 알려 주는 것 이상으로 확인하지 않으며, 배송비·수수료는 없다. 이 문장은 부품 목록 아래와 비용 제안 위에 항상 쓴다.
- **상대 서비스를 아낀다.** 프록시 README가 요청을 늘리지 말고 호출 쪽에서 캐시하라고 한다. 그래서 (a) 가격은 **버튼으로만**(목록을 열거나, 제안을 만들거나, 가격이 오래됐다고 자동으로 받지 않는다), (b) **한 번에 한 요청**, (c) **우리 쪽 캐시 7일**(프록시는 30분), (d) 404("그 색으로 팔지 않음")도 저장, (e) 429/503/응답 없음이면 **5분 조용히** 있고 대기 중이던 것은 버린다.
- **보내는 것은 부품 번호와 색 번호뿐.** 모델, 이름, 파일 경로는 어떤 요청에도 들어가지 않는다. 부품 번호는 `litor_parts::bricklink`가 **확정한**(`is_settled`) 것만 쓴다: 인쇄 부품이나 다른 부품의 키워드가 가로챈 번호는 가격을 비우고 이유를 말한다.

## 2. 구조

```text
 Get prices 버튼 ──▶ BrickLink (apps/desktop/src/app/bricklink.rs)
                       ├ 한 줄 큐 + 일꾼 스레드 1개 (색 목록과 가격이 같은 큐, 같은 조용한 시간)
                       ├ bricklink-prices.json / bricklink-colours.json (지원 폴더)
                       └ price_table(통화) ──▶ litor_build::cost::PriceTable
                                                     │
        부품 목록 창 ◀── cost::quote_all / totals ◀──┤
        (app/parts_list.rs, ui/parts_list.rs)         │
                                                     ▼
        어시스턴트 ◀── assistant::savings::find(workspace, catalog, scope, &PriceTable, options)
        (app/assistant.rs)        └▶ Found { proposals, wanted: [(BL 부품, BL 색)], saving, … }
```

| 파일 | 하는 일 |
|---|---|
| `crates/litor_build/src/cost.rs` | `Price`, `Entry`(가격/팔지 않음 + 받은 때), `PriceTable`, `key_of`(BOM 줄 → BrickLink 부품·색 또는 이유), `quote_line`, `totals`(몇 줄이 가격이 있는지), `money`/`date`, 가격이 든 CSV |
| `crates/litor_build/src/assistant/savings.rs` | 비용 최적화. **순수 함수**: 모델 + 가격표 → 제안 + 더 필요한 가격 목록. 네트워크도 `litor_ai`도 모른다 |
| `…/assistant/proposal.rs` | `Topic::Cheaper(Saving)`: 개당 전/후 가격, 통화, 모양/색이 바뀌는지(`Look`), 지켜지는 커넥터, 가격 받은 날 |
| `apps/desktop/src/app/bricklink.rs` | 위의 색 목록 서비스를 일반화한 BrickLink 클라이언트(큐, 캐시, TTL, 조용한 시간, 가격 파싱) |
| `apps/desktop/src/app/parts_list.rs`, `ui/parts_list.rs` | 부품 목록 창: 줄, 검색, 묶기, 정렬, 가격 받기, 합계, CSV |
| `apps/desktop/src/app/assistant.rs`, `ui/assistant.rs` | "더 싼 부품 찾기": 동의 → 가격 받기 → 제안, 카드의 숫자와 라벨 |

## 3. BrickLink 클라이언트

`GET {base}/items/PART/{부품}/price?color_id={색}&guide_type=stock&new_or_used=N&currency_code={통화}` → `{ meta: { code }, data: { avg_price, qty_avg_price, min_price, max_price, unit_quantity, total_quantity } }`, 숫자는 4자리 소수 문자열이다.

- 200 → `Entry::Priced`, 단가는 `avg_price`(lot 평균). `qty_avg_price`와 최저·최고가, lot 수는 줄의 툴팁에만 쓴다. `avg_price`가 0이거나 숫자가 아니면 응답을 못 읽은 것으로 보고 조용히 간다.
- 404 → `Entry::NotSold`(그 색으로 팔지 않거나 그런 부품이 없다). 저장하고 "가격 없음"으로 보인다.
- 429/503/연결 실패/읽을 수 없는 본문 → 조용한 시간 5분. 큐에 남은 것은 버리고 진행 표시는 "답하지 않아서 멈춤"으로 끝난다.
- 캐시 키는 `부품|색|통화`다. 통화를 바꾸면 그 통화로 받은 것만 보인다(환산해서 섞지 않는다). 7일이 넘으면 "오래됨"으로 **그대로 보이고**, **오래된 가격 새로 받기**를 눌러야 다시 묻는다.
- 주소는 환경설정 `parts.bricklink_server`, `LITOR_BRICKLINK_URL`(`off`면 끔)이 이긴다. 테스트의 `tests/support`는 `off`로 두고, 가짜 프록시가 필요한 테스트만 `headless_bricklink_proxy(base)`로 자기 소켓을 쓴다. **어떤 테스트도 진짜 프록시를 부르지 않는다.**

## 4. 비용 최적화(`savings::find`)

1. 범위(전체 또는 선택)의 줄(부품 × 색) 가운데 가격표에 가격이 있는 것을 **줄 합계**로 정렬해 위 10줄(`top_lines`)을 본다.
2. 줄마다 Replace 엔진(`replace::similar`)이 순위를 매긴 대체 후보 중 **커넥터를 하나도 잃지 않고**(`lost() == 0`) 상자가 0.7 이상 겹치고 BrickLink 번호가 확정된 것을 **위 3개**(`parts_per_line`)까지 본다. 같은 색으로 가격표를 찾는다.
   - 가격이 없으면 **제안하지 않고** `Found::wanted`에 (BrickLink 부품, 색)을 적는다. 호출한 쪽이 사용자 동의를 받아 그것만 받아 오고 다시 부른다.
   - `NotSold`면 버린다. 더 싸지 않으면 버린다.
3. 줄마다 가장 싼 후보 하나를 `Change::Replace`(인스턴스마다)로 묶은 제안으로 만들고 `Proposal::validate`를 통과해야 한다(충돌, 커넥터, 조립 순서: 다른 제안과 같은 검사). 적용할 수 있는 항목이 하나도 없으면 버린다.
4. 모양이 달라지면(`fit < 0.98` 또는 다른 분류) `Look::Shape`로 라벨이 붙는다.
5. `Options::colours`가 켜져 있으면 같은 부품을 흔한 색(LDraw 71, 72, 0, 15) 가운데 줄마다 최대 2개로 칠하는 `Change::Recolour` 제안이 **따로** 나온다. `Look::Colour`: 카드에 "겉모습이 바뀌어요"가 붙고 **체크가 꺼진 채** 시작하며, 절약 합계(`Found::saving`)에도 들어가지 않는다.

요청 수의 상한은 `top_lines × (parts_per_line + colours_per_line)`(기본 10 × 3, 색 포함 10 × 5)이고, 앱은 그 수를 **미리 사용자에게 보여 주고** 누를 때만 보낸다.

앱 쪽 흐름(`app/assistant.rs`): `더 싼 부품 찾기` → 일꾼이 지금 있는 가격으로 `find` → 더 필요한 가격이 있으면 **동의 카드**(몇 개, 무엇이 나가는지) → **가격 N개 받기**면 큐로 보내고 배치가 끝나기를 기다린 뒤 다시 `find` → 제안 카드. **있는 것으로 계속**이면 묻지 않는다. 적용은 다른 제안과 똑같이 `Proposal::apply` 한 번 = 실행 취소 한 번이다. (적용 뒤에 다시 읽지 않는다: 이 검색은 말로 한 요청이 아니라 자기 버튼이 있다.)

## 5. 한계

- 가격은 BrickLink가 지금 올려 둔 **새 부품의 평균 호가**다. 실제 살 때의 값, 수량이 맞는지, 한 가게에서 다 살 수 있는지는 모른다. 배송비, 수수료, 세금은 없다.
- 통화 환산은 프록시가 한다(ECB/Frankfurter). BrickLink 안의 환율과 소수점에서 조금 다를 수 있다.
- 부품 번호 매핑은 확정된 것만 쓰므로 인쇄 부품과 스티커는 가격이 비는 것이 정상이다.
- 한 부품에 몇 초가 걸리고(실측 1.4~4.8초) 익명 할당량이 있어서 큰 모델은 몇 번에 나눠 받아야 할 수 있다. 줄을 골라서 받거나, 받다가 취소하고 나중에 이어 받는 방식이 그래서 있다.
- 비용 최적화는 "가장 비싼 10줄"만 본다. 싼 부품을 수천 개 쓰는 줄은 줄 합계가 크면 들어가지만, 개당 가격이 싸고 개수도 적은 줄은 보지 않는다.
- 가격 평균이 요동치면(lot이 적은 부품) 절약이 작아 보여도 의미가 없을 수 있다. 카드의 툴팁에서 최저·최고가를 볼 수 있다.

## 6. 테스트

- `crates/litor_build/src/cost.rs`: 줄 → BrickLink 키, 합계와 "몇 줄이 가격이 있는지", 날짜, 통화 표기, 가격이 든 CSV.
- `crates/litor_build/tests/savings_real.rs`: 가격을 건네받는 순수 함수. 가격이 없는 후보는 제안하지 않고 `wanted`에 올라오는지, 가격이 있으면 절약·퍼센트·합계가 맞는지, 비싼 후보는 제안하지 않는지, 색 제안이 따로이고 기본이 꺼져 있는지, 적용 한 번 = 실행 취소 한 번.
- `apps/desktop/src/app/bricklink.rs`: 가격 파싱(200/404/429/503/깨진 본문), 캐시와 7일, 한 번만 묻기, 조용한 시간과 큐 비우기, 취소.
- `apps/desktop/tests/parts_list_ui.rs`, `tests/cost_ui.rs`: 앱 전체와 `TcpListener` 가짜 프록시. 버튼 전에는 아무것도 묻지 않는지, 요청 줄에 부품·색 번호만 있는지, 부분 합계 표시, 동의 → 가격 받기 → 제안 → 적용 → 실행 취소.
