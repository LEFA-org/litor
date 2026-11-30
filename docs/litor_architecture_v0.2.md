# Litor — Product & Technical Architecture

**Version:** 0.2 (v0.1 개정)
**Status:** Draft
**Related Platform:** LEFA
**변경 요약:** 법무/IP 전략 신설 · Part 데이터 파이프라인 신설 · MVP 순서 재배열(PHOTO-first) · 의존성 레이어 수정 · 코드네임 중립화 · 성능 목표 상향 · Joint Load 우선순위 상향

---

## 0. v0.1 대비 주요 변경

| # | 변경 | 이유 |
|---|---|---|
| 1 | **§1 Legal & IP Strategy 신설** | v0.1에 법무 항목이 전무. `.io` 역공학과 LEGO 상표 사용은 Alpha 0 착수 전 결론이 필요한 선행 조건 |
| 2 | **§7 Part Data Pipeline 신설** | Connector/Weight/Joint 메타데이터를 Moat로 선언했으나 확보 경로가 없었음. 프로젝트 최대 일정 리스크 |
| 3 | **MVP 순서 변경: Viewer → PHOTO → ANALYZE → POSE → BUILD** | 기존 순서는 가장 어려운 Connection Engine을 통과해야 첫 차별점이 등장. PHOTO는 Connector 데이터 의존이 없어 리스크를 우회한 채 출시 가능 |
| 4 | **코드네임 LEGON/LEGIN/LEGIT → litor_render/litor_rig/litor_photo** | 세 이름 모두 "LEGO+접미사"로 읽혀 상표 리스크. 크레이트명은 한번 박히면 되돌리기 어려움 |
| 5 | **의존성 다이어그램 수정** | v0.1 §56에서 렌더러가 Connection/Physics에 의존하는 모순. §55·§74와도 불일치 |
| 6 | **성능 목표 5k → 50k 파트로 상향** | 드로우콜은 파트 수가 아니라 고유 (part, color) 쌍 수에 비례. 기존 목표로는 "빠름"을 차별점으로 주장 불가 |
| 7 | **Joint Load를 후속 → 초기로** | Problem 4가 "무기를 들면 팔이 처지는가"를 첫 문제로 꼽는데 해당 기능이 후속에 배치되어 있었음 |
| 8 | **Stability % 표기 폐기** | 단위 없는 백분율은 방어 불가. mm 마진 + 3단계 정성 등급으로 변경 |
| 9 | **투명/특수 머티리얼, 유연 파트, 배포/서명/테스트 항목 추가** | 실제 `.io` 파일과 상용 배포에 필수인데 누락 |

v0.1의 제품 비전(§1 BUILD→POSE→ANALYZE→PHOTO 단일 그래프 공유)과 차별화 논리는 **변경 없이 유지**한다. 개정 범위는 실행 전제와 순서다.

---

# PART I — 전제 조건

## 1. Legal & IP Strategy

**이 섹션의 결론 없이는 Alpha 0 코드를 작성하지 않는다.**

### 1.1 상표

LEGO 그룹의 Fair Play 정책은 제3자가 LEGO를 제품명·도메인·마케팅 헤드라인에서 명사로 사용하는 것을 금지한다. 적용 규칙:

| 항목 | 금지 | 허용 |
|---|---|---|
| 제품명 | `LEGO Editor`, `LegoCAD` | `Litor` |
| 코드네임 | `LEGON`, `LEGIN`, `LEGIT` | `litor_render`, `litor_rig`, `litor_photo` |
| 마케팅 문장 | "LEGO 전용 앱" | "brick model" / "brick creator app" |
| 상표 표기 | 무표기 | "LEGO® is a trademark of the LEGO Group, which does not sponsor, authorize or endorse this software." |

제품 문장을 다음으로 교체한다.

```text
Build, pose, analyze and shoot brick creations in one place.
```

내부 문서에서는 LEGO 표현을 유지해도 무방하나, **레포지토리·바이너리·UI·웹사이트에 나가는 모든 문자열은 위 규칙을 따른다.**

### 1.2 `.io` 포맷

BrickLink는 2019년부터 LEGO 그룹 소유이며, Studio와 `.io`는 상표권자 본인의 자산이다. 즉 `.io` import는 "경쟁사 포맷 호환"이 아니라 **상표권자 독점 포맷에 대한 접근**이다. v0.1 §58이 이를 초기 Adoption의 기둥으로 세워둔 만큼, 실패 시 Alpha 0이 무너진다.

리스크 등급별 대응:

| 경로 | 리스크 | 판단 |
|---|---|---|
| LDraw `.ldr` / `.mpd` import | 낮음 | **1순위.** 공개 표준, Studio가 `.ldr` export 지원 |
| 사용자가 Studio에서 export한 `.ldr`을 Litor로 가져오기 | 낮음 | **기본 워크플로우로 채택** |
| `.io` 직접 파싱 | 높음 | 법률 검토 전까지 **보류** |
| `.io` export | 매우 높음 | **범위 제외** |

→ **v0.1 §58 "Open .io"를 "Open .ldr / .mpd (Studio가 export 지원)"로 교체한다.** 사용자에게는 Studio에서 File → Export → LDraw 한 단계가 추가될 뿐이고, 법적 노출은 크게 줄어든다. `.io` 직접 지원은 법률 자문 결과가 나온 뒤 재검토한다.

### 1.3 파트 지오메트리 라이선스

| 자산 | 라이선스 | 조건 |
|---|---|---|
| LDraw Parts Library | CCAL 2.0 (CC-BY 계열) | 저작자 표기 필수. 상업 배포 가능 |
| LDraw 공식 파트 | 동일 | About 화면 및 배포 패키지에 라이선스 전문 동봉 |
| BrickLink 파트 무게/카탈로그 | 독자 ToS | **재배포 라이선스 별도 확인 필요** (§7.3) |

### 1.4 Action Items

- [ ] IP 전문 변호사 검토 — `.io` 처리, 상표 표기, LDraw 재배포 (Alpha 0 착수 전)
- [ ] 제품명 `Litor` 상표 출원 가능성 조사
- [ ] 파트 무게 데이터 출처의 재배포 조건 확인
- [ ] About / 라이선스 고지 화면 사양 확정

---

## 2. Product Definition

Litor는 브릭 창작자가 모델을 불러오고 편집하고, 포즈를 잡고, 물리적 안정성을 확인하고, 사진처럼 연출·렌더링하는 네이티브 데스크톱 애플리케이션이다.

Litor는 브릭 CAD 클론이 아니다. 핵심은 다음 네 단계를 **하나의 Model Graph 안에서** 연결하는 것이다.

```text
BUILD → POSE → ANALYZE → PHOTO → PUBLISH
```

사용자가 모델을 수정하면 그 변경이 리깅·무게중심·안정성·렌더링까지 즉시 전파된다.

```text
Build and shoot in Litor. Present on LEFA.
```

### 2.1 Litor ↔ LEFA

| | Litor | LEFA |
|---|---|---|
| 성격 | Editor / Creator App | Portfolio / Community Platform |
| 형태 | Native Desktop (Rust) | Web App |
| 역할 | Create · Edit · Analyze · Render | Publish · Gallery · Feedback |
| 수익 | **주요 Monetization Layer** | 유입 / 리텐션 |

---

## 3. Problems

| # | 문제 | Litor의 대응 | 해당 영역 |
|---|---|---|---|
| 1 | 브릭 모델은 수천~수만 개의 반복 파트로 구성되어 일반 3D 에디터 구조에서 드로우콜·메모리·로딩이 폭증한다 | 반복 구조 기반 Instancing Runtime | `litor_render` |
| 2 | 대형 모델은 열고 조작하는 것 자체가 무겁다 | Editor 성능을 제품 기능으로 취급 | `litor_render` |
| 3 | 브릭 메카는 Bone/Skinning이 아니라 rigid part group이 관절 중심으로 움직인다 | 브릭 전용 Joint Graph | `litor_rig` |
| 4 | **디지털 포즈가 실제로 가능한지 알 수 없다** — 무기를 들면 팔이 처지는가, 백팩 때문에 넘어지는가 | Weight · CoM · **Joint Torque** · Stability | `litor_physics` |
| 5 | 좋은 결과 이미지를 얻으려면 Blender 수준의 렌더링 지식이 필요하다 | 브릭 전용 Virtual Photography Studio | `litor_photo` |

> **우선순위 변경:** v0.1은 Problem 4에 대해 Support Polygon(전도 안정성)을 초기, Joint Load를 후속으로 두었다. 그러나 실제 메카 MOC의 지배적 실패 모드는 **전도가 아니라 어깨·고관절의 처짐(클러치 파워 한계)** 이다. Problem 4의 첫 문장과도 일치하므로 **Joint Torque를 ANALYZE 초기 범위로 올린다.**

---

# PART II — 데이터

## 7. Part Data Pipeline `신설`

v0.1 §73은 Connector Metadata / Collision Data / Weight DB / Joint Metadata를 장기 Moat로 선언했으나, **확보 경로를 기술하지 않았다.** 동시에 Snap·Collision·Weight·CoM·Joint Load — 제품 기능의 절반 이상이 이 데이터에 의존한다. 본 섹션은 그 공백을 메운다.

### 7.1 현황

| 데이터 | 출처 | 상태 |
|---|---|---|
| Geometry | LDraw Parts Library | ✅ 확보 가능 (CCAL 2.0) |
| Category / Name | LDraw 헤더 | ✅ 확보 가능 |
| **Connector 메타데이터** | 없음 | ❌ **직접 구축 필요** |
| **Collision Hull** | 없음 | ⚠️ Geometry에서 생성 가능, 파트별 튜닝 필요 |
| **Weight** | BrickLink / Rebrickable | ⚠️ **재배포 라이선스 확인 필요** (§1.3) |
| **Joint 메타데이터** | 없음 | ❌ **직접 구축 필요** |

LDraw 파트는 2만 개를 넘는다. 전수 수작업은 수년짜리이며, 순수 자동 추출은 정확도를 담보하기 어렵다.

### 7.2 3단 전략

```text
① 자동 추출 (Geometric Inference)
     ↓  커버리지 넓음 / 정확도 중간
② 상위 N개 수작업 검증 (Curated Core Set)
     ↓  커버리지 좁음 / 정확도 높음
③ 커뮤니티 기여 (Contribution Loop)
     ↓  시간에 따라 누적
```

**① 자동 추출** — LDraw 파트는 표준 primitive(`stud.dat`, `stud2.dat`, `peghole.dat`, `axlehole.dat` 등)를 서브파일로 참조한다. 이 참조를 파싱하면 커넥터 위치·축·종류를 **기하학적 추론 없이 선언적으로** 얻을 수 있다. 이것이 파이프라인의 핵심 지렛대다.

```text
3001.dat
  └ 1 16 -10 -4 -10 ... stud.dat     → Stud @ (-10, -4, -10), axis +Y
  └ 1 16  10 -4 -10 ... stud.dat     → Stud @ ( 10, -4, -10), axis +Y
  └ ...
```

**② Curated Core Set** — 실사용 파트 분포는 극단적인 롱테일이다. **상위 500개 파트가 실제 모델 사용량의 80% 이상을 커버**한다는 가정 하에, 이 집합만 수작업 검증한다. 자동 추출 결과를 리뷰·수정하는 방식이므로 처음부터 그리는 것보다 훨씬 빠르다.

**③ Contribution Loop** — Litor 안에서 사용자가 커넥터를 수정하면 익명 제안으로 수집. 검증 후 카탈로그에 반영. LEFA 커뮤니티가 이 루프의 유통 채널이 된다.

### 7.3 무게 데이터

라이선스가 불확실한 소스에 의존하지 않는 대안:

1. **밀도 기반 추정** — ABS 밀도 1.04 g/cm³ × 지오메트리 부피. 중공 구조 보정 필요하나 ±15% 수준으로 수렴 가능
2. **실측 캘리브레이션** — 대표 파트 수십 개 실측 후 카테고리별 보정 계수 도출
3. **라이선스 확보** — Rebrickable 등과 협의

→ **1+2 조합을 기본으로 채택**하고 UI에 `Estimated`로 표기한다. 라이선스 확보 시 교체한다.

### 7.4 Alpha 0 검증 항목 `중요`

v0.1의 Alpha 0 검증 항목(Load Time / FPS / Memory / Draw Calls)에 **다음을 추가한다.**

```text
□ 자동 Connector 추출 정확도 (상위 500 파트 기준 목표 ≥ 90%)
□ 밀도 기반 무게 추정 오차 (실측 대비 목표 ≤ ±15%)
```

**이 두 항목이 실패하면 BUILD(Snap/Collision)와 ANALYZE가 함께 무너진다.** 그러므로 Alpha 0에서 반드시 선검증한다. 실패 시 PHOTO-first 전략(§12)이 대안 경로가 된다.

### 7.5 측정 결과 `2026-09-12`

LDraw 공식 라이브러리(complete.zip, 파트 24,737 / 프리미티브 1,784 / 컬러 322)에 `litor_ldraw`를 물려 전수 측정했다.

| 항목 | 결과 | 판정 |
|---|---|---|
| 파싱 성공률 | **20,834 / 20,834** (리다이렉트·폐기 제외 후 카탈로그 파트 전체) | ✅ |
| 감김(winding) 정합성 | 4,899만 삼각형 중 **뒤집힌 면 0개** | ✅ |
| **스터드 추출 정확도** | **75 / 75 (100%)** | ✅ **목표 ≥90% PASS** |
| 처리 비용 | 파트당 **2.1 ms** (단일 스레드, 프리미티브 캐시 적용) | ✅ |

정답셋은 라이브러리 자체의 설명 줄에서 자동 유도했다 — 설명이 정확히 `Brick W x D` / `Plate W x D` / `Brick W x D x H`인 파트는 상단 스터드가 `W×D`개, `Tile W x D`는 0개여야 한다. `with ...` 절이 붙은 파트는 확신할 수 없으므로 채점에서 제외했다. **75개는 표본이 작다** — 추정치가 아니라 확실한 것만 센 결과이며, 커버리지를 넓히려면 수작업 라벨링이 필요하다(§7.2 ②).

추출 총계: 스터드 174,903 · 튜브 37,486 · 핀 홀 22,709 · 축 홀 4,779 · 핀 378 · 축 26. 카탈로그 파트의 **54.3%가 커넥터를 하나 이상** 가진다.

**결론: §7.2 ①(자동 추출)이 예상보다 강하다.** LDraw 파트가 커넥터를 명명된 프리미티브(`stud.dat`, `peghole.dat` …)로 조립하기 때문에, 기하학적 추론 없이 참조 트리를 훑는 것만으로 얻어진다. 다만 ②(수작업 검증)를 없앨 수는 없다 — 정답셋 75개가 커버하는 범위가 좁고, 슬로프·힌지처럼 커넥터 축이 비직교인 파트는 아직 검증되지 않았다.

**부수 소득: 파이프라인이 큐레이션 데이터의 오류를 두 건 잡았다.** 손으로 친 카탈로그의 `6637`("Tile 2 × 4")은 실제로는 광섬유 부품으로 가는 `~Moved to` 리다이렉트였고, `3023`("Plate 1 × 2")도 `3023b`로 가는 리다이렉트였다. 라이브러리에는 이런 리다이렉트가 **1,160개** 있다. BrickLink와 LDraw의 파트 번호 체계가 갈라지는 지점이라 §1.2의 Studio 호환 전략에도 영향이 있다.

### 7.6 무게 추정 측정 `2026-09-12`

메시가 감싸는 부피(부호 있는 사면체 합) × ABS 밀도 1.04로 §7.3 ①을 구현하고, 실측 기준 16종과 대조했다.

| 보정 방식 | ±15% 이내 | 최대 오차 |
|---|---|---|
| 보정 없음 | 10 / 16 | 32% |
| 단일 계수 (0.905) | 10 / 16 | 28.5% |
| **카테고리별 계수** (Brick 0.891 / Plate 0.818 / Tile 1.223) | **15 / 16** | 16.6% |

원시 오차가 카테고리 안에서는 좁게 뭉치고(브릭 +13±3%, 플레이트 +30±2%) 카테고리 사이에서는 크게 갈리는데, 이는 무작위 잡음이 아니라 계통 오차의 신호다. 그래서 카테고리별 계수 하나씩으로 대부분이 회수된다.

**다만 이 수치를 검증으로 보면 안 된다. 두 가지 이유가 있다.**

1. **LDraw 파트 메시는 대부분 수밀(watertight)이 아니다** — 16종 중 2종만 닫혀 있다. 닫히지 않은 표면의 부피는 원리적으로 정의되지 않으며, 지금 값이 그럴듯한 것은 개방 경계가 카테고리 안에서 일관되기 때문이다.
2. **기준 무게 자체가 손으로 입력한 값이다.** 오차가 기준 데이터의 불확실성보다 작아서, 실제로 무엇을 측정하고 있는지 말할 수 없다.

→ **§7.3 ②(실측 캘리브레이션)는 여전히 필요하다.** 저울과 실물 파트 수십 개가 있어야 이 계수가 의미를 갖는다. 그때까지 모든 추정 무게는 `Estimated` 등급으로 표시한다.

### 7.7 카탈로그 구축 `2026-09-12`

파트 카탈로그가 라이브러리 전체(20,834종)로 확장되었다. 핵심은 **지연 로딩**이다.

| | 비용 |
|---|---|
| 전체 나열 (설명 줄만 읽기) | **0.3~1초**, 시작 시 1회 |
| 전체 지오메트리 로드 | 45초 · 4,899만 삼각형 |
| **실제 동작** | 쓰이는 파트만 해석 — 18파트 데모는 **20,834개 중 2개**만 로드 |

치수(`GridSize`) 결정 방식:

- **이름에서 읽기 (우선)** — `Brick 2 x 4`, `Tile 1 x 2`, `Brick 1 x 2 x 3`. 접미사(`with Handle` 등)는 무시한다. 등급 `Curated`.
  - 축 순서 주의: `Brick 2 x 4`는 X로 4스터드, Z로 2스터드다. 즉 **첫 숫자가 depth**. 라이브러리 실측과 대조해서 잡아냈다.
- **경계 상자에서 측정 (차선)** — 슬로프·테크닉처럼 이름이 치수를 말하지 않는 경우. 스터드 높이(4 LDU)는 빼야 한다 — 스터드는 위 셀에 속하기 때문이다. 등급 `Inferred`.

**이것이 격자 모델의 한계가 드러나는 지점이다.** 경계 상자 기반 치수는 충돌에 대해 보수적(실제보다 큼)이고, 비직교 커넥터를 가진 파트는 스냅이 근사적이다. §19의 실수 트랜스폼 + 커넥터 매칭으로 가기 전까지는 이 근사가 유지된다.

### 7.8 엣지 렌더링 `2026-09-12`

LDraw 라인 타입 2(하드 엣지)를 살려 인스턴싱 라인 패스로 그린다. 실제 파트는 유격 없이 격자에 딱 맞으므로, 외곽선이 없으면 인접한 두 브릭이 하나의 덩어리로 보인다 — 에디터에서는 치명적이다.

구현 메모: WebGPU는 라인 토폴로지에 `DepthBiasState`를 금지한다. 클립 공간에서 상수 오프셋을 주는 방식도 실패했다 — 원근 깊이가 극도로 비선형이라 가까이서는 1 LDU 미만이지만 멀리서는 수십 LDU가 되어, 먼 엣지가 가까운 표면을 뚫고 나온다. **월드 공간에서 시점 방향으로 0.35 LDU 밀어내는 방식**이 거리와 무관하게 균일하며 이것이 정답이었다. 근평면도 1 → 4 LDU로 올렸다(카메라 최소 거리 40).


### 7.9 성능 측정 `2026-09-12` — **A0 게이트 미통과**

§17의 파트 수 목표를 1920×1080, 실제 LDraw 지오메트리로 측정했다. (GPU: Radeon Pro 5300M. 프레임 완료를 강제하려면 readback이 필요한데 8MB 복사 비용이 2,000파트 렌더보다 크므로, 빈 씬 바닥값 8.4ms를 빼고 계산했다.)

| 파트 수 | 삼각형 | **드로우콜** | 순수 렌더 | FPS | 목표 | 판정 |
|---|---|---|---|---|---|---|
| 2,000 | 105만 | **7** | 4.8 ms | 207 | 120 | ✅ |
| 10,000 | 526만 | **7** | 10.2 ms | 98 | 60 | ✅ |
| 50,000 | 2,630만 | **7** | 57.1 ms | **18** | 30 | ❌ |

**§11.1의 주장은 완전히 검증되었다 — 5만 파트가 드로우콜 7개다.** 파트 수가 25배 늘어도 드로우콜은 변하지 않는다. 병목은 드로우콜이 아니라 **삼각형 처리량**으로 옮겨갔다 (2,630만 삼각형 / 57ms ≈ 4.6억 tri/s, 이 GPU의 실질 한계).

→ **따라서 LOD(§11.3)는 선택 사항이 아니라 게이트가 강제하는 작업이다.** 필요한 개선폭은 약 1.9배인데, 삼각형의 대부분이 스터드에 있다 — 2×4 브릭 700 삼각형 중 본체 박스는 12개뿐이다. §11.3의 LOD2(저폴리 스터드) / LOD3(스터드 제거)만으로도 충분히 넘길 수 있다.

### 7.10 A0 게이트 종합

| 항목 | 상태 |
|---|---|
| LDraw 파서 · wgpu 인스턴싱 뷰어 | ✅ |
| Connector 자동 추출 정확도 ≥90% | ✅ **100%** (§7.5) |
| 무게 추정 오차 ≤±15% | ⚠️ 카테고리별 보정으로 15/16. **단 검증 불가** — 메시 비수밀 + 기준값 미실측 (§7.6) |
| 성능 목표 (§17) | ✅ **LOD 적용 후 통과** (§7.11) |
| egui 한글 IME | ✅ **조합 로직 통과** (§7.13) · OS↔winit 계층만 실기 확인 필요 |

**A0는 사실상 닫혔다.** 남은 것은 실기 확인 두 가지뿐이다 — IME의 OS 계층, 그리고 무게 실측.

### 7.13 한글 IME 검증 `2026-09-13`

키스트로크가 검색창의 글자가 되기까지는 세 계층을 지난다.

| 계층 | 내용 | 검증 |
|---|---|---|
| 1 | macOS가 키를 한글로 조합해 preedit/commit 이벤트를 발생 | 실기 필요 |
| 2 | `winit`이 `WindowEvent::Ime`로 노출 → `egui-winit`이 `egui::Event::Ime`로 변환 | **소스 확인** |
| 3 | `egui`의 `TextEdit`가 그 이벤트로 문자열을 조립 | ✅ **테스트 7개** |

**위험은 실질적으로 3계층에 있었다.** 매 프레임 자신을 다시 만드는 immediate-mode 텍스트 위젯이 조합 상태를 유지해야 하기 때문이다. 그리고 3계층은 검증 가능하다 — 실제 한국어 IME가 내보내는 이벤트 시퀀스를 그대로 주입하고 결과를 보면 된다. `egui_kittest` 하네스로 `apps/desktop/tests/ime.rs`에 구현했다.

검증한 것:

- 자모 조합 (`ㅎ` → `하` → `한`)
- 다음 음절 시작 시 앞 음절 commit (`한글`)
- 조합 취소 시 아무것도 남지 않음
- 한글 + ASCII 혼용 (`브릭 2x4`)
- 음절이 3바이트 1문자로 세어짐
- 백스페이스가 음절을 쪼개지 않음

**테스트가 공허하지 않다는 증명도 넣었다.** 한국어 IME는 키를 누를 때마다 **음절 전체를 다시 보낸다**(`ㅎ`, 그다음 `하`, 그다음 `한`). preedit를 교체하지 않고 이어붙이는 위젯은 `ㅎ하한`이 되지만, 최종 commit만 보는 테스트는 그래도 통과한다. 그래서 조합 **중간 상태**를 단언한다 — 차이가 드러나는 지점이 거기다.

2계층은 소스로 확인했다. `egui-winit`은 `set_ime_allowed`를 호출하고 `Ime::Preedit`/`Commit`을 번역하며, 심지어 Windows 기본 한국어 IME의 커서 위치 버그에 대한 우회 코드까지 들고 있다 — 상류에서 이 경로를 실제로 관리하고 있다는 뜻이다.

**남은 1계층은 실기 확인이 맞다.** 헤드리스에서는 macOS 입력 소스를 띄울 수 없고, `egui_winit::State`는 실제 윈도우 핸들을 요구한다. 다만 이건 "egui가 한글을 처리하는가"가 아니라 "이 머신에서 OS 이벤트가 창까지 오는가"이며, 위험도가 훨씬 낮다.

### 7.11 LOD 구현과 성능 재측정 `2026-09-13`

§11.3의 LOD를 구현했다. 핵심 통찰은 **어떤 삼각형이 스터드에서 왔는지 이미 안다**는 것이다 — §7.2의 커넥터 분류가 `stud.dat` / `stud4.dat` 안으로 들어가는 순간을 잡아내므로, 해석 중에 삼각형에 `Body` / `Stud` / `Interior` 라벨을 공짜로 붙일 수 있다. 기하학적 분석도, 추측도 필요 없다.

**메모리 비용 0.** 삼각형을 `Body → Stud → Interior` 순으로 정렬해두면 LOD는 **같은 인덱스 버퍼의 접두부를 짧게 그리는 것**이 된다. 두 번째 메시도, 추가 업로드도 없다.

| LOD | 내용 | 2×4 브릭 |
|---|---|---|
| 0 | 전체 | 100% |
| 1 | 밑면 튜브 제거 (어차피 안 보임) | — |
| 2 | 스터드까지 제거 | **< 25%** |

전환은 화면상 스터드 지름(12 LDU)의 픽셀 크기로 결정하며, 밴드를 겹쳐서(7/9 px, 2.5/3.5 px) 줌을 미세 조정할 때 모델 전체가 튀지 않게 했다.

**재측정** (1920×1080, 에디터가 GPU를 함께 쓰는 상태라 보수적인 값):

| 파트 수 | LOD 전 삼각형 | LOD 후 | 순수 렌더 | FPS | 목표 | |
|---|---|---|---|---|---|---|
| 2,000 | 105만 | 60만 | 3.9 ms | 259 | 120 | ✅ |
| 10,000 | 526만 | 46만 | 3.1 ms | 320 | 60 | ✅ |
| 50,000 | 2,630만 | **230만** | 18.0 ms | **56** | 30 | ✅ |

50,000파트가 **18 → 56 FPS**. 삼각형이 11.4배 줄었다. 드로우콜은 여전히 7개다.

**측정 방법에 관한 메모.** 처음 측정은 틀렸다. 프레임마다 8MB를 CPU로 읽어와 GPU 완료를 강제했는데, 그 복사 비용이 2,000파트를 그리는 것보다 컸다. 지금은 배치(8프레임)당 readback 1회로 분할 상환하고, 중앙값 대신 **최솟값**을 쓴다 — GPU를 공유하는 다른 프로세스는 프레임을 느리게만 만들 수 있으므로 최솟값이 견고한 추정치다. 중앙값을 쓰던 동안에는 4배 개선이 0으로 찍히기도 했다.

**실제 모델로 다시 잰 것은 [`docs/perf.md`](perf.md)에 있다** `2026-11-29` — 샘플(Voltron 2,317파트)과 그것을 반복한 1만·5만 파트의 열기·첫 프레임·프레임 지연·메모리, 피킹 BVH, 연결/충돌의 증분 계산. 실제 파트는 스터드가 삼각형의 대부분이 아니어서, 5만 파트는 22 FPS로 **30 FPS 목표에 못 미친다**.

### 7.12 파트 썸네일 · 검색 랭킹 `2026-09-13`

브라우저의 각 행에 파트 렌더 이미지를 붙였다. 파트마다 128×128 텍스처에 한 번 그려 egui에 넘긴다 — 아틀라스가 아니라 파트당 텍스처인 이유는, egui가 우리 패스가 끝난 **뒤에** 샘플링하기 때문이다.

생성은 속도 제한한다. 2만 개를 스크롤하면 그릴 수 있는 속도보다 빠르게 지나가므로, **화면에 실제로 보이는 행만** 큐에 넣고 프레임당 4개씩 그린다. 목록은 반응성을 유지하고 썸네일은 뒤따라 채워진다. 캐시 상한은 512개(각 64KB).

**검색 랭킹도 필요했다.** 단순 부분 문자열 검색으로 "brick"을 찾으면 실제 브릭이 하나도 나오기 전에 한 파트의 스티커 변종 수천 개가 먼저 나온다 — 파트 번호가 붙어 있어 같이 정렬되기 때문이다. 정확 일치 → 접두 일치 → 짧은 설명 순으로 정렬하니 "Brick 2 x 4"가 "Slope Brick Curved 2 x 1 with ... Sticker" 위로 올라온다. `Catalog::search`에 있으며, 브라우저와 컨택트 시트 도구가 같은 코드를 쓴다.

---

## A1 — PHOTO `진행 중`

### A1.1 구현 범위 `2026-09-13`

로드맵상 **첫 출시 가능 단계**(§25.2)다. §22의 PHOTO 워크스페이스를 `litor_photo` 크레이트 + 렌더러 확장 + 앱 탭으로 구현했다.

**`litor_photo`는 GPU를 모른다.** 카메라·조명·배경·구도를 순수 데이터로 기술하고 `Scene::render_params()`로 렌더 파라미터를 생산한다. §15의 "litor_photo는 렌더 파라미터를 생산할 뿐 GPU를 직접 다루지 않는다"를 그대로 지킨 것이고, 덕분에 사진의 정의 전체가 테스트·직렬화·undo 가능하다.

| 영역 | 구현 |
|---|---|
| 렌즈 | 24 / 35 / 50 / 85mm + 임의 초점거리. 35mm 환산으로 FOV 산출 |
| 카메라 프리셋 | Front · Side · Top · Isometric · Hero · Detail |
| 구도 | 1:1 · 4:5 · 16:9 · 9:16 · 3:2, 삼분할·중앙·세이프에어리어 가이드 |
| 조명 | Key / Fill / Rim 3점 + 반구 앰비언트, 켈빈 색온도 |
| 조명 프리셋 | 6종 (§22 그대로) |
| 배경 | 무한 화이트/블랙 · 그라디언트 · 단색 · 투명 |
| 노출 | EV 스톱 단위 |
| Export | PNG, 1080p / 1440p / 4K, 투명 알파 |

### A1.2 그림자 `2026-09-13`

**사진처럼 보이게 만드는 단일 최대 요인이었다.** 그림자가 없으면 모델이 배경 위에 떠 보인다.

키 라이트 시점의 2048² 뎁스 맵 + 3×3 PCF. 구현 메모:

- **키만 캐스팅한다.** 필 라이트가 자기 그림자를 던지면 키와 싸우는데, 사진가가 필을 두는 이유가 바로 그걸 피하기 위해서다.
- **바이어스는 경사 비례.** 광원에 평행한 면은 정면을 향한 면보다 훨씬 큰 오프셋이 필요하고, 전자에 맞춘 상수 바이어스는 후자의 그림자를 분리시킨다.
- **섀도우 맵은 피사체가 아니라 피사체의 발자국(Y=0)에 맞춘다.** 그림자가 떨어지는 곳이 거기다.
- **박스는 피사체가 아니라 그림자를 담아야 한다.** 낮은 키는 긴 그림자를 던지고, 맵 밖은 "그림자 없음"으로 읽혀 스윕을 가로지르는 하드 엣지로 나타난다. 처음 구현에서 실제로 그렇게 됐다.
- 섀도우 파이프라인은 **자체 바인드 그룹 레이아웃**이 필요하다. 쓰고 있는 텍스처를 동시에 샘플링하면 배타적 사용 충돌이다.

### A1.3 무한 스윕 `2026-09-13`

제품 사진은 바닥에서 벽으로 이음매 없이 휘어지는 종이 앞에서 찍는다. 궤도 카메라에서 가장 충실한 저비용 구현은 **조명을 받는 바닥면이 거리에 따라 하늘 그라디언트로 녹아드는 것**이다 — 수평선이 프레임을 가로지르지 않고 용해되므로 어느 각도에서도 성립한다.

톤 매핑(ACES)도 같이 넣었다. 형태를 드러낼 만큼 밝은 키 라이트는 톤 매핑 없이는 모든 하이라이트를 흰색으로 뭉개는데, 그게 렌더와 사진의 차이다.

### A1.4 프레이밍 `2026-09-13`

카메라 거리를 **추정이 아니라 해**로 구한다. 바운딩 박스 8개 꼭짓점을 카메라 기저에 투영하고, 전부가 프레임 안에 들어오는 최소 거리를 택한다.

높이만 맞추는 명백한 지름길은 **위에서 내려다본 높은 피사체의 아래쪽 앞 모서리를 자른다** — 그 모서리가 중심보다 카메라에 가깝기 때문이다. 실제로 그렇게 잘렸고, 데모 타워의 밑단이 프레임 밖으로 나갔다.

### A1.5 남은 것

- **앰비언트 오클루전** — 접촉 부위 어두워짐이 없어 파트 사이 결합이 덜 읽힌다
- **피사계 심도** — §22의 DoF/Focus Point 미구현
- **HDRI 환경광** — 반구 앰비언트로 대체 중
- **WebP export**, 8K
- **저장 다이얼로그** — 현재 `litor-scratch/`에 고정 경로로 기록 (§10.3의 `rfd` 항목)

---

## 8. Part Data Model

```text
Part
├ Geometry         메시 + LOD
├ Collision        AABB → Convex Hull
├ Connectors       Stud / Tube / Pin / Axle / Bar / Clip / Ball / Hinge / Turntable
├ Weight           g (Estimated 또는 Measured)
├ Category
├ Colors           지원 컬러 목록
└ Metadata         출처, 검증 등급(auto / curated / community)
```

`검증 등급`은 v0.1에 없던 필드다. 자동 추출 결과와 검증된 데이터를 구분해야 UI에서 신뢰도를 표현하고 §7.2 ③의 기여 루프를 운영할 수 있다.

---

## 9. Internal Model Graph

```text
Litor Model
├── PartInstance ─ part_id · color · transform · parent · connectors
├── SubModel     ─ Definition + Instance (재사용 가능)
├── Connection   ─ ConnectorRef ↔ ConnectorRef · kind
└── Step
```

### 9.1 Source of Truth `신설`

v0.1은 Model Graph(§9), Command 기반 Undo(§16), ECS(§54)를 각각 기술했으나 **무엇이 단일 진실 공급원인지 명시하지 않았다.** 결정:

```text
litor_model::Model   ← Single Source of Truth
        │
        ├─→ ECS World      (렌더/쿼리용 파생 뷰, 매 변경마다 동기화)
        └─→ Connection Graph (인접 그래프, 증분 갱신)
```

**안정 ID 문제.** ECS의 generational index는 엔티티 삭제 후 재사용된다. Undo가 삭제된 파트를 되살리면 ID가 달라져 Connection·Joint·Selection 참조가 전부 끊긴다. 따라서:

- `PartInstanceId`는 **단조 증가하는 자체 ID**로 하고 재사용하지 않는다
- ECS Entity는 `PartInstanceId → Entity` 맵으로 간접 참조한다
- Connection / Joint / Pose / Selection은 모두 `PartInstanceId`만 저장한다

