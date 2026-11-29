# 설치하기

[← 차례](README.md)

**아직 설치 패키지가 없습니다.** macOS용 앱 번들(.app/.dmg)이나 Windows 설치
프로그램은 만들어지지 않았고, 서명과 공증도 되어 있지 않습니다. 지금은 소스
코드에서 직접 빌드해야 합니다. 패키지가 나오면 이 문서를 바꿉니다.

## 필요한 것

- **Rust 1.85 이상** — <https://rustup.rs>의 `rustup`으로 설치합니다.
- **git**
- macOS: Xcode Command Line Tools (`xcode-select --install`)
- Windows: Visual Studio Build Tools의 "C++를 사용한 데스크톱 개발" (MSVC 링커)
- **디자인 시스템 저장소 접근 권한** — Litor의 화면 부품(`ultima-egui`)은 비공개
  GitHub 저장소(`officeshinyujun/ultima-rust`)에 있습니다. 그 저장소를 읽을 수 있는
  GitHub 계정으로 git이 로그인되어 있어야 빌드가 됩니다. 권한이 없으면 첫 빌드에서
  저장소를 가져오지 못했다는 오류가 납니다.
- 디스크 여유 공간: 빌드에 몇 GB, LDraw 라이브러리에 약 600 MB

## 빌드하고 실행하기

```sh
git clone https://github.com/LEFA-org/litor.git
cd litor
cargo run --release -p litor-desktop
```

첫 빌드는 컴퓨터에 따라 몇 분에서 십여 분이 걸립니다. 다음부터는 같은 명령이
바로 실행됩니다. 만들어진 실행 파일은 `target/release/litor`
(Windows는 `target\release\litor.exe`)이며, 이 파일만 따로 실행해도 됩니다.

## 처음 실행하면

- 홈 화면이 열립니다. 처음 한 번은 짧은 둘러보기가 나옵니다.
- 부품 라이브러리는 창이 열린 뒤 뒤에서 읽습니다. 읽는 동안 부품 목록이 기다리는
  중이라고 알려 줍니다. LDraw 라이브러리를 지정하는 방법은
  [다음 장](library.md)에 있습니다.
- 언어는 **환경설정 › 일반 › 언어**에서 시스템 / English / 한국어 중에서 고릅니다.
  "시스템"은 운영체제 언어를 따릅니다.

## 지우기

앱을 지우려면 내려받은 `litor` 폴더를 지웁니다. 설정, 최근 파일 목록, 복구본,
로그는 따로 남아 있습니다.

| | 위치 |
|---|---|
| macOS | `~/Library/Application Support/Litor` |
| Windows | `%APPDATA%\Litor` |

이 폴더도 지우면 Litor가 남긴 것이 모두 지워집니다. 직접 저장한 `.litor` 파일은
여기에 없으니 지워지지 않습니다.
