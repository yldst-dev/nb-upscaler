# NanoBanana Upscaler

NanoBanana Upscaler는 이미지를 더 선명하게 복원하고 업스케일하기 위한 데스크톱 프로그램입니다.

이미지를 선택한 뒤 AI 공급자와 모델을 고르고 업스케일을 실행하면, 원본의 구도와 색감은 유지하면서 노이즈 제거, 선명도 향상, 디테일 복원 중심으로 결과 이미지를 생성합니다. 여러 이미지를 한 번에 대기열에 넣어 처리할 수 있고, 처리 전후 이미지를 비교하면서 결과를 확인할 수 있습니다.

## 어떤 프로그램인가요?

이 프로그램은 이미지 업스케일 작업을 데스크톱 앱 안에서 편하게 실행하도록 만든 도구입니다.

일반적인 이미지 생성 앱처럼 새로운 내용을 마음대로 추가하는 방향이 아니라, 기존 이미지의 내용을 최대한 보존하면서 품질을 개선하는 복원형 업스케일을 목표로 합니다. 코드에 포함된 기본 프롬프트도 원본의 구성, 색상, 배경, 객체를 유지하고 노이즈 제거와 선명도 향상에 집중하도록 구성되어 있습니다.

## 무엇으로 작성되었나요?

주요 기술 스택은 다음과 같습니다.

- Rust 2021
- Dioxus 0.7 Desktop
- Dioxus Desktop/Wry 기반 웹뷰 데스크톱 앱
- Reqwest 기반 API 요청
- Serde/serde_json 기반 설정 및 API 데이터 처리
- rfd 기반 폴더 선택 다이얼로그
- image, base64, mime_guess 기반 이미지 파일 처리

프로젝트는 Rust 네이티브 애플리케이션이며, UI는 Dioxus 컴포넌트로 작성되어 데스크톱 웹뷰 안에서 실행됩니다.

## 주요 기능

### 이미지 업스케일

- 선택한 이미지를 AI 모델에 전달해 복원형 업스케일을 실행합니다.
- 결과 이미지는 지정한 출력 폴더에 저장됩니다.
- 기본 출력 폴더는 사용자 사진 폴더 아래의 `NanoBanana` 폴더입니다.

### 여러 AI 공급자 지원

다음 공급자를 선택할 수 있습니다.

- Google Gemini
- OpenRouter
- Google Vertex AI

각 공급자별 API 키와 모델을 앱의 환경 설정 화면에서 관리할 수 있습니다.

### 모델 선택 및 목록 갱신

- 공급자별 기본 모델 목록을 제공합니다.
- API 키가 있는 경우 가능한 모델 목록을 불러와 선택할 수 있습니다.
- 설정한 모델은 저장되어 다음 실행 시 다시 사용됩니다.

### 작업 대기열

- 여러 이미지를 대기열에 추가할 수 있습니다.
- 각 이미지의 처리 상태, 진행률, 파일명, 저장 위치를 확인할 수 있습니다.
- 진행 중인 작업은 중단 요청을 보낼 수 있습니다.

### 비교 뷰어

- 원본 이미지와 업스케일 결과를 나란히 비교할 수 있습니다.
- 마우스 휠로 확대/축소하면서 세부 차이를 확인할 수 있습니다.
- 원본과 결과의 스크롤 위치가 함께 맞춰지도록 구성되어 있습니다.

### 작업 프리셋

- 업스케일 배율을 선택할 수 있습니다.
  - 2x
  - 4x
  - 6x
  - 8x
  - 16x
- 이미지 비율을 선택할 수 있습니다.
  - 원본 비율
  - 1:1
  - 2:3
  - 3:2
  - 4:3
  - 3:4
  - 4:5
  - 5:4
  - 9:16
  - 16:9
  - 21:9
- 창의도 값을 조절할 수 있습니다.
- 추가 프롬프트를 입력해 질감, 조명, 노이즈 처리 방향을 지정할 수 있습니다.

### 환경 설정

- 공급자별 API 키 저장
- 공급자별 모델 선택
- 출력 경로 선택
- 완료 후 결과 폴더 자동 열기
- 디버그 모드 켜기/끄기
- 라이트/다크 테마 전환

## 실행 방법

### 필요 조건

- Rust 개발 환경
- Cargo
- Dioxus CLI

Dioxus CLI가 설치되어 있지 않은 경우, 개발 실행 스크립트가 `dioxus-cli` 0.7.6 버전을 자동 설치하도록 구성되어 있습니다.

### 개발 모드 실행

```bash
make dev
```

또는 스크립트를 직접 실행할 수 있습니다.

```bash
./scripts/dev-hot-reload.sh
```

스크립트는 내부적으로 다음 명령을 실행합니다.

```bash
dx serve --platform desktop
```

### Cargo로 확인하기

컴파일 확인은 다음 명령으로 할 수 있습니다.

```bash
cargo check
```

일반 실행은 다음 명령으로 시도할 수 있습니다.

```bash
cargo run
```

## 환경 변수

앱은 `.env` 파일과 저장된 설정 파일을 함께 사용합니다. 실제 API 키가 들어가는 `.env` 파일은 Git에 포함하지 않는 것이 안전합니다.

예시 파일은 `.env.example`로 관리할 수 있습니다.

주요 환경 변수는 다음과 같습니다.

```bash
IMAGE_PROVIDER=google
GEMINI_API_KEY=
GEMINI_IMAGE_MODEL=gemini-3-pro-image-preview
OPENROUTER_API_KEY=
OPENROUTER_MODEL=google/gemini-2.5-flash-image
VERTEX_AI_API_KEY=
VERTEX_AI_MODEL=gemini-3-pro-image-preview
VERTEX_AI_PROJECT_ID=
VERTEX_AI_LOCATION=global
OUTPUT_DIR=
```

공급자는 `google`, `openrouter`, `vertex` 중 하나를 사용할 수 있습니다.

## 프로젝트 구조

```text
.
├── assets/               앱 전역 스타일
├── icons/                데스크톱 앱 아이콘 리소스
├── scripts/              개발 실행 스크립트
├── src/                  메인 Rust 애플리케이션 코드
│   ├── app.rs            Dioxus UI와 앱 상태 관리
│   ├── config.rs         설정 로드 및 저장
│   ├── model.rs          앱 데이터 모델
│   ├── pipeline.rs       업스케일 API 처리 파이프라인
│   ├── preview.rs        이미지 미리보기 처리
│   └── prompt.rs         업스케일 기본 프롬프트
├── ui/v2-design-system/  별도 디자인 시스템 샘플 프로젝트
├── Cargo.toml            Rust 패키지 설정
├── Dioxus.toml           Dioxus 앱 설정
└── Makefile              개발 명령 모음
```

## 설정 저장 위치

앱에서 입력한 API 키, 모델, 출력 경로 등은 운영체제의 사용자 설정 디렉터리에 `config.json` 형태로 저장됩니다. 실행 시 `.env` 값과 저장된 설정을 함께 읽어 현재 사용할 공급자와 모델을 결정합니다.

## 참고 사항

- 현재 루트 프로젝트는 Rust/Dioxus Desktop 앱입니다.
- `ui/v2-design-system/` 폴더에는 별도의 Git 저장소와 Dioxus 디자인 시스템 샘플이 포함되어 있습니다.
- 실제 API 키가 포함된 `.env` 파일은 저장소에 포함하지 않는 편이 안전합니다.