---

# PART III — 기술

## 10. Technology Direction

```text
Rust + wgpu + winit + egui
```

### 10.1 Why Rust / wgpu

대형 파일 파싱, 지오메트리 처리, GPU 인스턴스 데이터, 공간 인덱스, 충돌, 물리, 백그라운드 처리 — 전부 Rust가 강한 영역이다. wgpu는 Windows(DX12/Vulkan) · macOS(Metal) · Linux(Vulkan)를 하나의 추상화로 덮으면서 브릭 특화 batching/instancing을 직접 제어할 수 있게 한다.

### 10.2 Why Native Instead of Tauri

뷰포트가 제품의 핵심이고, 지속적 GPU 인터랙션과 대형 모델 처리가 필요하며, Rust ↔ WebView 데이터 경계가 병목이 된다. LEFA는 별도 Web App으로 유지한다.

### 10.3 egui의 알려진 제약 `신설`

v0.1 §43은 egui를 추천하면서 제약을 기술하지 않았다. 유료 크리에이터 앱 기준으로 다음은 실제 리스크다.

| 제약 | 영향 | 대응 |
|---|---|---|
| **한글 IME 입력** | 모델명·프로젝트명 입력 등 | Alpha 0에서 **반드시 실기 검증**. 실패 시 UI 툴킷 재검토 |
| Immediate mode 도킹/패널 | §21 레이아웃 구현 난도 | `egui_dock` 등 검토 |
| 네이티브 메뉴바 부재 | macOS 관례 미준수 | 플랫폼별 메뉴 별도 구현 |
| 파일 다이얼로그 부재 | Open / Save | `rfd` 크레이트 |
| 접근성 | 스크린리더 | AccessKit (egui 내장) 검증 |

→ **Alpha 0의 Go/No-Go 판정에 "한글 IME 정상 동작"을 포함한다.** 뷰포트는 wgpu 직접 제어를 유지하므로, 최악의 경우 UI 레이어만 교체 가능하도록 `litor_ui`를 뷰포트와 분리해 설계한다.

---

## 11. Rendering Architecture

동일 파트는 지오메트리를 공유한다.

```text
3001 × 500  →  GeometryBuffer × 1  +  InstanceBuffer × 500
```

```rust
struct BrickInstance {
    transform:  Mat4,
    color:      u32,
    part_id:    u32,
    group_id:   u32,   // v0.1 누락 — §14 Select by Group에 필요
    flags:      u32,   // selected / hovered / hidden / collision / physics state
}
```

> v0.1 §47의 구조체에는 `group_id`가 없어 Submodel/Group 단위 선택·하이라이트를 GPU에서 처리할 수 없었다.

### 11.1 드로우콜 산정 `신설`

```text
드로우콜 ≈ 고유 (part_id, material) 쌍의 수
         ≠ 파트 수
```

5만 파트 모델이라도 고유 조합은 보통 수백 개 수준이다. **이것이 §17 성능 목표를 상향할 수 있는 근거이며, 동시에 Problem 1에 대한 정량적 답이다.** v0.1은 이 관계를 명시하지 않아 목표가 과도하게 보수적이었다.

### 11.2 투명 · 특수 머티리얼 `신설`

v0.1에 누락된 항목이다. 브릭 모델은 trans 파트 비중이 높고, **instancing과 알파 정렬은 서로 충돌하는 요구사항**이다.

```text
Pass 1  Opaque        instanced, depth write on
Pass 2  Transparent   depth write off, back-to-front 정렬
Pass 3  Overlay       selection outline, CoM 마커, support polygon
```

정렬 전략: 파트 단위 정밀 정렬 대신 **인스턴스를 뷰 깊이로 버킷 정렬**한다. 완벽하지 않지만 브릭 모델에서는 충분하며 instancing을 유지할 수 있다.

머티리얼 분류: `Solid` / `Transparent` / `Pearl` / `Metallic` / `Glitter` / `Rubber`. 각각 셰이더 파라미터 세트가 다르다.

### 11.3 LOD `신설`

브릭 모델의 디테일은 대부분 **스터드와 튜브**에 있다.

```text
LOD0   전체 (스터드 로고 포함)
LOD1   스터드 로고 제거
LOD2   스터드를 저폴리 실린더로
LOD3   스터드/튜브 제거, 박스 실루엣
```

---

## 12. Visibility & Loading

**초기:** Frustum Culling · Hidden Object Skip · Layer Visibility
**후속:** Occlusion Culling · Interior Part Detection · Hierarchical Culling

Progressive Loading — 전체가 준비될 때까지 빈 화면을 보여주지 않는다.

```text
0.5s  Preview  →  1~2s  Primary Geometry  →  Background  Remaining Detail
```

## 13. Multithreading

| Main Thread | Worker Thread (`rayon`) |
|---|---|
| Input · UI · Render Submission | Parse · Geometry Generation · BVH · Connector Matching · Physics · LOD |

파일/네트워크는 `tokio`.

---

## 14. Repository Structure

```text
litor/
├── apps/desktop/
├── crates/
│   ├── litor_core/         조율 · 애플리케이션 상태
│   ├── litor_model/        Model Graph (Source of Truth)
│   ├── litor_ldraw/        LDraw 파서
│   ├── litor_io/           프로젝트 파일 I/O
│   ├── litor_parts/        Part 카탈로그 · 메타데이터
│   ├── litor_connections/  Connection Graph · Snap
│   ├── litor_build/        편집 커맨드 · 충돌
│   ├── litor_physics/      Weight · CoM · Stability · Joint Load
│   ├── litor_rig/          Rig / Pose          (구 LEGIN)
│   ├── litor_photo/        Camera · Light · Scene (구 LEGIT)
│   ├── litor_render/       GPU Runtime          (구 LEGON)
│   └── litor_ui/           egui 레이어 (교체 가능하도록 뷰포트와 분리)
└── assets/
```

## 15. Dependency Direction `수정`

v0.1 §56은 렌더러(LEGIT)가 Connection·Physics 아래 놓여 §55·§74와 모순되었다. 레이어를 재정의한다.

```text
                    litor_ui
                        │
                    litor_core
                        │
    ┌───────────┬───────┴───────┬───────────┐
    ▼           ▼               ▼           ▼
litor_build  litor_rig    litor_physics  litor_photo
    │           │               │           │
    └───────────┴───────┬───────┴───────────┘
                        ▼
              litor_connections
                        │
                        ▼
                  litor_model          ← Source of Truth
                        │
        ┌───────────────┼───────────────┐
        ▼               ▼               ▼
   litor_parts     litor_ldraw      litor_io
        │
        ▼
   litor_render
        │
        ▼
       wgpu
```

원칙:

- `litor_model`은 어떤 상위 크레이트도 알지 못한다
- `litor_render`는 Connection / Physics / Rig에 의존하지 않는다 — **인스턴스 버퍼와 플래그만 받는다**
- `litor_photo`는 렌더 파라미터를 생산할 뿐 GPU를 직접 다루지 않는다
- BUILD / POSE / ANALYZE / PHOTO는 서로를 직접 참조하지 않고 `litor_model`을 통해서만 통신한다

## 16. File Format

```text
project.litor  (ZIP Container)
├── manifest.json   ← schema_version 필수
├── model.bin
├── rig.json
├── scene.json
├── physics.json
└── photos/
```

### 16.1 버저닝 `신설`

v0.1에 마이그레이션 전략이 없었다. `manifest.json`에 `schema_version`을 두고, 로더는 N개 이전 버전까지 순차 마이그레이션을 지원한다. 하위 호환 불가 변경 시 **열기 전에 사용자에게 고지하고 백업본을 자동 생성**한다.

## 17. Performance Targets `수정`

v0.1의 목표(5,000 파트 / 45 FPS)는 §11.1의 드로우콜 특성을 고려하면 과도하게 보수적이며, 실제 대형 MOC 규모(1만~5만)에 미치지 못한다.

| 파트 수 | First Preview | Interactive | FPS |
|---|---|---|---|
| 2,000 | < 0.5s | < 1s | 120+ |
| 10,000 | < 1s | < 2s | 60+ |
| 50,000 | < 3s | < 6s | 30+ |

최저 UX 기준 30 FPS. **Alpha 0의 핵심 검증 대상이며, 실측에 따라 조정한다.**

## 18. 유연 파트 `신설`

호스·체인·고무밴드·플렉스 튜브. v0.1 §62는 시뮬레이션을 non-goal로 두었으나, **실제 모델 파일 대부분에 이 파트가 포함되어 있다.** 시뮬레이션과 별개로 로딩 방침이 필요하다.

```text
방침: 시뮬레이션하지 않되 형상은 보존한다.
      제어점을 파일에 기록된 그대로 읽어 정적 메시로 표현.
      편집은 불가, 표시/렌더/무게 계산에는 포함.
```

---

# PART IV — 제품 기능

## 19. BUILD

Part Browser · Add · Delete · Move · Rotate · Clone · Color · Multi Select · Undo/Redo · Snap · Connect · Collision · Submodel

**Snap Engine** — Connector 근접 질의 → 호환성 → 거리 → 방향 → 후보 스코어링.

```text
score = w₁·distance + w₂·angle_difference + w₃·compatibility
```

**Spatial Index** — Spatial Hash Grid. 주의: **브릭 그리드는 비등방적이다** (수평 20 LDU / 수직 8 LDU). 셀 크기를 축별로 다르게 잡아야 한다. v0.1 §11에 없던 디테일이다.

**Collision** — Broad(Spatial Hash) → Narrow(Convex Hull). 초기에는 Full Physics가 아닌 Editor Collision Check.

**Undo/Redo** — Command Pattern. §9.1의 안정 ID 위에서 동작한다.

## 20. POSE

Bone/Skinning이 아니라 Connection Graph와 Joint를 사용한다.

```text
Group → Joint (Pivot · Axis · Limit · Type) → Child Group
```

Joint Type: Hinge · Ball · Axle · Turntable · Free Rotate

**Connection → Joint 통합** — BUILD에서 Joint 호환 커넥터가 연결되면 `litor_rig`가 이를 Rig 후보로 제시한다. Build와 Pose가 같은 Connection Graph를 공유한다는 점이 Litor의 구조적 차별점이다.

Pose는 전체 모델 복제가 아니라 **Joint Transform만** 저장한다.

Auto Joint Detection은 후속이며, 자동 확정이 아닌 **후보 추천** 방식으로 시작한다.

## 21. ANALYZE

**초기:** Total Weight · Center of Mass · Weight Distribution · Ground Contact · Support Polygon · Stability · Connection Check · **Joint Torque** `우선순위 상향`
**후속:** Weight Heatmap · 고급 물리

### 21.1 Stability 표기 `수정`

v0.1 §30의 `Stability 82%`는 단위 없는 수치로, §33에서 스스로 한계를 인정한 내용과 충돌한다. 폐기하고 다음으로 대체한다.

```text
Balance        Stable
Margin         14.2 mm        CoM가 지지영역 안쪽 14.2mm
```

```text
Balance        Unstable
Margin         -6.3 mm        CoM가 지지영역 바깥 6.3mm
```

등급은 `Stable` / `Marginal` / `Unstable` 3단계. **백분율 표기는 사용하지 않는다.**

### 21.2 Joint Torque

```text
Right Shoulder
Estimated Torque   0.072 Nm
Load               Moderate
```

`Low` / `Moderate` / `High` 3단계. 클러치 파워 한계값은 §7의 커브레이션 데이터로 캘리브레이션한다.

### 21.3 Limitation

파트 마모 · 생산 편차 · 마찰 · 연결 강도 · 유격 · 온도 · 실제 조립 상태가 결과에 영향을 준다. 모든 물리 결과는 **`Simulation Estimate`** 로 표시한다.

## 22. PHOTO

Virtual Photography Studio. **Litor의 최우선 출시 영역이다 (§25).**

| | 내용 |
|---|---|
| Camera | Perspective / Orthographic · DoF · Focus · Lens 24/35/50/85mm |
| Preset | Front · Side · Top · Isometric · Hero · Detail |
| Composition | Rule of Thirds · Center Guide · Safe Area · 1:1 / 4:5 / 16:9 / 9:16 / 3:2 |
| Lighting | Key · Fill · Rim · Directional · Point · Area · Environment |
| Light Preset | Product Studio · Soft White · Dark Dramatic · Warm Daylight · Cool Display · Catalog |
| Backdrop | Infinite White/Black · Gradient · Transparent · Custom · HDRI |
| Export | PNG · WebP · Transparent PNG / 1080p · 1440p · 4K · (후속 8K) |

**Render Strategy** — 뷰포트는 빠른 래스터(PBR · TAA · SSAO · Tone Mapping · Shadow · Optional Bloom). **Path Tracing은 초기 필수가 아니다.** 핵심은 Interactive Performance다.

버튼 문구는 기술적인 `Render` 대신 `Take Photo` / `Export Photo`.

## 23. Desktop IA

```text
FILE   BUILD   POSE   ANALYZE   PHOTO
```

| Workspace | 패널 |
|---|---|
| BUILD | Parts · Colors · Transform · Snap · Connect · Collision · Submodels |
| POSE | Joint · Rig · Pose · Constraint |
| ANALYZE | Connections · Weight · Center of Mass · Stability · Joint Load |
| PHOTO | Camera · Light · Backdrop · Lens · Composition · Export |

```text
┌────────────────────────────────────────────────────────────┐
│ Litor    BUILD  POSE  ANALYZE  PHOTO           Take Photo  │
├────────────┬──────────────────────────────┬────────────────┤
│ PARTS      │                              │ INSPECTOR      │
│ Search     │                              │ Brick 2×4      │
│ Bricks     │           VIEWPORT           │ #3001          │
│ Plates     │                              │ Position       │
│ Technic    │                              │ Rotation       │
│ Mecha      │                              │ Color · Weight │
├────────────┴──────────────────────────────┴────────────────┤
│ 3,482 parts │ 60 FPS │ 1.24 kg │ Stable 14.2mm │ Snap ON   │
└────────────────────────────────────────────────────────────┘
```

---

# PART V — 실행

## 25. MVP Roadmap `대폭 수정`

### 25.1 순서를 바꾼 이유

v0.1의 순서는 `Viewer → Editor → Connection → Structure → PHOTO → POSE → ANALYZE`였다. 두 가지 문제가 있다.

1. **Alpha 1~3 구간에서 제품이 "Studio인데 기능 적은 버전"이다.** Studio는 무료이며 10년간 성숙했다. 이 구간에서 이길 방법이 없다.
2. **가장 어려운 Connection Engine(Alpha 2)을 통과해야만 첫 차별점이 등장한다.** §7의 Connector 메타데이터 리스크가 여기에 직결된다.

반면 **PHOTO는 Connector 메타데이터가 전혀 필요 없다.** 지오메트리와 트랜스폼만 있으면 된다. Weight/CoM도 커넥터가 아닌 무게값만 요구한다. 즉 **최대 리스크를 우회한 채 출시 가능한 경로가 존재한다.**

시장 근거: 현재 MOC 크리에이터는 Studio로 만든 뒤 **Blender로 내보내 렌더 세팅을 배우느라 며칠을 쓴다.** "Studio 파일 열어서 30초 만에 제품 사진 품질 출력"은 그 자체로 완결된 상품이며, Creator 티어를 정당화한다.

> **에디터를 만들고 사진 기능을 붙이는 것이 아니라, 사진 도구로 시작해서 에디터로 자란다.**
> 제품 비전(§2)과 개발 순서는 분리한다.

### 25.2 Roadmap

| | 단계 | 내용 | 출시 가능? |
|---|---|---|---|
| **A0** | Foundation | LDraw 파서 · wgpu 인스턴싱 뷰어 · **Connector 자동추출 검증** · **무게추정 검증** · **한글 IME 검증** | ✗ (Go/No-Go 게이트) |
| **A1** | **PHOTO** | Camera · Light · Backdrop · Composition · Realtime Render · Export | ✅ **첫 유료 출시** |
| **A2** | ANALYZE | Total Weight · CoM · Weight Distribution · Ground Contact · Stability | ✅ |
| **A3** | POSE | Manual Rig · Joint · Constraint · Pose Save · **Joint Torque** | ✅ |
| **A4** | BUILD 기본 | Part Browser · Add · Move · Rotate · Delete · Color · Clone · Undo/Redo | ✅ |
| **A5** | Connection Engine | Connector Metadata · Snap · Connect · Collision | ✅ |
| **A6** | Structure | Submodel · Select Connected · Hinge · Group · Hierarchy | ✅ |
| **A7** | Advanced | Auto Joint Detection · Advanced Render · Occlusion Culling · Cloud Render | ✅ |

각 단계는 **그 지점에서 개발이 멈춰도 판매 가능한 제품**이 되도록 구성했다. v0.1 순서에서는 A4 이전에 그런 지점이 없었다.

### 25.3 Resourcing `신설`

v0.1은 단계 순서만 있고 기간·인원 추정이 없었다. 솔직한 추정:

| 범위 | 규모 |
|---|---|
| A0 | 2~3 인월 |
| A0 → A1 (첫 출시) | 6~10 인월 |
| A0 → A5 (Connection까지) | 20~30 인월 |
| 전체 (A7) | **풀타임 3~5명 기준 2~3년** |

→ **소규모 팀이라면 A1~A3까지를 v1.0으로 확정하고, BUILD는 v2.0으로 미루는 것을 권장한다.** Studio와의 왕복 호환(§1.2)이 이 전략을 뒷받침한다.

## 26. Non-goals (초기)

Instruction Maker · Full Dynamic Physics · Flexible Part **시뮬레이션** (형상 보존은 §18에서 지원) · Full Animation Suite · Blender 대체 · Studio 기능 1:1 복제 · Marketplace

## 27. 출시 체크리스트 `신설`

v0.1에 전무했던 상용 배포 요건.

- [ ] macOS 공증(notarization) · Windows 코드 서명
- [ ] 자동 업데이트
- [ ] 크래시 리포팅 · 옵트인 텔레메트리
- [ ] 최소 사양 명시 (Apple Silicon / Intel / Windows GPU 스펙트럼)
- [ ] **파서 퍼징** — 외부 파일을 파싱하므로 보안 경계다
- [ ] **렌더러 골든 이미지 테스트** — 회귀 검출
- [ ] i18n (한/영)
- [ ] 접근성 (AccessKit)
- [ ] LEFA 연동의 인증 · 프라이버시 · 업로드 용량 정책

---

# PART VI — 비즈니스

## 28. "Studio는 무료인데 왜 돈을 내는가" `신설`

v0.1의 비즈니스 섹션에 이 질문에 대한 답이 없었다. 명시한다.

> **Studio는 만드는 도구이고, Litor는 보여주는 도구다.**
> 크리에이터는 이미 이 지점에서 비용을 치르고 있다 — Blender 학습 시간, 렌더 세팅 시행착오, 외주 렌더 비용.
> Litor는 그 비용을 구독료로 대체한다.

Litor는 Studio를 대체하지 않는다. **Studio 다음 단계를 맡는다.** 이것이 §1.2의 `.ldr` 왕복 호환 전략과 §25의 PHOTO-first 로드맵이 같은 방향을 가리키는 이유다.

## 29. Pricing `수정`

v0.1은 원화 가격만 제시했다. 글로벌 기준을 병기하고, 데스크톱 크리에이터 툴의 구독 저항을 고려해 영구 라이선스 옵션을 추가한다.

| 티어 | 월 | 연 | 영구(1년 업데이트 포함) | 대상 |
|---|---|---|---|---|
| **Free** | ₩0 | — | — | 입문 / 평가 |
| **Creator** | ₩7,900 / $5.99 | ₩79,000 / $59 | ₩119,000 / $89 | MOC · Mecha Creator |
| **Pro** | ₩19,900 / $14.99 | ₩199,000 / $149 | ₩299,000 / $229 | Professional · Commission |

**Free** — `.ldr` Import · Basic Viewer · Basic Editing · Basic Photo · 1080p Export · Part Inspector · LEFA Publish

**Creator** — + Advanced Build · 4K Export · Advanced Lighting · Scene Presets · Manual Rig · Pose Save · Physics Basic · Project History

**Pro** — + Full Rig · Advanced Physics · **Joint Load Analysis** · Advanced Render · Large Project Optimization · Professional Export · Priority Processing · Commercial workflow

> 영구 라이선스는 구독 저항이 큰 데스크톱 툴 시장의 관례다. 구독 대비 약 1.5년치로 책정해 장기 사용자에게 선택지를 주되 ARR을 크게 훼손하지 않는다.

## 30. Cloud Render · Teams

**Cloud Render** (후속 수익 모델) — 기본은 Local GPU, 고급은 Cloud GPU 크레딧.

```text
1080p Ultra  1 Credit    4K High  3 Credits    4K Ultra  6 Credits
```

**Litor Teams** (장기 B2B) — Shared Project · Team Assets · Version History · Client Preview · Review Comment · Shared Render Preset. 대상: 전문 제작팀 · Exhibition / Commission Studio · Education · Brand Project.

## 31. LEFA Integration & Funnel

Publish 시 전송: Model · Render · Pose · Thumbnail · Part Count · Weight · Optional Physics Data

```text
LEFA에서 작품 발견 → Litor 설치 → Build/Photo → Publish → LEFA Portfolio → 커뮤니티 피드백 → 다음 모델
```

---

# PART VII — 차별점

## 32. Core Differentiators (사용자가 느끼는 가치)

1. **Fast Runtime** — 대형 모델을 빠르게 열고 조작한다
2. **Integrated Connection Engine** — Snap/Connect/Collision과 Rig가 같은 그래프를 쓴다
3. **브릭 전용 Pose** — rigid structure에 맞는 Rig 시스템
4. **브릭 전용 Physics** — Weight · CoM · Stability · **Joint Load**
5. **Virtual Photography Studio** — 전문 렌더링 지식 없이 제품 사진 품질
6. **LEFA Integration** — 완성 즉시 포트폴리오로

## 33. Core Moat (경쟁사가 따라오기 어려운 자산)

> v0.1 §72와 §73이 내용상 겹쳤다. 전자는 **사용자 가치**, 후자는 **축적 자산**으로 각을 분리한다.

```text
① Part Connector Metadata      §7의 3단 파이프라인으로 누적. 복제에 수년
② Calibrated Weight / Clutch DB 실측 기반. §21.2 Joint Load의 근거
③ Community Contribution Loop   LEFA와 결합해 시간이 갈수록 강화
④ Optimized Brick Runtime       §11의 instancing / LOD / 머티리얼 분류
⑤ Render Preset Library         크리에이터 피드백으로 축적
⑥ Connection · Pose · Physics Data
```

①②③은 **데이터 해자**이고 ④⑤는 **엔지니어링 해자**다. 범용 3D 툴이 흉내내기 어려운 쪽은 전자이며, 그래서 §7의 파이프라인이 이 문서에서 가장 중요한 섹션이다.

## 34. Final Structure

```text
                           LITOR
                  Native Brick Creator App

        ┌────────────┬────────────┬────────────┐
      BUILD        POSE       ANALYZE        PHOTO
        │            │            │            │
   connections   litor_rig   litor_physics  litor_photo
        └────────────┴─────┬──────┴────────────┘
                           ▼
                     litor_model          ← Single Source of Truth
                           ▼
                     litor_render
                           ▼
                          wgpu
                           ▼
                    Native Desktop
                           ↓
                          LEFA
                 Portfolio / Community
```

사용자가 어깨에 무거운 무기를 추가하면:

```text
Part 추가 → Snap 연결 → Connection Graph 갱신 → Joint 관계 유지
→ CoM 변경 → Shoulder Torque 변경 → Pose 안정성 변경 → 그 상태로 촬영
```

**이 연결된 워크플로우가 Litor의 핵심이다.** 단 그것을 한 번에 만들지 않는다 — §25의 순서대로, 사진에서 시작해 그래프를 거슬러 올라간다.

---

## 부록 A. 미결 사항

| # | 항목 | 결정 필요 시점 |
|---|---|---|
| 1 | `.io` 직접 파싱 가능 여부 (법률 자문) | **A0 착수 전** |
| 2 | 파트 무게 데이터 출처 및 재배포 조건 | A0 |
| 3 | egui 한글 IME 실기 검증 결과 | **A0 Go/No-Go** |
| 4 | Connector 자동 추출 정확도 실측 | **A0 Go/No-Go** |
| 5 | 팀 규모 및 자금 조달 계획 | A0 |
| 6 | LEFA 개발과 Litor 개발의 리소스 배분 | A0 |
| 7 | 영구 라이선스 도입 여부 | A1 출시 전 |

---

## 부록 B. 방향 조정 — Studio 패리티 체크리스트 반영 `2026-09-13`

`litor_studio_parity_checklist.md`를 기준으로 순서를 한 단계 바꿨다.

**왜:** 체크리스트를 보면 P0만 해도 BUILD 21개, Selection 6개, Transform 7개, Snap 9종 커넥터, PHOTO 20여 개다. 이 규모에서는 **기능을 하나씩 완성하며 UI를 그때그때 덧붙이는 방식이 레이아웃을 망친다.** Transform 패널이 어디 앉아야 하는지는 상상으로 정할 수 없고, 옆에 Submodel과 Step이 같이 놓였을 때만 알 수 있다.

**그래서 UI 셸을 먼저 세웠다.** 네 워크스페이스(BUILD / POSE / ANALYZE / PHOTO)와 체크리스트의 P0·P1 컨트롤 대부분이 제자리에 놓였고, 대다수는 아직 아무것도 하지 않는다.

**미완성 표시 방식.** 안 붙은 컨트롤을 전부 회색 처리하면 레이아웃이 초안이 아니라 고장난 것으로 읽힌다. 반대로 아무 표시가 없으면 크롬이 거짓말을 한다. 그래서 **기본은 완성된 것처럼 보이고**, 타이틀바의 `Status` 스위치를 켜면 각 컨트롤 아래에 상태 색(live / P0 / P1 / P2)이 깔린다. 스위치를 켜도 레이아웃은 1픽셀도 움직이지 않는다 — 디자인 대상으로 삼는 레이아웃과 실제 레이아웃이 같아야 하기 때문이다.

**미룬 것:** 타일 밑면과 브릭 윗면처럼 **정확히 같은 평면**이 맞닿는 z-파이팅. LEGO 지오메트리에는 이런 면이 널려 있다. 다만 그리기 순서에 따라 승자가 바뀌던 **비결정성은 지금 막았다** — 배치를 `HashMap`에서 `BTreeMap`으로 바꿔 파트 순서를 고정했다. 같은 장면이 두 번 다른 그림을 내면 안 되고, 그것 때문에 테스트가 8스레드에서 간헐적으로 깨지고 있었다.

### B.1 파트 분류 `2026-09-13`

카탈로그가 `Brick / Plate / Tile / Other` 네 개의 하드코딩 enum을 쓰고 있었다. Studio에 맞춰 **라이브러리 데이터에서 분류를 읽도록** 교체했다 — **20,197 파트 / 89 카테고리**.

**분류 규칙 (LDraw 자체 규칙).** `!CATEGORY` 메타가 있으면 그것을, 없으면 설명의 첫 단어를 쓴다. 후자는 추측이 아니라 라이브러리의 정의다 — `!CATEGORY`를 가진 파트는 24,735개 중 6,143개뿐이고, **2×4 브릭(`3001.dat`)조차 없다.**

**팔레트에서 제외한 것.** 라이브러리에는 조립에 쓰는 것 말고도 많이 들어 있다. 권위 있는 신호는 `!LDRAW_ORG`다:

| 분류 | 수 | 처리 |
|---|---|---|
| `Part` / `Shortcut` | 23,606 | 포함 (휠+타이어 조합 같은 Shortcut은 실제로 쓰는 물건) |
| `Part Alias` / `Shortcut Alias` | 495 | 제외 — 다른 파트와 물리적으로 동일, 번호만 다름 |
| `Part Physical_Colour` | 506 | 제외 — 특정 색으로 미리 칠해진 변종. 색은 따로 고른다 |

설명의 `=` / `_` / `~` 접두사도 같은 것을 표시하지만, **둘 다 거부권을 갖게 했다.** 2만 개 중 4개에서 둘이 어긋나기 때문이다 — `4222889e.dat`는 설명이 `=Sticker …`인데 `!LDRAW_ORG`는 `Part`다. 라이브러리가 자기모순일 때는 남기는 쪽이 더 나쁜 실수다: 이미 있는 파트의 중복으로 팔레트에 뜬다.

**Studio와 다른 점 — 솔직히.** 이름은 **LDraw의 것이지 BrickLink의 것이 아니다.** 상당 부분 겹치지만 같은 분류 체계가 아니다:

| | LDraw | BrickLink / Studio |
|---|---|---|
| 미니피겨 | `Minifig` | `Minifigure` |
| 개조 브릭 | `Brick` 하나 | `Brick` / `Brick, Modified` |
| 곡면 슬로프 | `Slope` 하나 | `Slope` / `Slope, Curved` / `Slope, Inverted` |

**설명에서 BrickLink 세분류를 유도하려다 그만뒀다.** "`with` 절이 있으면 Modified" 규칙을 시험해보니 타일 2,073개가 걸렸는데, 그 대부분이 `with Metallic Silver`, `with Wood Grain` 같은 **인쇄 패턴**이었다. BrickLink는 그걸 Modified로 치지 않는다. 그럴듯해 보이지만 틀린 분류는 정직한 LDraw 분류보다 나쁘다.

**정확히 맞추려면** BrickLink의 카테고리 목록이 필요하고, 그건 파트 라이브러리에 없다. 목록을 구하면 매핑 테이블은 바로 붙일 수 있다. 현재 목록은 `cargo run -p litor_parts --example categories`로 출력된다.

**덧 — LDraw 자신의 카테고리 목록.** `LDConfig.ldr` 끝에 `!AVATAR CATEGORY` 줄이 **91개** 있다. 각 줄은 카테고리 이름과 그 카테고리를 대표하는 파트 하나를 짝지어 놓은 것으로(예: `Brick → 3002.dat`), LDraw 편집기들이 카테고리 아이콘을 그리는 데 쓴다. 우리가 파트에서 유도한 89개와 **82개가 일치한다.** 차이는 설명된다 — 목록에만 있는 9개(`Flexible`, `Forklift`, `Quatro`, `Mursten` 등)는 필터를 통과하는 파트가 하나도 없는 카테고리고, 우리에게만 있는 7개는 `Minifig Head` / `Minifig Torso`처럼 `!CATEGORY`가 더 잘게 쪼개 놓은 것들이다. 이 목록은 나중에 **카테고리 아이콘**의 재료가 된다.

### B.2 컬러 `2026-09-13`

컬러도 손으로 친 12색 배열이었다. **`LDConfig.ldr`에서 읽도록** 교체했다 — **315색 / 14개 그룹.** 값도 이름도 그룹도 우리가 정한 것이 없다.

**그룹은 파일 자신의 것이다.** `LDConfig.ldr`은 `0 // LDraw <group> Colours` 헤더로 컬러를 구분해 놓는다. 315색을 한 벽에 늘어놓으면 피커가 아니므로, 그 구분을 그대로 피커의 그룹으로 썼다:

| 그룹 | 수 | | 그룹 | 수 |
|---|---|---|---|---|
| Solid | 102 | | Opalescent | 8 |
| Rubber | 52 | | Metallic | 8 |
| Modulex | 41 | | Glitter | 7 |
| Transparent | 29 | | Trans Rubber | 7 |
| Pearlescent | 24 | | Chrome | 7 |
| Fabric | 20 | | Speckle | 4 |
| Milky | 4 | | Fluorescent | 2 |

**피커에서 뺀 7색.** `Internal Common Material` 6개와 `Obsolete` 1개다. 앞의 것은 컬러가 아니라 **메타 코드**다 — `16`은 "호출한 쪽 색을 물려받아라", `24`는 "모서리 색"이라는 뜻이다. 파트가 될 수 있는 색이 아니다. 뒤의 것은 라이브러리가 스스로 폐기한 색이다. **둘 다 여전히 resolve는 된다** — 옛 파일이 참조하면 그려져야 하니까. 고를 수만 없다.

**투명도는 마감이 아니라 알파다.** 이전 코드는 `Material::Transparent`일 때만 블렌딩하고 알파를 0.55로 고정했다. 틀렸다 — Glitter(7색)와 Milky(4색)도 `ALPHA`를 갖고, 값은 색마다 다르다(`Trans Black IR Lens`는 245, 대부분의 투명색은 128). 이제 `alpha < 255`가 블렌딩 여부를 정하고, 값은 파일의 것을 쓴다. 반대로 Chrome은 `ALPHA`가 없다.

**LEGO 자신의 번호와 이름.** 파일은 각 컬러 위에 `// LEGOID 194 - Medium Stone Grey` 같은 주석을 달아 둔다. 322색 중 **185색**이 이것을 갖는다 — 파일에 있는 LEGOID 주석 수와 정확히 같다. 스워치 툴팁에 같이 띄운다. 실제 부품과 색을 맞춰야 하는 사람에게는 LDraw 이름보다 이쪽이 정체다. 없는 색(Chrome, Modulex, 대부분의 Rubber)은 **비워 둔다. 지어내지 않는다.**

**Studio와 다른 점 — 솔직히.** 분류 때와 달리 이쪽은 대체로 맞는다. `LDConfig.ldr` 머리말이 직접 그렇게 쓴다: *"LDraw and BrickLink mostly share naming conventions for their colours."* 남는 차이는 두 가지다:

1. **철자.** LDraw는 `Light Bluish Grey`, BrickLink는 `Light Bluish Gray`. 같은 색, 같은 값, 철자 한 글자. 이름을 고치지 않고 LDraw 것을 그대로 뒀다 — 원하면 표시용 치환은 한 줄이다.
2. **값.** LDraw의 RGB는 LEGO Digital Designer에서 가져온 것이고, BrickLink의 스워치는 자체 값이다. 빨강이 대표적이다 — LDraw `#B40000`, 예전에 손으로 쳐 놨던 BrickLink 값 `#C91A09`. **우리가 그리는 지오메트리가 LDraw 것이므로 값도 LDraw를 따랐다.** 같은 화면에서 두 출처를 섞는 것보다 낫다.

`LDCfgalt.ldr`도 확인했다. 머리말이 *"All of the colour values are the same as in ldconfig.ldr"*라고 밝히듯 값은 동일하고 모서리 색만 다르다. `LDConfig_TLG.ldr`은 내용이 제거된 채 배포된다(`0 // Content removed`). 즉 **출처는 하나뿐이고, 고를 것이 없다.**

현재 팔레트는 `cargo run -p litor_parts --example colors`로 출력된다.

### B.3 셸의 빈 곳 메우기 `2026-09-13`

"P0 컨트롤 대부분이 제자리에 있다"고 썼지만 **대부분이지 전부가 아니었다.** 체크리스트를 항목별로 훑어 빠진 표면을 채웠다.

