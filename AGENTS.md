# AGENTS.md

Rust 기반 MITM 프록시. Tauri 데스크톱 앱, React UI.

```
Tauri UI (React/FSD) ↔ Tauri IPC ↔ proxy_daemon (UDS) ↔ Rust Proxy Core (proxyapi_v2) ↔ TLS/HTTP
```

## Docs

- [문서 루트](document/README.md) — 문서 목차 및 작성 가이드
- [한국어 가이드](document/ko/guide/index.md) — 사용법, 트러블슈팅
- [기능: TLS 1.0/1.1](document/ko/features/tls-support.md) — TLS 버전별 처리, 터널 모드
- [기여: 개발 환경](document/ko/contributing/development-setup.md) — 빌드/실행
- [기여: 코드 구조](document/ko/contributing/code-structure.md) — 모노레포, 레이어
- [코딩 스타일](document/ko/contributing/index.md) — Rust/TS 컨벤션 ("코딩 스타일" 섹션)

## 코드 규칙

- 커밋 메시지는 한국어로 작성
- 응답은 항상 한국어로

## Git 워크플로우

- PR을 만들지 않고 `main`에 직접 커밋·푸시한다. PR은 사용자가 명시적으로 요청할 때만 만든다(`/pr` 커맨드의 규칙을 따른다)
- 작업 시작 전과 푸시 직전에 `git pull --rebase origin main`으로 최신화한다
- `main`에 force push하지 않는다
- GUI 코드 변경 시 `cd desktop && bun run extract`로 i18n 카탈로그 업데이트 필수
- Rust 코드 변경 시 `cargo fmt --all`로 포맷 확인 필수
- PR 단계의 CI 검증이 없으므로, 변경 범위에 해당하는 포맷·린트·테스트를 푸시 전에 로컬에서 통과시킨다
- 푸시 후 CI 결과를 확인하고, 실패하면 바로 수정 커밋을 올린다 (Rust Format Check, Rust Unit Test, JavaScript/TypeScript Lint Check, Frontend Unit Tests)

## CLI 서브커맨드 가이드라인

MCP 도구와 동일한 기능을 CLI 서브커맨드로 제공한다. 새 CLI 커맨드를 추가할 때 아래 규칙을 따른다.

### 아키텍처 원칙

- **핵심 로직 재사용**: MCP 도구와 CLI 커맨드는 `cheolsu_ops` 크레이트의 동일한 비즈니스 로직을 공유한다.
- **로직 중복 금지**: MCP `tools/*.rs`와 CLI `main.rs` 양쪽에 로직을 복사하지 않는다. 비즈니스 로직은 반드시 `cheolsu_ops`에 위치한다.
- **daemon 통신**: CLI도 MCP와 동일하게 UDS를 통해 `proxy_daemon`과 통신한다. `OpsContext`를 그대로 사용한다.

### 커맨드 구조

- clap derive 모드를 사용한다.
- MCP 도구 카테고리에 맞춰 서브커맨드를 그룹화한다:
  ```
  cheolsu traffic search --host example.com --method GET
  cheolsu rule list
  cheolsu analyze performance
  ```
- 서브커맨드 이름은 MCP 도구 이름과 일관성을 유지한다.

### 파라미터 매핑

- `cheolsu_ops/src/params.rs`의 파라미터 struct를 CLI에서 직접 생성하여 ops 함수에 전달한다.
- Optional 필드는 CLI에서도 optional flag로 유지한다.

### 출력 규칙

- 에러는 stderr로, 결과는 stdout으로 출력한다.
- exit code: 성공=0, 에러=1.
