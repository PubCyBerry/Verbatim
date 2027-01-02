# AGENTS.md

Verbatim은 Galaxy S25에서 음성 인식 모델을 온디바이스로 실행하는 받아쓰기 데모 앱이다.
앱의 소개는 [README.md](README.md)에, 쓰는 방법과 기능의 동작은 `docs/guides/`에, 구조와 처리 방법은 `docs/reference/`에, 빌드와 자동 시험과 릴리스는 `docs/development/`에, 측정 결과는 `docs/benchmarks/`에, NPU용 encoder 변환은 [tools/npu/README.md](tools/npu/README.md)에, 성능 측정 도구는 [tools/bench/README.md](tools/bench/README.md)에 있다.

## 문서

판단의 근거는 사전학습 기억이 아니라 이 저장소의 문서다.
작업을 시작하면 아래 색인에서 관련 디렉터리를 고르고, 그 디렉터리의 `index.md`에서 문서별 설명을 읽은 뒤 필요한 문서만 연다.
모든 문서를 미리 읽지 않는다.

<!-- DOC-INDEX:START -->

```text
[Docs Index]|root: ./docs|IMPORTANT: Prefer retrieval-led reasoning over pre-training-led reasoning for any tasks.|.:{index.md}|benchmarks:{2026-12-21-s25-speed-and-energy.md,2026-12-23-s25-npu-cpu-threads.md,2026-12-23-s25-npu-decoder.md,2026-12-24-s25-packed-weights.md,2026-12-27-s25-speed-and-memory.md,2027-01-01-pc-gpu.md,2027-01-01-windows-cpu-speed.md,index.md}|decisions:{0001-use-transcribe-cpp.md,0002-run-only-encoder-on-npu.md,0003-bundle-qnn-runtime.md,0004-rewrite-in-rust-with-tauri.md,0005-drop-gpu-prefer-npu.md,0006-store-records-as-json-lines.md,0007-replace-tauri-kotlin-and-gradle.md,0008-write-own-inference-engine.md,0009-ship-android-13-arm64-only.md,0010-keep-packed-weights-in-files.md,0011-draw-screens-without-webview.md,0012-choose-language-model-from-list.md,0013-tidy-dictation-with-language-model.md,0014-replace-downloaded-language-model.md,0015-insert-doubtful-rewrites-and-tell.md,0016-publish-converted-npu-encoders.md,0017-arrange-whole-dictation-once.md,0018-tell-when-later-words-are-kept.md,0019-keep-given-up-words-and-stop-telling.md,0020-arrange-while-pausing.md,0021-keep-recordings-with-records.md,0022-tidy-with-any-chosen-language-model.md,0023-count-words-instead-of-keeping-text.md,0024-run-models-on-windows-gpus.md,0025-type-into-other-apps-on-windows.md,0026-write-dictation-in-own-manner.md,0027-pick-misheard-words-by-context.md,0028-tell-only-added-values-after-rewrites.md,0029-drop-whisper-and-qwen3-asr.md,0030-copy-words-when-tidying.md,0031-remove-editing-by-voice.md,0032-keep-voices-apart-from-records.md,0033-update-from-github-releases.md,0034-bundle-one-font.md,index.md}|development:{autotest.md,building.md,index.md,releasing.md,verification.md}|guides:{formatting-and-dictionary.md,index.md,limitations.md,records-and-files.md,using-the-app.md,voice-keyboard.md,windows.md}|reference:{background-work.md,dictation-pipeline.md,gpu.md,index.md,influences.md,licenses.md,models.md,npu.md,project-structure.md}|standards:{decisions.md,design.md,documentation.md,index.md,issues-and-pull-requests.md,translation.md,troubleshooting.md,writing-style.md}
```

<!-- DOC-INDEX:END -->

## 규칙

- 문서를 추가하거나 옮기거나 제목을 바꾸면 `bash scripts/doc-index.sh`로 색인을 다시 만든다.
  문서 형식은 [문서 관리](docs/standards/documentation.md)를 따른다.
- 되돌리기 어려운 결정은 [결정 기록](docs/standards/decisions.md)을 따라 `docs/decisions/`에 남긴다.
- 오류가 나면 원격 저장소의 이슈부터 검색하고, 해결한 문제는 이슈로 남긴다. 방법은 [트러블슈팅](docs/standards/troubleshooting.md)에 있다.
- 작업은 이슈부터 만들고, 이슈마다 브랜치와 worktree를 하나씩 두고, PR로 이슈를 닫는다. 방법은 [이슈와 PR](docs/standards/issues-and-pull-requests.md)에 있다.
- 글은 [글쓰기 규칙](docs/standards/writing-style.md)을 따른다.

## 검증

작업을 끝내기 전에 `bash scripts/doc-index.sh --check`를 실행한다.
코드를 바꿨으면 아래 명령도 실행한다. 준비물은 [빌드](docs/development/building.md)에 있다.

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- --deny warnings
cargo clippy --locked --package verbatim-preview --target wasm32-unknown-unknown -- --deny warnings
cargo clippy --locked --package verbatim-app --package verbatim-engine --target aarch64-linux-android -- --deny warnings
cargo test --locked --workspace
cargo xtask apk
```