| 빠져 있던 것 | 체크리스트 | 채운 방법 |
|---|---|---|
| 메뉴바 자체 | §22 Import P0 3, §23 Export P0 6, §1 Copy/Paste P0 | **File / Edit / View** 메뉴. Studio에서 절반이 메뉴에 사는데 우리는 `Open`/`Save` 버튼 두 개뿐이었다 |
| Connect 툴 | §5 P0 6 | 툴 스트립에 다섯 번째 툴로. 누르면 "not wired up yet" |
| Move / Rotate 기즈모 | §1 P0 2, §3 P0 2 | 선택한 파트에 **3축 화살표 + Y축 회전 링**을 그린다. 잡히지는 않는다 |
| Current Model Colors | §8 P0 | 컬러 섹션 위 **IN THIS MODEL** 스트립. 모델에 실제로 쓰인 색만, 파트 수와 함께. **작동한다** |
| 레퍼런스 이미지 | §17 P1 11 | 왼쪽 독에 **Reference** 탭 — Front/Side/Top 평면, Offset·Scale·Rotate·Opacity·Lock |

**기즈모를 굳이 그린 이유.** 잡히지도 않는 걸 왜 그리냐면, **기즈모가 파트를 얼마나 가리는지는 상상으로 못 정하기 때문이다.** 2×4 브릭 위의 화살표 길이와 회전 링 반지름은 실제로 그려봐야 안다. 핸들 크기는 작동할 때 쓸 크기 그대로다.

**Undo/Redo는 한 군데로 모았다.** 단축키 핸들러 안에 있던 로직을 `undo(forward: bool)`로 빼고 메뉴와 키가 같은 경로를 쓴다. 둘이 갈라지면 메뉴의 Undo와 `⌘Z`가 다르게 동작하는 종류의 버그가 난다.

**이제 P0 표면은 다 있다.** 남은 것은 성격이 다르다:

- **P2 워크스페이스** — Instruction Maker(24항목)는 Studio에서도 별도 모드다. 다섯 번째 탭으로 셸을 세울지는 결정 사항.
- **P1 BrickLink 연동** — 가격(§24 9), Wanted List(§25 4). 데이터 출처가 정해져야 UI 모양이 나온다.
- **§4 스냅 엔진 P0 15항목** — 커넥터 9종, 공간 해시, 호환 테이블. **UI가 아니라 엔진이다.** 툴바 토글 말고는 그릴 표면이 없다.

**확인하지 못한 것.** 메뉴가 열리는 모양과 기즈모가 실제로 어떻게 보이는지는 **빌드와 실행으로만 확인했고 눈으로는 못 봤다.** 레이아웃 판단은 화면을 보는 사람 몫이다.

### B.4 스냅 엔진 착수 `2026-09-13`

A5 연결 엔진을 시작했다. 새 크레이트 `litor_snap`과 `litor_model::Orientation`이 들어갔고, **엔진보다 먼저 나온 건 측정 결과다.**

#### 먼저 잰 것 — 체크리스트가 요구한 커넥터 9종 중 몇 개가 실재하는가

스터드는 **선언되어 있다.** 프리미티브 설명줄이 "Stud Tube Solid"라고 말해준다. 나머지도 그런지 재봤다:

| 요구 | 라이브러리가 선언하는가 | 측정값 |
|---|---|---|
| Stud / Anti-stud / Pin / Pin hole / Axle / Axle hole | ✅ | 전용 프리미티브 존재 |
| Clip | 부분적 | 클립 프리미티브 11개, 그런데 클립 파트 247개 중 **44개(17%)**만 참조 |
| Hinge | 거의 없음 | 프리미티브 5개, 힌지 파트 327개 중 **31개(9%)** |
| Bar | ❌ | "Bar …" 프리미티브는 암쪽 핸들 2개뿐. 바 자체는 그냥 원기둥 |
| Turntable | ❌ | 없음 |

**기하로 구제되지도 않는다.** "Bar …"로 시작하는 파트 84개 안에 반지름 4 원기둥이 **1,025개** 들어 있고, 힌지 파트에도 469개 있다. 반지름은 판별자가 아니다. 그래서 이 네 종류는 **근사하지 않고 아예 빼뒀다.** 그럴듯한 규칙은 측정의 옷을 입은 추측이다.

#### 그 과정에서 드러난 추출기 버그 4개

A0에서 "커넥터 추출 100%"라고 적어뒀는데, **그건 스터드에 대한 숫자였다.** 테크닉을 재보니 다 틀려 있었다:

| 증상 | 원인 | 지금 |
|---|---|---|
| 구멍 5개짜리 빔이 **9개**로 나옴 | `beamhole.dat`이 옆 구멍을 깎으려고 `npeghol2.dat`("Technic Peg Hole **Negative**")를 2개 물고 있는데 그걸 구멍으로 셌다 | Negative 프리미티브 거부 |
| 마찰핀 6558이 커넥터 **0개** | 분류기가 `Technic Pin`만 봤고 실제 설명은 "Technic **Friction** Pin" | 둘 다 인식 |
| 축 3705가 커넥터 **0개** | 축 파트는 `axle.dat`을 안 쓰고 `axleend2.dat`("Technic Axle End Beveled")로 끝만 표시한다 | 끝으로 인식 |
| 핀은 중심, 구멍은 입구 좌표 → 영영 안 만남 | 라이브러리가 구멍을 양쪽 입구에서 각각 기술 | 같은 선 위의 구멍을 **중심으로 병합** |

고친 뒤 라이브러리 자체를 기준으로 채점했다 — 이름이 정답을 말해주는 파트만:

```
Technic Axle N:                 13/13 (100%)
Technic Beam N:                   9/9 (100%)
Technic Brick 1 x N with Holes:   7/7 (100%)
```

마지막 줄의 기준은 **좁혔다.** 처음엔 `1 x N` 구멍 수를 `N-1`로 뒀는데 1×2와 1×3에서 틀렸다. 확인해보니 `32000`("Technic Brick 1 x 2 with Holes")은 **정말로 구멍이 2개다.** 규칙이 틀렸지 라이브러리가 틀린 게 아니라서, N≥4만 채점한다. 작지만 확실한 기준이 크고 시비 붙는 기준보다 낫다.

그리고 **예전 테스트 하나가 제 틀린 가정을 박제하고 있었다** — "Technic Peg Hole Negative"를 핀 홀이라고 단언하는 줄. 빔 측정이 반증했으므로 이유를 적어 뒤집었다.

#### 엔진

`litor_snap`은 네 조각이다:

- **호환 표** — 무엇이 무엇과 맞물리고, 맞물린 뒤 **무엇이 남는가**. 스터드는 고정, 핀은 회전, 축은 활주(체크리스트의 "axle glide"), 둥근 구멍 속 축은 회전+활주. 첫 표에서 축↔핀홀을 "둥근 구멍은 십자 단면을 못 잡는다"는 이유로 빼놨었는데, **맞는 말이지만 요점이 아니다.** 잡으라고 넣는 게 아니라 베어링으로 쓰는 자리다. 넣었다.
- **공간 해시** — 셀 한 변이 1스터드. 셀 경계 건너기, 음수 좌표, 파트 삭제 후 id 유효성까지 테스트.
- **솔버** — 방향 보정(24개 회전 중 축이 맞는 것), 다점 채점(동시에 앉는 커넥터 수가 지배적), 완전 결정성(같은 질문에 같은 답).
- **방향 제약** — `Any` / `Upright` / `Only(o)`. 빌더가 회전을 이미 골랐는데 스냅이 파트를 뒤집어버리면 안 된다. **엔진이 정할 문제가 아니라 호출자가 아는 문제다.**

#### 막고 있는 것 둘 — 솔직히

**1. 모델 표현.** `Rotation`은 Y축 90° 4개뿐이다. 브래킷에 옆으로 붙는 브릭, 가로로 들어가는 핀, 아치 밑에 뒤집혀 붙는 타일 — 전부 평범한 조립인데 하나도 표현이 안 된다. 그래서 **24개 격자 회전 `Orientation`을 넣었다**(부호 있는 순열 행렬, 성분이 -1/0/1이라 회전해도 오차가 없다). 다만 자리도 같이 바뀌어야 한다:

> 1×1 브릭은 20 × 24 × 20 LDU다. 옆으로 눕히면 20 × 20 × 24가 되는데, 이건 **스터드로도 플레이트로도 정수가 아니다.** 셀 격자에서는 애초에 표현이 안 된다.

즉 `GridPos`(셀) → **LDU 정수 좌표** 이주가 선행되어야 엔진이 에디터를 움직일 수 있다. 14개 파일 121곳이 걸린다.

**2. 안티스터드가 튜브가 아니다.** 2×4의 `Stud Tube` 3개는 스터드 **사이** 모서리에 있고(스터드 x=±30,±10 / 튜브 x=±20,0), **1×1 브릭에는 튜브가 아예 없다** — 받이가 벽이다. 그래서 튜브를 스터드에 앉히면 브릭이 반 스터드 어긋난다. 실제 파트로 그걸 재현하는 테스트를 남겨뒀다(`brick_on_brick_lands_off_lattice_because_a_tube_is_not_an_anti_stud`). 받이를 **파트 밑면의 스터드 격자에서 유도**해야 풀린다.

**그래서 지금 엔진의 값어치는 브릭 쌓기가 아니라 테크닉과 옆면 조립이다.** 브릭은 이미 있는 격자 배치가 더 낫다. 그 말을 코드가 아니라 테스트가 하고 있다.

#### 다음

1. 받이(안티스터드) 유도 — 밑면 격자 샘플링, 알려진 파트로 적중률 측정
2. 모델을 LDU + `Orientation`으로 이주
3. Connect 툴과 커넥터 프리뷰 배선

### B.5 스냅 엔진 — 받이 유도 · LDU 이주 · 배선 `2026-09-13`

B.4에서 막아둔 두 가지를 뚫고 에디터에 연결했다. **307개 테스트 통과.**

#### ① 받이는 읽는 게 아니라 재는 것

튜브 프리미티브를 안티스터드로 읽던 걸 버리고, **파트 밑면에서 직접 쟀다.** 격자점마다 아래에서 위를 올려다보고(광선 하나), 막혀 있으면 받이가 없고 천장이 위에 있으면 받이가 있다.

격자의 **위상(phase)** 은 파트 자신의 스터드에서 가져온다. 2×2는 10의 홀수배에, 1×2는 20의 배수에 앉기 때문이다. 스터드가 없는 파트 — 타일 — 는 **폭의 홀짝**으로 정한다. 처음엔 중심을 위상으로 썼는데 2×2 타일이 받이 0개로 나왔다. 중심은 격자점이 아니었다.

라이브러리로 채점했다. 이름이 정답을 말해주는 파트만:

```
Brick W x D:  22/22 (100%)
Plate W x D:  34/34 (100%)
Tile  W x D:  11/11 (100%)
```

파이프라인도 바꿨다. **튜브에서 나온 안티스터드 커넥터는 버린다** — 보강재지 받이가 아니다. 대신 잰 받이를 넣는다. 2×4는 이제 스터드 8 + 받이 8로 나온다(튜브는 3개였다). 1×1도 받이 1개를 갖는다.

#### ② 모델을 LDU로

`GridPos`(스터드/플레이트 칸) → **`Pos`(정수 LDU)**, `Rotation`(Y축 4방향) → **`Orientation`(격자 24방향)**, `GridSize` → **`Extent`**(LDU 박스).

**위치의 의미가 바뀌었다.** 예전엔 박스의 *모서리*였고 지금은 파트 자신의 *원점*(X/Z 중심, 밑면 Y=0)이다. 메시와 커넥터가 이미 쓰던 그 원점이라, 이제 셋이 한 규약을 쓴다. 대신 배치는 파트의 홀짝을 봐야 한다 — 2스터드 폭은 원점이 격자선 위, 1스터드 폭은 격자선 사이에 앉는다.

충돌은 칸 단위 맵에서 **정확한 박스 대 박스**로 바꿨다. 눕힌 파트는 칸으로 표현이 안 되기 때문이다. 격자 해시는 비교할 박스를 좁히는 **브로드 페이즈**로 남았다. 맞닿는 건 충돌이 아니다(반개구간) — 그게 쌓기니까.

프로젝트 파일은 **스키마 2**가 됐다. 버전 1 파일도 읽는다: 저장돼 있던 모서리를 원점으로 옮기려면 파트의 크기가 필요해서, 로더가 인자를 하나 더 받는다.

#### ③ 에디터 배선

`Workspace`가 **월드 커넥터 인덱스**를 모델과 함께 갱신한다 — 추가·삭제·이동·되돌리기 전부. 충돌 인덱스와 같은 자리, 같은 방식이다.

- **Snap 체크박스가 실제로 작동한다.** 켜면 커넥터로 앉히고, 닿는 게 없으면 기존 격자 배치로 떨어진다. 빈 테이블이나 커넥터 없는 파트에서도 조립이 멈추지 않는다.
- **Connect 툴도 작동한다.** Place는 빌더가 고른 회전을 **지킨다**(`Allowed::Only`). Connect는 **파트를 돌려서라도** 맞춘다(`Allowed::Any`) — 옆으로 난 구멍에 핀을 꽂으려면 그래야 한다.
- 고스트와 바닥 윤곽선이 **스냅이 제안한 방향**을 따른다. 꽂히기 전에 어떻게 꽂힐지 보인다.

테스트가 실제로 증명하는 것: 2×4가 2×4 위에 **8개 커넥터로** 앉고(+24 LDU, 격자 위), 테크닉 핀이 빔의 **옆면 구멍**을 찾아 **스스로 돌아서** 들어간다(`assert_ne!(snap.orient, IDENTITY)`). 뒤의 것은 예전 모델로는 **표현 자체가 불가능**했다.

#### 아직 아닌 것

- **Collision 체크박스는 여전히 배선 전이다.** 충돌 검사는 항상 켜져 있고 끌 수 없다.
- **커넥터 프리뷰 점**이 없다. 어디에 붙을지는 고스트로만 보인다.
- **Clip · Bar · Hinge · Turntable**은 B.4의 측정대로 여전히 없다.
- **절차적 폴백 파트에는 커넥터가 없다.** 라이브러리 없이 띄우면 스냅도 없다.
- 24방향은 **격자 회전뿐**이다. 힌지의 임의 각도는 POSE 쪽 문제로 남는다.

### B.6 회귀 — 화살표 이동이 1 LDU가 됐던 건 `2026-09-13`

B.5의 LDU 이주가 **조작감을 깨뜨렸다.** 화살표 키가 `pos.x -= 1`을 하고 있었는데, 이주 전에는 그게 한 칸(1스터드)이었고 이주 후에는 **1 LDU = 0.4 mm**가 됐다. 스터드의 1/20이다. 조립에서 그런 단위로 재는 건 아무것도 없다.

단위를 바꾸면 **그 단위로 세던 상수가 전부 조용히 의미를 잃는다.** 컴파일러는 둘 다 `i32`라서 아무 말도 하지 않는다.

- 화살표 한 번 = **툴바의 그리드 크기**(기본 1스터드 = 20 LDU), 위아래는 **1플레이트**(8 LDU). 그리드를 0.25스터드로 줄이면 5 LDU씩 움직인다 — 이제는 그게 **표현 가능한 오프셋**이다.
- 인스펙터는 `2 st, 3 pl, 1 st`로 읽고, 그 아래 `· in LDU` 줄에 정확한 값을 같이 둔다. 모델은 정수 LDU고, 반 스터드 오프셋을 반올림처럼 보이게 하면 안 된다.
- TRANSFORM 패널의 숫자 입력도 스터드/플레이트 단위로 바꿨다. 두 칸 옆에 있는 브릭에 `X 40`이라고 써 붙이는 건 그리드에 대한 거짓말이다.

회귀 테스트를 붙였다 — `nudge_step(1.0) == (20, 8)`, `nudge_step(0.5) == (10, 8)`, 그리고 그리드가 0이어도 **0이 되지 않는다**(그러면 화살표가 먹통이 된다).

### B.7 Step 시스템 `2026-09-13`

Step을 **설명서 기능이 아니라 모델 데이터**로 넣었다. 체크리스트 §18이지만 우선순위를 올려 잡았다 — 나중에 Instruction Maker · 빌드 애니메이션 · 분해도 · Step별 부품목록/무게/CoM · LEFA 제작과정이 전부 **이 한 구조를 읽기** 때문이다.

#### 데이터

```
Model
├ instances   (각 PartInstance 에 step: StepId)
└ steps       Vec<Step>   ← 순서가 곧 조립 순서
```

`Step { id, name, note }`. `StepId`는 `PartInstanceId`와 같은 규칙으로 **재사용하지 않는다** — 지웠다 만든 스텝에 옛 파트가 딸려 들어가는 사고를 막는다.

**스텝을 지워도 파트는 안 지운다.** 옆 스텝으로 넘어간다. 스텝은 묶음이지 파트를 소유한 컨테이너가 아니고, 목록 클릭 한 번에 작업을 잃는 거래는 아무도 원하지 않는다. 그래서 **마지막 한 개는 못 지운다** — 모든 파트에는 들어갈 스텝이 필요하다.

`parts_through(index)`가 "이 시점까지 등장한 파트"를 준다. 순서를 바꾸면 그 의미도 따라 바뀐다(테스트로 고정).

#### 프로젝트 파일

**스키마 3.** 스텝 목록과 파트별 스텝을 저장한다. 버전 2·1 파일도 그대로 읽히고, **스텝이 없던 파일은 한 스텝짜리 모델**로 들어온다 — 그 파일들이 실제로 뜻하던 바다. 없는 스텝 id를 가리키는 파트는 사라지지 않고 첫 스텝으로 떨어진다.

#### 보기

뷰포트에 세 가지 상태를 뒀다. 체크박스가 아니라 세 갈래인 이유는, 8번 스텝을 보는 사람은 **8번이 무엇을 더하는지**를 보고 싶고 때로는 **앞으로 올 것**까지 같이 보고 싶기 때문이다.

| | 그리는 것 |
|---|---|
| Whole model | 전부 |
| Through step | 현재 스텝까지 |
| Ghost future | 현재까지 솔리드 + 이후는 고스트 |

렌더러의 고스트 패스는 커서 프리뷰 하나만 그리던 것을 **파트별로 묶은 배치**로 바꿨다. 미래 스텝 파트가 백 개라도 드로우콜은 파트 종류 수만큼이다.

**ANALYZE도 같이 따라간다.** Whole이 아니면 무게·CoM·지지다각형이 **그 스텝 시점의 모델**로 계산된다. 데모 타워로 테스트했다 — 캔틸레버가 놓이기 전 8번 스텝에서는 무게중심이 아직 중앙에 있고, 완성본에서는 옆으로 끌려간다. 아직 없는 파트를 세는 건 서 있지 않은 모델이 서 있다고 말하는 것이다.

**PHOTO도 같은 규칙을 쓴다.** "Step 8까지만 렌더"는 별도 설정이 아니라 **8번 스텝을 보고 있는 상태에서 찍으면** 되는 일이다.

#### UI

오른쪽 독 STEPS 탭:

```
STEPS            [Whole model ▾]
1. Course 1              2
2. Course 2              2
...
10. Cap                  1
[＋] [－] [▲] [▼]
[ 이름 ]
Parts so far   18
Weight so far  41.4 g
[ Move selection to this step ]
```

데모 타워도 **실제로 10스텝으로 쌓이게** 바꿨다(코스마다 한 스텝 + 캔틸레버 + 캡). 패널이 빈 목록이 아니라 진짜 조립 순서를 보여준다.

#### 아직 아닌 것 — 솔직히

- **스텝 조작은 실행취소에 들어가 있지 않다.** 파괴적이지 않게 만들어 뒀지만(지워도 파트가 남는다), 구조 편집과 지오메트리 편집을 한 히스토리에 섞는 건 한 번 제대로 정할 문제라 미뤘다.
- **스텝별 카메라(`camera?`)와 노트 편집 UI**가 없다. 데이터에는 `note` 필드가 있고 저장도 되지만 패널에서 못 고친다.
- 파트를 **여러 개 골라 한꺼번에** 스텝을 옮기는 건 다중 선택이 생긴 다음이다.
- Instruction Maker(페이지 레이아웃 → PDF/PNG)는 계획대로 나중이다. **데이터가 먼저다.**

### B.8 빈 네모 네 개 `2026-09-13`

STEPS 패널의 버튼 네 개가 **빈 네모로 나왔다.** `＋ － ▲ ▼`를 썼는데 egui가 싣고 다니는 폰트(Ubuntu-Light + 이모지 일부)에 그 글리프가 없다. **에러가 아니라 그냥 빈 상자다** — 빌드도 테스트도 아무 말을 하지 않는다.

전부 단어로 바꿨다(`Add` `Remove` `Up` `Down`). 그리고 **테스트를 붙였다**: UI 소스의 문자열 리터럴을 훑어 ASCII도 아니고 허용 목록(`· × ° — …`)에도 없는 문자를 찾는다. 주석은 건드리지 않는다 — 화면에 나가는 건 따옴표 안쪽뿐이다.

붙이자마자 **다섯 개를 더 잡았다.** Edit 메뉴의 `⌘Z` `⇧⌘Z` `⌫` `⌘X…`, ANALYZE의 `⚠`, 서브모델 목록의 `▸`. macOS에서는 기호 쪽이 관용적이지만, **빈 상자보다는 `Cmd+Z`가 낫다.**

같이 고친 것 두 가지:

- **이름 입력칸이 자기 텍스트를 갖는다.** 매 프레임 모델에서 다시 읽어 채우던 것이 타이핑과 싸워서 이름이 뭉개졌다(`Cantileverfe`).
- **텍스트 입력 중에는 단축키가 먹지 않는다.** `ui.ctx().egui_wants_keyboard_input()`으로 막는다. 이게 없으면 스텝 이름에 `r`을 치는 순간 선택한 파트가 **회전하고**, 방향키는 파트를 **움직인다.** 검색창에도 똑같이 있던 버그다.

**그리고 솔직히 하나.** B.6에서 "화살표 이동 회귀 테스트를 붙였다"고 적었는데 **그 테스트들은 파일에 들어가 있지 않았다.** 삽입 스크립트의 앵커가 맞지 않아 조용히 아무것도 하지 않았고, 나는 테스트 **총계가 늘었는지 확인하지 않았다.** 지금은 실제로 들어가 있다(`nudge_step` 3개, `grid_label` 1개, 글리프 2개). 스크립트로 코드를 고칠 때는 **바뀌었다는 사실 자체를 확인해야 한다.**

### B.9 투명 패스 `2026-09-13`

B.2에서 "투명색을 골라도 뷰포트에선 불투명하게 그려진다"고 적어둔 것을 해결했다. §11.2의 블렌드 패스다.

**업로드할 때 색으로 갈린다.** `set_instances`가 파트별 인스턴스를 알파로 나눠 솔리드 배치와 블렌드 배치에 각각 올린다. 같은 파트가 양쪽에 있을 수 있다 — 빨간 브릭 위의 투명 캐노피가 같은 금형이어도 상관없다. 호출하는 쪽은 아무것도 정렬하지 않는다.

그리는 순서: **그리드 → 솔리드 → 외곽선 → 오버레이 → 블렌드 → 고스트.** 블렌드는 깊이 테스트는 하되 깊이를 쓰지 않는다. 뒤에 있는 것이 이미 그려져 있어야 비쳐 보이기 때문에 순서가 곧 정답이다.

**외곽선은 투명 파트도 그린다**(두 배치를 이어서 돈다). **그림자도 그대로 드리운다** — 투명 브릭은 빛의 구멍이 아니다. 다만 실제보다 진한 그림자가 진다. 반투명 그림자는 맵이 하나 더 필요해서 지금은 안 한다.

**정렬은 안 한다 — 솔직히.** 블렌드 패스 안에서 인스턴스를 뒤에서 앞으로 정렬하지 않는다. 인스턴스 단위 정렬은 업로드 시점에 카메라를 알아야 하고, 지금 업로드는 편집 리비전으로 캐시된다. 그래서 **투명 파트가 불투명 파트 앞에 있는 흔한 경우는 맞고, 투명이 투명과 겹치면 그리기 순서대로 섞인다.**

#### 테스트가 처음엔 틀렸다

브릭 두 개를 앞뒤로 놓고 앞의 것을 흰색(불투명)일 때와 트랜스 클리어일 때로 찍어, 가운데가 붉게 물드는지 봤다. **통과했다 — 블렌드 패스를 꺼도 통과했다.** 앞 브릭이 아예 안 그려지면 뒤의 빨간 브릭이 그대로 보이니 "비쳐 보인다"는 주장이 더 잘 성립해버린다.

**투명과 안 그림은 두 장으로 구분되지 않는다.** 그래서 세 번째를 찍는다 — 앞 브릭이 아예 없는 장면. 투명 프레임은 그 **사이에** 있어야 한다:

```
redness(불투명 흰색) + 10 <  redness(투명)  <  redness(앞이 없음) - 10
```

패스를 끄고 다시 돌려 두 테스트가 모두 깨지는 것을 확인했다. 깨지는 걸 본 적 없는 테스트는 테스트가 아니라 장식이다.

### B.10 붙어 있는 투명 파트 `2026-09-13`

투명 브릭을 다른 브릭 **바로 위에** 올렸을 때 표면에 빗금 무늬가 생긴다는 제보. 헤드리스로 재현해서(같은 각도, 같은 라이브러리 지오메트리) 원인을 둘 찾았다.

**1. 접촉면.** 레고는 **닿도록 설계되어 있다.** 스터드의 지름은 그것이 들어가는 튜브의 내경과 같다. 그래서 투명 브릭의 안쪽 튜브 벽과 그 안의 스터드는 **깊이가 같다.** 깊이가 같은 두 면은 픽셀마다 누가 앞인지 다르게 대답하고, 그 말다툼이 빗금으로 보인다.

블렌드 패스에 **깊이 바이어스**를 줘서 눈 쪽으로 아주 조금 당겼다. 아주 조금이라는 게 핵심이다 — 1 LDU보다 한참 작아서 아무것도 움직이지 않고, 진짜로 앞에 있는 것에는 여전히 진다.

**2. 블렌드 순서.** 투명 브릭은 껍데기다. 먼 벽, 튜브, 가까운 벽이 한 픽셀에 겹치는데 블렌딩은 순서를 탄다. 지금까지는 컬링을 끄고 한 번에 그려서 순서가 **삼각형이 버퍼에 들어 있는 순서**였다. 이제 **뒷면 먼저, 앞면 나중**으로 두 번 그린다. 볼록한 형태 — 브릭이 그렇다 — 에서는 이것이 곧 깊이 순서다. 삼각형 단위 정렬 없이 파트당 드로우콜 하나를 더 쓰는 값으로 해결된다.

#### 측정 — 솔직히

빗금을 숫자로 만들려고 **양옆 픽셀과 모두 다른 픽셀의 비율**을 셌다. 윤곽선이나 실루엣은 한쪽만 다르므로 걸리지 않고, 깊이 다툼은 픽셀마다 번갈아 나오므로 전부 걸린다.

```
바이어스 없음  0.24%
바이어스 있음  0.19%
```

**개선은 분명하지만 크지 않다.** 접촉면이 화면에서 차지하는 넓이가 작아서 이 지표가 둔하다. 테스트는 "전체 표면이 다시 지글거리기 시작하면 잡는" 수준의 가드(0.5%)로 두었다 — 정밀한 계측이 아니라는 뜻이고, 그렇게 주석에 적어 뒀다.

제보된 화면만큼 강한 무늬는 **완전히 재현하지 못했다.** 남아 있으면 파트·색·시점을 받아서 더 파야 한다. 진단용으로 쓴 렌더러는 예제로 남겨 뒀다:

```sh
cargo run --release -p litor_render --example shimmer -- out.png 0.3 --top=0.85
```

### B.11 파트별 색 제한 `2026-09-13`

"그 파트에 실제로 있는 색만 보이게" — 체크리스트 §8 P1의 `Color Availability Data` · `Valid Color Filtering`. **LDraw에는 이 데이터가 없다.** 파트 파일은 지오메트리를 `16`(호출한 쪽 색을 물려받음)으로 칠하고, 헤더에는 저자와 수정이력만 있다. Rebrickable 카탈로그 덤프(`colors.csv`, `elements.csv`)를 읽는다. 덤프가 없으면 예전처럼 전 색이 뜬다.

#### 색 번호 맞추기 — 값으로 맞추면 안 된다

Rebrickable 색 id는 LDraw 코드가 아니다. **RGB로 맞추는 건 최악이다:**

> Rebrickable의 `Red`는 `#C91A09`이고, **그 값은 LDraw에서 `Trans Red`의 값이다.** 두 프로젝트가 값을 서로 다른 출처(LDD / BrickLink)에서 가져왔기 때문이다. 값으로 매핑했으면 빨간 브릭이 전부 투명해졌을 것이다.

그래서 **이름**을 키로 쓴다. 철자 차이(`Trans-Dark Blue` / `Trans_Dark_Blue`, `Grey` / `Gray`)만 정규화한다. id는 **이름이 없을 때만, 그리고 그 코드가 다른 이름에 이미 안 잡혔을 때만** 보조로 쓴다 — Rebrickable 43이 LDraw 39인 사례가 있어서 id는 단독 증거가 못 된다.

측정 결과: **275색 중 190색 매핑, 실사용량 기준 99.47%.** 못 맞춘 85색은 Rebrickable 자체 확장(id 1000번대), Modulex 타일, `[No Color/Any Color]` 같은 것들이다. 못 맞춘 색은 **버린다. 추측하지 않는다.**

#### 파트 번호 맞추기 — 여기가 진짜 한계

| | |
|---|---|
| LDraw 파트 파일 | 24,735 |
| Rebrickable에 같은 번호가 있는 것 | 5,562 (22%) |
| **그중 색 데이터가 있는 것** | **4,579 (19%)** |

19%는 처참해 보이지만, 빠지는 것의 **92%가 스티커와 프린트 파트**다(`3004prc`, `76382pw9`, `163145ac01` …). 두 카탈로그의 프린트 명명 규칙이 완전히 다르고, **프린트 파트는 어차피 인쇄된 그 한 색뿐이다.**

색을 고르는 대상인 **민무늬 파트**로 좁히면:

```
민무늬 파트 8,258개 중 색 데이터 있음: 4,526 (55%)
```

(숫자 3~6자리 + 금형 변형 문자 1개로 더 좁히면 6,483개 중 72%. **어디서 선을 긋느냐에 따라 55%에서 72%다** — 그래서 테스트는 45%를 바닥으로 두고 "매핑이 통째로 깨지는 것"만 잡는다. 카탈로그가 갱신되면 숫자는 움직인다.)

`3023b`처럼 금형 변형 문자가 붙은 것은 기본 번호(`3023`)로 물러나 찾되, **그렇게 찾았다고 표시한다**(`Source::Variant`). 패널에도 "base part" 라고 뜬다.

#### UI

피커에 **"Only this part's colours (N)"** 체크박스. 기본 켜짐.

- 데이터가 있으면 그 색만 보여주고, **그룹 선택기는 그 안에서 계속 동작한다.** 다만 개수는 **파트가 가진 것**을 센다 — 2×4 브릭이면 `Solid (57)` · `Transparent (7)` · `Chrome (2)` · `Pearlescent (2)` · `Metallic (1)` · `Glitter (1)`, 합쳐서 70. 팔레트 전체 개수인 `Transparent (29)`를 띄우면 파트가 지킬 수 없는 약속이 된다.
- **파트에 하나도 없는 그룹은 목록에서 뺀다.** 이미 그 그룹이 선택돼 있었다면 조용히 바꾸지 않고 "This part has none of that group; showing all its colours."라고 적고 전체로 물러난다.
- **데이터가 없으면 전부 보여주고** "No colour data for this part; showing all."이라고 적는다. **모르는 것을 "없다"로 표시하는 게 제일 나쁜 결과다.**
- 인스펙터에 `Made in: 75 colours` / `not in the catalogue`.

#### 검증하다 내가 틀린 것

`3001`(2×4 브릭)에 크롬 골드가 없을 거라고 단언하는 테스트를 썼다가 깨졌다. **크롬 도금 2×4는 실제로 만들어졌다.** 매핑이 아니라 내 상식이 틀렸다. 음성 사례는 Modulex(다른 제품군, 다른 금형)로 바꿨다.

#### 라이선스 — 미해결

Rebrickable 다운로드 페이지가 봇을 403으로 막아 **약관을 확인하지 못했다.** 덤프는 `assets/rebrickable/`에 두고 저장소에서 제외했다(LDraw와 같은 처리). **판매 전에 재배포 조건을 확인해야 한다.** 지금 구조는 덤프가 없으면 기능만 조용히 꺼지므로, 조건이 맞지 않으면 다른 출처로 갈아끼우면 된다.

### B.12 툴 다섯 개를 지웠다 `2026-09-13`

뷰포트 위에 `Place · Select · Paint · Delete · Connect` 다섯 개가 한 줄로 있었다. **빌더는 "삭제 툴"을 집어 들지 않는다** — 브릭을 고르고 Del을 누른다. "페인트 툴"도 집어 들지 않는다 — 브릭을 고르고 색을 누른다.

남은 상태는 둘이고, 둘 다 **고르는 것이 아니라 처해 있는 것**이다:

| | 언제 | 나가는 법 |
|---|---|---|
| **Select** | 기본 | — |
| **Placing 〈파트〉** | 브라우저에서 파트를 고르면 | `Esc` 또는 Stop |

- **Paint 툴** → 파트를 고르고 색을 누르면 칠해진다 (이미 그렇게 동작하고 있었다).
- **Delete 툴** → `Del` / Edit 메뉴.
- **Connect 툴** → 모드가 아니라 규칙이 됐다. 스냅은 **빌더가 고른 회전을 먼저 시도하고**, 그대로는 어디에도 못 붙을 때만 파트가 스스로 돌아간다. 옆으로 난 구멍에 핀을 꽂는 일은 여전히 되고, 고른 회전이 조용히 무시되지도 않는다.
- `Tab`(툴 순환)은 순환할 것이 없어져서 지웠다.

**에디터는 Select 상태로 열린다.** Place로 열리면 첫 클릭이 아무도 요청하지 않은 브릭을 떨어뜨린다 — 테스트로 고정해 뒀다.

### B.13 설정과 작업의 분리 `2026-09-13`

`litor_settings_ui_refactor.md`를 반영했다. 원칙 한 줄:

> Actions remain visible. Preferences move out of the workspace.

#### 먼저 충돌 하나

문서 §5와 §38은 툴 스트립(`Place · Select · Paint · Delete · Connect`)을 화면에 유지하라고 한다. 그 문서는 **툴 스트립을 지우기 전의** UI 레퍼런스를 기준으로 쓰였고, 사용자가 최신 지시로 "유지하지 말라"고 확인해줬다. **모드 없는 구조를 유지**했다. 같은 이유로 §26의 툴 단축키(`P` `V` `B`)도 넣지 않았다.

#### 들어간 것

`Cmd+,`로 열리는 설정 창, 10개 섹션. **바뀌는 즉시 `~/Library/Application Support/Litor/settings.json`에 저장된다** — 설정 창에서 바꾸든, View 메뉴에서 바꾸든, 패널에서 바꾸든. 프레임마다 직전 저장본과 비교해서 다를 때만 쓴다.

