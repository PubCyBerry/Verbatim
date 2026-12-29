# NPU용 encoder 변환

Cohere Transcribe 2와 Qwen3-ASR GGUF의 encoder, Cohere Transcribe 2의 단어 경계 head를 Snapdragon NPU(Hexagon HTP)가 실행하는 QNN context binary로 바꾸는 도구입니다. Whisper large-v3-turbo는 Qualcomm AI Hub Models가 배포하는 변환본을 앱이 직접 받으므로 변환하지 않습니다.

```mermaid
flowchart LR
    G["GGUF"] -->|cargo npu export| O["고정 길이 ONNX<br>encoder_N.onnx"]
    O -->|qairt-converter<br>--float_bitwidth 16| D["DLC (fp16)"]
    D -->|qnn-context-binary-generator<br>soc_model 69, v79| B["context binary<br>encoder_N.bin"]
    B -->|adb push| P["기기의 모델 폴더"]
```

`cargo npu convert`가 context binary를 만드는 데까지 차례로 실행합니다. Qualcomm의 변환 도구는 Linux용이라 Docker 컨테이너에서 실행합니다.

## 준비물

| 항목 | 내용 |
|---|---|
| Docker | 메모리 20 GB 이상 할당 권장 |
| Cohere Transcribe 2의 GGUF | [cohere-transcribe-2.0-nano-gguf](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf), [cohere-transcribe-2.0-gguf](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf)의 `-F16.gguf` |
| Qwen3-ASR의 GGUF | 앱이 쓰는 `-Q8_0.gguf`. `cargo xtask model qwen3-asr-1.7b-q8_0 qwen3-asr-0.6b-q8_0`으로 받음 |
| QAIRT SDK 2.53.0 | `cargo xtask qairt`로 `.toolchain/qnn`에 내려받음(약 3.1 GB). 내려받으면 Qualcomm의 SDK license에 동의하는 것임 |
| 디스크 | Nano 약 3 GB, Cohere Transcribe 2 약 16 GB, Qwen3-ASR 0.6B 약 1.5 GB, 1.7B 약 2.6 GB (중간 파일 포함) |

## 변환

```bash
cargo npu convert models/cohere-transcribe-2.0-nano-F16.gguf models/npu/cohere-transcribe-2.0-nano-npu --seconds 5,10,20,30
```

그래프가 걸리는 시간은 음성이 아니라 그래프의 길이가 정합니다. `--seconds`에 길이를 여러 개 주면 길이마다 그래프를 만들어 파일 하나에 담고, 앱은 음성이 들어가는 가장 짧은 그래프를 실행합니다. 그래프들은 가중치를 함께 씁니다. 그래프가 하나뿐인 파일도 그대로 쓸 수 있습니다.

| 옵션 | 기본값 | 의미 |
|---|---|---|
| `--seconds` | 30 | 그래프가 한 번에 받는 음성의 최대 길이. 여러 개를 쉼표로 나열할 수 있음(Cohere Transcribe 2만). 가장 긴 것보다 긴 구간은 앱이 CPU로 실행 |
| `--parts` | 1 | encoder의 block을 나눠 담을 context binary의 수. Cohere Transcribe 2에만 씀 |
| `--decoder` | 없음 | encoder 대신 decoder를 변환. 앱은 쓰지 않음. 한 번에 계산하는 토큰의 수를 쉼표로 나열. Cohere Transcribe 2에만 씀 |
| `--soc-model`, `--dsp-arch` | 69, v79 | 대상 SoC. 기본값은 Snapdragon 8 Elite(Galaxy S25). Snapdragon 8 Gen 3는 57, v75 |
| `--optimization` | 3 | 그래프를 최적화하는 수준. 높을수록 변환이 오래 걸림 |
| `--boundary` | 없음 | encoder 대신 단어 경계 head를 변환. `--seconds`는 encoder와 같게 줌 |
| `--memory-gb`, `--cpus` | 20, 모두 | 컨테이너의 메모리와 CPU 한도 |

