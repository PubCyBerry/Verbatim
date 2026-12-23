# 성능 측정 도구

기기에서 모델과 실행 장치(`cpu`, `npu`) 조합마다 전사 시간과 배터리 전력을 재고, 속도와 전성비와 전사 정확도의 Pareto frontier를 구합니다. 잰 결과는 [docs/benchmarks/](../../docs/benchmarks/index.md)에 있습니다.

| 명령 | 역할 |
|---|---|
| `run <기기> <결과 폴더> <모델> <실행 장치>...` | 조합마다 기기가 식기를 기다린 뒤 앱의 성능 측정(`--ei bench`)을 실행하고 보고 파일, logcat, 전압 기록을 받아 옴 |
| `report <결과 폴더>... <그림 폴더>` | 조합별 전사 시간, 전력, 에너지와 Pareto frontier를 표로 출력하고 그림 세 장을 그림 |

## 준비

| 대상 | 조건 |
|---|---|
| 기기 | ADB 연결, 충전기 분리, 잠금 해제, 모델 파일과 NPU용 encoder 설치 |
| PC | 그림에 쓸 한글 글꼴(Pretendard, 맑은 고딕, Noto Sans CJK KR 가운데 하나) |

잠금 화면이 떠 있으면 앱이 화면 뒤에서 제한된 상태로 실행되어 다른 조합과 값을 비교할 수 없습니다. `run`은 조합을 시작할 때와 끝낼 때 잠금 여부를 확인하고, 잠겨 있으면 멈춥니다. 측정하는 동안에는 3초마다 화면을 깨웁니다.

## 실행

```bash
export MINSEC=45 RECHECK=1
cargo run -p verbatim-bench -- run <adb devices에 나오는 이름> out nano-q8_0 cpu npu
cargo run -p verbatim-bench -- report out out/fig
```

모델을 바꿔 같은 결과 폴더로 여러 번 실행하면 `report`가 한 표로 모읍니다. 같은 조합을 다시 잴 때는 결과 폴더를 나누고 `report out1 out2 out/fig`처럼 폴더를 모두 적습니다. 속도와 전력은 측정별 값의 평균으로 계산합니다.

| 환경 변수 | 기본값 | 뜻 |
|---|---|---|
| `MINSEC` | 60 | 전사를 이어 가는 최소 시간(초) |
| `IDLESEC` | 15 | 전사하기 전에 쉴 때의 전력을 재는 시간(초) |
| `THREADS` | 8 | CPU 스레드 수. NPU로 실행하는 Cohere Transcribe 2 계열과 Whisper는 앱이 4개까지만 씀 |
| `GATE` | 36.5 | 기기 표면 온도(SKIN)가 이 값 이하로 내려간 뒤 시작 |
| `MINWAIT` | 0 | 온도와 상관없이 식히는 최소 시간(초). 실행 장치끼리 비교할 때는 180을 쓰고 순서를 바꿔 두 번 잼 |
| `MAXWAIT` | 480 | 식기를 기다리는 최대 시간(초) |
| `MINLEVEL` | 20 | 배터리 잔량(%)이 이보다 낮으면 중단 |
| `RECHECK` | 0 | 1이면 NPU 결과 검증을 다시 실행 |
| `ALLOW_CHARGING` | 0 | 1이면 충전 중에도 실행하고 그 결과도 정리. 전력 값은 쓸 수 없음 |
| `ADB` | `.toolchain/android-sdk/platform-tools/adb` | adb 경로 |

## 계산 방법

| 값 | 계산 |
|---|---|
| 전류 | 앱이 100 ms마다 읽는 `BatteryManager`의 `BATTERY_PROPERTY_CURRENT_NOW`. S25에서는 약 0.3초마다 갱신 |
| 전압 | `run`이 3초마다 `dumpsys battery`로 읽은 값. 앱이 받는 전압은 늦게 바뀌어서 쓰지 않음 |
| 전사 중 전력 | 전류와 전압을 곱한 값의 전사 구간 시간 평균 |
| 쉴 때의 전력 | 전사 직전 10초의 평균. 화면이 켜져 있고 앱이 떠 있는 상태 |
| 음성 1분당 에너지 | (전사 중 전력 - 쉴 때의 전력) × 전사 시간 ÷ 전사한 음성 길이 × 60 |
| 글자 오류율 | `src/report.rs`의 `MODELS`에 옮겨 적은 값. 이 도구로 잰 값이 아님 |

`report`는 요청한 실행 장치에서 실행되고 두 음성의 전사 결과가 기준 글과 유사도 0.9 이상인 조합만 씁니다.
