# NPU용 encoder 변환

Cohere Transcribe 2 GGUF의 encoder를 Snapdragon NPU(Hexagon HTP)가 실행하는 QNN context binary로 바꾸는 도구입니다. Whisper large-v3-turbo는 Qualcomm AI Hub Models가 배포하는 변환본을 앱이 직접 받으므로 변환하지 않습니다.

```mermaid
flowchart LR
    G["F16 GGUF"] -->|cohere_encoder_onnx.py| O["고정 길이 ONNX<br>encoder_N.onnx"]
    O -->|qairt-converter<br>--float_bitwidth 16| D["DLC (fp16)"]
    D -->|qnn-context-binary-generator<br>soc_model 69, v79| B["context binary<br>encoder_N.bin"]
    B -->|adb push| P["기기의 모델 폴더"]
```

## 준비물

| 항목 | 내용 |
|---|---|
| Docker | 변환 도구가 Linux용이라 컨테이너에서 실행. 메모리 20 GB 이상 할당 권장 |
| F16 GGUF | [cohere-transcribe-2.0-nano-gguf](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf), [cohere-transcribe-2.0-gguf](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf)의 `-F16.gguf` |
| QAIRT SDK 2.53.0 | `convert.ps1`이 없으면 `.toolchain/qnn`에 내려받음(약 3.1 GB). 내려받으면 Qualcomm의 SDK license에 동의하는 것임 |
| 디스크 | Nano 약 3 GB, Cohere Transcribe 2 약 16 GB (중간 파일 포함) |

## 변환

```powershell
pwsh tools/npu/convert.ps1 `
    -Gguf models/cohere-transcribe-2.0-nano-F16.gguf `
    -Out models/npu/cohere-transcribe-2.0-nano-npu
```

| 옵션 | 기본값 | 의미 |
|---|---|---|
| `-Seconds` | 30 | 그래프가 한 번에 받는 음성의 최대 길이. 이보다 긴 구간은 앱이 CPU로 실행 |
| `-Parts` | 1 | encoder의 block을 나눠 담을 context binary의 수 |
| `-SocModel`, `-DspArch` | 69, v79 | 대상 SoC. 기본값은 Snapdragon 8 Elite(Galaxy S25) |
| `-MemoryGb` | 20 | 컨테이너의 메모리 한도 |

결과는 `-Out` 폴더의 `encoder_0.bin`(구간을 나누면 `encoder_1.bin` ..)과 `encoder.json`입니다. `work/` 아래의 ONNX와 DLC는 검증이 끝나면 지워도 됩니다.

Cohere Transcribe 2는 fp16 가중치가 4.1 GB라서 context binary 세 개로 나눕니다. NPU 쪽 프로세서(cDSP)는 32-bit라서 session 하나에 3.75 GB까지 올리고, context binary 하나는 여러 session에 걸칠 수 없습니다. 합계가 3.75 GB를 넘으면 QNN이 두 번째 session을 열어 남은 context를 올리는데, 이 동작은 기기가 지원해야 합니다.

```powershell
pwsh tools/npu/convert.ps1 `
    -Gguf models/cohere-transcribe-2.0-F16.gguf `
    -Out models/npu/cohere-transcribe-2.0-npu -Parts 3
```

| 모델 | 옵션 | 결과 | 걸린 시간 (Xeon W-2245) |
|---|---|---|---|
| Cohere Transcribe 2 Nano | 기본값 | `encoder_0.bin` 755 MB | 5분 22초 |
| Cohere Transcribe 2 | `-Parts 3` | `encoder_0.bin` ~ `encoder_2.bin`, 각 1.37 GB | 25분 41초 |

## 기기로 복사

`encoder_*.bin`을 기기의 모델 폴더 아래 NPU 폴더에 넣습니다. 양자화 수준만 다른 모델(Q8_0, Q4_K_M)은 같은 폴더를 씁니다.