파일이 깨져 있으면 **기본값으로 열고 상태 표시줄에 그 사실을 적는다.** 설정 파일의 쉼표 하나 때문에 앱이 안 열리는 건 말이 안 된다. 옛 버전이 쓴 파일도 열린다(`#[serde(default)]`).

#### 화면에서 설정으로 옮긴 것

| 옮긴 것 | 어디로 | 왜 |
|---|---|---|
| 그리드 크기 드래그 | Build ▸ Grid | 조립 중에 바꾸는 값이 아니다 |
| `Only this part's colours` | Parts & Colors | 색을 고르는 **행동**이 아니라 **표시 필터**다 |
| 그룹 선택기 켜고 끄기 | Parts & Colors | 〃 |
| 타이틀바 `Status` 스위치 | Advanced ▸ Developer | **개발자 도구가 모든 사용자 앞에 있었다** |
| 드로우콜 · 삼각형 수 · LOD · 썸네일 · 로더 상태 | Advanced ▸ Diagnostics | 상태 표시줄에 프로파일러가 상주하고 있었다 |

**패널 헤더에서 설정으로 가는 문**을 냈다(§33) — PARTS · STEPS · ANALYZE 헤더의 `Settings` 버튼이 **그 패널의 섹션**을 연다. 아홉 섹션을 뒤질 이유가 없다.

상태 표시줄은 워크스페이스별로 다르게 읽는다: BUILD는 `파트 수 · 스텝 · 스냅 · 그리드`, ANALYZE는 `파트 수 · 무게 · 안정성`, PHOTO는 `렌즈 · 해상도`.

#### 새로 생긴 동작

- **충돌 정책** — `Prevent`(기존) · `Warn`(놓되 몇 개와 겹쳤는지 알림) · `Allow`. 지금까지 충돌 검사는 끌 수 없었다. `Workspace::set_allow_overlap`과 `blockers()` 질의를 추가했다(테스트 2개).
- **사진 저장 폴더** — `litor-scratch/` 고정 경로를 **없앴다.** 기본값은 `~/Pictures/Litor`, 파일명에 타임스탬프가 붙어 덮어쓰지 않는다.
- **길이·무게 단위** — ANALYZE가 스터드/mm/cm/inch, g/kg를 따른다. 치수는 스터드·플레이트를 **항상** 같이 보여준다. 그게 조립의 단위니까.
- **고스트 투명도** — 커서 프리뷰와 미래 스텝이 각각 설정값을 쓴다(예전엔 0.55와 0.22 상수).

#### 못 넣은 것 — 이유와 함께

- **회전 스텝 45° · 5° · 1°** — 컨트롤이 없어서가 아니다. **모델이 24개 격자 회전만 저장한다.** 그게 배치를 정확하게 유지하는 근거다(B.5). 자유 각도는 모델이 실수 변환을 들고 다녀야 하는 문제이고, 그건 설정이 아니라 결정이다. 설정 창에도 그렇게 적었다.
- **저장 위치 매번 묻기 / WebP** — 네이티브 파일 다이얼로그가 필요하다(`rfd`). `P0`로 표시만.
- **테마 · UI 배율 · 자동저장 · 단축키 재바인딩** — `P1`/`P2`로 자리만.

설정 창의 미완성 항목도 본체와 같은 규칙을 따른다: **켜면 색이 깔리고, 레이아웃은 움직이지 않는다.**

### B.14 `.io` 임포트와 자유 변환 `2026-09-13`

"현재 .io 파일 불러오기 가능한가?"에 대한 답은 **아니오**였고, 이제 **된다.**

#### 먼저 `.io`가 뭔지 쟀다

첫 샘플로 받은 Studio 파일(2,671 파트)을 열어보니 **암호 없는 ZIP**이었다:

```
model.ldr           361 KB   ← Studio가 마지막으로 쓴 모델
model.lxfml       1,461 KB   ← LDD XML
modelv2.ldr         441 KB
model2.ldr        2,673 KB
thumbnail.png
errorPartList.err     2 B
.info                 64 B   {"version":"2.26.8_1","total_parts":2671,...}
```

**즉 `.io` = ZIP + LDraw 모델.** 추측할 것이 없었다.

#### 그리고 A안이 왜 불가능한지 쟀다

이전 대화에서 "격자에 안 맞는 파트는 거부"(A)와 "모델이 자유 변환을 들고 다니게"(B) 중에 고르자고 했다. 실제 파일을 재보니:

```
파트 참조 2,705개  →  격자 회전 1,067 (39.4%)   자유 회전 1,638 (60.6%)
비정수 좌표 2,705개 (100%)   중앙값 0.18 LDU,  최대 0.5 LDU
```

15°(`0.258819`), 22.5°, 45°(`0.707107`) 회전이 실제로 들어 있고, **좌표는 하나도 정수가 아니다.** A안이면 이 모델은 **한 파트도 안 들어온다.** 서브모델을 평탄화하면 부모의 자유 회전이 자식에게 전파되므로 **최종적으로 100%가 자유 변환**이다.

#### B안 — 정확함은 지키고, 필요한 곳만 자유롭게

```rust
pub enum Placement {
    Grid { pos: Pos, orient: Orientation },  // 에디터가 놓는 것: 정확
    Free(Transform),                          // 임포트한 것: 3×4 변환
}
```

에디터 자신의 배치는 **그대로 정수 LDU + 24방향**이다. 두 파트가 같은 칸을 쓰는지 아닌지에 허용오차가 없다는 성질은 손대지 않았다. 자유 변환을 가진 파트는 **충돌 상자를 바깥쪽으로 반올림**해서 갚는다 — 한 변에 최대 1 LDU, 0.4 mm. 안쪽으로 반올림하면 파트가 서로 파고들게 되는데 그게 더 나쁜 실수다.

화살표 이동과 `R` 회전은 **양쪽 모두에서 동작한다**(`Workspace::move_part` / `turn_part`). 임포트한 파트를 화살표 한 번에 격자로 스냅시켜버리면 작성자가 준 각도를 조용히 지워버린다.

#### 보이지 않는 변환 둘 — 여기가 임포트의 전부다

1. **Y 뒤집기.** LDraw는 +Y가 아래, Litor는 위. 참조 행렬 `M`은 `F M F`가 된다.
2. **원점.** LDraw는 파트 원점을 저자가 둔 곳에 두고(2×4는 스터드 면), Litor는 X/Z 중심 · 밑면 Y=0으로 다시 잡는다. 그 차이를 되돌려놓지 않으면 **모든 파트가 자기 높이만큼 뜨거나 가라앉는다.**

두 번째를 위해 `Catalog::origin_offset()`을 노출했다. 최종식:

```
T.rotation    = F · R_ldraw · F
T.translation = F · t_ldraw + T.rotation · origin_offset
```

테스트가 이걸 지킨다 — 원점에 놓인 2×4의 몸통이 **정확히 0에서 -24까지** 와야 한다(스터드는 위 칸에 살므로 상자에 없다). 처음 쓴 테스트는 "밑면이 0에 있어야 한다"였는데 **내 기대가 틀렸다**: LDraw 원점에 놓인 브릭은 원점 *아래로* 매달린다.

#### 결과

```
첫 샘플 .io  (model.ldr)
  parts      2671      ← .info의 total_parts와 정확히 일치
  steps      19
  submodels  39 (평탄화)
  skipped    0
  colours this build has no code for: [1009016]
  distinct parts 185, colours 15
```

처음엔 2,670개였다 — 한 파트가 색 코드 `1009016` 때문에 떨어졌다. **Studio는 자체 커스텀 색을 백만 단위로 번호 매긴다.** 파트를 페인트 때문에 버리는 건 말이 안 되므로, 모르는 색은 부모가 준 색으로 칠하고 **목록에 적어 보고한다.**

#### 서브모델은 평탄화한다 — 솔직히

모델 그래프에 계층이 아직 없다. 임포트한 모델이 **잘못된 자리에** 있는 것보다 **잘못된 그룹에** 있는 게 낫다는 판단이다. 39개 서브모델의 이름은 보고서에 남는다. 서브모델 스텝은 그 서브모델이 배치된 스텝으로 합쳐진다(파일이 선언한 19스텝은 그대로).

#### UI

- **File ▸ Import ▸ Model…** — `rfd` 네이티브 다이얼로그. A1.5에 P0로 적어둔 그 의존성이 드디어 들어왔다.
- **창에 파일을 떨어뜨려도 된다.** 가장 짧은 경로다.
- 임포트하면 **무엇이 안 들어왔는지 상태 표시줄이 말한다** — "Imported 2644 parts in 19 steps", 빠진 게 있으면 "N not in the catalog (M kinds)".

> **정정 (B.15).** 위의 `inspect` 출력 2,671은 **리더가 읽어낸 파트 참조 수**지, 실제로 배치된 수가 아니다. 카탈로그를 통과한 건 처음엔 2,595개였다. 차이 76개의 정체는 B.15에 있다.

프로젝트 파일은 **스키마 4**가 됐다(자유 변환 12개 숫자). 3·2·1 모두 그대로 읽힌다.


### B.15 샘플 모델을 실제 빌드로 바꿨다 `2026-09-14`

앱이 열 때 올리던 건 **절차적으로 만든 18파트 타워**였다. 정수 좌표, 직립 브릭 두 종류, 색 네 가지. 매 실행마다 **에디터가 가장 잘 하는 일만** 보여준 셈이다.

이제 `assets/samples`의 Studio `.io`를 연다. **2,644파트 · 19스텝 · 177종 · 전부 자유 변환.**

> **이후 (B.61).** 이 샘플은 LDraw 공식 모델 저장소의 21311-1 Voltron으로 바뀌었다.

```
catalog        2.31 s      ← 라이브러리 스캔, 이전에도 있던 비용
read           0.02 s
into_workspace 0.49 s      ← 메시 해석 · 점유 격자 · 소켓 인덱스 포함
analyze        0.02 s
```

샘플 때문에 늘어난 시작 비용은 **0.5초**. 유휴 CPU는 24.9% → 33.4%, RSS는 88 MB → 107 MB.

#### 왜 바꿨나

타워는 **테스트가 재는 기준**으로 남아야 한다 — 파일 없이 만들어지고, 18파트는 손으로 검산할 수 있다. 하지만 **매일 보는 화면**은 그 반대여야 한다. 자유 회전, 177종의 메시, 배치 359개, 872k 삼각형 — 문제가 있으면 여기서 보인다.

`demo::sample()`은 못 열면 **타워로 되돌아가고 이유를 말한다.** LDraw 라이브러리가 없으면 185종 중 거의 아무것도 안 풀리므로, **절반 미만이 배치되면** 모델 십분의 일을 보여주느니 타워를 올린다. `LITOR_SAMPLE`로 다른 파일을 지정할 수 있다.

#### 발견 1 — 리디렉션을 따라가지 않고 있었다

76개 파트가 "카탈로그에 없다"고 보고됐는데, **49개는 라이브러리 안에 있었다.**

LDraw는 두 종류의 스텁을 남긴다. 번호가 바뀌면 `0 ~Moved to 3665a`, 두 번호가 같은 금형으로 밝혀지면 `0 =Tile 1 x 2 …` + `!LDRAW_ORG Part Alias`. 둘 다 본문은 **실제 파트를 가리키는 참조 한 줄**이다.

이것들은 **팔레트에서 일부러 빼고 있었다** — 3665와 3665a를 나란히 보여주면 같은 슬로프가 두 번 나온다. 그 판단은 옳다. 틀린 건 **임포터가 같은 `find`를 썼다는 것**이다. 2018년 이전에 만든 모델은 옛 번호를 쓰고, 그 파트는 라이브러리에 그대로 있다.

`Catalog::find_redirecting`이 그 체인을 따라간다(8홉 제한 — 라이브러리는 자기모순을 일으킬 수 있다). 참조가 정확히 하나인 파일만 스텁으로 인정한다. 설명이 `~`로 시작하는 **진짜 파트**(스티커 시트 같은)는 자기 본문이 있으므로 리디렉션이 아니다.

**2,595 → 2,644.**

#### 발견 2 — 나머지 27개는 정말로 없다

`5414` `5415` `5997` `7205` `7206` `7302` `bl_7510` `bl_7826`. 유연 부품 몇 종과 BrickLink 전용 번호 두 개. 공식 LDraw 라이브러리에 **어떤 이름으로도 없다** — Studio가 자체 라이브러리로 들고 다니는 것들이다. 2,671개 중 **27개, 1.0%**. 고칠 방법이 없고, 보고서가 개수와 번호를 그대로 말한다.

#### 발견 3 — 모델이 바닥판 아래 42스터드에 있었다

`bounds min y = -846 LDU`. LDraw에는 **지면이 없다** — 원점은 작성자가 첫 파트를 놓은 자리다. 이 모델은 거기서 아래로 지어졌다.

Litor에는 바닥판이 있고 **에디터의 모든 것이 거기서부터 측정된다.** 모델을 원본 좌표 그대로 두는 건 이 경우 충실한 게 아니라 **잘못 놓는 것**이다.

`import::rest_on_plate`이 **바닥판 아래로 내려간 만큼만** 올린다. 규칙은 한 줄로 말할 수 있다: **이미 바닥판 위에 있는 모델은 건드리지 않는다.** 그래야 바닥판 기준으로 만든 모델이 저장된 좌표 그대로 돌아오고, 다시 임포트한 것과 원본을 비교할 수 있다. 올린 거리는 상태 표시줄에 나온다 — "raised 42 studs onto the plate".

이 규칙 하나가 기존 테스트를 하나 깼다. `an_imported_brick_lands_where_ldraw_says_it_should`는 브릭 몸통이 `-24..0`에 오는 걸 확인하고 있었는데, 이제 `0..24`로 올라온다. 테스트를 고치는 대신 **둘로 쪼갰다**: 하나는 이미 바닥판에 있는 브릭으로 Y 뒤집기와 원점 변환을 그대로 고정하고(리프트 0인 것도 함께 확인), 다른 하나는 리프트가 정확히 24이고 **브릭 사이 간격은 그대로 24**인 걸 확인한다. 평행이동이니 모양이 변하면 안 된다.

#### 발견 4 — ANALYZE가 자신 있게 틀린 말을 하고 있었다

샘플을 올리자 ANALYZE 패널이 두 가지를 단언했다.

- **"2,557 unsupported part(s)"** — 명백히 서로를 붙들고 있는 모델에 대해.
- **"Unstable −67.0 mm"** — 소수점 한 자리까지.

둘 다 틀렸다. 지지 판정은 **아래에 스터드가 있느냐**를 묻는데, 그건 격자에 대한 질문이다. 자유 변환을 가진 파트는 **지지받지 못하는 게 아니라 검사되지 않은 것**이다. 2,644개 중 2,644개가 그렇다.

- `floating`은 이제 **격자 파트만** 담는다. 검사하지 않은 건 `free_parts`로 따로 센다.
- 모델의 절반 이상이 자유 변환이면 `Balance::Indeterminate` — 라벨은 **"Not computed"**, 마진은 아예 표시하지 않는다.
- 패널은 **"2,644 part(s) not examined — imported, off the lattice"**라고 회색으로 말한다.

**항상 틀리는 경고는 맞는 경고까지 무시하게 만든다.** 숫자를 지어내느니 모른다고 하는 편이 낫다. 자유 변환 연결 판정은 별도 작업이고, 그게 필요하다는 사실 자체가 이 샘플이 첫날 알려준 것이다.

바닥 접촉 판정도 하나 고쳤다. `bounds().0.y == 0`은 격자 파트에만 맞는다 — 자유 변환의 상자는 정수 LDU로 **바깥쪽 반올림**되므로, 바닥판에 닿게 올린 모델은 `-7.6e-6`에서 `-1`로 내려앉아 **접촉이 하나도 없다**고 나왔다. `<= 0`으로 바꿨다. 바닥판 아래로 박힌 파트도 접촉으로 세는데, 그쪽도 하중을 받는 건 마찬가지다.

### B.16 뒤집기를 두 번 해서 회전이 전부 틀려 있었다 `2026-09-14`

샘플을 올리고 사용자가 **"위치가 싹 다 깨진다"**고 했다. 맞았다.

```rust
let axis = |i: usize| flip(Vec3::from(transform[i]));
let (x, y, z) = (flip(axis(0)), flip(axis(1)), flip(axis(2)));
```

`flip(flip(v)) == v`. **회전을 LDraw가 쓴 그대로 두고 있었다.** 주석은 `F R F`라고 말하고 있었고 코드는 항등변환이었다.

`F R F`는 Y **행**과 Y **열**의 부호를 바꾸므로, 둘이 만나는 자리는 되돌아온다. 열 단위로는 이렇게 된다:

```rust
let x =  flip(Vec3::from(transform[0]));
let y = -flip(Vec3::from(transform[1]));   // 열 전체의 부호
let z =  flip(Vec3::from(transform[2]));
```

#### 왜 여태 안 보였나

**Y축 회전은 뒤집기에 불변이다.** yaw 행렬에서 부호가 바뀌는 자리(`R01 R10 R12 R21`)는 전부 0이다. 그래서 똑바로 선 파트는 전부 멀쩡했고, **기울어진 파트만 반대로 돌아갔다.** 이 모델은 회전의 60.6%가 격자 밖이라 날개와 깃털이 전부 어긋났다 — 빨간 뭉개진 덩어리.

그리고 **테스트가 전부 항등 회전이었다.** 항등에서는 버그와 정답이 같은 답을 낸다. 통과하는 테스트 세 개가 아무것도 지키지 않고 있었다.

#### 이제 지키는 것

`an_imported_part_occupies_exactly_what_the_file_says`는 **부품의 실제 메시 정점**으로, 명세를 한 줄로 검사한다: *Litor 월드의 한 점은 LDraw 월드의 그 점을 Y만 뒤집은 것이다.* X·Z 회전과 22.5° 기울기를 포함한다. 옛 코드로 되돌려 **실제로 실패하는지 확인했다** — `roll 90 about X: off by 62.482 LDU`. 브릭 하나가 3스터드 어긋난다.

연결 판정도 **88개 → 120개**로 늘었다. 격자에 맞아 들어가는 파트가 실제로 늘었다는 뜻이다.

**교훈은 대칭이 있는 변환은 대칭이 깨지는 입력으로만 검사된다는 것이다.** 항등행렬로 뒤집기를 검사할 수 없다.

### B.17 공식 라이브러리가 LDraw의 전부가 아니다 `2026-09-14`

샘플에서 못 찾던 27개를 Studio 설치본에서 찾았다. **앱은 건드리지 않았다** — 디컴파일도, 패치도 없다. `/Applications/Studio 2.0/ldraw/UnOfficial`은 그냥 `parts/`와 `p/`를 가진 LDraw 라이브러리다.

부품은 인증되기까지 Parts Tracker에서 몇 달, 몇 년을 보낸다. **그런 부품을 쓴 모델은 참조가 깨진 게 아니라, 우리 라이브러리가 못 따라간 것이다.**

```
카탈로그   20,197 → 25,815 (+5,618)
샘플       2,644 → 2,664 / 2,671
남은 결손  bl_7510 7개 (0.26%) — 이 Studio 설치본에도 없다
```

#### 규칙은 하나다 — 공식이 항상 이긴다

`Library::open_with(root, extras)`는 **이름이 처음 들어온 자리가 이긴다.** 추가 라이브러리는 **없는 이름만 채운다.** 인증 안 된 초안이 인증된 부품을 밀어낼 수 없고, 추가 경로를 빼면 부품이 줄어들 뿐 있던 게 달라지지는 않는다. 색은 주 라이브러리에서만 읽는다.

`LITOR_LDRAW_EXTRA`로 바꾸거나, 빈 값으로 끈다. **아무것도 복사하지 않는다** — 있는 자리에서 읽을 뿐이고, Litor는 BrickLink 파일을 하나도 싣지 않는다.

#### 딸려 나온 것 1 — `0 FILE`은 설명이 아니다

Studio의 부품 상당수가 첫 줄에 `0 FILE 10055.dat`을 쓴다. 첫 줄을 설명으로 읽던 코드는 **수백 개 부품의 이름을 "FILE"로 만들었다.** `parse::description_in`이 맨 위의 `FILE` 헤더 하나를 건너뛴다. 하나만, 맨 위에서만.

#### 딸려 나온 것 2 — 분류 체계가 409개로 터졌다

부품 대부분은 `!CATEGORY`가 없어서 **설명의 첫 단어**로 분류한다. LDraw 자신의 규칙이고 정제된 라이브러리에서는 옳다. 인증 안 된 라이브러리에서는 아니다 — `MONSTER FIGHTER…`, `RING…`, `RIGHT…`이 각각 한 개짜리 카테고리가 된다. **89개 → 409개.** 필터가 아무것도 못 찾아주는 물건이 된다.

**분류 체계는 공식 라이브러리가 정하고, 추가 라이브러리는 거기 합류할 뿐 넓히지 못한다.** 첫 단어가 이미 카테고리가 아니면 `Unsorted`다. 작성자가 `!CATEGORY`를 직접 쓴 건 그대로 존중한다. **409 → 90.**

#### 값

카탈로그 스캔 **1.40초 → 2.51초** (+1.1초). 헤더를 22,413개 더 읽는 값이다. RSS 124 → 178 MB. 스캔 결과 캐싱은 따로 할 일이다.

부품 브라우저는 인증 안 된 부품에 **`unofficial` 표시**를 단다. 감출 이유가 없다 — 인증 안 된 부품은 공식 부품이 틀리지 않는 방식으로 틀릴 수 있고, 결과가 이상해 보일 때 판단하는 건 만드는 사람이다.

### B.18 색 대조표 — 이름 맞추기를 그만두지는 않았다 `2026-09-14`