결과는 두 번째 인자로 준 폴더의 `encoder_0.bin`(구간을 나누면 `encoder_1.bin` ..)과 `encoder.json`입니다. `work/` 아래의 ONNX와 DLC는 검증이 끝나면 지워도 됩니다.

Cohere Transcribe 2는 fp16 가중치가 4.1 GB라서 context binary 세 개로 나눕니다. NPU 쪽 프로세서(cDSP)는 32-bit라서 session 하나에 3.75 GB까지 올리고, context binary 하나는 여러 session에 걸칠 수 없습니다. 합계가 3.75 GB를 넘으면 QNN이 두 번째 session을 열어 남은 context를 올리는데, 이 동작은 기기가 지원해야 합니다.

```bash
cargo npu convert models/cohere-transcribe-2.0-F16.gguf models/npu/cohere-transcribe-2.0-npu --parts 3
```

단어 경계 head는 `--boundary`로 변환합니다. 결과는 `boundary.bin`이고, encoder의 파일과 같은 폴더에 두면 앱이 NPU에서 실행합니다. 없으면 CPU가 계산합니다.

```bash
cargo npu convert models/cohere-transcribe-2.0-nano-F16.gguf models/npu/cohere-transcribe-2.0-nano-npu --boundary --seconds 5,10,20,30
```

Qwen3-ASR은 encoder가 작아 context binary 하나에 담습니다. decoder(언어 모델)는 변환하지 않고 CPU에 둡니다.

```bash
cargo npu convert models/Qwen3-ASR-1.7B-Q8_0.gguf models/npu/qwen3-asr-1.7b-npu
```

| 모델 | 옵션 | 결과 | 걸린 시간 (Xeon W-2245) |
|---|---|---|---|
| Cohere Transcribe 2 Nano | 기본값 | `encoder_0.bin` 755 MB | 5분 22초 |
| Cohere Transcribe 2 Nano | `--seconds 5,10,20,30`, `--cpus 3` | `encoder_0.bin` 780 MB | 23분 39초 |
| Cohere Transcribe 2 Nano | `--boundary --seconds 5,10,20,30` | `boundary.bin` 5 MB | 재지 않음 |
| Cohere Transcribe 2 | `--parts 3` | `encoder_0.bin` ~ `encoder_2.bin`, 각 1.37 GB | 25분 41초 |
| Qwen3-ASR 0.6B | 기본값 | `encoder_0.bin` 390 MB | 2분 33초 |
| Qwen3-ASR 1.7B | 기본값 | `encoder_0.bin` 660 MB | 4분 36초 |

### Snapdragon 8 Gen 3

context binary는 Hexagon의 세대마다 다릅니다. v79로 만든 파일을 v75에서 열면 QNN이 지원하지 않는 세대라며 거절합니다. `--soc-model 57 --dsp-arch v75`로 따로 변환해, 이름이 `-v75`로 끝나는 폴더에 둡니다.

```bash
cargo npu convert models/cohere-transcribe-2.0-nano-F16.gguf models/npu/cohere-transcribe-2.0-nano-npu-v75 --seconds 5,10,20,30 --soc-model 57 --dsp-arch v75
cargo npu convert models/Qwen3-ASR-1.7B-Q8_0.gguf models/npu/qwen3-asr-1.7b-npu-v75 --soc-model 57 --dsp-arch v75 --optimization 2
```

Qwen3-ASR은 `--optimization 2`로 변환합니다. 0.6B를 3으로 변환하니 20분이 지나도 끝나지 않아 멈췄고, 2로는 context binary를 만드는 데 0.6B가 70초, 1.7B가 153초 걸렸습니다.

## 앱의 표에 추가

앱은 배포하는 파일의 구성을 표에서 읽습니다. 파일을 다시 변환했으면 표에 추가합니다. 표에 없는 파일은 `libQnnSystem.so`로 구성을 읽으므로 추가하지 않아도 열립니다.

```bash
cargo npu describe models/npu/cohere-transcribe-2.0-nano-npu/encoder_0.bin engine/assets/npu-graphs.txt
```

## 기기로 복사