| 모델 | NPU 폴더 |
|---|---|
| Cohere Transcribe 2 | `cohere-transcribe-2.0-npu` |
| Cohere Transcribe 2 Nano | `cohere-transcribe-2.0-nano-npu` |
| Whisper large-v3-turbo | `whisper-large-v3-turbo-npu` (앱의 모델 목록에서 받음) |

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
$dir = "/sdcard/Android/data/dev.verbatim.demo/files/models/cohere-transcribe-2.0-nano-npu"
& $adb shell mkdir -p $dir
Get-ChildItem models/npu/cohere-transcribe-2.0-nano-npu/encoder_*.bin | ForEach-Object { & $adb push $_.FullName "$dir/" }
```

복사한 뒤 앱의 모델 목록을 다시 열면 그 모델에 "NPU용 encoder 있음"이 표시됩니다. 설정 패널의 실행 장치에서 NPU를 고르면 encoder를 NPU에서 실행합니다.

## 그래프 구성

NPU는 입력 크기가 고정된 그래프만 실행하고 연산을 fp16으로 계산합니다. `cohere_encoder_onnx.py`는 transcribe.cpp의 encoder(`src/arch/cohere_v2/encoder.cpp`)와 같은 연산을 다음과 같이 옮깁니다.

| 항목 | 처리 |
|---|---|
| 길이 | mel을 최대 길이까지 0으로 채우고, 유효한 frame을 표시한 mask 세 개(`mask0`, `mask1`, `mask2`)를 입력으로 받음. subsampling의 각 단과 conv module, attention이 mask를 적용 |
| layout | 내부 표현은 `[1, 채널, 1, 시간]`. linear는 1x1 convolution, BatchNorm은 depthwise convolution에 합침 |
| RMSNorm | 축의 최댓값으로 나눈 뒤 제곱해 fp16 범위(65504)를 넘지 않게 함 |
| attention mask | 가려진 frame의 점수에 -30000을 더함 |
| RoPE | 길이가 고정이라 회전 값을 상수로 넣음 |
| 출력 | `enc_dec`(decoder 입력), `ctc_hidden`과 `wbh_hidden`(단어 타임스탬프 head의 입력). head 자체는 transcribe.cpp가 CPU로 계산 |

## 검증 도구

| 파일 | 용도 |
|---|---|
| `check_encoder.py` | ONNX를 ONNX Runtime(fp32)으로 실행해 transcribe.cpp의 dump와 비교. `--outputs`를 주면 다른 곳에서 실행한 출력을 비교 |
| `fp16_ranges.py` | 실제 음성의 mel로 모든 중간값의 최댓값을 구해 fp16 범위를 넘는 tensor가 있는지 확인 |
| `sim/run_graph.cpp` | 앱의 실행 코드(`app/src/main/cpp/npu/qnn_runner.cpp`)로 context binary를 PC의 HTP 시뮬레이터에서 실행 |
| `sim/run_encoder.cpp` | 앱의 연결 코드(`whisper_npu.cpp`, `cohere_npu.cpp`)까지 같은 시뮬레이터에서 실행해 transcribe.cpp에 넘기는 값을 파일로 저장 |
| `gguf_reader.py` | numpy만 쓰는 GGUF reader |

기준값은 transcribe.cpp를 PC에서 빌드해 `TRANSCRIBE_DUMP_DIR=<폴더>`, `TRANSCRIBE_COHERE_V2_DUMP_LEVEL=light`로 실행하면 나옵니다. 아래는 컨테이너 안에서 실행하는 순서입니다(`/tools`는 이 폴더, `/npu`는 `app/src/main/cpp/npu`, `/ref`는 dump 폴더).

```bash
# 1. fp32 그래프가 transcribe.cpp와 같은지
python3 /tools/check_encoder.py --graphs /out/work/onnx --ref /ref
# 2. fp16 범위
python3 /tools/fp16_ranges.py --graphs /out/work/onnx --mel /ref/enc.mel.in.f32
# 3. HTP 시뮬레이터로 실행해 비교
clang++ -std=c++17 -O2 -DVERBATIM_HAVE_QNN=1 -I/qairt/include/QNN -I/npu \
    /tools/sim/run_graph.cpp /npu/qnn_runner.cpp -ldl -lpthread -o run_graph
python3 /tools/check_encoder.py --graphs /out/work/onnx --ref /ref --write-inputs in
./run_graph /out/encoder_0.bin htp mel=in/mel.raw mask0=in/mask0.raw mask1=in/mask1.raw mask2=in/mask2.raw
python3 /tools/check_encoder.py --graphs /out/work/onnx --ref /ref --outputs htp
# 4. 앱의 연결 코드로 실행. app/ 아래에 enc_dec.raw, ctc_hidden.raw, wbh_hidden.raw가 생김
clang++ -std=c++17 -O2 -DVERBATIM_HAVE_QNN=1 -I/qairt/include/QNN -I/npu /tools/sim/run_encoder.cpp \
    /npu/qnn_runner.cpp /npu/whisper_npu.cpp /npu/cohere_npu.cpp -ldl -lpthread -o run_encoder
mkdir -p app && ./run_encoder cohere /out /ref/enc.mel.in.f32 app 768 1024
```

`run_encoder`의 마지막 두 인자는 `encoder.json`의 `d_enc`와 `d_dec`입니다.

시뮬레이터는 실제 NPU보다 매우 느립니다. Nano는 11초 그래프 한 번에 약 100초, 30초 그래프 한 번에 약 4분이 걸립니다.

시뮬레이터는 session이 하나라서 합계가 3.75 GB를 넘는 Cohere Transcribe 2의 context binary 세 개를 한 번에 올리지 못합니다. 이때는 `run_graph`로 하나씩 실행하고 `hidden_out`을 다음 구간의 `hidden_in`으로 넘깁니다.

```bash
./run_graph /out/encoder_0.bin p0 mel=in/mel.raw mask0=in/mask0.raw mask1=in/mask1.raw mask2=in/mask2.raw
./run_graph /out/encoder_1.bin p1 hidden_in=p0/hidden_out.raw mask2=in/mask2.raw
./run_graph /out/encoder_2.bin p2 hidden_in=p1/hidden_out.raw mask2=in/mask2.raw
```
