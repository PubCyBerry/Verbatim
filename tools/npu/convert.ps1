<#
.SYNOPSIS
    Cohere Transcribe 2나 Qwen3-ASR GGUF의 encoder를 Snapdragon NPU용 파일로 변환한다.

.DESCRIPTION
    Qualcomm AI Runtime(QAIRT) SDK의 변환 도구를 Docker 컨테이너(Linux)에서 실행한다. Docker만 있으면 된다.

    1. Docker 이미지(tools/npu/Dockerfile)를 만든다.
    2. QAIRT SDK가 없으면 .toolchain/qnn에 내려받는다(약 3.1 GB). 내려받으면 Qualcomm의 SDK license에 동의하는 것이다.
    3. GGUF의 encoder를 고정 길이 ONNX로 내보내고, fp16 DLC를 거쳐 QNN context binary로 컴파일한다.

    결과는 -Out 폴더의 encoder_0.bin(구간을 나누면 encoder_1.bin ..)과 encoder.json이다.
    이 파일들을 기기의 모델 폴더 아래 NPU 폴더로 복사한다. 폴더 이름은 tools/npu/README.md에 있다.

.PARAMETER Gguf
    변환할 모델의 GGUF. F16이나 Q8_0 파일을 읽는다. Q8_0 파일로 변환하면 가중치의 양자화 오차가 그대로 들어간다.

.PARAMETER Seconds
    그래프가 한 번에 받는 음성의 최대 길이(초). 이보다 긴 구간은 앱이 CPU로 실행한다.

.PARAMETER Parts
    encoder의 block을 나눠 담을 context binary의 수. context binary 하나가 NPU의 메모리 한도를 넘을 때 늘린다.
    Cohere Transcribe 2에만 쓴다.

.EXAMPLE
    pwsh tools/npu/convert.ps1 -Gguf models/cohere-transcribe-2.0-nano-F16.gguf -Out models/npu/cohere-transcribe-2.0-nano-npu

.EXAMPLE
    pwsh tools/npu/convert.ps1 -Gguf models/Qwen3-ASR-1.7B-Q8_0.gguf -Out models/npu/qwen3-asr-1.7b-npu
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Gguf,
    [Parameter(Mandatory)][string]$Out,
    [int]$Seconds = 30,
    [int]$Parts = 1,
    # Snapdragon 8 Elite(Galaxy S25). 다른 SoC의 값은 QAIRT 문서의 "Supported Snapdragon Devices"에 있다.
    [int]$SocModel = 69,
    [string]$DspArch = 'v79',
    [int]$MemoryGb = 20
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$image = 'verbatim-qairt:2.53'
$sdkVersion = '2.53.0.261127'

function Invoke-Docker {
    & docker @args
    if ($LASTEXITCODE -ne 0) { throw "docker $($args[0]) 실패" }
}

# Docker는 Windows 경로를 C:/... 형태로 받는다.
function Get-MountPath([string]$Path) { (Resolve-Path $Path).Path.Replace('\', '/') }

$ggufFile = Get-Item $Gguf
New-Item -ItemType Directory -Force $Out | Out-Null
$qnn = Join-Path $root '.toolchain/qnn'
New-Item -ItemType Directory -Force $qnn | Out-Null

Invoke-Docker build -q -t $image $PSScriptRoot | Out-Null
$tools = "$(Get-MountPath $PSScriptRoot):/tools:ro"
Invoke-Docker run --rm -v $tools -v "$(Get-MountPath $qnn):/qnn" $image python3 /tools/fetch_sdk.py /qnn

Invoke-Docker run --rm "--memory=${MemoryGb}g" `
    -v $tools `
    -v "$(Get-MountPath (Join-Path $qnn "sdk/qairt/$sdkVersion")):/qairt:ro" `
    -v "$(Get-MountPath $ggufFile.DirectoryName):/gguf:ro" `
    -v "$(Get-MountPath $Out):/out" `
    $image bash /tools/convert_encoder.sh "/gguf/$($ggufFile.Name)" /out $Seconds $Parts $SocModel $DspArch

Write-Host "변환 완료: $((Resolve-Path $Out).Path)"