Snapdragon 8 Elite에서는 Cohere Transcribe 2, Cohere Transcribe 2 Nano, Qwen3-ASR의 파일을, Snapdragon 8 Gen 3에서는 Cohere Transcribe 2 Nano의 파일을 앱의 모델 목록에서 받을 수 있습니다. 공개한 파일을 [taehunkim/verbatim-npu-encoders](https://huggingface.co/taehunkim/verbatim-npu-encoders)에서 PC로 받아 복사해도 됩니다. 직접 변환한 파일을 쓰려면 `encoder_*.bin`과 `boundary.bin`을 기기의 모델 폴더 아래 NPU 폴더에 넣습니다. 양자화 수준만 다른 모델(Q8_0, Q4_K_M)은 같은 폴더를 씁니다.

| 모델 | NPU 폴더 |
|---|---|
| Cohere Transcribe 2 | `cohere-transcribe-2.0-npu` |
| Cohere Transcribe 2 Nano | `cohere-transcribe-2.0-nano-npu` |
| Qwen3-ASR 1.7B | `qwen3-asr-1.7b-npu` |
| Qwen3-ASR 0.6B | `qwen3-asr-0.6b-npu` |
| Whisper large-v3-turbo | `whisper-large-v3-turbo-npu` (앱의 모델 목록에서 받음) |

Snapdragon 8 Gen 3에서는 폴더 이름의 끝에 `-v75`를 붙입니다(예: `cohere-transcribe-2.0-nano-npu-v75`). Whisper는 이 세대의 파일을 쓰지 않습니다.

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
$dir = "/sdcard/Android/data/dev.verbatim.demo/files/models/cohere-transcribe-2.0-nano-npu"
& $adb shell mkdir -p $dir
Get-ChildItem models/npu/cohere-transcribe-2.0-nano-npu/*.bin | ForEach-Object { & $adb push $_.FullName "$dir/" }
```

공개한 Cohere Transcribe 2의 파일은 다음처럼 받아 복사합니다.

```bash
hf download taehunkim/verbatim-npu-encoders --include "sm8750-v79/cohere-transcribe-2.0-npu/*" --local-dir npu
adb push npu/sm8750-v79/cohere-transcribe-2.0-npu /sdcard/Android/data/dev.verbatim.demo/files/models/
```

복사한 뒤 앱의 모델 목록을 다시 열면 그 모델에 "NPU용 encoder 있음"이 표시됩니다. 앱은 NPU용 encoder가 있는 모델의 encoder를 NPU에서 실행하고, `boundary.bin`이 있으면 단어 경계 head도 NPU에서 실행합니다.

## 그래프 구성

NPU는 입력 크기가 고정된 그래프만 실행하고 연산을 fp16으로 계산합니다. `src/cohere.rs`는 transcribe.cpp의 encoder(`src/arch/cohere_v2/encoder.cpp`)와 같은 연산을 다음과 같이 옮깁니다.

| 항목 | 처리 |
|---|---|
| 길이 | mel을 최대 길이까지 0으로 채우고, 유효한 frame을 표시한 mask 세 개(`mask0`, `mask1`, `mask2`)를 입력으로 받음. subsampling의 각 단과 conv module, attention이 mask를 적용 |
| layout | 내부 표현은 `[1, 채널, 1, 시간]`. linear는 1x1 convolution, BatchNorm은 depthwise convolution에 합침 |
| RMSNorm | 축의 최댓값으로 나눈 뒤 제곱해 fp16 범위(65504)를 넘지 않게 함 |
| attention mask | 가려진 frame의 점수에 -30000을 더함 |
| RoPE | 길이가 고정이라 회전 값을 상수로 넣음 |
| 출력 | `enc_dec`(decoder 입력), `ctc_hidden`과 `wbh_hidden`(단어 타임스탬프 head의 입력). CTC head는 CPU가 계산 |

`src/decoder.rs`는 decoder(`src/arch/cohere_v2/decoder.cpp`)를 옮깁니다. 앱은 decoder를 CPU에서 실행하므로 이 그래프를 쓰지 않습니다. 까닭과 잰 값은 [Cohere Transcribe 2 Nano의 decoder를 NPU에서 실행한 결과](../../docs/benchmarks/2026-12-23-s25-npu-decoder.md)에 있습니다. 그래프는 둘로 나뉩니다. `decoder_cross`는 cross-attention의 key와 value를 음성마다 한 번 계산하고, `decoder_N`은 토큰 N개를 한 번에 읽어 자리마다 다음 토큰을 냅니다.

| 항목 | 처리 |
|---|---|
| KV cache | 두지 않음. 실행할 때마다 토큰열 전체를 계산하고, 자리마다 점수가 가장 높은 토큰의 번호만 출력 |
| 위치와 mask | 자리마다 위치와 볼 수 있는 자리, frame을 입력으로 받음 |
| 음성 뒤의 frame | encoder의 출력이 모두 0일 수 있어 key를 정규화할 때 0으로 나누지 않게 함 |

`src/boundary.rs`는 단어 경계 head를 옮깁니다. GroupNorm이 쓰는 평균은 음성의 길이에 따라 달라지므로, 그래프 전체 길이로 구한 평균에 길이의 비율(`scale`)을 곱합니다.

`src/qwen.rs`는 Qwen3-ASR의 encoder(`src/arch/qwen3_asr/encoder.cpp`)를 옮깁니다. 입력은 `mel`과 유효한 token을 표시한 `mask`, 출력은 decoder에 넣는 `enc_out`입니다.

| 항목 | 처리 |
|---|---|
| chunk | 원래 encoder는 mel을 1초(100 frame) chunk로 나눠 chunk마다 convolution 3단을 따로 계산함. 그래프는 chunk 사이에 0인 열 4개를 끼워 한 줄로 이은 뒤 한 번에 계산하고, 각 단 뒤에 그 열을 다시 0으로 만듦. stride 2인 convolution 3단을 지나면 chunk마다 token 13개가 나옴 |
| 길이 | mel을 최대 길이까지 0으로 채움. 음성이 끝난 뒤의 token은 `mask`로 attention에서 가림 |
| 위치 정보 | chunk마다 0번부터 시작하는 sinusoidal 값을 상수로 넣음 |
| LayerNorm | 평균을 뺀 뒤 축의 최댓값으로 나눠 제곱해 fp16 범위를 넘지 않게 함 |
| GELU | 입력을 -5와 5 사이로 자른 값에 GELU를 적용하고, 5를 넘는 부분은 그대로 더함. HTP의 fp16 GELU는 입력이 크면 값이 틀리고, 0.6B는 block 14에서 입력이 58까지 커짐. `x * 0.5 * (1 + erf(x / sqrt(2)))`의 연산 순서로 쓰면 변환기가 GELU 하나로 합침 |
| attention | key의 bias를 뺌. softmax 결과는 같고 점수의 최댓값이 0.6B에서 243에서 28로 줄어듦 |

## 검증

| 명령 | 용도 |
|---|---|
| `cargo npu check` | ONNX를 fp32로 실행해 transcribe.cpp의 dump와 비교하고, 모든 중간값이 fp16의 범위 안에 있는지 확인. `--outputs`를 주면 다른 곳에서 실행한 출력을 비교 |
| `cargo npu simulate` | HTP 시뮬레이터가 있는 컨테이너에서 명령을 실행 |
| `cargo npu check-boundary` | 단어 경계 head의 그래프를 dump와 비교 |
| `cargo npu check-decoder` | decoder의 그래프를 dump의 글로 실행해 다음 토큰을 비교 |
| `cargo npu describe` | context binary의 그래프와 입출력을 앱의 표(`engine/assets/npu-graphs.txt`)에 추가 |
| `cargo npu inputs` | 그래프에 넣는 값을 파일로 씀. `run_graph`로 그래프 하나만 실행할 때 씀 |
| `cargo npu f32` | GGUF의 encoder 가중치 가운데 Q8_0인 것을 F32로 풀어 쓴 사본을 만듦. Qwen3-ASR의 기준값을 낼 때 씀 |

### decoder

dump는 `TRANSCRIBE_COHERE_V2_DUMP_LEVEL=full`로 만듭니다. `--prompt`는 dump를 만들 때 쓴 prompt의 토큰이고, 순서는 GGUF의 `prefix_token_ids`, 모드, 언어입니다. 아래는 verbatim 모드와 한국어입니다.

```bash
cargo npu check-decoder work/decoder ref --prompt 13764,7,4,5,221,110
```

### 앱의 전사 결과

`engine/tests/npu.rs`는 앱의 실행 코드로 CPU와 시뮬레이터에서 같은 음성을 전사해 글과 단어 시각을 비교합니다. `models`의 모델 파일과 `models/npu`의 NPU용 encoder를 씁니다.

```bash
cargo npu simulate cargo test --locked -p verbatim-engine --release --test npu -- --ignored --nocapture qwen3_asr
```

시험은 `cohere_transcribe_2`(Nano), `qwen3_asr`(0.6B), `whisper` 세 가지입니다. 시뮬레이터는 실제 NPU보다 매우 느립니다. encoder를 한 번 실행하는 데 Nano는 약 4분, Qwen3-ASR 0.6B는 약 5분, Whisper는 약 26분이 걸립니다.

### encoder의 출력

기준값은 [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) v0.6.0을 따로 받아 PC에서 빌드하고 `TRANSCRIBE_DUMP_DIR=<폴더>`, `TRANSCRIBE_COHERE_V2_DUMP_LEVEL=light`로 실행하면 나옵니다. 아래에서 `ref`는 dump 폴더, `out`은 변환 결과 폴더입니다.

```bash
# 1. fp32 그래프가 transcribe.cpp와 같은지, 중간값이 fp16의 범위 안에 있는지
cargo npu check out/work/onnx ref
# 2. context binary를 HTP 시뮬레이터로 실행해 비교
cargo npu inputs out/work/onnx ref out/in
cargo npu simulate cargo run --locked -p verbatim-engine --release --example run_graph -- \
    out/encoder_0.bin out/htp mel=out/in/mel.raw mask0=out/in/mask0.raw mask1=out/in/mask1.raw mask2=out/in/mask2.raw
cargo npu check out/work/onnx ref --outputs out/htp
```

컨테이너는 저장소의 루트에서 명령을 실행하므로 `out`은 저장소 안의 상대 경로여야 합니다. Qwen3-ASR의 입력은 `mel`과 `mask`입니다.

Qwen3-ASR의 그래프는 Q8_0 GGUF를 CPU로 실행한 dump와 정확히 같지 않습니다. transcribe.cpp의 CPU 경로는 Q8_0 가중치와 곱할 때 입력값도 8 bit로 양자화하고, convolution을 F16으로 계산하기 때문입니다. 그래프가 원래 encoder와 같은 계산을 하는지는 두 차이를 없앤 뒤 비교합니다.

```bash
# encoder 가중치를 F32로 푼 사본을 만들고, 이 사본을 transcribe-cli로 실행해 dump(ref32)를 냄
cargo npu f32 models/Qwen3-ASR-0.6B-Q8_0.gguf work/Qwen3-ASR-0.6B-encF32.gguf
# convolution의 입력과 kernel을 F16으로 반올림한 그래프를 만들어 비교
cargo npu export models/Qwen3-ASR-0.6B-Q8_0.gguf work/f16conv --f16-conv
cargo npu check work/f16conv ref32
```

| 비교 | 0.6B의 가장 큰 상대 오차 | 1.7B의 가장 큰 상대 오차 |
|---|---:|---:|
| 변환에 쓰는 그래프와 Q8_0 GGUF의 dump | 3.0e-1 | 9.1e-2 |
| 변환에 쓰는 그래프와 F32 사본의 dump | 5.5e-2 | 4.6e-3 |
| `--f16-conv` 그래프와 F32 사본의 dump | 5.5e-3 | 1.3e-4 |

시뮬레이터는 session이 하나라서 합계가 3.75 GB를 넘는 Cohere Transcribe 2의 context binary 세 개를 한 번에 올리지 못합니다. 이때는 `run_graph`로 하나씩 실행하고 앞 구간의 출력 `hidden_out.raw`를 다음 구간의 입력 `hidden_in`으로 넘깁니다.
