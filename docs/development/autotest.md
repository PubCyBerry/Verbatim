---
type: Guide
title: 자동 시험
description: adb로 샘플 음성을 받아쓰게 하는 방법과 extra, 결과로 찍히는 줄, 기록 꺼내기, 성능 측정
---

# 자동 시험

기기에서 받아쓰기의 과정 전체를 adb로 시험하는 방법을 설명합니다.

기기를 USB로 연결한 상태에서 내장 샘플 음성을 받아쓰기 과정 전체에 통과시키고 결과를 logcat으로 확인합니다.

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
& $adb shell am start -n dev.verbatim.demo/.Autotest --es autotest ko-26s
& $adb logcat -s Verbatim:*
```

`.Autotest`는 `android.permission.DUMP` 권한이 있어야 열리므로 adb로는 실행할 수 있고 다른 앱은 실행할 수 없습니다.

| extra | 값 |
|---|---|
| `--es autotest` | `ko-10s`, `ko-26s`, `en-26s`(PC에서만). `file:<이름>`이면 기기의 `Android/data/dev.verbatim.demo/files/autotest/`에 넣어 둔 음성 파일(m4a, mp3, wav, flac, ogg 등). PC에서는 16 kHz 16-bit WAV만 읽음. 푼 소리의 길이와 끝까지 풀었는지를 `AUTOTEST_SOUND` 줄에 남김 |
| `--es model` | `2b-q8_0`, `2b-q4_k_m`, `nano-q8_0`, `qwen3-asr-1.7b-q8_0`, `qwen3-asr-1.7b-q4_k_m`, `qwen3-asr-0.6b-q8_0`, `whisper-large-v3-turbo-q8_0`, `tinyasr-ko`, `tinyasr-en` |
| `--es language` | 언어 코드 또는 `auto` |
| `--ei threads` | CPU 스레드 수. NPU로 실행하면 앱과 같은 한도(4개)를 적용함 |
| `--ez clean`, `--ez partials` | 자동 포맷, 중간 결과 표시 |
| `--ef vadThreshold` | 음성 판정 임계값 |
| `--ez realtime` | `false`면 음성을 실제 속도로 기다리지 않고 한꺼번에 넣음(속도 측정용) |
| `--es device` | `cpu`면 NPU가 있어도 CPU로 실행. `npu`면 NPU가 없는 기기에서 실패로 끝남. 저장하지 않음 |
| `--ez words` | 단어 타임스탬프 |
| `--ez diarize` | 화자 구분. `--ez keep true`로 이어 실행하면 화자 번호가 유지됨 |
| `--ez keep` | `true`면 방금 받아쓴 기록에 이어 붙임. 결과에는 이번 시험의 구간만 적음 |
| `--ez save` | `true`면 결과를 기록에 저장. 기본값은 저장하지 않음 |
| `--ez compare` | `true`면 받아쓰지 않고, 받은 음성 모델마다 받아써 견줌. "음성 모델 비교"를 열어 두면 화면에도 나옴. 설정과 기록은 바꾸지 않음 |
| `--ez import` | `true`면 `file:<이름>`을 홈에서 고른 음성 파일처럼 받아씀. 사본을 만들고 풀고 화자를 나누는 데까지 지나가고, 길이와 걸린 시간을 `AUTOTEST_IMPORT` 줄에 남김. `--ez save true`가 아니면 끝난 뒤 기록을 지움 |
| `--ez pack` | `false`면 `--ez import true`에서 구간을 28초까지 묶지 않고 하나씩 전사함 |
| `--ez keyboard` | `true`면 음성 키보드에 넣음. 음성 키보드가 열릴 때까지 60초 기다리므로, 그 사이에 다른 앱의 입력란을 누름 |
| `--es fix` | 음성 키보드의 고치기 버튼으로 샘플 음성을 넣고, 들은 말 대신 이 값을 지시로 읽음(예: `"목요일을 금요일로 바꿔"`). `--ez keyboard true`와 함께 쓰면 받아쓴 글을 고치고, 혼자 쓰면 60초 안에 선택한 글을 고치고, 10초가 지나도 선택하지 않으면 커서가 있는 줄을 고침. `\|`로 나누면 차례로 이어서 고침 |
| `--es answer` | `--es fix`의 지시를 규칙이 읽지 못하면 언어 모델의 답 대신 3초 뒤에 이 글을 씀. 모델 없이 키보드의 흐름을 볼 때 씀. `\|`로 나누면 지시마다 하나씩 씀 |
| `--es tidy`, `--ei tidyMs` | 자동 포맷에서 언어 모델의 답 대신, 받은 글에서 `찾을 글=>바꿀 글`만 바꾼 것을 `tidyMs`(기본값 500 ms) 뒤에 씀. `\|`로 나누면 여러 곳을 바꾸고, 찾을 글이 없으면 고칠 것이 없다는 답이 됨. 모델 없이 키보드의 흐름을 볼 때 씀. `--es tidy` 없이 다음 시험을 실행할 때까지 남음 |
| `--ez partialBudget` | `false`면 느린 중간 결과를 건너뛰는 규칙을 끔. 규칙이 있을 때와 없을 때의 지연을 비교하는 용도 |
| `--ez rarePartials` | `true`면 2분을 기다리지 않고 처음부터 중간 결과를 드물게 뽑음. 언어를 고른 앱의 받아쓰기에만 해당함. 전력을 비교하는 용도 |
| `--ez writeEarly` | `true`면 말이 0.2초 멈췄을 때 확정할 글을 미리 받아씀. 말이 끝난 뒤 글이 확정될 때까지의 시간과 전력을 비교하는 용도. 정하지 않으면 앱의 값(`app/src/controller/recording.rs`의 `WRITES_EARLY`, 지금은 끔)을 씀 |
| `--ez recheck` | `true`면 이 모델에 저장해 둔 "NPU 결과 검증" 결과를 지우고 다시 검증 |
| `--es rewrite`, `--es text` | 언어 모델에 지시(`rewrite`)와 고칠 글(`text`)을 넘김. 둘을 함께 쓰고, `--es autotest` 없이 씀 |
| `--es joined` | 바로 앞에 한 말까지 합쳐 함께 듣는 시간(초). `off`면 구간마다 따로 들음. 정하지 않으면 15. 함께 들은 길이는 `partial`과 `segment` 줄의 `before`에 찍힘 |
| `--es second` | 말이 끝나면 다시 받아쓸 모델. 값은 `--es model`과 같고, 그 밖의 값이면 다시 받아쓰지 않음. 걸린 시간은 `second pass` 줄에 찍힘 |
| `--es writer`, `--ez think` | `--es rewrite`에 쓰는 언어 모델(`gemma-4-e2b-q4_0`, `lfm3-1.7b-q4_0`, `qwen3-1.7b-q4_k_m`, `raon-1-nano-q4_k_m`)과 답하기 전에 생각할지 여부. 앱 설정에 저장됨 |
| `--ez prepare`, `--ei stopAfter` | `--es rewrite`에서 묻기 전에 모델을 열고 지시문을 읽어 둘지 여부와, 물은 뒤 멈출 때까지의 초 수 |
| `--ei bench` | 성능 측정. 내장 한국어 샘플의 5.4초 구간과 21.5초 구간을 이 초 수 이상 번갈아 전사하면서 배터리 전류를 100 ms마다 기록. `--es autotest` 없이 씀 |
| `--ez stop` | `true`면 실행하고 있거나 차례를 기다리는 자동 시험과 성능 측정을 그만두고 `AUTOTEST_STOPPED` 줄을 남김. 그 시험이 넣은 음성의 글은 버리고, 시험 때문에 바뀐 설정은 그대로 둠. 사용자가 말하는 중인 것은 멈추지 않음. 다른 값과 함께 쓰면 멈춘 다음 그 시험을 실행함(시험을 실행하면 사용자의 받아쓰기도 멈춤) |
| `--ei benchIdle` | 성능 측정에서 전사하기 전에 쉬면서 전류를 기록하는 초 수. 기본값 15 |

`AUTOTEST_RESULT` 줄에 구간 수, 음성 길이, 처리 시간, RTFx, 메모리 사용량, 실행한 중간 결과 수(`partialRuns`), 말이 잠깐 멈췄을 때 미리 받아쓴 수(`earlyRuns`)와 그 가운데 확정된 글로 쓴 수(`earlyUsed`), 구간이 닫힌 때부터 최종 결과가 나올 때까지 걸린 시간의 최댓값(`maxFinalLatency`)이 찍히고, `AUTOTEST_WORDS` 줄에 구간별 단어와 시각이, `AUTOTEST_SPEAKERS` 줄에 화자별로 나눈 글이, `AUTOTEST_DEVICE_CHECK` 줄에 NPU 결과 검증의 통과 여부가 찍힙니다. 모델, 언어처럼 설정에 있는 값은 앱 설정에 저장됩니다.

`--es rewrite`는 단계가 바뀔 때마다 `AUTOTEST_REWRITE_STEP` 줄을, 끝나면 `AUTOTEST_REWRITE` 줄에 생각한 시간, 전체 시간, 답을 막은 까닭(`refused`), 막지 않고 알릴 것(`noted`), 고친 글을 찍습니다.

기록 하나를 PC로 가져올 때는 `.Export`에 방송을 보냅니다. 받아쓴 글을 꺼내는 것이라 `VERBATIM_LABEL`을 주고 빌드한 시험판에만 있고, 공개하는 APK에는 없습니다. `.Autotest`처럼 `android.permission.DUMP`로 막혀 있어 다른 앱은 보낼 수 없습니다. 다만 제조사의 시스템 앱과, `pm grant`로 이 권한을 받은 앱은 보낼 수 있습니다. 화면을 열거나 마이크와 모델을 쓰지 않고, 기록은 읽기만 합니다.

```powershell
& $adb shell am broadcast -n dev.verbatim.demo/.Export --es export list    # 기록의 번호, 출처, 구간 수, 말한 길이, 녹음 길이, 화자 수, 글자 수
& $adb shell am broadcast -n dev.verbatim.demo/.Export --es export <번호>  # 그 기록을 export-<번호>.jsonl로 복사
& $adb shell am broadcast -n dev.verbatim.demo/.Export --es export clear   # 복사한 것을 모두 지움
```

복사본은 자동 시험의 WAV를 넣는 `Android/data/dev.verbatim.demo/files/autotest/`에 생깁니다. 받아쓴 글이 그대로 들어 있으므로 가져온 뒤에 `clear`로 지웁니다. 지우지 않아도 10분이 지나거나, 앱에서 그 기록을 지우면 지워집니다. 그 사이에 앱이 끝났으면 다음에 시작할 때 지웁니다. logcat에는 `EXPORT_LIST`, `EXPORT_RECORD`, `EXPORT_DONE`(크기와 SHA-256), `EXPORT_CLEARED`, `EXPORT_FAIL` 줄이 찍히고 받아쓴 글은 찍히지 않습니다.

성능 측정은 `BENCH_BEGIN`, `BENCH_RUN`(전사 한 번의 시간과 encoder, decoder 시간), `BENCH_SAMPLES`(전류 기록), `BENCH_END` 줄을 찍고 같은 내용을 `Android/data/dev.verbatim.demo/files/bench/last.txt`에 저장합니다. 충전기를 꽂은 채로 실행하면 결과에 `plugged`가 표시됩니다. 여러 조합을 차례로 재고 표와 그림으로 정리하는 도구는 [tools/bench/](../../tools/bench/README.md)에 있습니다.