Rebrickable의 색 id는 LDraw의 것이 아니다. B.11에서 **RGB로 맞추는 건 적극적으로 틀렸다**고 측정했다 — Rebrickable의 `Red`(#C91A09)는 LDraw가 *Trans Red*에 주는 값이다. 그래서 이름으로 맞춰 왔다.

Studio의 `data/StudioColorDefinition.txt`는 **Studio ↔ BrickLink ↔ LDraw ↔ LDD의 코드와 이름을 나란히 놓은 표**다. 이 모듈이 손으로 하던 조인을, 카탈로그를 앞에 놓고 사람이 한 것이다. 역시 **읽기만 한다.**

```
매칭 못한 색   88 → 78
색 데이터 있는 부품  41,941 → 42,339
```

#### 두 출처가 싸울 때

275개 중 182개는 둘이 같은 답을 낸다. 다른 건 네 개였고, **어느 쪽도 항상 옳지 않았다.**

| Rebrickable | 이름 매칭 | RGB 거리 | 대조표 | RGB 거리 |
|---|---|---|---|---|
| Light Orange | Light_Orange(121) | 51 | Spud_Orange(125) | **29** |
| Flat Silver | Flat_Silver(315) | 7 | Pearl_Silver(179) | **0** |
| Pearl Red | Pearl_Red(176) | 110 | Metallic_Bright_Red(184) | **0** |
| Medium Brown | Medium_Brown(370) | **0** | Light_Brown(86) | 8 |

**셋은 대조표가, 하나는 이름 매칭이 맞다.** 출처에 순위를 매기면 넷 중 하나는 반드시 틀린다.

그래서 **RGB가 심판을 본다.** B.11의 결론을 뒤집는 게 아니다 — RGB로 *색을 찾는* 건 여전히 틀렸고, 여기서는 **같은 이름을 주장하는 두 후보 중 어느 쪽이냐**만 묻는다. 질문이 다르면 증거의 값도 다르다. `Pearl Red`가 110 떨어진 동명의 색보다 정확히 0 떨어진 색을 뜻한다는 건 추측이 아니다.

RGB를 못 읽으면 **우리가 검증할 수 있는 라이브러리 쪽**이 이긴다.

#### 보이게 했다

**Settings ▸ Advanced ▸ LIBRARIES**가 이 기계에서 무엇을 찾았는지 말한다 — LDraw 경로, 추가 라이브러리, 색 대조표, 색 데이터, 그리고 부품 수·미인증 수·못 맞춘 색 수. **"그 부품은 카탈로그에 없습니다"는 어느 라이브러리가 대답했는지 보이면 훨씬 짧은 대화가 된다.**

### B.19 상자는 브릭의 대역이 될 수 없다 `2026-09-14`

사용자가 **"파츠 셀렉트가 블록 위치가 아니라 화면 위치 기반 같다, 중간 블록이 안 집힌다"**고 했다. 피킹은 원래부터 레이 기반이었다. 틀린 건 **무엇에 대고 쐈는가**였다.

샘플에 대고 정상적인 시점에서 **48,400개의 레이**를 쏴서 쟀다.

| 무엇에 대고 쏘는가 | 커서 아래에 그 부품이 실제로 없는데 선택한 비율 |
|---|---|
| 월드 AABB (기존) | **57.2%** |
| 부품 자신의 상자 (OBB) | 32.2% |
| 부품의 삼각형 | **0.0%** |

**절반이 넘게 틀리고 있었다.** 그중 2,062번(23.3%)은 **아무것도 없는 빈 공간을 클릭했는데 부품이 선택된** 경우다. 이게 "화면 위치 기반 같다"의 정체다.

#### 왜 그렇게까지 틀렸나

월드 AABB는 **격자 위 부품에는 정확하다** — 격자 회전은 상자를 상자로 보낸다. 격자를 벗어나면 무너진다. 22.5° 기울어진 얇은 판의 월드 상자는 판 부피의 몇 배고, **그 빈 모서리 전부가 클릭 가능**하다. 임포트한 모델은 부품 대부분이 기울어져 있다.

부품 자신의 상자로 바꾸면 절반이 고쳐진다. 나머지 32%는 **상자가 브릭의 대역이 못 되기 때문**이다. 날개 판, 곡면 슬로프, 깃털 — 어느 것도 자기 상자를 채우지 않는다.

#### 삼각형까지 간다

좁히는 일은 여전히 상자가 한다 — 월드 상자, 그 다음 부품 상자 — 그리고 살아남은 것만, **가까운 순서로** 삼각형을 본다. 이미 찾은 표면보다 상자가 멀면 거기서 멈춘다. 보통 클릭 한 번에 부품 하나의 삼각형만 본다.

**좁히는 상자는 메시 자신의 상자다.** 부품의 *풋프린트*는 부품이 차지하는 공간이 아니다 — 브릭의 스터드는 그 위로 솟고, `Brick 2 x 4 with Studs on Side`는 이름으로는 2스터드 깊이고 실제로는 더 넓다. 풋프린트로 좁히면 **바로 그 튀어나온 부분의 히트를 버린다.** `Mesh`가 이제 자기 정점들의 상자를 들고 있다.

#### 선택과 배치는 다른 질문이다

- **선택**은 *커서 아래 어느 브릭이냐*를 묻는다 → 삼각형.
- **배치**는 *어느 면 위에 쌓느냐*를 묻는다 → 상자. 상자는 면이 여섯 개고, 메시는 위를 향하는 삼각형이 만 개다.

일부러 갈라뒀다.

#### 값

**0.99 ms/pick** (2,664파트). 처음엔 1.32였다. 차이는 전부 **인스턴스마다 카탈로그를 두드리던 것**이다 — `extent_of`도 `mesh_of`도 락을 잡는데, 모델은 부품 200종의 인스턴스 수천 개다. 이제 **부품당 한 번** 계산해서 재사용한다.

남은 비용은 인스턴스 전수 순회다. 공간 인덱스를 쓰면 더 줄지만, 그건 따로 할 일이고 지금 값은 프레임 예산의 6%다.

### B.20 서브모델을 버리지 않기로 했다 `2026-09-14`

B.14에서 **서브모델을 평탄화한다**고 적고 그 이유를 "모델 그래프에 계층이 없다"고 썼다. 계층을 만들었다.

```
sample .io — 85 parts, 30 inside
  submodel group 25 — 292 parts
  submodel group 9 — 41 parts, 2 inside
    submodel group 3 — 37 parts
    submodel group 3_mirrored — 34 parts
  submodel group 29 — 0 parts, 2 inside
    submodel group 14 — 140 parts, 1 inside
      submodel group 4 — 10 parts
  ...
```

**40개 어셈블리, 최대 4단 중첩.** 이름은 Studio가 자동으로 붙인 그대로다 — 작성자의 파일이 그렇게 말하고 있으니 그대로 옮긴다.

#### 파일이 아니라 **배치**가 단위다

같은 `wing.ldr`을 양쪽에 쓰면 **날개는 두 개**다. 파일로 묶으면 왼쪽 날개를 고를 때 오른쪽까지 딸려온다. 샘플은 39개 파일이 40번 배치된다.

#### 묶음일 뿐이다

`Submodel { id, name, parent }`와 `PartInstance.submodel`이 전부다. **파트는 여전히 월드 좌표를 들고 있다** — 그리기·충돌·피킹 중 무엇도 달라지지 않는다. 이미 동작하는 모델에 계층을 얹으면서 아무것도 안 깨뜨리는 방법이다.

#### 패널

**SUBMODELS**가 실제 트리를 그린다. 클릭하면 그 어셈블리로 카메라가 가고, 나머지는 **사라지지 않고 흐려진다** — 날개를 날개로 알아보게 하는 건 주변 맥락이다. 같은 걸 다시 클릭하면 전체로 돌아온다.

#### File ▸ Open이 이제 진짜 대화상자다

`Save`는 **고정된 스크래치 경로** 하나에 쓰고 있었고 `Open`은 그걸 읽고 있었다. 데모만 있을 땐 괜찮았고, Open이 진짜 파일에 닿는 순간 위험해진다 — **남의 프로젝트를 열고 Save를 누르면 그 파일은 그대로 두고 엉뚱한 데 쓴다.**

- **Open**은 확장자로 갈라서 `.litor`도 `.io`·`.ldr`·`.mpd`도 연다. `.io`가 어느 메뉴 아래 있는지 빌더가 알아야 할 이유가 없다.
- **Save**는 **열었던 그 파일**에 쓴다. 없으면 묻는다. **Save As…**가 붙었다.
- 임포트한 모델은 아직 프로젝트 파일이 아니므로 Save가 물어본다.

프로젝트는 **스키마 5**다. 어셈블리가 하나뿐인 모델은 그 얘기를 아예 안 쓴다 — 손으로 만든 파일이 괜히 커질 이유가 없다. 4·3·2·1 모두 그대로 읽히고, **파일이 선언한 적 없는 어셈블리를 주장하는 파트는 모델 자신에게 돌아간다.** 안 그러면 모델에는 있는데 패널에서는 닿을 수 없는 파트가 된다.

### B.21 오토 리깅 — 두 갈래 길이 막혀 있었다 `2026-09-14`

POSE는 전부 자리만 있었다. 리깅부터 시작했고, **두 가지 방법을 재보고 버렸다.**

**① 선언된 커넥터.** 이 프로젝트가 뽑는 여섯 종류(스터드·튜브·핀·축과 구멍)로 2,664파트 모델에서 관절 쌍은 **4개** 나온다. 레고의 관절은 볼·클립·힌지에 있고 그중 무엇도 이 의미의 커넥터가 아니다.

**② LDraw 자신의 프리미티브.** `joint8ball.dat`은 존재하고, **라이브러리 전체에서 5개 부품만 쓴다.** 볼 소켓은 6개. 대부분의 관절 부품은 형상을 직접 그린다. 읽을 게 없다.

남은 건 **부품 설명**이다 — 카테고리를 뽑는 것과 같은 출처고, 이유도 같다. 25,000개를 다 덮는 건 그것뿐이다. 규칙은 일부러 좁게 썼다. **이름이 Ball로 끝난다고 축구공을 관절로 잡으면 리깅이 좋아지는 게 아니라 아무도 못 보는 방식으로 틀린다.**

```
샘플 2,664파트 중 관절 포트 152개
  clip 77 · ball 27 · bar 20 · socket 20 · click hinge 8
```

#### 세그먼트를 세 번 고쳐 잡았다

**1차 — 닿으면 붙인다.** 결과: **세그먼트 1개, 관절 0개.** 빽빽한 모델에서 상자는 늘 겹치고, 볼 조인트 주변의 자잘한 부품이 **항상 관절을 우회해 다리를 놓는다.**

**2차 — 움직이지 않는 커넥터로만 붙인다.** 원칙적으로 옳다. 결과: 세그먼트 591개(한 부품짜리 379개), 관절은 **여전히 0개.** 트리를 루트 하나에서만 뻗었기 때문이다. 모델은 트리가 아니라 **숲**이다 — 조각마다 루트가 필요하다.

**3차 — 커넥터로 붙이고, 남은 낱개만 접촉으로 흡수한다.** 단, **완성된 덩어리 둘은 접촉으로 절대 합치지 않는다.** 이 제한이 안전의 전부다: 관절의 양쪽은 둘 다 덩어리라서 무엇도 다리를 놓을 수 없다. 그리고 **관절을 가진 부품은 접촉 흡수에서 제외한다** — 볼을, 그 볼이 도는 소켓에다 중간 부품을 통해 용접해버리기 때문이다.

```
36 세그먼트 · 0 관절   ← 관절 부품을 흡수시켰을 때
112 세그먼트 · 33 관절  ← 제외했을 때
```

#### 포즈는 모델이 아니다

`Pose`는 관절 id별 각도일 뿐이고 **모델은 작성자가 놓은 그대로 남는다.** 숫자 하나를 지우면 포즈가 사라지고, 사진용으로 구부린 모델도 여전히 만들어진 그대로 내보내진다. 회전은 **트리 순서로 누적**된다 — 어깨가 팔을 데려가는 이유다. 피벗은 **지금 있는 자리**로 부모 변환을 통과시켜 잡는다.

**Apply to the model**을 누르면 그때 파트에 써넣는다. 포즈된 파트는 전부 자유 변환이 된다 — **23도 굽은 팔은 더 이상 격자 위에 없고**, 아닌 척하면 조용히 반올림된다.

#### 정직하게 남는 것

관절 33개는 대부분 **클립 3~4개짜리 작은 것들**이다. 날개와 머리는 스터드로 고정돼 있어 관절이 아니다 — 그게 사실일 수도 있고, 힌지를 못 알아본 것일 수도 있다. 세그먼트가 112개인 것도 커넥터 커버리지가 86%라서다. **포즈 라이브러리와 관절 한계각은 아직 자리만 있다.**

### B.22 포즈 라이브러리·관절 한계각·선택 강조 `2026-09-14`

#### 라이브러리는 관절 번호로 저장하면 안 된다

관절은 **오토 리깅을 돌릴 때마다 새로 번호가 매겨진다.** 번호로 저장한 포즈는 모델이 바뀌는 순간 **남의 각도를 엉뚱한 관절에 얹는다.** 그래서 `NamedPose`는 **관절을 이루는 두 파트**로 저장한다 — 빌더가 손가락으로 가리킬 대상이 그것이다.

불러올 때 파트 쌍으로 관절을 찾고, **못 찾은 개수를 돌려준다.** 조용히 버리면 적용된 것처럼 보이는데 아닌 포즈가 남는다. 파트 순서는 뒤집혀 있을 수 있다 — 루트가 어디냐에 따라 어느 쪽이 부모인지 달라지므로 양방향으로 찾는다.

프로젝트에는 **스키마 6**으로 들어간다. 키는 파트 id가 아니라 **`parts` 배열에서의 위치**다. id는 불러올 때 새로 매겨지고 관절 번호는 리깅마다 바뀌지만, **파일 안에서의 순서는 왕복해도 그대로다.**

#### 한계각 — 관례지 측정값이 아니다

LDraw에는 관절이 얼마나 꺾이는지 적혀 있지 않고, 이 프로젝트에는 잴 방법이 없다. 할 수 있는 건 **부품 계열이 알려진 대로 시작해 빌더가 고치게 하는 것**이고, 문서와 UI가 그렇게 말한다.

| 계열 | 기본값 |
|---|---|
| Ball / Socket | ±45° (원뿔) |
| Click | ±180°, **22.5° 단위** |
| Clip / Bar / Turntable | 자유 |
| Hinge | 자유 — 부품마다 너무 달라 숫자를 주장할 수 없다 |

**22.5°만은 관례가 아니다.** 클릭 힌지는 한 바퀴에 열여섯 칸이고, 그게 "클릭"의 정의다.

클램프는 `Pose::set` 안에 있다 — 패널이 아니라. 파일에서 불러온 포즈나, 한계를 좁힌 뒤의 포즈가 **관절이 더는 허용하지 않는 각도를 들고 있을 수 없다.** 한계를 좁히면 현재 각도도 그 자리에서 다시 잡힌다. 안 그러면 슬라이더와 뷰포트가 서로 다른 말을 한다.

#### 선택은 보여야 한다

**관절은 부품이 아니라 자리다.** 어느 관절을 잡고 있는지 아는 유일한 방법은 **그게 무엇을 데려가는지 켜 보는 것**이다. 선택한 관절이 움직이는 파트 전부에 선택 하이라이트가 붙고, 뷰포트에 **피벗 십자와 회전축**이 그려진다. 볼 조인트에는 축을 안 그린다 — 하나를 그리면 그 축으로만 돈다고 주장하는 셈이다.

강조는 **POSE 탭에서만** 나온다. 만드는 중인 모델 위에서는 소음이다.

### B.23 회전축과 세그먼트 — 둘 다 틀려 있었다 `2026-09-14`

사용자가 **"힌지가 연결된 각도로 돌지 않고, 연결된 부품이 같이 움직이지도 않는다"**고 했다. 둘 다 사실이었고, 원인은 별개였다.

#### ① 축 — 두 파트의 중심을 잇는 선은 힌지선이 아니다

B.21의 축은 `중심b − 중심a`였다. 샘플의 실제 클립으로 재보니:

```
clip  axis -0.99, 0.00, 0.17   bar runs -0.00, 0.00, 1.00   dot +0.17
clip  axis  0.99, 0.00, 0.16   bar runs -0.00, 0.00, 1.00   dot +0.16
```

**거의 수직이다.** 그 축으로 돌리면 클립이 봉을 도는 게 아니라 **모델을 뚫고 지나간다.**

계열마다 잴 수 있는 것이 따로 있다:

- **클립은 봉을 중심으로 돈다** — 봉의 축은 봉 자신의 길이 방향이다.
- **힌지와 클릭**은 힌지선을 따라 마디가 엇물리므로, **두 파트가 공유하는 영역이 바로 그 방향으로 가장 길다.**
- **턴테이블**은 쌓인다. 그래서 공유 영역이 회전축 방향으로 **가장 얇다** — 모양이 반대니 규칙도 반대다.
- **볼**은 축이 하나가 아니다. 스토크 방향을 롤 축으로 제시하고 패널이 세 방향으로 돌린다.

측정 결과 **dot +1.00**. 클립 축이 봉과 정확히 일치한다.

#### ② 세그먼트 — 볼이 자기 팔을 두고 갔다

관절이 **1~4개 파트만** 움직였다. 볼 조인트는 **1개** — 볼 자신뿐이었다.

B.21의 규칙 **"관절을 가진 부품은 접촉 흡수에서 제외한다"**가 원인이다. 그 규칙은 볼이 소켓으로 다리를 놓는 걸 막았지만, **볼이 자기가 달고 있는 팔에 붙는 것도 같이 막았다.** 스터드로 용접된 짝이 없는 볼은 혼자 남는다.

정확한 형태로 바꿨다: **무엇도 한 관절의 양쪽을 같은 세그먼트에 넣을 수 없다.** 파트마다 자기가 어느 관절의 어느 쪽인지 들고 있고, 합치기 전에 확인한다. 볼은 자기 팔에 붙고, 소켓 쪽으로는 못 건너간다.

```
                 관절이 움직이는 파트 수
이전   ball 1 · clip 1~4 · 단일 파트 세그먼트 58개
이후   ball 111~148 · click 7~13 · clip 3~22 · 단일 파트 세그먼트 4개
       트리 깊이 2 → 3
```

두 수정 모두 회귀 테스트가 있다. 축 테스트는 **옛 답(중심선)이 새 답과 수직인 것까지** 확인한다 — 통과하는 방향이 하나뿐이어야 테스트가 일을 한다.

### B.24 암수가 어느 쪽인지가 규칙이다 `2026-09-14`

사용자가 스크린샷으로 짚었다: **"암수가 있으면 암은 고정이고 수가 움직이는 거다."** 그리고 **"오토 리깅할 때 세그먼트가 계속 바뀐다."** 둘 다 맞았다.

#### ① 크기로 고정할 쪽을 고르면 안 된다

B.21의 루트는 **가장 큰 세그먼트**였다. 빌더가 생각 없이 쓰는 규칙은 그게 아니다 — **소켓이 서 있고 볼이 움직인다.** 팔을 들 때 어깨가 따라 돌지 않는다.

크기 규칙은 **움직여야 할 쪽이 더 클 때마다 반대로 집는다.** 날개 달린 모델에서는 그게 대부분이다.

`Sex`를 붙였다. 볼과 봉은 정의상 수컷, 소켓과 클립은 암컷이다. 이름을 공유하는 계열(힌지·클릭·턴테이블)은 **설명이 말해준다** — `socket`·`ring`·`receptacle`이면 암, `pin`·`ball`이면 수, `base`·`bottom`이면 암, `top`이면 수.

관절 간선은 **한 방향만** 넣는다. 거꾸로 걸으면 소켓이 흔들리는데, 그게 애초에 막으려던 실수다. 그쪽으로만 닿는 조각은 그냥 **루트가 된다** — 숲에는 이미 루트가 많고, **루트 하나 더가 모델의 틀린 쪽을 돌리는 관절 하나보다 낫다.**

```
이전  ball joint가 Female 쪽을 59파트만큼 움직임
이후  ball·socket·bar 전부 Male 쪽이 움직임
      Female이 움직이는 건 (by size) 하나뿐 — 양쪽 다 자기가 뭔지 안 밝힌 클릭 힌지
```

양쪽 다 안 밝히면 크기로 정하고 **`anchored_by_size`로 그렇다고 말한다.** 패널이 목록에 `?`를 달고, 고른 관절에는 **"어느 쪽이 소켓인지 아무도 말하지 않아 큰 쪽을 고정했다"**고 경고한다. **틀린 쪽을 잡고 있을 가능성이 가장 높은 경우**라서 숨길 이유가 없다.

#### ② 리그가 가만히 있지 않았다

같은 모델을 세 번 리깅하면 **228 · 232 · 232 세그먼트**가 나왔다.

`HashMap`은 실행마다 버킷을 다른 순서로 내어주고, **유니온-파인드는 순서에 민감하다.** 접촉 흡수 패스가 그 순서대로 합쳐서 매번 다른 답이 나왔다. 셀 키를 정렬해서 돈다.

```
234 · 234 · 234 세그먼트, 26 · 26 · 26 관절
```

테스트가 같은 모델을 여덟 번 리깅해서 **세그먼트·루트·관절의 부모와 자식까지** 같은지 확인한다. **가만히 있지 못하는 리그는 포즈를 잡을 수 없다.**

### B.25 피벗은 관절 위에 있어야 하고, 사슬은 끊기면 안 된다 `2026-09-14`

#### ① 피벗이 관절에 없었다

피벗은 두 파트의 **풋프린트 박스**가 겹치는 자리의 중심이었다. 두 가지가 틀렸다.

**풋프린트에는 관절이 없다.** `Plate 1 x 2 with Ball Joint-8 on End`의 풋프린트는 플레이트 1×2다 — **볼은 그 안에 없다.** 서로 만나는 features를 담고 있지도 않은 상자로 만나는 지점을 계산하고 있었다.

**월드 정렬 상자는 회전한 파트보다 훨씬 크다.** 두 상자의 겹침은 **어느 파트도 실제로는 없는 영역**이다.

이제 **메시 박스**(피킹에 쓰려고 이미 넣어둔 것)를 파트의 변환으로 **기울여서** 쓰고, 만나는 지점은 각 상자의 꼭짓점을 상대 상자 안으로 끌어당겨 평균낸다.

```
측정: 관절 35개 중 34개가 양쪽 파트 형상 안에서 0.0 LDU
```

#### ② 사슬이 끊겼다

B.24에서 관절 간선을 **한 방향**으로만 넣었다. 소켓이 흔들리는 걸 막으려던 것이고, **다리를 끊어놨다.**

다리는 고관절·무릎·발목이 줄지어 있다. **무릎의 소켓이 허벅지가 아니라 정강이에 붙어 있으면** 그 한 방향 간선은 다리를 거슬러 위를 가리킨다. 허벅지에서 내려갈 길이 없어지고, 정강이는 자기 루트가 되고, **고관절을 돌리면 허벅지만 가고 나머지 다리는 남는다.**

**어느 쪽이 고정인지는 관절의 성질이 아니라 트리의 성질이다.** 루트가 어디냐에서 따라 나온다. 간선은 양방향으로 넣고, 걸을 때 **자기가 고정하는 관절을 먼저** 편다.

#### ③ 루트는 본체다

그러자 루트 선택이 드러났다. "관절을 가장 많이 고정하는 세그먼트"를 우선하니 **무릎이 뒤집힌 다리에서는 허벅지가 루트**가 됐다 — 고관절을 돌리면 골반이 움직인다.

순수 앵커(무언가를 고정하고 자신은 절대 움직이지 않는 세그먼트) 중에서 **가장 큰 것**이 루트다. **모델의 주된 질량이 서 있는 것**이고, 크기가 그게 무엇인지 말해준다.

회귀 테스트는 **무릎을 일부러 거꾸로 끼운 다리**를 쓴다 — 몸통 5파트에 고관절·무릎·발목. 고관절을 돌리면 **발까지 여덟 파트가 따라가고 몸통은 남는다.** 한 방향 간선으로 되돌리면 관절을 두 개밖에 못 찾고 실패한다.

```
사슬 복구 후: 관절 30 → 35, 트리 깊이 3, 세그먼트 234 (세 번 실행 모두 동일)
```

### B.26 세그먼트가 234조각으로 부서져 있었다 `2026-09-15`

사용자가 셋을 짚었다: **발의 일부만 움직인다, 날개를 움직이랬더니 몸이 움직인다, 연결된 방향대로 틸팅이 안 된다.** 앞의 둘은 같은 원인이었다.

#### 파편화가 원인이었다

B.24의 규칙 **"완성된 덩어리 둘은 접촉으로 절대 합치지 않는다"**는 안전했고, 모델을 **234조각**으로 남겼다. 상위 12개가 2,664파트 중 1,308개밖에 안 들고 있었다.

발은 전부 스터드로 붙어 있지 않다. 클립·봉·힌지로 잡힌 부분이 있고 그중 무엇도 여기서는 커넥터가 아니다. 그래서 발이 여러 조각으로 갈라졌고 **발목을 굽히면 발의 일부만 갔다.** 그리고 **몸이라고 부를 만큼 큰 세그먼트가 없으니** 날개가 루트가 되고 몸이 흔들렸다.

지킬 것은 **하나뿐이다: 무엇도 한 관절의 양쪽을 같은 세그먼트에 넣을 수 없다.** 합칠 때마다 세그먼트 전체에 대해 확인하므로 **접촉의 어떤 연쇄도 관절을 우회할 수 없다.** 크기 제한은 필요 없었다.

접촉 판정도 풋프린트가 아니라 **기울어진 형상 상자**로 바꿨다. 22° 돌아간 파트를 감싼 축정렬 상자는 파트보다 한참 크고, 그걸로 용접하면 닿지도 않는 것들이 붙는다. 여섯 면 방향의 분리축 검사를 쓴다 — 모서리 축은 빼서 "닿는다" 쪽으로 기운다. 용접에서는 그게 안전한 방향이다.

```
234 세그먼트 → 31.  상위 12개가 2,664 중 2,641을 든다.
```

#### 루트는 "소켓을 가진 것 중 가장 큰 것"이다

파편화를 고치자 루트 규칙이 드러났다. 두 후보를 모두 틀리게 써봤다:

- **그냥 가장 큰 것** — 몸이 움직인다. 2파트 어깨에 4파트 팔이면 팔이 루트가 되고, 팔을 들면 어깨가 흔들린다.
- **순수 앵커 우선** (무언가를 고정하고 자신은 안 움직이는 것) — 2,664파트 모델이 **81파트 브래킷**에 뿌리내리고 관절 하나에 **2,005파트**가 매달렸다. 몸도 어딘가에서는 볼 쪽이라 실격됐기 때문이다.

**무언가를 고정하기만 하면 후보**고, 그중 가장 크다. 관절 하나가 거꾸로 끼워졌다고 모델이 어디서 잡히는지가 바뀌지 않는다.

```
루트 584파트(몸) · 날개 관절이 568·576파트를 움직인다
```

#### 볼은 월드가 아니라 자기 스토크를 중심으로 돈다

볼 회전이 **월드 축 오일러 각**이었다. 관절이 어느 쪽을 보고 있느냐에 따라 "틸트"의 의미가 전부 달라진다 — **옆으로 끼운 볼은 앞으로 기울었다.**

이제 관절의 스토크에서 직교 기저를 만들어 **스토크를 가로지르는 스윙 둘과 스토크를 따라가는 트위스트 하나**로 돈다. 슬라이더 이름도 **Tilt · Swing · Twist**로 바꿨다.

### B.27 몸통을 지목할 수 있게 했다 `2026-09-15`

사용자: **"하나의 몸통에 여러 관절이 붙어 있으면 그 몸통이 모체여야 한다. 지금은 날개의 암과 수를 둘 다 움직인다."**

샘플에서 그 경우를 찾았다.

```
parent seg3 child seg2  | 47455 Male seg2 (163) <-> 44224 Female seg3 (584) ROOT
parent seg2 child seg11 | 14704 Female seg2 (163) <-> 14417 Male seg11 (413)
```

seg2는 **날개의 소켓을 들고 있으면서 자기도 자식**이다. 몸통의 클릭 관절을 돌리면 소켓까지 따라간다. **트리로는 맞고 보는 사람에게는 틀리다.**

#### 관절 수로 루트를 고르면 사슬이 끊긴다

사용자의 말대로 **"관절을 많이 고정하는 것"**을 크기보다 앞에 놓아봤다. 다리 한가운데가 무릎과 발목 둘을 고정하고 몸통은 고관절 하나만 고정하므로, **리그가 다리 중간에 뿌리내리고 고관절을 돌리면 골반이 움직인다.** 회귀 테스트가 바로 잡았다.

질량이 더 둔한 규칙이고, 살아남는 규칙이다.

#### 그래서 네 번째 추측을 만들지 않았다

**질량이 틀리는 곳에서는 어떤 규칙도 맞지 않는다.** 대신 지목하게 했다: 뷰포트에서 파트를 고르고 **Hold this part still**을 누르면 그 조각이 루트가 되고 트리 전체가 거기서부터 뻗는다. **Release**로 되돌린다.

`auto_rig_held(model, parts, welded, held)`. 지목한 파트는 다른 모든 순위를 이긴다. 모델에 없는 파트를 주면 아무것도 바뀌지 않는다.

### B.28 닿는 것은 붙는 것이 아니다 `2026-09-15`

사용자: **"맞닿아있다고 무조건 묶지 마라. 몸에 붙어있는 애를 왜 저렇게 잡나. 회전 방향도 틀린 게 있다. 자식 노드도 선택이 안 된다."**

#### 접촉 용접을 버렸다

B.26에서 **닿으면 붙인다**로 세그먼트를 만들었다. 틀렸다. 빽빽한 모델에서 **닿는 것은 붙는 것이 아니다** — 플레이트 위에 나란히 놓인 두 브릭은 한 면 전체가 닿지만 서로가 아니라 플레이트가 잡고 있다. 소켓은 자기가 돌릴 볼에도 닿는다. 그래서 **몸통에 볼트로 박힌 소켓이 스쳐 지나간 날개에 묶였다.**

레고 두 파트를 붙이는 건 **하나가 다른 하나 안으로 들어가는 것**이다. 스터드가 위 튜브로 들어가고 핀이 구멍으로 들어간다. 이제 커넥터를 자기 축으로 4 LDU 밀어 **상대 파트 형상 안에 1 LDU 이상 들어갔는지** 묻는다. 물리적 판정이고, 그냥 기대어 있는 파트에는 발동하지 않으며, **리셉터클을 못 뽑아낸 결합까지 찾아낸다.**

```
접촉 용접     30 세그먼트 — 너무 뭉침, 몸에 날개가 붙음
커넥터만      234 세그먼트 — 너무 부서짐, 발이 갈라짐
안으로 들어감  69 세그먼트 — 몸통 589, 날개 407·407 대칭
```

날개 둘이 **407 · 407로 같다.** 모델이 좌우 대칭이니 맞게 나온 것이다.

#### 회전 디스크는 납작한 축으로 돈다

`79505 Technic Rotation Joint Disk`는 **원판**이다. 클릭 관절 축을 **공유 영역의 가장 긴 방향**으로 잡고 있었는데, 원판에서는 그게 지름이다 — 납작하게 도는 대신 **모서리로 굴렀다.**

이제 공유 영역의 세 변을 비교한다. 두 변이 크고 하나가 얇으면 **원판**이니 얇은 축으로 돈다. 하나만 길면 **막대**니 긴 축으로 돈다. 턴테이블 규칙을 일반화한 것이다.

#### 자식 선택

관절 목록을 **트리로 들여썼다** — 관절이 사슬의 어디에 있는지가 무엇을 데려갈지를 말해준다.

그리고 **뷰포트에서 파트를 클릭하면 그 파트에 가장 가까운 관절이 선택된다.** 서른 줄짜리 목록에서 눈앞에 보이는 관절을 찾아 헤맬 이유가 없다.

### B.29 아무것과도 함께 움직이지 않는 130파트 `2026-09-15`

사용자: **"날개에 안 따라오는 애들이 있다. ball류 틸트 축이 이상하다."**

#### 재보니 130파트가 무엇과도 움직이지 않았다

세그먼트 69개 중 **30개가 섬**이었다 — 관절이 하나도 없는 루트. 날개가 움직여도 제자리에 서 있는다. 클립이나 봉으로 잡혀 있는데 그 결합을 읽지 못한 조각들이다.

**용접은 조각을 하나로 만들 뿐이고, 조각과 조각을 잇는 건 관절뿐이다.** 그래서 기준을 바꿨다: **관절이 없는 조각은 자기가 가장 깊이 파묻힌 것에 붙는다.**

이건 B.28에서 버린 접촉 용접과 다르다. 그건 **모든 쌍**에 대해 돌아서 몸통에 박힌 소켓을 스쳐간 날개에 넣었다. 이건 **달리 답이 없을 때만** 돌고, 여전히 관절을 가로질러 붙일 수 없다.

```
섬 30개 · 130파트  →  섬 0개 · 0파트
세그먼트 69 → 39, 몸통 660, 날개 414 · 414
```

날개가 여전히 **414 · 414로 대칭**이다.

#### 볼의 축은 목이지 두 파트의 중심선이 아니다

볼 조인트 축이 **두 파트 상자 중심을 잇는 선**이었다. 볼 부품은 대부분 볼이 아니다 — `Plate 1 x 2 with Ball Joint-8 on End`은 모서리에 혹이 달린 플레이트다. 그 선은 **목이 아니라 플레이트를 따라간다.**

피벗이 이제 정확하므로(B.25) 목을 실제로 잴 수 있다: **볼을 든 부품의 몸통 중심에서 피벗까지.** 샘플에서 그 목이 **21.6 LDU**다 — 노이즈가 아니라 실측이다.

### B.30 몸통·팔·다리는 추론할 게 아니라 읽을 것이다 `2026-09-15`

사용자: **"몸체라는 걸 잘 못 잡는다. 자잘한 것으로밖에 못 잡고 몸체·팔·다리 같은 큰 개념을 잡질 못한다. 모델을 불러올 때 그걸 인식하고 그걸 기반으로 만들어봐라."**

맞는 지적이고, 그 정보는 **이미 파일 안에 있었다.**

#### 작성자의 서브모델이 조각을 정한다

`.mpd`와 `.io`는 **이름 붙은 서브모델**로 지어진다. 모델을 만든 사람이 파트마다 어디 속하는지 직접 넣어뒀다. B.20에서 그걸 읽어 모델에 넣어놓고도, 리깅은 스터드와 클립으로 몸통을 **추측**하고 있었다.

**같은 서브모델의 파트는 한 조각이다** — 사이에 관절이 지나가면 거기서 갈린다. 세그먼트는 **가장 많은 파트가 온 서브모델의 이름**을 갖는다. 관절에 잘려나간 조각도 같은 이름을 유지한다. 날개와 날개끝은 만든 사람에게는 둘 다 날개다.

```
커넥터 추론    39 세그먼트, 몸통이라 부를 것 없음
서브모델 기반  25 세그먼트, 22 관절, 섬 0개
              414 · 414  "submodel group 1" / "submodel group 1_mirrored"  — 양 날개
```

이름은 Studio가 자동 생성한 것이라 "wing"이 아니라 "submodel group 1"이다. **파일이 그렇게 말하니 그대로 쓴다.**

**서브모델이 하나뿐인 모델에는 적용하지 않는다.** 그건 분해된 게 아니라 아무도 나누지 않은 모델이고, 그걸 "작성자가 전부 한 덩어리라고 했다"로 읽으면 손으로 만든 모델은 리깅이 불가능해진다.

#### 암수를 한 몸에 가진 부품

`79505 Technic Rotation Joint Disk with Pin and 2 Perpendicular Click Rotation Ring Sockets` — **핀과 소켓을 다 가졌다.** 규칙에서 "socket"이 먼저 걸려 암으로 읽었고, 그런 부품 둘이 맞물리면 어느 쪽이 고정인지 말할 게 없어 **크기로 떨어졌다.**

`Sex::Either`를 넣었다. 양쪽 단어가 다 나오면 **맞물린 상대의 반대**가 된다. 순수한 암을 만나면 수가 되고, 순수한 수를 만나면 암이 된다. 둘 다 Either일 때만 크기로 간다.

#### 패널이 이름을 말한다

관절 목록이 **관절 종류 대신 그것이 데려가는 조각의 이름**을 보여준다. `wing · 414 parts`는 찾을 만한 것이고 `ball · 414 parts`는 목록의 한 줄일 뿐이다. 고정된 조각도 이름으로 말한다 — "Held on submodel group 25 — 385 parts stay put".

### B.31 손잡이는 봉이고, 핀 구멍은 관절이다 `2026-09-15`

사용자가 화면의 한 부품을 가리켰다: **"이게 연결부로 인식이 안 되는 거임?"** 안 되고 있었다. 샘플에서 관절처럼 생겼는데 분류되지 않은 부품을 전부 뽑아보니 두 종류가 나왔다.

#### ① 손잡이는 봉이다

```
28 x 26047   Plate 1 x 1 Round with Horizontal Handle on Side
15 x 60478   Plate 1 x 2 with Handle on End
 6 x 48336   Plate 1 x 2 with Handle Type 2
 2 x 2540    Plate 1 x 2 with Handle
```

**51개 파트가 연결로 취급되지 않았다.** 클립은 손잡이를 봉과 똑같이 문다.

B.21에서 `handle`을 규칙에서 뺐다 — 문손잡이와 드라이버 손잡이와 맥주잔 손잡이까지 잡았기 때문이다. 이제 **부품이 벽돌류일 때만** 센다: 설명이 `Plate`·`Tile`·`Brick`·`Bar`·`Panel`로 시작할 때. 문과 드라이버는 그대로 빠진다.

#### ② 핀 구멍 결합이 용접도 관절도 아니었다

`welded_pairs`는 **움직이지 않는 것만** 고른다. 그리고 다른 무엇도 mating 표를 보지 않았다. 그래서 **핀이 구멍에 꽂힌 결합은 용접도 아니고 관절도 아니었다** — 그게 붙들고 있던 파트들은 마지막 그룹핑 규칙으로 떨어졌다.

`connect::turning_pairs`가 **도는 결합**을 뽑는다. 미끄러지기만 하는 것(축이 축구멍에 든 것)은 각도를 유지하므로 제외한다.

이것들이 **가장 좋은 관절이다.** 피벗도 축도 커넥터 자신의 것이다 — 상자에서 유추한 게 아니라 부품 형상에서 잰 값이다.

```
관절 22 → 42, 세그먼트 25 → 45, 섬 0개
```

### B.32 거꾸로 — 전체를 하나로 두고 관절에서만 자른다 `2026-09-15`

사용자가 방식을 지정했다: **"일단 전체를 하나로 묶고, 관절 부품이 있으면 거기서부터 다음 조각으로 인식해라. 사용자가 submodel을 제대로 안 나누는 경우가 많다."**

맞다. B.21부터 B.31까지의 규칙은 전부 조각을 **쌓아 올렸다** — 스터드에서, 서브모델에서, 커넥터에서. **하나도 빠짐없이 뭔가를 놓쳤고** 매번 모델을 파편으로 남겼다.

이제 반대로 한다. **모델은 하나로 시작하고, 자르는 것은 관절뿐이다.** 찾아내야 할 것이 없으므로 빠뜨릴 것도 없다.

- 붙어 있는 것은 전부 한 조각이다. 가장 깊이 겹친 것부터 합친다 — **얼마나 많이 공유하는지가 어느 쪽에 속하는지를 말한다.** 몸통에 깊이 박힌 소켓은 몸통이 먼저 가져가고, 스쳐 지나가는 볼에는 가지 않는다.
- **한 관절의 양쪽은 절대 같은 조각에 들어가지 않는다.** 어떤 접촉의 연쇄도 관절을 우회할 수 없다.
- 조각 하나를 고르면 **그 아래 매달린 모든 것이 함께 선택된다.**

**서브모델은 더 이상 조각을 정하지 않는다.** 대부분의 빌더는 나누지 않고, 아무도 만들지 않은 분해 위에 세운 리그는 아무것도 아닌 것 위에 세운 리그다. 서브모델은 **이름만** 준다 — 그게 가져갈 만한 부분이다.

```
서브모델 기반  25 세그먼트 · 22 관절
전체에서 자르기 21 세그먼트 · 19 관절 · 섬 0개
              몸통 1493 · 564 · 575
```

#### 이 작업 중에 rig.rs를 망가뜨렸다

편집 스크립트에서 잘라낼 구간의 끝 표지가 시작 표지보다 **앞에** 있었다. 빈 문자열을 치환 대상으로 넘긴 셈이고, 파이썬은 그것을 **모든 문자 사이에 삽입하라**는 뜻으로 읽는다. 2,090줄 파일이 138만 줄이 됐다.

삽입은 정확히 한 문자열의 반복이었으므로 **그 문자열을 전부 지워 원본을 그대로 되살렸다.** 커밋 이후의 리깅 작업을 하나도 잃지 않았다. 앞으로 슬라이스로 구간을 잡을 때는 **끝이 시작보다 뒤인지 먼저 확인한다.**

### B.33 관절이 19개만 남았던 이유 — 장부를 두 벌 쓴 대가 `2026-09-15`

B.32를 넣고 나서도 사용자가 스크린샷을 보냈다. **볼 관절 두 개를 가로지르는 파란 팔 전체가 한 조각으로 잡혀 있었다.** 몸통은 1,493개짜리 덩어리 하나였고, 마디는 나뉘지 않았다.

측정부터 했다. 모델 안에서 관절로 분류된 부품은 **203개**이고, 그중 **180개**가 이미 짝이 될 부품과 상자가 맞닿아 있다. 나머지 23개도 대부분 진짜로 멀리 떨어져 있다. 즉 **관절 후보는 충분히 찾아내고 있었다.** 그런데 리그에는 관절이 19개뿐이었다. 후보가 없는 게 아니라 **만들어진 관절이 다시 용접되어 사라지고 있었다.**

원인은 장부를 두 벌 썼기 때문이다.

세그먼트를 합치는 `try_union!`은 두 가지 일을 한다. 하나는 **어떤 조각이 어느 관절의 어느 쪽에 있는지**를 보고 관절을 가로지르는 합치기를 거부하는 것, 다른 하나는 합친 뒤 **그 장부를 옮겨 적는 것**이다. 장부는 union-find의 루트로 색인된다.

그런데 커넥터 관통 패스는 같은 판정을 **자기 안에서 다시 구현하면서 장부도 새로 만들어 썼다.** 그 패스가 부품들을 합치는 동안 바깥 장부는 갱신되지 않았고, 루트가 바뀐 항목들은 **더 이상 루트가 아닌 번호로 색인된 채 남았다.** 그 뒤에 오는 접촉 패스는 바깥 장부를 조회한다. 조회는 전부 빗나가고, 빗나간 조회는 "이 조각은 어느 관절에도 속하지 않는다"로 읽힌다. 가드가 통과시킨다. **관절이 용접되어 닫힌다.**

고친 것은 한 줄짜리 원칙이다. **판정과 장부는 한 벌만 존재한다.** 커넥터 패스도 `try_union!`을 쓴다.

```
             세그먼트   관절   섬   몸통
장부 두 벌      21      19    0   1493
장부 한 벌      71      69    0    569
```

팔은 마디마다 끊겼고, 몸통은 25개의 관절이 달린 하나의 덩어리가 되었다.

회귀 시험 `nothing_that_welds_may_lose_track_of_which_side_of_a_joint_it_is_on`은 이 결함의 모양을 그대로 세운다 — 커넥터가 전혀 없어서 접촉으로만 붙을 수 있는 매끈한 블록이 관절을 가로질러 놓여 있다. **옛 코드에서 실패하는 것을 먼저 확인했다:** 다섯 부품이 한 세그먼트가 되고 관절은 0개가 된다.

#### 0.3 LDU 때문에 갈라져 있던 절반

그러고도 뿌리가 둘이었다. 두 번째 뿌리는 577개 부품이고, 첫 번째 뿌리의 어떤 부품과도 상자가 겹치지 않는다. 가장 가까운 두 부품 사이는 **0.3 LDU — 0.12 mm**다.

실제 부품의 끼움 여유보다 한참 작다. 맞닿도록 만든 것이 맞닿게 나오지 않았을 뿐이다. 접촉 판정에 **0.5 LDU의 피부**를 주었다.

```
피부 없음   68 세그먼트 · 67 관절 · 뿌리 2 · 2087 + 577
피부 0.5   68 세그먼트 · 67 관절 · 뿌리 1 · 몸통 570
```

세그먼트 수와 관절 수는 그대로이고 **모델만 하나로 붙었다.** 피부는 붙일 것을 붙이는 데만 쓰였고 아무것도 더 삼키지 않았다.

측정 도구 둘을 남긴다. `joint_pairs` 예제는 짝이 될 부품이 있는데도 붙지 않은 관절 부품을 거리순으로 세고, `two_roots` 예제는 뿌리가 여럿일 때 그 뿌리들이 서로 얼마나 떨어져 있는지를 말한다.

### B.34 리깅 설계서 반영 — 관절은 부품이 아니라 간선이다 `2026-09-15`

사용자가 `litor_rigging_architecture.md`(v0.1, 36절)를 주고 반영을 지시했다. 먼저 **이미 맞는 것과 없는 것을 갈라야** 했다.

#### 핵심 알고리즘은 이미 그것이었다

설계서의 마지막 한 문장은 이렇다.

> **Joint-to-Joint traversal을 하지 말고, articulated edge를 제거한 뒤 rigid connected components를 계산한다.**

B.32에서 사용자가 지시한 방식이 정확히 이것이고, B.33에서 그것이 실제로 동작하게 만들었다. §6(관절 부품에서 멈추지 말 것), §8(articulated 제외 후 union), §9(component = body), §10(union-find 권장), §20(의사코드), §35(예시) — 전부 현재 `auto_rig_edited`가 하는 일 그대로다. §15(모델 그룹 ≠ 리지드 바디)도 B.32에서 이미 처리했다. **다시 쓸 것이 없었다.**

설계서 §34의 자가진단 여섯 항목도 전부 통과한다: 관절은 부품 속성이 아니고, 관절 부품에서 탐색을 멈추지 않고, rigid/articulated를 나누고, 커넥터의 소유 부품을 알고, 연결을 트리로 가정하지 않고, joint-to-joint BFS를 쓰지 않는다.

#### 없던 것 1 — 사용자가 고칠 수단 (§22, §24, §25)

자동 리깅은 **아무도 주석을 달지 않은 모델을 읽는 일**이고, 읽기는 틀릴 수 있다. 지금까지 그 말을 되받을 방법이 루트 지정 하나뿐이었다.

`RigEdits`를 넣었다. 그런데 설계서가 나열한 여덟 가지 조작(Merge / Split / Create Joint / Delete Joint / Change Type / Pivot / Axis / Limit) 중 **둘은 만들지 않았다.** Merge Bodies와 Split Body다. 만들 필요가 없기 때문이다.

**관절이 부품이 아니라 간선이라면**(설계서 §3, 이 프로젝트의 B.32), 간선을 하나 **넣으면** 그것이 지나는 덩어리가 저절로 둘로 갈라지고, 간선을 하나 **빼면** 두 덩어리가 저절로 하나가 된다. Split과 Merge는 별도의 기계장치가 아니라 Cut과 Weld를 반대편에서 읽은 것이다. 세그먼테이션 코드는 사용자가 개입했다는 사실조차 모른다.

```
cut   : 손으로 낸 관절.  지나는 덩어리가 갈라진다.
weld  : 이 관절은 안 움직인다. 두 덩어리가 합쳐진다.
bond  : 아무것도 잇지 않는 두 부품을 손으로 붙인다.
tuning: 종류 · 피벗 · 축 · 한계각을 항목별로 덮어쓴다.
```

**부품으로 키를 잡는다.** 세그먼트와 관절은 재계산할 때마다 새로 번호가 매겨지므로, 번호로 보관한 수정은 다음 리빌드에서 엉뚱한 관절에 얹힌다. 포즈 라이브러리가 부품 쌍으로 키를 잡는 것과 같은 이유다. 모델에서 사라진 부품을 가리키는 수정은 리빌드마다 조용히 버린다.

`bond`도 `try_union!`을 통과한다. 즉 **손으로 붙이는 것조차 관절을 가로지를 수 없다.** 관절을 없애고 싶으면 `weld`라고 말해야 한다 — 시험 `a_bond_still_cannot_weld_a_joint_shut`가 그것을 지킨다.

스키마 7이 이것을 저장한다. 집합과 맵은 정렬해서 쓴다: 같은 프로젝트를 두 번 저장하면 두 개의 다른 파일이 나오기 때문이다.

#### 없던 것 2 — 검사 (§21)

설계서가 요구한 네 가지 검사를 `RigCheck`로 내놓는다. 그런데 첫 측정에서 **loops가 81**로 나왔다. 샘플이 잃어버린 자유도가 81개라는 뜻이 되는데, 그건 사실이 아니다.

두 가지가 한 숫자에 뭉쳐 있었다.

- **이미 이어진 두 덩어리를 또 잇는 관절.** 너클이 둘인 경첩, 클립 네 개로 붙은 날개. 자유도는 하나뿐이고 컨트롤도 하나면 맞다. **잃은 것이 없다.**
- **세 덩어리 이상을 도는 진짜 고리.** 포즈는 트리를 걷으므로 이건 정말로 제공할 수 없는 자유도다.

갈라놓으니 이렇게 나온다.

```
겹친 관절 62 · 진짜 고리 19 · 용접되어 닫힌 관절 0 · 뿌리 1 · 섬 0
```

62는 알릴 일이지 경고할 일이 아니고, 19는 경고할 일이다. **한 숫자로 뭉뚱그리면 둘 다 거짓말이 된다.**

#### 없던 것 3 — 눈으로 보는 리그 (§23, §33)

덩어리마다 다른 색을 칠하는 토글과, 관절 **전부**의 피벗·축을 그리는 토글. 색상은 황금각으로 색상환을 돌린다 — 이웃한 번호가 멀리 떨어지는 유일한 규칙이고, 리그에는 덩어리가 예사로 일흔 개 있다.

이게 없으면 잘못 묶인 곳을 **찾을 방법이 슬라이더를 끌어 보는 것뿐**이다. 두 덩어리가 다른 색이면 틀린 것이 즉시 보인다.

#### 만들지 않은 것과 그 이유

- **§18 Option B — 질량중심 기준 루트.** Option A(가장 큰 덩어리)와 Option C(사용자 지정)가 있고, 질량중심은 세 번째 추측이다. B.31에 적었듯 **질량이 틀리는 곳에서는 네 번째 규칙도 틀린다.** 사용자가 손으로 찍는 것이 답이다.
- **§31 증분 갱신.** 설계서 자신이 "초기 버전에서는 전체 재계산으로 시작해도 된다"고 적었다. 2,664개 부품 전체 리깅이 **68 ms**다. 고칠 것이 없다.
- **§29 Joint Load.** 물리 쪽이고 이번 범위가 아니다.
- **§4의 `Connection` / `Connector` 구조체로의 리팩터링.** 그 정보는 이미 `connect.rs`와 `rig.rs` 안에 그대로 있다. 이름을 설계서와 맞추는 것 말고 얻는 것이 없어서, 얻는 것이 생길 때 하기로 한다.

#### 고아 처리 패스에도 장부가 두 벌 있었다

B.33에서 고친 것과 **똑같은 형태**가 마지막 패스에 하나 더 있었다. 그 패스는 맨 마지막이라 뒤에서 읽는 사람이 없어서 무사했을 뿐이다 — 설계가 아니라 운이다. `try_union!`으로 바꿨다. **이제 장부는 한 벌뿐이다.**

측정: 68 덩어리 · 67 관절 · 섬 0 · 뿌리 1, 그대로.

### B.35 닿음 ≠ 연결 — 확정된 결합만 리그에 들어간다 `2026-09-15`

사용자 진단: **"맞닿아 있음"과 "실제로 커넥터가 체결됨"을 같은 것으로 취급해서** 몸통처럼 암/수 커넥터가 밀집된 곳에서 연결되지 않은 부품이 한 덩어리로 합쳐진다. 개정 요구는 세 불변식 — **touching ≠ connected, connector exists ≠ joint exists, nearby ≠ mated** — 과 파이프라인 `후보 → 검증 → 확정 연결 → 부품쌍 집계 → rigid/articulated → union / joint`.

#### 먼저 잰 것

**스터드 결합은 오탐 원인이 아니었다.** 2 LDU 안의 수-암 스터드 쌍 4,048개의 축 내적이 **전부 −1.000**이다. 거리 기준만으로도 이미 정확했다. 축 검사(`MIN_ALIGNMENT` 0.98, 약 11°)와 점유(튜브 하나에 스터드 하나)를 넣었고, 이 샘플에서는 아무것도 바꾸지 않는다 — 규칙이 틀려서가 아니라 조밀한 곳에서의 보험이다.

**관절 부품 쌍은 오탐 원인이었다.** 상자가 겹치는 상보적 관절 부품 쌍 124개의 삽입 깊이(한 부품의 표면 표본이 다른 부품의 상자 안으로 들어간 최대 깊이)를 쟀다.

```
깊이 ≥ 4 LDU   99
깊이 2–4       0     ← 완전히 빈 구간
깊이 < 2       25
```

기준선 `MIN_INSERTION = 3.0`을 빈 구간 한가운데 그었다. 떨어져 나간 것을 보면 사용자 진단이 그대로 보인다.

- `93571` Constraction 커넥터에는 소켓이 **두 개 나란히** 있다. 볼 `#1383`은 `#1789`에 깊이 9.99로 들어가 있고, 옆 소켓 `#1791`에 대해서는 −9.36이다. **예전에는 둘 다 관절이었다.**
- 클릭 힌지는 디스크 `79505`가 핀 두 개와 빔에 각각 13–23 LDU 들어간다. 그런데 핀 `47455`와 빔 `44224`는 서로 −3.00 — 둘 사이에 디스크가 있어서 **서로 맞물린 적이 없다.** 예전에는 이것도 관절이었다.

표면 표본은 정점만으로는 부족했다. **원기둥은 정점이 양 끝에만 있어서** 클립 한가운데를 지나는 바의 정점은 클립 상자 안에 하나도 없다. 삼각형 무게중심과 모서리 중점을 더했다.

#### 접촉을 완전히 빼면 — 측정

사용자 안대로 접촉을 리그 그래프에서 **완전히** 빼고 확정 커넥터만으로 묶어 봤다.

```
어떤 확정 결합에도 없는 부품   371 / 2,664  (14%)
확정 커넥터만의 강체 조각       587  (그중 단일 부품 371)
```

가장 많은 것: `Slope Brick Curved 2 x 1 with Cutout` 69개, `Plate 1 x 1 x 0.667` 30개, `Tile 3 x 2 with Angled End` 20개. **라이브러리가 이 부품들을 커넥터 프리미티브 없이 그렸다.** 코드 입장에서 이것들은 떠 있다. B.21–B.31에서 떠 있게 두는 것을 이미 해 봤고, 날개가 움직일 때 그 자리에 남았다.

그래서 접촉은 **지우지 않고 가뒀다.**

#### 접촉이 들어갈 수 있는 유일한 자리

확정 연결(강체 + 관절)로 이어진 가장 큰 그래프 성분을 **모델 본체로 한 번 정한다.** 거기에 **아무것으로도 이어지지 않은 조각만** 자기가 가장 깊이 파묻힌 부품 **하나에 한 번** 붙는다.

- 본체는 절대 손을 뻗지 않는다.
- 떨어진 조각은 한 번만 뻗는다.

그러면 각 조각의 선택은 나가는 간선 하나짜리 숲을 이루고, **이미 연결된 두 조각이 접촉의 연쇄로 합쳐지는 일은 구조적으로 불가능하다.** 모든 부착은 `LinkVerdict::Inferred`로 기록되고 세어지고 따로 칠해진다. 추측이고, 추측이라고 말한다.

본체는 매 라운드 다시 고르지 않는다. 다시 고르면 부착으로 커진 덩어리가 본체 자리를 차지하고, 옛 본체가 손을 뻗는 쪽이 되어 **연결된 두 조각이 접촉으로 합쳐진다** — 이 패스가 절대 하면 안 되는 바로 그 일이다.

#### 부품쌍 집계

같은 두 부품이 볼과 스터드로 동시에 이어져 있으면 **스터드가 이긴다.** 볼트로 고정된 볼 관절은 안 움직인다. `check.locked`로 센다. 손으로 한 bond도 강체 간선이므로 같은 규칙을 따른다. 손으로 한 cut은 반대로 강체 간선을 **덮어쓴다** — 빌더는 모델을 보고 있고 라이브러리의 커넥터는 그렇지 않다.

강체 union에서 관절 가드는 뺐다. 확정 연결만 들어오는 지금은 **벽돌이 정말로 관절 양쪽을 붙잡고 있다면 관절은 정말로 닫힌 것**이고, 검사가 그렇게 보고한다.

#### 결과

```
                 B.34(접촉 flood)   B.35(확정 연결)
조각                  68               83
관절                  67               82
겹친 관절             62               10
진짜 고리             19                1
뿌리 / 섬            1 / 0            1 / 0
몸통                 570              447
거부된 관절 후보       —               47
잠긴 관절              —                8
접촉 부착              —         528회 · 2,222 부품
```

**고리가 19에서 1로, 겹친 관절이 62에서 10으로** 줄었다. 거짓 관절이 만들던 가짜 평행 간선과 가짜 고리가 사라진 것이다.

그리고 **접촉 부착이 2,222 부품**이라는 숫자를 숨기지 않는다. 확정 연결로 본체에 이어지는 것은 모델의 **17%뿐**이고 나머지는 접촉으로 달려 있다. 이것은 알고리즘의 한계가 아니라 **라이브러리 커넥터 데이터의 한계**이고, 이 모델(Studio 비공식 부품 다수)에서 특히 크다. 개선 경로는 접촉 규칙을 다듬는 것이 아니라 **커넥터를 더 많이 읽어 내는 것**이다 — 커브드 슬로프의 튜브, 1 x 1 x ⅔ 플레이트의 스터드.

#### 시험

- `touching_never_joins_what_connections_already_hold` — 몸통에 소켓 둘, 팔 둘, 두 팔의 바깥 벽돌이 맞닿음. 새 코드: 조각 3 · 관절 2. **옛 코드에서 먼저 돌려 실패를 확인했다:** 조각 2 · 관절 1 — 한 팔에 어깨 둘.
- `a_joint_part_beside_its_mate_is_not_a_joint`, `a_joint_also_held_by_studs_does_not_move`, `a_bond_on_a_joint_locks_it`, `a_piece_held_by_nothing_confirmed_is_attached_and_says_so`
- 커넥터: `near_is_not_mated`, `a_tube_takes_one_stud`, `a_stud_in_a_tube_is_a_connection`, `a_pin_hole_is_a_line_so_either_end_will_do`

테스트 대역의 관절 부품에는 **각 면 중앙에서 6 LDU 튀어나온 돌기**를 줬다. 볼은 플레이트 위로 솟아 있고 바는 클립을 관통한다 — 그 돌기가 짝 부품 안으로 들어가는 것이다. 돌기 없는 볼·소켓(6, 7)은 맞닿기만 할 수 있는 부품이다.

#### 안 한 것

- **커넥터 볼륨(구·원기둥·캡슐), 커넥터별 반경, 삽입 길이.** 선언 커넥터는 점과 축뿐이고 길이가 없다. 스터드는 이미 정확하므로 지금 이득이 없다. 핀(`Technic Pin with Friction and Slots` 11개가 어느 구멍과도 안 맞음)에서는 이득이 있을 것이고, 그때 추출기에 길이를 넣는다.
- **Confidence 점수 (0.35·위치 + 0.30·방향 + …).** 가중치를 잴 방법이 없다. 재지 못한 가중치는 측정의 옷을 입은 추측이다. 대신 검증 단계마다 통과/거부와 **실측값**(거리, 정렬, 깊이)을 남긴다.
- **Ball / Clip / Hinge를 커넥터 종류로.** B.4대로 라이브러리가 선언하지 않는다. 부품 설명으로 찾은 포트 + 삽입 깊이 검증이 그 자리를 대신한다.

### B.36 커넥터를 더 읽어 내기 — 소켓은 스터드가 있는 곳에 있다 `2026-09-15`

B.35는 접촉 부착이 **2,222 부품**이라는 숫자를 남겼고, 개선 경로는 커넥터를 더 읽어 내는 것이라고 적었다. 사용자 지시: "커넥터 추출 늘리는 거 ㄱㄱ".

#### 무엇이 연결을 못 찾았는지 — 먼저 잰 것

접촉만으로 붙은 528곳마다 두 부품 사이의 가장 가까운 호환 커넥터 쌍을 봤다.

```
가장 가까운 쌍이 2 LDU보다 멂     413   (대부분 8–20 LDU)
호환 종류가 아예 없음(튜브-튜브 등) 83   ← 진짜로 맞닿기만 한 것
커넥터가 하나도 없는 부품           25   (Constraction 팔다리, 새 날개)
정렬됨, 점유에 밀림                  7
```

**413곳이 핵심이었다.** 스터드는 선언 프리미티브라 정확하다. 틀린 쪽은 **받는 쪽** — `receptacles::derive`가 부품 하나씩, 바닥면 아래 격자를 깔고 공동이 열린 격자점마다 튜브를 만든다. 부품이 상자가 아니면 그 추측이 빗나간다. 커브드 슬로프의 튜브는 옆으로 정확히 4.0 LDU, 홈 있는 타일은 7.8 LDU 어긋나 있었다.

#### 스터드 삽입 — 추측 대신 보기

소켓 위치를 더 잘 추측하는 대신, **어떤 튜브와도 짝이 안 된 스터드마다 그것이 무엇 안에 들어가 있는지 형상으로 묻는다.** 스터드 높이의 중간이 다른 부품 상자 안에 있으면 그 부품의 삼각형에 광선을 쏜다.

- **천장:** 스터드 축 방향으로 첫 면이 3.3–24 LDU 위에 있어야 한다. 더 가까우면 스터드 자리에 재료가 있는 것 — 겹침이지 결합이 아니다.
- **둘레:** 축에 수직인 8방향 중 **2방향 이상**에서 5–10 LDU 안에 벽이나 튜브가 있어야 한다. 1 x 1의 네 벽, 2 x 4의 대각선 튜브.

**보정부터 했다.** 튜브와 이미 확정 짝인 스터드 3,971개에 같은 검사를 돌려 같은 부품을 고르는지 봤다.

```
같은 부품        3,884   97.8%
다른 부품           47    1.2%   (거의 전부 커브드 슬로프 — 격자 튜브가 의심스러운 바로 그곳)
찾지 못함           40    1.0%
```

확정 짝이 있는 스터드에는 이 검사를 쓰지 않으므로 불일치는 결과를 바꾸지 않는다. 짝 없는 스터드에서 **1,039곳**을 새로 찾았다. `LinkKind::Inserted`("stud inside (measured)")로 따로 기록해 WHY에서 구분된다.

#### 핀과 축 — 점이 아니라 선

핀/축과 구멍을 쟀더니 **축에서 벗어난 거리가 전부 0.00 LDU**, 축 방향으로는 1–30 LDU 떨어져 있었다. 핀은 반쪽의 가운데에, 축은 끝에, 구멍은 구멍 가운데에 기록되므로 "2 LDU 이내"는 **결코 참이 될 수 없었다.** 모델의 절반을 잇는 핀을 아무것도 보지 못하고 있었다.

핀/축을 **그 부품이 차지하는 선분**으로 본다. 같은 부품의 같은 종류 커넥터 중 한 직선 위의 것들을 묶고, 핀은 양끝으로 11 LDU(반 스터드 + 여유), 끝이 둘인 축은 그 사이, 끝이 하나뿐인 축은 안쪽으로 2 스터드까지. 구멍이 그 선 위(1 LDU)에 있고 선분 안에 있으면 결합이다.

점유도 고쳤다. 처음에 핀 선분 하나가 구멍 **하나**만 가질 수 있었고, 그래서 두 벽돌을 잇는 모든 핀이 한쪽 벽돌만 잡았다. **핀은 반쪽마다 구멍 하나, 축은 길이만큼 여럿.**

#### 핀이 만든 새 문제와 두 규칙

핀을 찾자 핀이 관절이 됐고(구멍 속 핀은 돈다), 곧바로 **관절 하나가 2,087 부품을 움직였다.** 부품 쌍 단위로 찾은 관절이 실제로 조각이 움직이는 방식과 다르기 때문이다. 둘 다 샘플에서 먼저 보고 썼다.

1. **핀은 조각이 아니다.** 두 벽돌 구멍에 꽂힌 핀은 관절 둘 — 핀↔벽돌A, 핀↔벽돌B — 로 발견되고, 그대로 두면 핀 하나가 두 관절 사이의 1부품 조각이 된다. 두 벽돌은 핀을 축으로 **한 번** 돈다. 그래서 강체로 잡힌 게 없고 한 직선 위에서 두 곳 이상 도는 부품은 첫 핀 구멍 쪽에 붙이고 나머지를 관절로 남긴다. 클릭 회전 핀처럼 한쪽이 클릭 포트인 경우도 같은 규칙이다 — 클릭 축은 상자에서 추측한 것이라 믿지 않고, **측정된 핀 축 위에 클릭의 위치가 있는지**로 판단한다. 아무것도 잡지 않고 구멍 하나에서만 도는 막대 모양 부품(돌기만 하는 핀)도 구멍 쪽에 붙인다.
2. **같은 두 조각이 서로 다른 선 위의 두 곳에서 이어지면 움직일 수 없다.** 너클 둘인 경첩은 한 선 위라 돈다(B.34의 "겹친 관절"). 한 스터드 떨어진 핀 둘은 스터드만큼 단단하다. 병합이 새 쌍을 만들 수 있으므로 변화가 없을 때까지 반복한다. 추측 축(클립·클릭)끼리는 **두 관절의 위치를 잇는 선**이 그 축이다 — 추측 축만 쓰면 회전 디스크 양쪽의 클릭 핀이 잠겼다.

기존 시험 `a_hinge_found_twice_is_not_a_lost_degree_of_freedom`은 두 클립-바 쌍을 **평행한 다른 선**에 두고 "한 경첩"이라고 주장하고 있었다. 새 규칙이 그것을 잠금으로 판정했고, 물리적으로 그게 맞다. 픽스처를 바의 선 위로 옮기고 원래 배치는 `two_hinges_on_different_lines_hold_the_pieces_still`로 옮겼다.

#### 뿌리 — 몸통은 가운데에 있다

토르소가 확정 연결이 없는 이음새에서 둘로 갈라지자 **가장 큰 조각이 날개**가 됐고, 토르소가 날개에 매달려 관절 하나가 2,083 부품을 들었다.

무게와 상관없이 매달리는 것은 팔다리다. 몸통에서는 어느 관절 하나도 모델 대부분을 들지 않는다. 그래서 **어떤 관절 하나가 ⅔ 넘게 드는 곳은 뿌리가 될 수 없다.** 그 조건을 통과한 곳 중에서 기존 규칙(소켓 쪽, 크기)이 고른다. 정확한 중심만 쓰면 두 조각짜리 모델에서 항상 무거운 쪽이 뿌리가 되어 "소켓은 가만히" 규칙을 덮어썼다.

#### 결과

```
                  B.35    B.36
조각                83      84
관절                82      83
접촉 부착         528회    109회
접촉 부착 부품    2,222   1,271
잠긴 관절            8      26
진짜 고리            1       3
가장 무거운 관절  —      722  (한때 2,087)
뿌리              토르소   토르소
리깅 시간         71 ms   331 ms
```

**접촉에 기대는 부품이 2,222 → 1,271로 줄었다.** 여전히 48%다.

#### 남은 것 — 솔직하게

- **`group 13`(329부품)이 두 다리 사이에 볼로 매달려 있고 토르소와 전혀 맞닿지 않는다.** 토르소 → 목/꼬리 체인(`group 24`) → 클립 → `group 21` → 핀 → `group 20` → 다리 → `group 13` 순으로 달렸다. 발(`group 20/21`)을 거쳐 골반에 가는 경로는 틀려 보이지만, 모델을 보지 않고는 어디가 틀린지 가를 수 없다. 사용자 확인이 필요하다.
- 리깅이 **331 ms**로 느려졌다. 스터드 삽입이 130 ms, 결합 매칭이 60 ms. 결합 매칭은 한 번만 하도록 이미 줄였다.
- 볼 삽입, 클립-바 삽입은 여전히 부품 상자 기준(B.35)이다. 커넥터 볼륨은 아직 없다.

### B.37 리그를 눈으로 보다 — 접촉은 같은 어셈블리 안에서만 `2026-09-16`

사용자: "지금 제대로 작동을 안함. 몸통이나 이런 부분이 각각 잡히고, 팔 위를 잡으면 아래도 잡히고. 이번 한번으로 무조건 제대로."

B.35·B.36의 모든 규칙은 숫자를 보고 골랐고, **모델을 본 적이 없었다.** 그래서 먼저 보게 만들었다. `rigview` 예제가 리그를 네 방향에서 PNG로 그린다 — 조각별 색, 작성자의 서브모델별 색, 정면, 측면. 첫 장을 보자마자 두 발이 한 색이었다.

#### 발 두 개가 한 조각이었던 이유

`piece_of` 예제가 조각을 서브모델별로 분해한다: 조각 "13"(329) = 서브모델 13(165) + 14(140) + 15 + 4. 둘을 잇는 링크는 **딱 하나**, `Plate 1 x 3 #1915 ↔ #2063`, 접촉 부착(inferred). B.35의 "아무것도 안 잡는 조각은 가장 깊이 파묻힌 곳에 한 번 붙는다"가 오른발을 왼발에 붙였다.

왜 다리가 "아무것도 안 잡는 조각"이었나. 확정 연결만으로 만든 성분 중 가장 큰 것은 **날개**(556)였고 토르소는 261로 파편이었다. 본체가 날개였고, 토르소·다리·팔이 전부 "떠 있는 조각"으로 접촉에 매달렸다. 그 다음 다리 사슬(허리 소켓 20 ↔ 허벅지 6)은 볼 관절이 **둘**이라 잠겨(locked) 있었다 — 40 LDU 떨어진 두 볼을 "서로 다른 관절 둘"로 읽었다.

#### 네 가지 고침

1. **접촉은 같은 어셈블리 안에서만 잇는다.** 같은 서브모델에 있는 두 부품이 맞닿으면 함께 만든 것이다. 다른 어셈블리의 부품끼리 맞닿은 것은 그냥 만난 것이다. 서브모델을 안 나눈 모델은 어셈블리 하나라 B.32 규칙 그대로다. 관절 양쪽은 여전히 절대 합쳐지지 않는다(B.33의 가드를 되살렸다). **포함하는 어셈블리**까지 허용해 봤더니 최상위에 놓인 85개 부품이 모든 것을 포함하므로 날개와 토르소가 그것을 통해 붙었다 — 정확히 같은 어셈블리만.
2. **일직선의 볼 둘은 경첩이다.** 소켓 둘에 볼 둘이 들어간 허리는 두 볼을 지나는 선을 축으로 도는 경첩이다 — 자유도 하나. 두 볼 피벗을 잇는 선에 모든 피벗이 2 LDU 안에 있으면 `Port::Hinge`, 피벗은 중점, 축은 그 선. 날개 관절 하나도 같은 구조였다.
3. **떠 있는 조각은 본체에만 붙는다.** 떠 있는 조각끼리 붙는 것을 허용하면 오른발이 왼발에 붙는다. 본체에 닿지 않는 조각은 이웃이 먼저 붙을 때까지 기다린다.
4. **어디에 붙는지는 겹친 부피가 정하지 않는다.** 기울어진 부품의 세계 정렬 상자는 실제보다 훨씬 커서, 나란한 두 발의 "겹침"이 11,000 LDU³였다. 우선순위는 (a) 한쪽의 커넥터가 다른 쪽을 **향해** 2.5 LDU 안에서 멈춘 곳, (b) 어느 한쪽이 **관절 부품**인 곳 — 떠 있는 팔다리는 경첩 판이 스터드로 안 붙어서 떠 있는 것이므로, 경첩 판이 그것이 속한 자리다 — (c) 그 다음에야 겹침. 두 번째 다리는 자기 경첩 판(`48336 #1382`, 토르소의 클립 둘에 물린 바 손잡이)에서 0.3 LDU 떨어져 있었고, 첫 번째 발과는 크게 겹쳐 있었다.

#### 결과

```
                   B.36      B.37
조각                 84        63
관절                 83        62
접촉 부착 부품     1,271     1,115
뿌리               토르소    토르소
가장 무거운 관절    722       579 (날개)
리깅 시간          331 ms    110 ms
```

트리가 메카가 됐다. 토르소(416) → 날개 안쪽(27/26) → 날개 바깥(1/1_mirrored, 볼 둘 경첩) · 어깨(3/3_mirrored) → 팔뚝(9/10) → 손(12/11) · 허리(21) → 골반 소켓(20) → 허벅지(6, 볼 둘 경첩) → 발(13/14, 볼). 정면 렌더가 작성자의 서브모델 색 배치와 일치한다.

세 발 사이의 접촉 부착 1,115 부품은 대부분 날개 깃털(6부품 조각 44개)과 라이브러리에 커넥터가 없는 부품들이고, 이제는 같은 어셈블리 안에서 붙는다. `LinkVerdict::Touching`으로 따로 표시된다.

#### 시험

- `two_balls_in_a_row_are_a_hinge` — 소켓 둘 + 볼 둘, 60 LDU 떨어짐: 조각 2, 관절 1, 축은 두 볼을 잇는 선.
- `touching_never_joins_what_connections_already_hold` — 두 팔을 **각각의 어셈블리**로 옮겼다. 한 어셈블리 안에서는 이제 맞닿으면 붙는 것이 규칙이고, 그건 사용자가 B.32에서 지시한 그대로다.
- `a_piece_held_by_nothing_confirmed_is_attached_and_says_so` — 같은 어셈블리면 `Touching`, 다른 어셈블리면 `Inferred`로 세어진다.

`rigview`, `piece_of`, `tree`, `touching`, `near_point`, `stud_probe`, `submodels` 예제를 남긴다. **숫자만 보고 규칙을 고르지 말 것** — 이번의 네 가지는 전부 그림을 보고서야 찾았다.

### B.38 다섯 가지 지적 — 떠 있는 조각은 어디에 붙는가 `2026-09-16`

사용자: (1) 살짝 충돌만 한 부품이 묶임 (2) 팔 하나가 제대로 안 묶임 (3) 발을 움직이면 같이 가야 할 것이 안 감 (4) 연결 안 된 부분을 인식 못 하고, 근처면 자동으로 옮겨 줬으면 (5) 로딩 안 된 부품이 있음.

먼저 `matrix`(작성자 서브모델 × 조각)와 `seams`(조각 안의 어셈블리 간 접촉) 예제로 **잘못 묶인 곳 전부를 표로 뽑았다.** 열여섯 개 접촉이 전부였고, 모두 B.37의 "떠 있는 조각 부착"이 고른 것이었다.

#### (2) 팔 — 견갑 갑주

`sub:11,12,13,20,21,22`로 렌더해 보니 문제의 "팔"은 어깨 위의 **견갑 갑주**였다. 작성자는 갑주를 코어(41)와 좌우 반쪽(37, 34)으로 나눴고, 파일 안에 이 셋을 잇는 연결은 **하나도 없다.** 갑주 전체가 토르소의 클립 힌지 잎(클립 + 타일 + 10부품, 토르소 서브모델 소속)에 기대어 있을 뿐이다. 한 반쪽은 힌지 잎에 붙었고(맞음), 다른 반쪽은 옆면 스터드가 토르소 브릭 **안으로 1.5 LDU 박혀** 있어서 "커넥터가 향한다"로 읽혀 토르소에 붙었다(틀림). 왼쪽은 또 달라서 코어와 반쪽이 날개 밑동에 붙었다.

#### (1) 살짝 충돌 = 연결이 아니다

부착 후보의 두 상자가 서로 2 LDU 넘게 파고들면 **충돌**로 보고 맨 마지막으로 미룬다(`penetration`, 27점 표본). 1 LDU로 조이면 왼쪽 갑주가 자기 힌지 잎에 1.3–1.8 LDU 파고든 것까지 잘라 버려서, 2로 두고 나머지는 아래 등급이 가른다. "향한다"는 이제 커넥터의 **밑동이 상대 밖에** 있어야 성립한다 — 박힌 스터드는 향하는 것이 아니라 관통한 것이다.

#### 어디에 붙는가 — 등급을 다시 쌓다

같은 어셈블리 › **비어 있는 힌지 잎** › 친족(부모·자식·형제) › 향하는 커넥터 › 겹침. 세 가지가 새로 들어갔고 각각 한 번씩 틀리고서 자리를 잡았다.

- **비어 있는 힌지 잎.** 관절의 움직이는 쪽이 20부품 이하이고 **그 관절이 어셈블리를 가로지르지 않을 때** — 클립과 그 클립이 무는 손잡이를 작성자가 같은 어셈블리에 넣었을 때 — 그 잎은 무언가를 달려고 만든 경첩이다. 처음엔 "관절 부품이 있는 작은 조각"이면 됐는데, 그러자 꼬리 지느러미(17부품, 자기 어셈블리)가 잎으로 읽혀 최상위 부품 77개가 꼬리에 매달렸고 다리가 꼬리 경첩에서 흔들렸다.
- **친족.** 형제는 **진짜 어셈블리 아래에서만** 형제다. 최상위 어셈블리는 전부 모델의 자식이라 처음엔 토르소와 발이 친족이었다.
- **기다림.** 조각은 모델 본체로 가는 최선과 어디로든 가는 최선이 **같은 등급일 때만** 붙는다. 아니면 다음 라운드를 기다린다. 첫 라운드에서 코어가 아직 본체에 없다는 이유로 반쪽이 토르소 브릭을 잡은 것이 원래 결함이었다. 한 라운드에 아무것도 안 붙으면 본체로 가는 점수가 가장 높은 조각 하나가 그냥 붙는다 — 기다리는 것이 영영 안 올 수도 있으니까.

그리고 **버그 하나.** 한 라운드 안에서 첫 부착이 union-find의 루트 번호를 바꾸면, 라운드 시작 때 잡아 둔 루트로 비교하던 나머지 조각들은 본체를 **전혀 보지 못했다.** 조각마다 루트를 다시 찾는다.

#### (3) 발 — 버팀대는 먼 쪽을 따라간다

발과 허벅지 사이의 검은 스티어링 암은 **양끝이 볼 관절**이다. 트리는 허벅지에서 먼저 닿으니 거기 매달았고, 발만 움직이면 남았다. 양끝 관절인 작은 조각(12부품 이하)에 트리가 못 쓴 관절이 더 깊은 쪽으로 나 있으면 **그쪽으로 옮겨 단다.** 발을 움직이면 따라오고, 허벅지를 움직이면 발째로 따라온다. 제대로 하려면 역기구학이 필요하고 이건 그 대용이라고 CHECK에 적힌다(`rehung`). 고리 4 → 0.

#### (4) 연결 안 된 부품 — 옮겨서 잇는다

`connect::seatings`: 확정 결합이 **하나도 없는** 부품 중, 커넥터가 4 LDU 안의 짝을 정렬된 채 바라보고 있고, 그 부품의 모든 근접 짝이 **같은 이동**(¼ LDU 안)에 동의하는 것. 연결된 부품은 옮기지 않는다 — 잡고 있는 것이 끊어진다. 샘플에서 다섯 개: 커브드 슬로프 둘(4 LDU), 소켓 플레이트, 클립, 브래킷. POSE › CHECK의 **Seat them**이 옮기고 다시 리깅한다. 히프 판(0.8 LDU 앞, 10° 기운 브래킷)은 정렬이 안 맞아 대상이 아니다 — 그건 작성자가 다리를 돌려 둔 것이고, 옮기면 틀린다.

#### (5) 로딩 안 된 부품

로딩 안 된 것은 없다 — 2,664개 전부 삼각형이 있다(`missing_geometry`). 스크린샷의 "안 보이는" 부품은 **검정 부품**이다. 셰이더가 하이라이트를 부품 색에 곱하고 있어서 검정은 하이라이트가 0이었고, 흰 윤곽선만 남은 평평한 검정이 "안 불러온 것"으로 읽혔다. ABS는 유전체라 하이라이트는 빛의 색이다: 하이라이트와 프레넬 림을 **색에 곱하지 않는다.** 투명 부품은 불투명도만큼만 — 그대로 두면 투명 브릭 아래 스터드 모서리마다 밝은 점이 찍혀 shimmer 시험이 0.19% → 0.77%로 갔다.

정말로 없는 것은 `bl_7510` 일곱 개다. Studio의 BrickLink 번호이고 LDraw 공식·비공식 어느 라이브러리에도 없다. 지오메트리 없이는 그릴 수도 리깅할 수도 없다.

#### 결과

```
                     B.37    B.38
조각                   63      63
고리                    4       0
옮겨 단 버팀대           —       2
어셈블리 섞인 접촉       16      16 (전부 의도된 힌지 잎·힙 판·부착)
```

트리: 토르소 → 견갑 갑주(반쪽+힌지 잎 53 → 코어+반쪽 76, 핀) · 팔(볼) — 양쪽 대칭. 다리 → 발 → 버팀대. 3회 동일, 235 ms.

### B.39 없는 부품은 구멍이다 — bl_7510 일곱 개 `2026-09-18`

사용자가 어깨 근처의 검은 부품을 가리키며 물었다. "왜 이 부품만 로딩이 안 됨? 이것 때문에 인식도 안 되고, 스커트 같은 게 붙어서 리깅도 이상하다."

#### 그 검은 부품은 잘 불러와져 있다

모델의 **모든** 부품이 삼각형을 가진다(`geometry_check`). 메시가 발자국보다 터무니없이 크거나 작은 부품도 없다 — 가장 큰 비율 3.80(볼 조인트 플레이트, 볼이 발자국 밖으로 나오니 당연하다), 가장 작은 0.15(Bar 3L, 막대는 스터드 한 칸을 차지하지 않는다).

`closeup` 예제로 그 자리를 실제 색으로 네 방향에서 그려 보면, 검은 Technic 부품들은 축 구멍·핀 구멍·면이 전부 보인다. 사용자가 본 것은 **불러와지지 않은 부품이 아니라, 불러와지지 않은 부품이 있어야 할 빈 자리**다.

#### 없는 것은 bl_7510, 일곱 개

`.io` 안의 `model.ldr`이 `bl_7510.dat`를 일곱 번 참조한다. Studio가 BrickLink 번호로만 아는 부품이라는 뜻이다. 이 기계에는 없다:

```
LDraw 공식            23,645 부품   7510 없음
Studio ldraw/parts    12,135 부품   없음
Studio UnOfficial     22,414 부품   없음
Studio designID 매핑 (ldraw.xml, designid.xml)  7510 항목 없음
```

아카이브의 `errorPartList.err`는 비어 있다 — **만든 사람의 Studio에는 있었다.** 우리가 만들어 낼 방법은 없다.

일곱 개가 어디 있는지가 중요하다: 어깨 갑주 코어 좌우에 두 개씩, 골반 마운트 좌우에 하나씩, 허리에 하나. 전부 리깅이 고생하던 자리다. 사용자의 의심에는 근거가 있었다.

#### 그런데 그 부품들은 리깅을 바꾸지 않는다 — 측정

의심을 그대로 시험했다(`with_placeholders`). 일곱 자리에 1 x 1 브릭을 끼워 넣고 다시 리깅한다.

```
없을 때  63 조각 · 62 관절 · 접촉 부착 16
있을 때  63 조각 · 62 관절 · 접촉 부착 16
```

**하나도 달라지지 않는다.** 끼워 넣은 브릭은 전부 자기가 이미 앉아 있는 조각에 그대로 붙는다(스터드 삽입 또는 같은 어셈블리 접촉으로). 어깨 갑주가 몸통에 클립 힌지로 매달리는 것도, 골반이 클립으로 붙는 것도 이 부품들과 무관하다. 리깅이 이상한 이유는 다른 데 있다.

#### 고친 것 — 구멍을 구멍으로 보이게

부품을 조용히 버리는 것이 진짜 결함이었다. 어두운 부품들 사이의 빈 자리는 **렌더링이 깨진 부품과 구별할 수 없고**, 실제로 그렇게 읽혔다.

`Report`에 `missing_at`을 넣어 못 찾은 부품마다 이름·색·어셈블리·**있어야 할 자리**를 기록한다. 지오메트리가 없으니 원점 보정도 없다 — 부품이 선언한 자기 원점이 말할 수 있는 전부다. 플레이트에 올리는 들어올림은 같이 적용한다.

뷰포트는 그 자리에 **빨간 상자**를 그린다. 관절 피벗이 이미 십자라서 상자로 했다. POSE의 CHECK가 개수와 이름을 적는다: "7 parts are in no library on this machine — bl_7510 ×7. Red boxes in the viewport are where they belong; the rig cannot see them at all."

#### 허리의 스커트

`piece_table`과 `closeup --focus-pieces`로 허리 조각을 전부 켜 보면 스커트 판은 제대로 나뉘어 있다: 앞 21·17·17, 옆뒤 6×4, 골반 마운트 13×2. 각각 바/클립 관절로 몸통에 달리고 자기 6–21개만 움직인다. 축도 측정된 막대 축이다. 다리를 움직여도 스커트는 따라오지 않는다 — 트리에 그런 연결이 없다.

크고 납작한 판이 허벅지 앞을 덮고 있어서 다리를 고르면 **가려서** 같이 움직이는 것처럼 보일 수는 있다. 어느 판이 어떻게 틀렸는지는 그 판을 클릭하고 WHY를 보면 나온다.

측정 도구를 남긴다: `geometry_check`, `missing_parts`, `missing_markers`, `with_placeholders`, `piece_table`, `in_piece`, `black_among_orange`, `closeup`(`LITOR_PIECES`, `LITOR_FOCUS_PIECES`, `LITOR_AT`).

### B.40 부품을 찾아왔다 — bl_7510은 2026년 신부품이었다 `2026-09-18`

B.39에서 나는 "없는 부품 일곱 개는 리깅을 바꾸지 않는다"고 측정해서 보고했다. 사용자가 다시 말했다. **"아니 지금 얘가 없어서 저렇게 된다니깐? 인터넷에서 라이브러리 찾아보든 해서 갖고 오셈."**

사용자가 맞았고 **내 시험이 틀렸다.**

#### 그 부품이 무엇인지부터

BrickLink 카탈로그가 답을 갖고 있었다. **7510 = "Technic, Brick Modified 1 x 2 with Hole and Ball Socket", 2026년 출시.** 새 부품이라 어디에도 없었던 것이다:

```
LDraw 공식 / 비공식     7510.dat 없음 (라이브러리 검색·트래커 모두)
Studio ldraw/parts      없음
Studio UnOfficial       없음   ← 사용자 Studio의 부품 라이브러리가 이 부품보다 오래됐다
Studio designID 매핑    없음
```

아카이브의 `errorPartList.err`가 비어 있던 이유도 이것이다. 만든 사람의 Studio는 최신이었다.

#### 내 시험이 왜 틀렸나

B.39에서 일곱 자리에 **1 x 1 브릭**을 끼워 넣고 "아무것도 안 바뀐다"고 했다. 그 부품은 **볼 소켓**이다. 평범한 브릭 스탠드인은 관절을 만들 수가 없다 — 관절은 부품 설명에서 포트를 읽고(`socket` → `Port::Socket`) 기하가 실제로 물려야 생긴다. **대역이 틀리면 시험은 아무것도 시험하지 않는다.** 없는 부품을 대신 세울 때는 그 부품이 *무엇인지*부터 알아야 한다.

#### 찾아온 경로

GitHub 코드 검색이 Studio 비공식 라이브러리 미러에서 `bl_7510.dat`를 찾아냈다(`brycewalls/ldraw-parts-mirror`). 헤더가 그대로 `0 Technic, Brick Modified 1 x 2 with Hole and Ball Socket` / `0 BL_Item_No 7510`이고, Studio가 변환한 순수 삼각형 2,422줄이다. 상자는 40 × 28 × 49 LDU — 1 x 2 브릭 몸통에서 소켓 팔이 약 29 LDU 뻗어 나온다.

`assets/ldraw/parts/`에 넣었다. 거기가 이 기계의 LDraw 라이브러리이고 **`.gitignore`에 들어 있다** — Litor는 BrickLink 파일을 재배포하지 않는다는 규칙(B.4의 `STUDIO_UNOFFICIAL` 주석)이 그대로 유지된다. 다른 기계에서는 Studio 부품 업데이트를 받거나 같은 파일을 직접 넣어야 한다. 시험은 그것을 그대로 반영한다 — 라이브러리에 있으면 2,671, Studio 비공식만 있으면 2,664, 공식만이면 2,644.

#### 부품 하나가 리그를 어떻게 바꿨나

```
                    없을 때    있을 때
조각                   63        66
관절                   62        65
접촉 부착              16회       9회
접촉에 기대는 부품     1,115     1,018
몸통                  348       267
```

새로 생긴 관절 셋이 전부 **볼 관절**이고, 전부 그 부품이 앉아 있는 자리다:

- `group 9 (77) ← ball [53585 #348 | bl_7510 #1137]` — 오른쪽 어깨 갑주가 볼로 매달린다.
- `group 10 (77) ← ball [53585 #1546 | bl_7510 #1561]` — 왼쪽도 같다.
- `model.ldr (78) ← ball [53585 #119 | bl_7510 #930]` — **허리**. 78부품짜리 골반이 몸통에 볼로 달리고, 그 아래로 양쪽 엉덩이와 다리 685부품을 전부 들고 간다.

어깨 갑주는 전에 접촉으로 붙어 있었고, 골반은 아예 없이 엉덩이가 몸통에 직접 클립으로 붙어 있었다. 사용자가 "스커트 같은 게 붙어서 이상하다"고 한 것이 이것이다.

#### 일곱 개 중 셋만 관절이 된 이유

나머지 넷은 삽입 깊이 1.3–2.0 LDU로 거부됐다. 진짜로 안 물린 것인지 문턱이 너무 높은 것인지를 재기 위해, 각 소켓 브릭의 **자기 좌표계**에서 가장 가까운 볼이 어디 있는지 봤다.

```
관절이 된 셋    볼이 (0, 14.5, -15.3)
거부된 넷       볼이 (0, 14.5, -35.3)   ← 정확히 한 스터드 더 멀다
```

같은 관계가 아니다. 거부된 넷의 소켓은 비어 있고, 가까운 볼은 다른 곳에 물려 있다. 삽입 깊이 분포도 여전히 [2, 4)가 완전히 비어 있어, `MIN_INSERTION = 3.0`은 빈 구간 한가운데에 그대로 있다. 문턱은 건드리지 않았다.

#### 남는 교훈

없는 부품을 "없어도 된다"고 결론 내리려면 **그 부품이 무엇인지 알아야 한다.** 이름조차 모르는 것을 1 x 1 브릭으로 대신 세워 놓고 "영향 없음"이라고 한 것은 측정이 아니라 측정의 흉내였다. BrickLink 카탈로그 한 번 조회하면 끝날 일이었다.

### B.41 몸에 붙어 있다는 말 — 파일은 아니라고 한다 `2026-09-18`

사용자가 어깨의 세 갈래 발톱 같은 덩어리를 가리켰다. **"이렇게 겹치는 거 해결해 달라고, 얘는 몸에 붙어 있는 건데."**

#### 무엇이 한 조각이 되었나

그 조각(53부품)은 두 덩어리다.

```
초록 어깨 갑주 37부품   [submodel group 3]   + 팔 마운트 4부품 [group 7]
빨강·금색 12부품        [submodel group 25]  ← 몸통 어셈블리
```

빨강·금색 12개는 **똑같은 4부품 잎이 세 번** 반복된 것이다: 클립(60897) + 플레이트(3023b) + 타일(3069b) + 금색 커브드 슬로프(29119). 화면의 세 갈래가 그것이다.

#### 파일이 말하는 것

그 12부품이 바깥과 갖는 확정 연결은 **하나뿐이다.**

```
클립 #74 · #78 · #82  ──(bar 관절)──  Plate 1 x 2 with Handle #25  [몸통]
```

스터드 탐침을 돌려 보면 잎의 스터드는 전부 **자기 잎 안으로만** 들어간다(#76 → #75, #77). 몸통의 다른 부품과는 맞닿기만 하고, 가장 가까운 호환 커넥터는 18.6 LDU 떨어져 있다. 즉 **막대를 문 클립 셋이 이 덩어리를 붙잡는 전부다.** 클립이 막대를 물면 돈다 — 그래서 리그는 경첩으로 읽었다.

초록 갑주 쪽은 확정 연결이 아예 없고, 접촉으로 이 잎에 붙었다(B.38의 "비어 있는 힌지 잎" 등급). 그래서 잎 + 갑주 + 팔 마운트가 한 조각이 되어 막대에서 흔들린다.

#### "겹치니까 잠가라"는 규칙은 쓸 수 없다

두 조각이 서로 파고들면 못 움직이니 잠그자 — 그럴듯해서 **재 봤다.** 관절마다 양쪽 조각이 (관절 자신의 두 부품을 빼고) 얼마나 깊이 겹치는지 전부 잰 결과:

```
13.5 LDU  엉덩이 경첩 ← 다리      (진짜 관절)
10.8 LDU  골반 클립 ← 발 마운트   (진짜 관절)
 9.8 LDU  다리 볼 ← 발            (진짜 관절)
 7.1 LDU  몸통 bar ← 어깨         (문제의 관절)
```

**가장 깊이 겹치는 것이 가장 확실한 관절들이다.** 볼이 소켓에 박혀 있으면 당연히 깊이 겹친다. 이 규칙은 좋은 관절부터 죽인다. 버렸다.

#### 그래서: 판단은 빌더에게, 손은 한 번에

파일의 기하는 "경첩"이라고 말하고 사용자는 "몸"이라고 말한다. 모델을 만든 사람이 아는 것을 코드가 뒤집을 근거가 없다. 대신 **고치는 데 드는 손을 한 번으로** 줄였다.

WHY 목록이 이제 행동한다. 부품을 고르면:

- 맨 위에 **"moved by a bar joint · 53 parts go with it"** 과 `fix` 버튼. 그 부품을 움직이는 관절이 몇 부품 건너에 있어도 — 발톱을 클릭하면 저쪽 끝 클립의 관절이 잡힌다.
- 관절로 판정된 관계마다 `fix`(움직이지 않음 = weld), 깊이 부족으로 거부된 관계마다 `turn`(움직임 = cut).

모두 `RigEdits`로 기록되므로 다시 리깅해도, 저장했다 열어도 남는다.

세 클립을 weld하면 이렇게 된다 — 측정:

```
전  66 조각   발톱 #75 → 'group 3'(53)      초록 갑주 #1052 → 'group 3'(53)
후  65 조각   발톱 #75 → '몸통 group 25'(356)   초록 갑주 #1052 → 자기 조각(41)
              볼 관절 13개 그대로 — 팔은 계속 돈다
```

발톱은 몸으로 가고, 초록 갑주는 제 조각으로 남고, 팔은 그대로 움직인다. 사용자가 말한 그대로다.

### B.42 앉지 않은 볼 — 소켓 두 개가 있는데 관절이 하나였다 `2026-09-18`

> "겹치는 부품중 더 많은 쪽에 하나로 팔이 묶이게 해주셈. 이렇게 두개가 있으면. 저 볼관절을 더 해줘야지"

두 가지 요청이다. 하나는 붙는 쪽을 고르는 규칙, 하나는 볼 관절을 더 뽑는 것. 재 보니 **문제는 전부 두 번째에 있었다.**

#### 어깨에는 소켓이 두 개 있다

`bl_7510`(볼 소켓 브릭) 일곱 개가 모델에 있다. 소켓의 컵 위치를 앉아 있는 볼에서 측정해 각 소켓의 자기 좌표계로 환산하면:

```
#930   볼이 (0, 14.5, -15.3)   ← 앉음   관절 (깊이 13.95)
#1137  볼이 (0, 14.5, -15.3)   ← 앉음   관절 (깊이 14.22)
#1561  볼이 (0, 14.5, -15.3)   ← 앉음   관절 (깊이 14.22)
#1099  볼이 (0, 14.5, -35.3)   ← 한 스터드 모자람   깊이 1.36  거부
#1553  볼이 (0, 14.5, -35.3)                        깊이 1.32  거부
#2152  볼이 (0, 14.5, -35.3)                        깊이 1.98  거부
#2244  볼이 (0, 14.5, -35.3)                        깊이 1.98  거부
```

정확히 20.0 LDU — 한 스터드 — 모자란 것이 네 개. 어깨 어셈블리에는 `bl_7510`이 **두 개 나란히**(#1099, #1137) 박혀 있고, 그중 하나만 관절이 되었다. 사용자가 본 "두개"가 이것이다.

`MIN_INSERTION = 3.0`(B.19)이 네 쌍을 전부 버렸다. 그 대가:

| | 전 | 후 |
|---|---|---|
| 조각 | 66 | 70 |
| 관절 | 65 | 69 |
| 접촉으로 매단 부품 | **1,018** | **156** |
| 접촉 부착 | 9 | 5 |

77부품짜리 어깨가 몸통에 **접촉으로** 매달려 있었다. 165부품짜리 다리도 마찬가지였다. 볼 관절 네 개가 없어서 862개 부품이 추측으로 붙어 있었다.

#### 깊이는 "어느 소켓이냐"를 고르는 자이지 "소켓이 있느냐"를 재는 자가 아니다

B.19의 규칙 — 소켓 *옆에* 있는 볼은 관절이 아니다 — 은 옳다. 폐기하지 않고 좁혔다. 세 조건이 동시에 성립할 때만 구해 낸다:

- **조금이라도 들어가 있다** — 깊이가 0보다 크다. 옆에 있는 것은 면을 나눌 뿐 부피를 나누지 않는다. 샘플에서 거부되어야 할 쌍은 전부 0.00 이하, 구해야 할 네 쌍은 전부 1.32~1.98. **경계가 정확히 0이고, 그건 고른 값이 아니라 잰 값이다.**
- **양쪽 다 다른 관절에 없다** — 이미 볼을 물고 있는 소켓은 두 번째 볼에 끌려가지 않는다.
- **서로가 서로의 가장 가까운 짝이다** — 빈 소켓을 사방에 달고 있는 몸통이 지나가는 볼을 주워 담지 않는다.

`RigCheck.unseated`로 세어 CHECK 패널에 적는다. 추측이면 추측이라고 말한다.

리그 트리가 이렇게 바뀌었다:

```
몸통 (267)
├ model.ldr (78)      ball #119|#930          ← 골반
│  ├ group 21 (14)    ball #344|#2152   구해 냄 → 다리 (80→164→4)
│  └ group 21_m (14)  ball #1033|#2244  구해 냄 → 다리 (80→165→4)
├ group 9  (77)       ball #217|#1099   구해 냄 → group 7(2) → 팔 group 3(41) → 47 → 17
└ group 10 (77)       ball #218|#1553   구해 냄 → group 8(2) → 팔 (41) → 45 → 70
```

윗팔을 잡으면 아래가 따라온다. 양쪽이 대칭이다.

**B.41의 발톱도 저절로 풀렸다.** 초록 갑주 조각이 53부품에서 41부품으로 줄고, 세 갈래 발톱 12부품은 몸통의 봉에 걸린 제 조각(12)이 되었다. 어깨가 제 관절을 얻자 접촉으로 끌어모을 일이 없어진 것이다. 손으로 weld할 필요가 없어졌다 — `fix` 버튼은 남아 있지만 이 모델에서는 쓸 일이 없다.

#### 붙는 쪽 고르기 — 요청대로 고쳤고, 이 모델에서는 아무것도 바뀌지 않았다

떠 있는 조각이 붙을 곳은 이제 **조각 전체가 어느 몸체와 더 많이 만나느냐**로 고른다. 전에는 한 부품이 가장 깊이 문 곳으로 갔다. 근거의 등급(B.38)이 먼저, 그 등급으로 만나는 **부품 수**가 다음, 공유 부피가 마지막이다.

정직하게 적는다: **이 샘플에서는 결과가 한 글자도 달라지지 않았다.** 접촉 부착이 9개에서 5개로 줄어든 뒤에는 고를 것이 거의 남지 않는다. 규칙 자체는 옳고 — 여섯 부품으로 몸통에 얹힌 팔이 한 군데 물린 갑주로 가는 일은 이제 없다 — 하지만 사용자가 본 문제를 고친 것은 이 규칙이 아니라 볼 관절 네 개다.

453 → 455 테스트, clippy 0, 리그 145 ms, 세 번 돌려 결과 동일.

### B.43 볼 조인트를 돌려 보다 — 기울임은 어디서나 위아래다 `2026-09-19`

> "볼 조인트 꺾는 각도가 잘 안됨"

관절 하나를 여러 각도로 돌려 렌더하는 예제(`litor_render --example posed`)를 먼저 만들었다. 숫자로 재는 것보다 빠르고, 이 문제는 눈으로만 보인다. 어깨(#217)를 Tilt로 25°, 50°, -50° 돌려 보니 **팔 202부품이 어깨에서 도는 게 아니라 몸에서 떨어져 나갔다.** 세 가지가 잘못돼 있었다.

#### 1. 회전 중심이 볼 위에 없었다

`meeting_point`은 두 상자의 꼭짓점을 서로의 상자에 눌러 넣고 평균한다. 깊이 박힌 볼에서는 볼 위에 떨어진다 — 샘플의 앉은 관절에서 볼 부품 중심과 0.1~3.3 LDU 차이. 그런데 **겨우 스치는 두 반쪽에서는 두 상자 중심 사이로 끌려간다**: 어깨에서 10.8 LDU 어긋났고, 그만큼 팔이 휩쓸렸다.

B.42에서 구해 낸 네 관절만 **표면으로** 다시 잰다: 서로 가장 가까운 표면 샘플 쌍의 중점. 볼이 소켓에 닿는 부분이 곧 볼이기 때문이다. 상대 상자에서 12 LDU 안쪽 샘플만 보므로 네 쌍 값밖에 들지 않는다. 앉은 관절 13개는 손대지 않았다 — 거기선 기존 방식이 맞고, 렌더로 확인했다.

#### 2. 기울임 축이 아무 방향이었다

```rust
let across = axis.any_orthonormal_vector();   // 전
```

완벽하게 직교하는 프레임이고, 빌더에게는 쓸모가 없다. 축의 불연속 함수라서 **거울상인 두 어깨가 이런 기울임 축을 받았다**:

```
오른 어깨  across  (-0.42,  0.76, -0.49)
왼  어깨  across  (-0.42, -0.78, -0.47)
```

같은 슬라이더가 한쪽 팔은 들어 올리고 다른 쪽은 옆으로 휘둘렀다. 어느 쪽인지 드래그해 보기 전에는 알 수 없었다.

프레임을 월드에 묶었다. `across = (-Y) × stalk` — 수평이고 줄기에 직각. 그래서:

- **Tilt** 는 어디서나 위아래
- **Swing** 은 어디서나 옆으로
- **Twist** 는 제 줄기를 중심으로

LDraw의 Y는 아래를 향하므로 모델의 위는 `-Y`다. 줄기 자체가 수직이면 직각인 수평축이 없어 `Z`가 대신 선다 — 임의의 선택이지만, 어차피 모든 선택이 임의인 관절에서만 그렇다. 고친 뒤 샘플의 볼 관절 17개 전부 `across.y = 0.00`이고, 두 어깨는 제대로 거울상이 되었다:

```
오른 어깨  across  ( 0.85, 0.00,  0.53)
왼  어깨  across  ( 0.84, 0.00, -0.54)
```

#### 3. 비틀림이 원뿔에 갇혀 있었다

`Limits`는 min/max 한 쌍이고 세 축 전부에 적용됐다. 그래서 볼의 Twist가 원뿔의 45°에서 멈췄다 — **그런 한계를 가진 볼 조인트는 없다.** 소켓은 볼을 잡지 목을 잡지 않는다. `Joint::limits_of(axis)`가 Twist에만 `Limits::FREE`를 준다. 슬라이더도 축마다 제 범위를 묻는다.

458 테스트(볼 프레임·자유 비틀림 3개 추가), clippy 0, 리그 결과·시간 그대로.

### B.44 볼의 세 축은 붙어 있는 판의 세 축이다 `2026-09-19`

> "관절 틸트 있잖아. 그 붙여둔 패널 기준으로 xyz가 측정되도록 해주셈. 그 약간 표면에 붙여서 조작하는 그것처럼"

프레임을 세 번 바꿨고, 앞의 둘은 같은 이유로 틀렸다 — **빌더가 보고 있는 것에서 나오지 않았다.**

| | 틸트 축 | 왜 틀렸나 |
|---|---|---|
| `any_orthonormal_vector` | 줄기의 불연속 함수 | 거울상인 두 어깨가 무관한 평면에서 기울었다 |
| 월드 (B.43) | 수평, 줄기에 직각 | 일관되지만 여전히 빌더의 좌표계가 아니다 |
| **붙어 있는 판** | 판의 제 축 중 줄기에 가장 직각인 것 | — |

볼 플레이트가 비스듬히 박혀 있으면 — 이 모델에선 대부분 그렇다 — 월드 기준 기울임은 판 면을 가로질러 돈다. 팔이 어깨에서 경첩처럼 도는 게 아니라 어깨에서 빠져나갔다.

```rust
fn panel_axis(anchor: Mat4, axis: Vec3) -> Vec3   // 멈춰 있는 쪽 부품의 배치에서 읽는다
```

멈춰 있는 쪽(소켓을 든 쪽) 부품의 X·Y·Z를 월드로 옮기고, 줄기 성분을 뺀 뒤, **가장 직각으로 서는 것**을 Tilt로 삼는다. 줄기가 Twist, 나머지가 Swing. 두 축이 똑같이 직각이면 X, Y, Z 순 — 반올림에 답이 달리지 않도록.

고친 뒤 샘플의 볼 관절 17개:

```
오른 어깨  across  ( 0.23, -0.90, -0.36)
왼  어깨  across  (-0.23, -0.91, -0.36)   ← 제대로 된 거울상
오른 골반  across  ( 1.00,  0.01,  0.01)
왼  골반  across  (-1.00,  0.01,  0.01)
```

렌더로 확인: Tilt 0°/25°/45°/−45°에서 **어깨 갑주는 제자리에 있고 팔만 앞뒤로 돈다.** 월드 프레임에서는 갑주째 몸에서 밀려 나갔다.

#### 그리고 조작기는 관절 위에 그린다

"표면에 붙여서 조작하는 것처럼" — 고른 볼 관절에 세 축을 제 색으로 그린다: **빨강 Tilt, 초록 Swing, 파랑 Twist.** 어느 슬라이더가 무엇을 하는지 끌어 보고 알아내는 대신 보고 안다.

459 테스트(판 프레임 2개 추가, 월드 프레임 테스트는 뜻이 바뀌어 교체), clippy 0, 리그 결과 동일·결정적.

### B.45 포즈가 뷰포트 밖으로 나가다 `2026-09-19`

P0 감사에서 나온 가장 큰 정합성 구멍. **포즈는 뷰포트에만 적용되고 있었다.**

```
뷰포트    app.rs:2326  self.posed.get(&inst.id).map_or_else(..)   ← 포즈됨
ANALYZE   lib.rs:279   analyze(&self.model, &self.occ, ..)        ← 안 됨
PHOTO     ui/photo.rs  inst.model_matrix(size)                    ← 안 됨
```

팔을 받침 밖으로 벌려도 무게중심·지지다각형·균형 판정이 꿈쩍 안 하고, 찍은 사진에는 포즈가 없었다. 숫자를 화면과 맞추는 유일한 방법이 `Bake`였는데 그건 모델을 고치는 파괴적 연산이다.

#### 빠져 있던 건 작았다

**포즈된 부품은 자유 배치(`Placement::Free`)를 가진 부품이다.** `litor_model`은 자유 배치의 상자·행렬·셀을 이미 정확히 계산한다. 그러니 포즈된 모델은 그냥 `Model`이고, 모델을 읽는 모든 것이 손 안 대고 동작한다.

새 모듈 `crates/litor_build/src/posed.rs` — `posed_model()` 하나와 `View`(모델 + occupancy + `moved`). `Workspace::apply_pose`를 이걸로 다시 썼다. **Bake가 "보고 있는 것을 모델로 삼는다"가 되고, 포즈를 적용하는 경로가 하나만 남는다.**

앱에서는 `sync_gpu`가 프레임마다 포즈된 모델을 **한 번** 만들어 그리기와 재기가 같은 것을 본다. `map_or_else`가 사라지고, 덤으로 `model_bounds`가 포즈된 경계가 되면서 스윕 반경·그림자 맞춤·카메라 프리셋 프레이밍이 같이 고쳐졌다 — 전부 포즈를 무시하고 있었다.

#### 함정 하나: 포즈된 부품은 "수입품"이 아니다

`analyze`는 `free_parts * 2 > len`이면 균형 판정을 거부한다(B.15). 포즈는 부품을 자유 배치로 만드니, 그냥 포즈된 모델을 넣으면 **방금까지 참이던 판정이 침묵한다.** 그래서 `analyze_with(.., moved)`를 추가하고 `free_parts`에서 포즈가 움직인 부품을 뺐다. `posed_parts`로 따로 세어 패널에 적는다.

685부품짜리 관절을 돌려 재 봤다:

```
          무게중심 X      포즈됨   미검사
at rest      416.2           0      2671
tilt  20°    445.1         685      1986
tilt  45°    475.9         685      1986
tilt -45°    356.6         685      1986
```

무게중심이 따라 움직이고, 685개가 "수입품" 통에서 빠져나온다. (이 샘플의 균형 판정은 여전히 `Not computed`다 — 모델 전체가 수입된 자유 배치라 B.15의 거부 규칙에 걸린다. 그건 커넥터 엔진으로 연결을 다시 세는 작업이 할 일이다.)

#### 거부한 대안

`Workspace::set_pose()`로 워크스페이스 안에 포즈를 덮어 두면 호출부가 **하나도** 안 바뀐다. 그래서 솔깃하다. 하지만 `rig()`가 포즈된 모델을 다시 리깅해 세그먼트가 빌더 발밑에서 바뀌고, 새 부품이 슬라이더를 쥐고 있는 동안만 존재하는 기하에 스냅된다. **포즈는 보는 방식이고 워크스페이스는 빌드다.**

설계를 고정하는 테스트: `analysis_of_a_posed_model_equals_analysis_after_baking_it` — 보는 것과 커밋하는 것이 같은 분석을 내놓는다.

### B.46 저장이 파일을 먼저 비우고 있었다 `2026-09-19`

`std::fs::write`는 `truncate`로 연다. **바이트 하나 쓰기 전에 대상을 비운다.** 프로젝트를 자기 위에 저장하는 동안 디스크 위의 파일은 "사용자의 모델"이 아니라 "없음"인 창이 있었고, 그 안에서 크래시·디스크 참·전원 차단이 나면 모델이 사라진다.

`apps/desktop/src/storage.rs`: 임시 파일에 쓰고 → `sync_all` → `rename`. rename은 같은 디렉터리 안에서 원자적이라 대상은 **옛 파일이거나 새 파일이지 둘의 반쪽이 아니다.** `sync_all`을 빼먹으면 rename이 바이트보다 먼저 디스크에 닿아 "존재하는 빈 파일"이 남는다 — 빠뜨리기 쉽고 비싸다.

프로젝트 저장·설정 저장·사진 저장 셋 다 이걸 쓴다. Litor 폴더가 어디인지도 여기 한 곳에 모았다(복구 파일이 설정 옆에 앉도록).

### B.47 WebP — 무손실만 `2026-09-19`

`image` 0.25는 eframe·arboard 경유로 **이미 `Cargo.lock`에 있었다.** `features = ["webp"]`로 실제로 새로 들어온 크레이트는 `image-webp` 하나.

**품질 슬라이더는 없다, 일부러.** 평면 셰이딩 렌더는 큰 단색 면과 날카로운 경계로 이루어져 있어서 손실 압축이 정확히 망치는 종류의 이미지고, 투명 배경은 손실 WebP가 안 들고 다니는 알파 채널이 필요하다. `a_lossless_webp_gives_back_exactly_what_it_was_given`가 이걸 고정한다 — 이 테스트가 깨지면 누가 인코더를 손실로 바꿨고 투명 내보내기가 조용히 망가진 것이다.

포맷은 설정이 아니라 **씬**에 있다. Shot이 찍힌 포맷을 기억해야 하기 때문. 저장 다이얼로그에 `.webp`라고 치면 그게 이긴다 — 모든 이미지 앱이 그렇게 한다.

저장 다이얼로그는 기본 **꺼짐**. 사진 찍기는 조명을 만지며 연달아 하는 일이라 매번 다이얼로그를 띄우는 건 흔한 경우에 물리는 세금이다. 생성되는 이름은 그대로 **제안 이름**으로 남아서, 끄면 예전과 정확히 같게 동작한다.

### B.48 제스처 하나 = 실행취소 하나 `2026-09-19`

`Edit::Batch(Vec<Edit>)`. 역산이 **역순**인 게 핵심이다 — A를 놓고 B를 옮긴 걸 되돌리면 "B를 되돌리고, A를 치운다"지 그 반대가 아니다. 반대로 하면 더 이상 없는 부품을 옮기려 든다.

`transform_many`는 **이동자 전부를 occupancy에서 먼저 빼낸 뒤** 하나씩 검사한다. 기존 `replace_placement`는 **한 개**만 빼내서, 2단 블록을 옆으로 밀면 위 브릭이 아직 안 움직인 아래 브릭에 막혔다. 하나라도 막히면 **아무것도 안 바꾸고** 실패한다 — 반쯤 적용된 묶음 이동은 눈으로 복구가 안 된다.

### B.49 선택이 `Option` 하나였던 것 `2026-09-19`

`selection: Option<PartInstanceId>` 하나가 P0 여섯 항목의 뿌리였다: 다중 선택·복사·붙여넣기·복제·숨김·격리 전부 부품 하나로는 못 만든다.

`Selection`은 **Vec + HashSet** 두 벌을 쥔다. 잰 이유가 각각 있다:
- **Vec은 순서** — 마지막에 고른 게 primary이고, 선택은 렌더러로(언젠가는 파일로) 가므로 실행마다 같은 순서여야 한다. `HashSet`을 순회해 넣으면 같은 모델의 두 실행이 달라진다.
- **HashSet은 소속** — `sync_gpu`가 업로드마다 전 인스턴스를 검사한다. 300개 선택 × 10,000 인스턴스면 선형 탐색은 **업로드당 300만 번**, 해시는 1만 번.
- **revision 카운터** — `UploadKey`는 매 프레임 `!=`로 비교하는 튜플이라 `Vec`을 넣으면 프레임마다 복제된다. `Workspace::revision`이 같은 이유로 이미 쓰는 수법.

**드래그 예산.** BUILD에서 primary 버튼을 원하는 게 셋(기즈모·마퀴·카메라)인데 버튼은 하나다. 순서가 답이다: 기즈모 → 마퀴 → 카메라, 궤도는 secondary로. POSE/ANALYZE/PHOTO는 primary를 원하는 게 없으니 그대로 둔다 — 고칠 수 있는 습관만 고친다.

마퀴는 **겹치면 선택**(포함이 아니라). 감싸야만 잡히는 상자는 모델에서 못 쓴다 — 잡으려는 모든 브릭의 반대편까지 끌어야 한다. 카메라 뒤 꼭짓점(`w <= 0`)은 반드시 버려야 한다. 안 버리면 투영이 뒤집혀 등 뒤 부품이 상자 안에 들어온다.

### B.50 표시 규칙이 세 군데에 흩어져 있었다 `2026-09-19`

렌더러는 `sync_gpu` 안에서 인라인으로, 커서는 아예 판정 안 하고, 마퀴는 아직 없었다. 어긋나면 **없는 부품을 클릭하게 된다.**

```rust
fn shown(&self, inst) -> Shown { Solid | Ghost | Gone }
```

우선순위마다 판단이 있다. **숨김이 고스트를 이긴다** — 뒤를 보려고 숨긴 건데 흐리게 남으면 커서를 막고, 그게 숨김의 유일한 용도였다. 포커스 밖 어셈블리는 `Ghost`로 남긴다 — 맥락이 날개를 날개로 읽히게 한다.

렌더·커서·마퀴·Select All이 같은 술어를 쓰게 하자 **고스트된 미래 스텝 부품이 클릭되던 문제**가 덤으로 고쳐졌다.

`hidden`은 `PartInstance`의 필드로 저장한다. 사이드 테이블은 id가 파일을 못 넘어가서 `SavedPose`의 인덱스 키 트릭을 또 만들어야 한다 — v8이 안정 id를 넣은 지금은 그 논거가 약해졌지만, 부품을 설명하는 플래그는 그 부품 위에 있는 게 더 단순하다. **실행취소 대상은 아니다**(스텝과 같은 이유). 그 대가로 `View ▸ Show all (N hidden)`과 상태줄 카운트가 의무가 된다 — 숨긴 일이 보이지 않으면서 **잊히기까지** 하면 안 된다.

### B.51 기즈모가 잡히다 `2026-09-19`

주석이 `Drawn, not grabbable`이라고 적혀 있던 것. 고치면서 지킨 규칙:

- **그리는 쪽과 잡는 쪽이 같은 `gizmo()`를 부른다.** 두 벌이면 그려진 데가 아닌 데가 잡히는 버그가 남고, 그건 아무도 말로 설명 못 하고 모두가 느낀다.
- **허용오차는 픽셀 단위.** `8.0 / pixels_per_ldu` — LDU 고정값은 줌아웃하면 못 잡고 줌인하면 다 잡는다. `pixels_per_ldu`는 LOD가 이미 쓰고 있었다.
- 카메라가 링 평면과 ~10° 안쪽이면 **링 드래그 거부.** 스침각에서 교차가 수치적으로 발산해 링이 모델을 가로지른다.
- **프리뷰는 항상 `from`에서 계산.** 잡는 순간 박제한 배치에서 매번 다시 계산하므로 누적 오차가 없고 Esc가 되돌릴 게 있다. 프레임마다는 `preview_transform`(기록 없음), **놓을 때 `Edit::Batch` 하나**.
- 화살표 증분은 `nudge_step` — **기즈모와 방향키가 같은 만큼 움직인다.** 링은 90°만, pivot을 정수 LDU로 박제하면 `Orientation::apply`가 정확해 드리프트가 0.
- **커넥터 솔버를 다시 돌리지 않는다.** `resolve_snap`은 "이 광선이면 어디 앉을까"(배치 질문)에 답하고 회전까지 정한다. 드래그는 변위 질문이다. 섞으면 겨냥 안 한 스터드로 튄다.
- **드래그 중 분석을 건너뛴다.** 드래그는 매 프레임 리비전을 올리고 분석은 O(모델)이라, 대형 모델에서 프레임마다 전체 분석이 돈다.

### B.52 `fs::write`가 파일을 먼저 비우고 있었다 · 크래시 신호는 파일의 존재 `2026-09-19`

(B.46에 이어) 복구 설계에서 값이 있었던 결정 하나:

**`autosave.litor`가 있다는 사실 자체가 크래시 신호다.** 저널도, "정상 종료함" 플래그도 없다. 플래그는 **크래시가 못 쓰게 막는 바로 그것**이라, 없는 플래그와 크래시를 구분할 수 없다. 깨끗한 전이마다 파일을 지우고, 시작할 때 있으면 지난 세션이 정상 종료가 아니었던 것이다. 경쟁 조건도 스레드도 필요 없다.

복구 프롬프트는 **3지선다**여야 한다 — 복구/버림/**나중을 위해 보관**. 세 번째가 없으면 지금 결정하고 싶지 않은 사람이 실행할 때마다 영원히 물음을 받는다. 복구한 문서는 **dirty로 남긴다**: Save를 누르기 전엔 원본을 덮어쓰지 않는다.

`request_repaint_after`를 빼먹으면 자동저장이 안 돈다. egui는 놀 때 자는데, 자동저장이 돌아야 할 때가 정확히 놀 때다.

dirty 플래그는 **파생**이다(`document_revision() != saved_revision`). 손으로 세우고 내리는 플래그는 누가 새 변형을 추가하고 세우는 걸 잊는 순간 어긋난다.

### B.53 스텝 편집을 히스토리에 넣다 — 유보했던 결정 `2026-09-19`

`lib.rs`에 "구조적 편집과 기하적 편집을 한 선형 히스토리에 섞는 건 제대로 한 번 내려야 할 결정"이라고 유보해 둔 주석이 있었다. 내렸다: **선형 히스토리 하나.**

근거는 `Edit`이 이미 부품을 **id로** 주소하고 스텝도 id를 갖는다는 것이다. 스텝 편집은 부품 편집과 정확히 같은 의미로 위치 독립적이라, 섞어서 잘못될 수 있는 게 각각 안에서 잘못될 수 있는 것 이상이 아니다. 그리고 "스텝 연산은 비파괴적"이라는 옛 논거는 **삭제에만** 참이었다 — 이름 바꾸기는 이름을, 순서 바꾸기는 순서를 파괴한다.

까다로운 건 `RemoveStep` 하나다. `Model::remove_step`은 떠나는 스텝의 부품을 **앞 스텝으로, 첫 스텝이면 뒤 스텝으로** 넘기는데 그 규칙은 결과로부터 역산이 안 된다. 그래서 편집이 `moved: Vec<(PartInstanceId, StepId)>`를 들고 다닌다.

`add_step`은 **id를 미리 발급해 편집 안에 넣는다.** redo가 새 id를 찍으면, 그 사이에 그 스텝으로 놓았던 부품이 아무것도 아닌 id를 가리키게 된다.

### B.54 델타는 `Edit`이 아니다 `2026-09-20`

`Edit`에 `Serialize`를 파생시키고 싶은 유혹이 있다. 안 된다: `Edit::Add`는 `PartInstance`를 품고, 그 `part`는 **로드된 카탈로그에 대한 u16 인덱스**다. 디스크에 나가면 라이브러리를 다시 스캔하는 순간 뜻을 잃는다 — `SavedInstance.part`가 문자열인 바로 그 이유다.

그래서 `revision.rs`의 와이어 타입 `DeltaOp`. 이름은 브리프가 요구한 그대로(`ADD_PART`·`REMOVE_PART`·`TRANSFORM_PART`·`CHANGE_COLOR`·`CHANGE_STEP`). **모든 op는 제 내용만으로 역산 가능하다** — `REMOVE_PART`가 id가 아니라 인스턴스 전체를 들고 다니는 이유고, 그래야 히스토리를 모델 없이 양방향으로 걸을 수 있다.

저널은 `apply` — 모든 변형이 지나는 단 하나의 깔때기 — 에서 유지한다. `undo()`도 `apply(inverse)`를 부르므로 **저널에 되돌리기가 기록된다.** 그게 맞다: 문서의 역사는 *일어난 일*이지 *실행취소 스택에 남은 것*이 아니다. 상한 20,000을 넘치면 저널을 **버리고** 다음 저장이 `diff`로 델타를 만든다 — 반쪽 저널은 전부인 척하는 거짓말이다.

빌드 로그는 문서 **옆에** 산다(`.<이름>.litorlog/log.jsonl`, 한 줄에 한 레코드). 줄 추가는 프로세스가 중간에 죽어도 옳게 남는 유일한 쓰기다 — 잘린 줄은 읽을 때 버려지고 앞선 레코드는 멀쩡하다. 배열을 다시 쓰는 방식은 그렇지 않다.

**자동저장은 빌드 로그를 안 쓴다.** 자동저장은 빌더가 고른 리비전이 아니라 안전 사본이고, 그걸로 히스토리를 채우면 뜻 있는 항목이 파묻힌다.

LEFA 업로드는 `Sink` 트레이트 하나와 로컬 구현만 있다. 소켓을 여는 코드는 없다 — 보낼 서비스가 없고, **로컬에서 먼저 하는 요점은 아무도 올리기 전에 기록이 맞는지 확인하는 것**이다.

### B.55 커넥터로 승격하기 — 재 보고 거절했다 `2026-09-20`

요청은 "Ball/Socket + Clip/Bar까지 진짜 커넥터로". 라이브러리가 이것들을 프리미티브로 안 그리니(B.4, `mating.rs`), 부품 기하에서 위치를 뽑아야 한다. **규칙을 고르기 전에 쟀다.**

`examples/port_geometry`: 리그가 이미 찾아낸 관절 = 정답이다. 모든 볼·소켓·클립·봉 부품에 대해, 후보 규칙이 내놓는 위치가 리그가 말하는 관절 위치에서 얼마나 떨어지는지 부품 종류별로 재었다(부품 자기 좌표계, LDU).

```
부품            n      상자 중심        최극점         중간점
                     평균 / 편차     평균 / 편차    평균 / 편차
15712  clip    9     4.4 /  0.3     7.6 / 0.9     2.2 / 0.9
53585  ball   15     8.4 / 11.9     8.4 / 5.8     6.8 / 8.5
63868  clip   16    21.8 /  0.2     8.2 / 0.6     8.6 / 0.6
92013  socket  4    27.5 /  4.6    23.3 / 2.0    16.0 / 5.2
bl_7510 socket  7   22.1 /  9.9    12.3 / 9.0    11.4 / 3.7
```

**커넥터가 맞아야 하는 허용오차는 2.0 LDU다**(`TOLERANCE_LDU`). 어떤 후보도 근처에 못 간다. 한 부품 종류 **안에서의 편차**가 허용오차보다 크다 — 53585는 ±11.9. 규칙을 만들면 그건 측정의 옷을 입은 추측이고, `mating.rs`가 이미 쓴 바로 그 표현이다.

**거절했다.**

#### 대신: 리그는 다른 질문을 한다

커넥터는 **부품**에 대한 사실이다 — 부품 좌표계의 위치, 부품 번호당 한 번 캐시. 리그는 **놓인 부품 쌍**을 월드에서 잰다. 그래서 클립이 어디 있는지 몰라도 봉에 물린 클립을 찾는다.

그러니 리그가 잰 쌍을 연결 그래프에 **넘긴다**. 재발명하지 않는다. `analyze::Joined`.

```
                연결    분리된 그룹   떠 있음   미검사
커넥터만        2604       546        325      19
+ 리그          3552       103         60       9
```

이것이 "Ball/Socket + Clip/Bar까지"의 정직한 버전이다. **스냅에는 안 도움이 된다** — 새 클립을 봉에 붙이려면 부품당 커넥터가 필요하고, 측정이 그건 못 만든다고 말했다. 그건 한계고, 한계라고 적는다.

### B.56 연결이 스터드 쌓기였던 것 `2026-09-20`

`Connection`이 `below`/`above`/`studs`였다. 스터드-위-스터드 발상이다: 핀은 "아래"가 없고 벽에 붙은 브래킷도 없다.

**무엇이 무엇을 떠받치나**는 중력 질문이고 **무엇이 무엇에 붙었나**는 위상 질문이다. 섞은 게 이게 스터드 전용이던 이유다. 무방향 `{a, b, count, freedom}`으로 바꾸고 연결 계산을 커넥터 엔진(`connect::mates`의 `Confirmed`)으로 옮겼다.

`free_parts`("미검사")의 뜻도 바꿨다 — **"격자 밖"에서 "커넥터가 아예 없음"으로.** 전자는 수입 모델 전체를 미검사로 만들었다(2,671개). 후자는 9개다. 그리고 `analyze_with`가 옛 `free_parts`로 이미 균형 판정을 내려 놨기 때문에 **판정을 다시 계산해야 했다** — 안 하면 "Not computed"가 낡은 채로 남는다. `verdict()`로 들어내 두 경로가 "계산 안 함"의 뜻을 따로 갖지 못하게 했다.

접지 개수와 지지면적을 명시했다. 판정이 왜 그런지를 말해 준다 — 바닥에 닿은 게 없다는 게 `Unknown`의 전부이고, 좁은 발자국이 음의 마진의 전부다.

### B.57 첫 스레드 — 1.79초어치 `2026-09-20`

`LitorApp::new`가 창을 한 번 그리기 전에 라이브러리를 스캔했다. **쟀다: 25,816부품 1.79초.**

그 숫자가 이 워크스페이스의 첫 스레드 값을 치렀다. 스캔은 스레드로 가고, 도착할 때까지 앱은 절차적 카탈로그로 돈다 — 창이 열리고 패널이 있고 부품 브라우저가 무엇을 기다리는지 말한다. 그동안 **아무것도 못 짓는다**: `PartId`는 두 카탈로그에서 다른 뜻이고, 모델 밑에서 바꾸면 부품이 조용히 달라진다. 카탈로그가 바뀌면 썸네일 캐시도 버린다 — 썸네일도 `PartId`로 키를 잡으니 전부 엉뚱한 부품 그림이 된다.

`request_repaint`를 빼먹으면 egui가 자고 교체가 영영 안 일어난다. 자동저장과 같은 함정(B.52).

### B.58 디자인 토큰 — 재지 않고 읽어 왔다 `2026-09-20`

색·크기를 고르지 않았다. Figma에서 뽑은 두 화면(`litor_main_page.json`, `litor_pose_page.json`)을 읽어서 `apps/desktop/src/theme.rs`에 그대로 옮겼다. **이 파일에 없는 색이 앱에 있으면 그건 결정이 아니라 표류다.**

넘겨받은 `Colors`/`COLORS` 스펙을 파일 맨 위에 **고쳐 쓰지 않고 그대로** 두고, 역할 이름(`CANVAS`·`ACCENT`…)은 전부 그 필드의 별칭으로 만들었다. 값의 사본이 하나도 없으니 어긋날 곳이 없고, 디자인 대조가 열 줄 diff가 된다. `every_role_name_points_at_the_spec`가 이걸 지킨다.

export에서 값은 10개 다 맞았고 **이름이 두 개 틀렸다.**

- `background_fourth`(255,255,255)를 나는 ink로 쓰고 있었다. 스펙은 4번째 **표면**이라 부르는데 export 어디서도 그 색으로 뭘 채우지 않는다 — 두 화면 모두 딱 하나, 지금 있는 패널의 제목에 쓴다. 램프에서의 자리로 이름 붙이고 잉크로 쓰는 것이고, `INK_BRIGHT` 별칭이 그 두 사실이 만나는 자리다.
- `brand_hover`(172,80,73)를 나는 `WARN`으로 쓰고 있었다. **둘 다 맞다.** 스펙은 상태 색으로 이름 붙였고, pose export는 check 목록의 불평을 전부 이 색으로 칠한다. 한 값 두 일이고 만날 일이 없다 — 문장은 컨트롤이 아니라서 아무도 불평에 호버하지 않는다.

그래서 **호버가 회색에서 브랜드로 바뀌었다.** 회색은 깊이 스택이라 하나를 밝히면 컨트롤이 한 단 올라가 "다른 종류의 것"으로 읽힌다. 상태는 브랜드 램프 `brand_secondary → brand_primary → brand_hover`(어두움 → 밝음)가 맡는다. `the_brand_ramp_runs_dark_to_light`가 셋이 서로 다른 값인지 본다 — 둘이 같아지면 세 상태 중 하나가 안 보인다.

스펙에 **없는** 세 색은 없다고 표시했다: `EDGE`(81,72,72 — export의 `frame-211` 테두리), `SLOT`(64,64,64 — 썸네일 자리), `BAD`(237,62,62). 마지막 건 원래 인스펙터의 색 칩이고 **크롬이 아니라 브릭의 빨강**이다. 스펙에 에러 색이 없다는 게 그 판단을 확인해 줬다.

디자인이 지키는 세 규칙을 적어 두는 이유는, 안 적으면 다음 패널에서 깨지기 때문이다.

- **굵기 하나.** Wanted Sans, `wght` 500. 위계는 크기와 색이 만든다 → `.strong()`은 할 일이 없다. app.rs·ui/*에서 `.strong()`/`.italics()` 14군데를 걷어냈다.
- **크기 셋.** 10(레이블) / 12(값) / 14(패널 제목). 네 번째는 결정이지 미세조정이 아니다.
- **회색 넷, 쌓인다.** `CANVAS`(14,12,11) 위에 `PANEL`(19,17,17), 그 위에 `RAISED`(27,24,24), 이음매는 `HAIRLINE`(38,34,34). **깊이는 그림자가 아니라 어느 회색이냐다** — export의 `effects`가 비어 있다.

`the_greys_stack_from_dark_to_light`가 이 순서를 지킨다. 캔버스보다 어두운 표면은 구멍으로 읽힌다.

#### 가변 폰트는 기본값이 500이 아니다

`WantedSansVariable.ttf`는 축이 하나(`wght`, 400–1000)고 **기본값이 400**이다. 파일을 그냥 넣으면 Regular로 그려지고 **아무도 말해 주지 않는다.** `FontTweak::coords`로 500을 명시한다. `the_weight_the_design_asks_for_is_on_the_axis`가 (a) 축에 500이 있는지 (b) 기본값이 500이 아닌지 — 둘 다 본다. (b)가 깨지면 tweak이 죽은 코드라는 뜻이다.

폰트를 번들한 부수 효과 하나: **부품 검색창에 한글이 그려진다.** egui 기본 폰트에 한글이 없어서 `v0.2 §10.3`의 IME 확인이 빈 네모만 보여 주고 있었다.

#### 아이콘은 글리프가 아니다

export의 아이콘은 전부 1px 획의 `VECTOR`다. 그대로 따랐다 — `icon.rs`가 단위 정사각형 위의 폴리라인으로 14개를 그린다. 이건 취향이 아니라 이미 있는 테스트(`every_label_uses_a_character_the_font_has`)가 존재하는 이유다: 누가 `＋`와 `▲`를 쓰고 화면에 빈 네모가 떴는데 빌드도 테스트도 눈치채지 못했다. 점으로 그린 아이콘은 그렇게 실패할 수 없다.

`every_icon_stays_inside_its_box`가 단위 정사각형을 강제한다. 12px에서 옆 행을 침범하면 버그가 아니라 얼룩으로 읽혀서 아무도 쫓아가지 않는다.

#### 탭이 두 군데로 갈라졌다

디자인의 타이틀바는 **문서** 칩을 놓고, 왼쪽 36px 레일이 **모드**를 쥔다. 지금까지 둘 다 타이틀바에 있었다.

- 로고가 메뉴다. File/Edit/View는 체크리스트의 절반인데 디자인엔 메뉴 제목이 없다 — 마크를 누르면 열린다.
- 칩은 열린 문서 하나. 디자인은 셋을 그리지만 Litor는 한 번에 하나를 연다. **셋을 그리면 없는 기능을 그리는 것이다** — 모양은 디자인의 것이고 개수는 사실이다.
- 레일은 조건 없이 항상 그린다. 움직이는 모드 전환은 두 번 겨냥해야 하는 모드 전환이다.

#### 200px은 기본값이 아니라 제약이어야 했다

POSE를 좌우로 가른 뒤 왼쪽 독이 390px로 벌어졌다. `default_size(200)`인데도. **resizable 패널은 가장 넓은 행이 요구하는 너비를 가진다.** 범인은 `ui.horizontal`에 문장 하나와 버튼 하나를 같이 넣은 줄 — `horizontal`은 줄바꿈하지 않으므로 "안 맞는다"에 "독을 넓힌다"로 답한다.

`size_range(200..=260)`로 묶고, 안 맞던 줄 셋을 세로로 쌓았다. 체크박스 두 개를 한 줄에 놓는 것도 200px에서는 같은 함정이다.

#### 세그먼트는 라벨을 맞춘다

디자인의 세그먼트 컨트롤은 두 칸에 89px씩이다. 독에 네 칸을 넣으면 46px이고, 그 폭에서 단어들이 서로 겹쳐 읽을 수 없는 띠가 된다. `theme::fitted`가 12 → 10 → 말줄임 순으로 내려간다. **크기를 한 단 낮춰 단어를 온전히 남기는 쪽이 낫다** — "Colle…"는 두 탭 중 어느 쪽인지 말해 주지 않는다.

### B.59 브라우저가 스무 개만 보여주고 있었다 `2026-09-20`

"파츠 내릴 때 왜 중간에 멈춤?" — 두 개가 겹쳐 있었다.

**하나: 150개 상한.** `settings.parts.max_results`가 결과를 150개로 잘랐다. 25,816개짜리 라이브러리에서 목록이 5분의 1쯤에서 끝나는 건 제한이 아니라 **포기한 스크롤로 읽힌다.** 그리고 그 상한이 사 주는 게 없었다 — 쟀다:

```
 상한  질의        결과            search    rows      clone
  150  (빈칸)   150 / 25816      5.07ms   173.70µs   34.09µs
  all  (빈칸) 25816 / 25816      4.77ms    32.06ms    6.53ms
```

`Catalog::search`는 자르기 **전에** 라이브러리 전체를 순위 매기고 정렬한다. 상한이 아끼는 건 0 ms다. 진짜 비용은 `clone` 열이다 — 브라우저가 프레임마다 결과를 복제하는데, 행이 이름과 설명을 들고 있으면 **프레임당 6.53 ms**다.

그래서 캐시를 `Vec<PartId>`로 줄이고(50 KB, 10 µs) 이름은 그릴 때 카탈로그에서 읽고, `ScrollArea::show_rows`로 화면에 있는 스무 줄만 배치한다. 그러면 상한이 할 일이 없어진다. **설정을 지웠다** — 효과가 "스크롤을 일찍 멈춤"뿐인 설정은 설정이 아니고, 이 저장소는 `Mating::tolerance_ldu`에서 이미 같은 말을 했다.

**둘: 색 구역이 독 바닥에 잘려 있었다.** 목록에 `available_height() - 150`을 주는 마법의 숫자였는데, 스워치 격자가 줄바꿈하면 150을 넘는다. 남은 높이를 55 : 45로 나눈다. 둘 중 하나가 다른 하나를 숨길 수 없다.

#### 그리고 그 밑에 진짜가 있었다

세는 줄을 붙이자 **"parts 20"**이 나왔다. 25,816이 아니라 20.

`take_catalog`(B.57)가 절차적 카탈로그를 진짜 것으로 바꿀 때 썸네일은 버리면서 **검색 캐시는 안 버렸다.** `results_key`가 그대로라 `refresh_results`가 일찍 돌아갔고, 자리표시자가 준 20개의 `PartId`가 남았다. `PartId`는 **인덱스**다. 그 20개가 진짜 라이브러리의 이름으로 그려졌다 — "Tile 1 x 2 · 3069b" 같은, 완벽하게 그럴듯한 스무 줄. B.57이 이 위험을 적어 놓고 한 군데를 빠뜨린 것이다.

**측정 가능한 증상이 없었다.** 목록이 짧다는 걸 말해 주는 건 아무것도 없었고, 이름이 진짜였으니 눈으로도 안 잡힌다. 세는 줄 하나가 잡았다.

#### 빈 질의가 미인증 부품을 먼저 보여줬다

고치고 나니 첫 화면이 설명 없는 미인증 부품들이었다. `rank_match`는 빈 질의에 전부 같은 순위를 주고, 그 다음 정렬 키가 `description.len()`이다. 미인증 부품은 설명이 없어서 **가장 짧은 글자**고, 그래서 전부 맨 위로 떠올라 브릭을 묻었다. 정렬 키에 인증 여부를 단어보다 **앞에** 넣었다.

### B.60 아이콘을 Lucide로 — 렌더러는 안 들였다 `2026-09-20`

손으로 찍던 폴리라인을 진짜 Lucide 파일로 바꿨다. `assets/icons/lucide`에 벤더링(ISC).

**`resvg`를 안 쓴 이유:** 이 앱이 쓰는 13개 아이콘의 문법이 좁다. `<path>` · `<circle>` · `<rect>`, 경로 명령은 `M m L l H h V v A a Z z`뿐 — **3차 베지어가 한 개도 없다.** 그걸 그리자고 워크스페이스에서 가장 큰 의존성을 들이는 건 값이 안 맞는다. `svg.rs`가 그 부분집합만 읽고 폴리라인으로 편다. 테스트 11개.

읽지 **않는** 것(채움·그라디언트·변환·`<g>`·베지어)은 명시적으로 없다. 그런 파일은 **틀린 그림이 아니라 아무것도 아닌 것**으로 파싱되고, `icon.rs`의 `every_icon_draws_something`이 그걸 잡는다.

까다로운 데 두 곳:

- **호 플래그는 숫자가 아니라 글자 하나다.** `scale.svg`가 `a5 5 0 0 1-6 0`이라고 쓴다. 숫자로 읽으면 `1-6`이 1과 −6이 되고, sweep 플래그가 x좌표를 먹고, 호가 엉뚱한 데 앉는다.
- **`z` 다음에도 그림이 이어진다.** 같은 파일의 `…a5 5 0 0 1-6 0zV7`. `z`에서 펜 위치를 잃으면 다음 선분이 원점으로 날아간다.

호는 SVG 명세 F.6.5 그대로 — 끝점 형식에서 중심을 복원한 뒤 샘플링. 반지름이 양 끝에 못 닿으면 **거부하지 말고 키우라**고 명세가 말한다. 거부하면 그림에 구멍이 남는다.

Lucide는 24 상자에 획 2다. 그 **비율**을 지킨다(16px 아이콘 → 1.33px 획). 1px로 고정하면 작은 건 뭉개지고 큰 건 거미줄이 된다. 레일 아이콘은 12 → 16으로 올렸다 — 12에서 `settings`와 `person-standing`은 읽히지 않는다.

**로고만 Lucide가 아니다.** 나머지는 전부 흔한 동작에 이름이 붙어 있고 Lucide가 더 잘 그린다. 제품의 마크는 재고 아이콘이면 안 되는 단 하나의 그림이다. 같은 24 상자에 그려서 무게는 맞춰 뒀다.


### B.61 샘플을 Voltron(21311-1)으로 바꿨다 `2026-11-29`

B.15부터 열던 샘플은 팬이 만든 Studio `.io`였고, 만든 사람의 허락을 받은 적이 없다. 저장소가 공개되므로 **허락이 분명한 모델**로 바꿨다: LDraw 공식 모델 저장소(OMR)의 세트 21311-1, Voltron. 모델은 Orion Pobursky, 파일이 직접 들고 다니는 파트는 Gerald Lasser · Magnus Forsberg · Max Martin Richter · Owen Burgoyne · Philippe Hurbain. 모든 섹션이 `0 !LICENSE Redistributable under CCAL version 2.0`이고, LDraw의 `CAreadme.txt`는 이를 CC BY 2.0으로 읽으라고 한다. 출처 · 저자 · 라이선스 · 상표 고지는 `assets/samples/README.md`에 있고, 앱 화면에는 없다.

파일은 **한 바이트도 고치지 않았다**(`assets/samples/voltron-21311.mpd`, SHA-256은 README에). 앱이 바꾸는 건 이름뿐이다 — 파일의 메인 모델은 `21311 - main.ldr`이라 탭에 "21311 Main"으로 뜨므로, 출고된 샘플일 때만 `demo::SAMPLE_NAME`("Voltron")으로 부른다. `LITOR_SAMPLE`로 지정한 파일은 제 이름을 쓴다.

```
voltron-21311.mpd
  parts        2,317      빠진 것 0
  steps        761        빈 스텝 0, 한 스텝 최대 40
  submodels    115        가장 깊은 곳 4단
  distinct     227
  carried      파트 7 + 서브파트·프리미티브 9 = 파일 16개, 참조 51
  manual       384쪽 (두 스텝씩), 내보내기를 막는 것 없음
  rig          세그먼트 69, 관절 68
```

#### 새 샘플이 드러낸 것

- **파일이 들고 온 파트를 버리는 곳이 셋 있었다.** 앱의 `load_demo`는 `Sample::catalog`를 받아 썼지만, `litor_pack::convert`는 넓힌 카탈로그로 배치한 뒤 **원래 카탈로그로 메시를 찾다가** 패닉했고, 라이브러리를 바꾸면(`install_reloaded`) 새 라이브러리에 그 파트가 없다며 교체를 거절했다. 이제 변환은 넓힌 카탈로그를 끝까지 들고 가고, 라이브러리 교체는 `Catalog::carried_files()`로 모델이 가져온 파일을 새 카탈로그에 다시 얹는다.
- **"raised 0 studs onto the plate".** 반 스터드 미만으로 올린 것도 말하고 있었다. 이제 반올림해서 1 이상일 때만 말한다.
- **발이 안 움직이는 모델.** Voltron의 다리(노랑·파랑 사자)는 몸통에 축으로 고정이라 루트 세그먼트(1,621파트)에 들어간다. "들어 올린 발을 다시 바닥에" 테스트는 가장 낮은 팔다리 — 여기선 방패 — 를 **지어진 높이의 바닥**에 다시 내려놓는 것으로 바꿨다.


### B.62 바 · 클립 · 볼 · 클릭 힌지를 둥근 모양에서 읽는다 `2026-11-30`

B.4는 Bar · Clip · Hinge · Turntable을 커넥터에서 뺐다. 이유는 정확했다 — **반지름만으로는 가릴 수 없다**(바 부품과 힌지 부품에 반지름 4 실린더가 천 개 넘게 있다). 빠진 건 실린더의 **면이 어느 쪽을 보는지와 얼마나 감는지**였다. LDraw는 둘 다 써 둔다: 안쪽을 보는 면은 `BFC INVERTNEXT`, 감는 정도는 프리미티브 이름(`5-8cyli` = 5/8바퀴).

| 모양 (반지름 4 LDU = 3.2 mm) | 읽는 커넥터 |
|---|---|
| 바깥 면, 0.7바퀴 이상, 4 LDU 이상 | **Bar** (양 끝 두 점 — 축처럼 막대가 된다) |
| 안쪽 면, 거의 한 바퀴 | **Bar hole** (오픈 스터드 속, 둥근 플레이트 구멍) |
| 안쪽 면, 0.35–0.9바퀴 | **Clip** |
| 구, 반지름 5–13, 바깥 / 안쪽 | **Ball** / **Socket** |
| `Click Lock Hinge` 프리미티브 안의 작은 원들의 가운데 | **Hinge finger** / **Hinge fork** |

스터드 · 튜브 · 핀 · 축 프리미티브 안의 둥근 면은 그것들 것이라 읽지 않는다(오픈 스터드의 속만 예외 — 바가 들어간다). `4-4cylo`가 `4-4cyli`를 품고 있어서 한 번 센 프리미티브 아래는 다시 세지 않는다 — 안 그러면 C-클립이 한 바퀴를 넘어 구멍이 된다.

**읽은 종류는 연결 그래프에만 들어간다.** BUILD 스냅 · 끼우기 제안 · 리그의 용접/회전 쌍은 여전히 선언된 여섯 종류만 쓴다. 리그는 클립 · 볼 · 힌지를 제 방식(부품 설명 + 삽입 깊이)으로 이미 찾으니, 같은 관절을 두 번 건네지 않는다. Turntable은 프리미티브도 모양 규칙도 없어서 **여전히 읽지 않는다.**

```
Voltron (2,317 parts)
  connections        3,397 → 3,416
  held by contact       29 → 16     (13개가 진짜 연결로)
  collisions (as built)  5 → 5
  connector on part  2,303 / 2,317  (없음: 98138, 30259, 59895, 11609)
library (20,435 parts)
  Bar 1,930 · Bar hole 2,788 · Clip 2,217 · Ball 130 · Socket 43 · Hinge finger 41 · fork 79
  이름이 볼인 65개 중 49, 클립 199개 중 123, 바 192개 중 172에 그 커넥터가 있다
  소켓 41개 중 0 — 손으로 모델링돼 있다
```

남은 16개: 손으로 모델링된 핀 구멍(17485), 평면으로 그린 클립(`clip4.dat`, 30259), 스터드에서 조금 비켜 앉은 타일들. `examples/contact_held`가 목록을, `examples/connector_coverage`가 커버리지를(`-- --library`면 라이브러리 전체를) 출력한다.

같은 날: **포즈 충돌**(`posed::collisions`) — 포즈가 서로 다르게 움직인 쌍만 다시 면 대 면으로 검사하고 나머지는 만든 그대로를 쓴다. 다 구운 모델을 처음부터 검사한 것과 같은 답이고(테스트), Voltron의 큰 관절을 1.6 rad 돌리면 10–18 ms. **분석 내보내기**(`report`) — 충돌 · 받침 · 균형 · 커넥터 범위를 리비전 · 상태 · 허용 오차 · 빠진 데이터와 함께 JSON / CSV / Markdown으로. 이 Mac에만 쓴다 — LEFA가 무엇을 받을지 정해지지 않았다.

### B.63 BUILD가 바 · 클립 · 볼 · 클릭 힌지로도 끼운다 — 리그는 그대로 `2026-11-30`

B.62에서 읽은 일곱 종류가 BUILD의 스냅 · 끼우기 제안 · Rotate 피벗에 들어간다. 길은 따로 내지 않았다 — 같은 후보 탐색, 같은 점수, 같은 미리보기와 되돌리기.

| 짝 | 맞추는 법 | 남는 자유 |
|---|---|---|
| 클립 · 바 구멍 → 바 | 바의 선 위, 포인터 선이 바를 지나는 자리(바 양 끝 사이로 자른다) | 미끄러지고 돈다 |
| 바 → 바 구멍 | 바의 한 끝을 구멍 가운데에 — 두 끝 다 후보 | 미끄러지고 돈다 |
| 바 → 클립 | 바의 가운데를 클립에 | 미끄러지고 돈다 |
| 볼 → 소켓 | 가운데에 가운데, 축은 보지 않는다 | 돈다 |
| 힌지 핑거 → 포크 | 한 점, 두 힌지 선이 하나 | 돈다 |

바는 점이 아니라 선이다: 양 끝 커넥터를 한 선으로 묶고(`connect::rods`와 같은 규칙), 커서에서 두 끝이 다 멀어도 찾도록 바만 반경 + 100 LDU까지 본다.

**거짓 클립이 스터드 스냅을 빼앗지 않게.** 머리의 막힌 중공 스터드(3626b)나 1 x 2 x 5 브릭의 중공 스터드는 클립으로 읽힌다. 그래서 읽은 종류는 (1) 포인터가 겨눈 곳에서만 — 포인터 선에서 16 LDU 안 — 후보가 되고, (2) 겨눴을 때만 +15점(조인트 하나 반)을 받는데, (3) 그보다 커서에 가까운 선언된 커넥터(스터드 등)가 있으면 그 가산이 빠진다. 커서는 부품의 *상자*에 맞은 점이라 거칠어서(60478의 손잡이는 플레이트 상자 윗면 아래에 있다), 겨눔은 커서 점이 아니라 눈에서 포인터로 가는 선으로 잰다.

**같은 조인트의 여러 방향.** 힌지 반쪽은 힌지 선을 따라 네 번 구를 수 있고 엔진은 그 넷을 구별하지 못한다(점수가 같다). 동점 후보 중 이미 있는 부품 상자와 가장 덜 겹치는 것을 고른다 — 접혀서 포크 플레이트에 박힌 쪽이 아니라 펼쳐진 쪽. 동점이 아닌 후보는 건드리지 않으니 기존 스냅은 그대로다.

**끼우기 제안과 피벗.** 아무것에도 붙지 않은 클립 · 바 구멍이 바의 선에서 4 LDU 안에 있으면 선에 직각으로 옮기자고 제안한다 — 바를 따라 어디 있는지는 만든 사람이 정한 것이다. 볼은 소켓 가운데로. Rotate는 부품이 읽은 조인트로 붙어 있을 때(연결 그래프가 확정한 것) 바의 선 · 볼의 가운데 · 힌지 선을 피벗으로 내놓는다 — 이름에 조인트가 없는 부품(Fabuland 팔)도 바를 축으로 돈다. 리그의 `articulations_of`가 같은 선을 이미 내놓으면 한 번만.

**리그는 그대로.** `welded_pairs_of` · `turning_pairs_of`의 `is_declared` 필터는 손대지 않았다. Voltron의 리그(세그먼트 69, 조인트 68, 링크 3,548과 그 쌍 · 포트 · 판정의 체크섬)를 이 변경 전에 재서 테스트에 박았다.

**이어지는 짝은 길을 막지 않는다.** 충돌 정책(기본값 Prevent)은 상자만 본다. 클립의 상자는 쥔 바를 품고 핀의 상자는 빔 안에 있으니, 스냅이 맞춘 자리가 바로 그 조인트 때문에 거절됐다 — 기본 설정으로는 클립도, 빔 구멍의 핀도 놓을 수 없었다. 이제 놓을 자리에서 커넥터로 확정되는 짝(`connect::joins`, `mates`와 같은 규칙)은 막는 것에서 뺀다. `collisions`가 확정된 관계를 빼는 것과 같은 생각이다. 셋째 부품과 겹치면 여전히 거절되고, Warn도 그 셋째만 말한다. 짝을 면 대 면으로 다시 재지는 않았다 — 스냅은 커서가 움직일 때마다 돌고, 그 짝은 분석의 충돌 목록에서도 빠진다.

```
Voltron, 접촉으로만 붙은 16개 (examples/contact_seat)
  스냅이 제자리에 앉히는 것   1 (3070b 타일, 스터드 — 원래 되던 것)
  새 종류로 앉는 것           0 — 커넥터가 없거나(30259, 11609) 짝이 손으로 모델링됐다(90630의 볼, 핀 구멍)
```
