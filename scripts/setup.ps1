<#
.SYNOPSIS
    Verbatim 빌드에 필요한 것을 준비한다.

.DESCRIPTION
    1. transcribe.cpp v0.6.0 소스를 third_party/transcribe.cpp에 받고 patches/transcribe.cpp의 수정을 적용한다.
       GPU 백엔드를 컴파일하는 데 쓰는 Vulkan-Headers, SPIRV-Headers, OpenCL-Headers도 third_party에 받는다.
       NPU 실행 코드를 컴파일하는 데 쓰는 Qualcomm QNN header는 .toolchain/qnn/include에 받는다(Python 3 필요).
    2. -InstallSdk를 주면 Android SDK, NDK, CMake를 .toolchain/android-sdk에 설치한다.
       라이선스 동의는 sdkmanager가 묻는 화면에서 직접 한다.
    3. local.properties에 SDK 경로를 적는다.
    4. -Model을 주면 PC에서 기기로 옮길 GGUF 모델을 models/에 받는다.

.EXAMPLE
    pwsh scripts/setup.ps1
    pwsh scripts/setup.ps1 -InstallSdk
    pwsh scripts/setup.ps1 -Model Q8_0
    pwsh scripts/setup.ps1 -Model whisper-large-v3-turbo-Q8_0
#>
[CmdletBinding()]
param(
    [switch]$InstallSdk,
    [string]$SdkRoot,
    [ValidateSet('', 'Q8_0', 'Q4_K_M', 'nano-Q8_0', 'qwen3-asr-1.7b-Q8_0', 'qwen3-asr-0.6b-Q8_0', 'whisper-large-v3-turbo-Q8_0')]
    [string]$Model = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

$TranscribeTag = 'v0.6.0'
$TranscribeCommit = 'fcdf11ce393741db1bf7a84c9d3b6d74c6684866'
# NDK에는 Vulkan C header만 있다. ggml의 Vulkan 백엔드는 vulkan.hpp와 SPIRV-Headers도 쓴다.
$VulkanSdkTag = 'vulkan-sdk-1.4.370.0'
# Android에는 OpenCL header가 없다. ggml의 OpenCL 백엔드를 컴파일할 때만 쓴다.
$OpenClHeadersTag = 'v2026.05.29'
$KhronosHeaders = @(
    @{ Name = 'Vulkan-Headers'; Tag = $VulkanSdkTag; Commit = 'ca4ece43971296ea761ab4d80425b2bdc142db71'; Probe = 'include' },
    @{ Name = 'SPIRV-Headers'; Tag = $VulkanSdkTag; Commit = 'fb1379425b16e58dcbdda7be0f8604a7f5cdce78'; Probe = 'include' },
    @{ Name = 'OpenCL-Headers'; Tag = $OpenClHeadersTag; Commit = '6fe718c31a45fe25151362a72ef041c3a1047cbd'; Probe = 'CL' }
)
$CmdlineToolsZip = 'commandlinetools-win-17093898_latest.zip'
$SdkPackages = @(
    'platform-tools',
    'platforms;android-36',
    'build-tools;36.0.0',
    'ndk;28.2.13676358',
    'cmake;3.31.6'
)

function Get-RemoteFile([string]$Url, [string]$Path) {
    New-Item -ItemType Directory -Force (Split-Path -Parent $Path) | Out-Null
    # curl은 끊긴 다운로드를 이어 받는다(-C -).
    & curl.exe -fL --retry 3 -C - -o $Path $Url
    if ($LASTEXITCODE -ne 0) { throw "다운로드 실패: $Url" }
}

# 1. transcribe.cpp ---------------------------------------------------------
$tcpp = Join-Path $root 'third_party/transcribe.cpp'
if (Test-Path (Join-Path $tcpp 'include/transcribe.h')) {
    Write-Host "transcribe.cpp: 이미 있음 ($tcpp)"
} else {
    Write-Host "transcribe.cpp $TranscribeTag 받는 중"
    & git clone --depth 1 --branch $TranscribeTag https://github.com/handy-computer/transcribe.cpp $tcpp
    if ($LASTEXITCODE -ne 0) { throw 'git clone 실패' }
}
$head = (& git -C $tcpp rev-parse HEAD).Trim()
if ($head -ne $TranscribeCommit) {
    Write-Warning "transcribe.cpp가 검증한 commit과 다릅니다: $head (검증한 commit: $TranscribeCommit)"
}
foreach ($patch in Get-ChildItem (Join-Path $root 'patches/transcribe.cpp') -Filter *.patch | Sort-Object Name) {
    # 거꾸로 적용할 수 있으면 이미 적용된 것이다.
    & git -C $tcpp apply --reverse --check $patch.FullName 2>$null
    if ($LASTEXITCODE -eq 0) {
        Write-Host "patch: 이미 적용됨 ($($patch.Name))"
        continue
    }
    & git -C $tcpp apply $patch.FullName
    if ($LASTEXITCODE -ne 0) { throw "patch 적용 실패: $($patch.Name)" }
    Write-Host "patch: 적용함 ($($patch.Name))"
}

foreach ($headers in $KhronosHeaders) {
    $dir = Join-Path $root "third_party/$($headers.Name)"
    if (Test-Path (Join-Path $dir $headers.Probe)) {
        Write-Host "$($headers.Name): 이미 있음 ($dir)"
    } else {
        Write-Host "$($headers.Name) $($headers.Tag) 받는 중"
        & git clone --depth 1 --branch $headers.Tag "https://github.com/KhronosGroup/$($headers.Name)" $dir
        if ($LASTEXITCODE -ne 0) { throw 'git clone 실패' }
    }
    $head = (& git -C $dir rev-parse HEAD).Trim()
    if ($head -ne $headers.Commit) {
        Write-Warning "$($headers.Name)가 검증한 commit과 다릅니다: $head (검증한 commit: $($headers.Commit))"
    }
}

# QNN header는 Qualcomm의 license를 따르는 파일이라 저장소에 두지 않고 Qualcomm AI Runtime SDK에서 받는다.
$python = if ($env:VERBATIM_PYTHON) { $env:VERBATIM_PYTHON }
          else { (Get-Command python, python3 -ErrorAction SilentlyContinue | Select-Object -First 1).Source }
if ($python) {
    & $python (Join-Path $PSScriptRoot 'fetch_qnn_headers.py') (Join-Path $root '.toolchain/qnn/include')
    if ($LASTEXITCODE -ne 0) { throw 'QNN header를 받지 못했습니다' }
} else {
    Write-Warning 'Python 3을 찾지 못해 QNN header를 받지 못했습니다. Python을 설치하거나 VERBATIM_PYTHON에 경로를 준 뒤 다시 실행하세요. NPU 없이 빌드하려면 -Pverbatim.qnn=false를 줍니다.'
}

# 2. Android SDK ------------------------------------------------------------
if (-not $SdkRoot) {
    $local = Join-Path $root '.toolchain/android-sdk'
    $SdkRoot = if ($InstallSdk -or (Test-Path $local)) { $local }
               elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME }
               elseif ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT }
               else { Join-Path $env:LOCALAPPDATA 'Android/Sdk' }
}

if ($InstallSdk) {
    $sdkmanager = Join-Path $SdkRoot 'cmdline-tools/latest/bin/sdkmanager.bat'
    if (-not (Test-Path $sdkmanager)) {
        $zip = Join-Path $root ".toolchain/dl/$CmdlineToolsZip"
        Get-RemoteFile "https://dl.google.com/android/repository/$CmdlineToolsZip" $zip
        $tmp = Join-Path $SdkRoot 'cmdline-tools/_extract'
        Expand-Archive -Path $zip -DestinationPath $tmp -Force
        Move-Item (Join-Path $tmp 'cmdline-tools') (Join-Path $SdkRoot 'cmdline-tools/latest')
        Remove-Item $tmp -Recurse -Force
    }
    # 패키지 이름의 ';'이 cmd에서 잘리지 않도록 따옴표로 감싼다.
    $quoted = ($SdkPackages | ForEach-Object { "`"$_`"" }) -join ' '
    & cmd /c "`"$sdkmanager`" --sdk_root=`"$SdkRoot`" $quoted"
    if ($LASTEXITCODE -ne 0) { throw 'sdkmanager 실패' }
}

# 3. local.properties ---------------------------------------------------------
if (Test-Path (Join-Path $SdkRoot 'platforms')) {
    $escaped = (Resolve-Path $SdkRoot).Path.Replace('\', '\\').Replace(':', '\:')
    Set-Content -Path (Join-Path $root 'local.properties') -Value "sdk.dir=$escaped" -Encoding ascii
    Write-Host "Android SDK: $SdkRoot"
} else {
    Write-Warning "Android SDK를 찾지 못했습니다 ($SdkRoot). -InstallSdk로 설치하거나 Android Studio에서 SDK Platform 36, NDK 28.2.13676358, CMake 3.31.6을 설치한 뒤 다시 실행하세요."
}

# 4. 모델 -------------------------------------------------------------------
if ($Model) {
    $repo, $file, $size, $sha256 = switch ($Model) {
        'Q8_0'      { 'cohere-transcribe-2.0-gguf', 'cohere-transcribe-2.0-Q8_0.gguf', 2352361856, '5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca' }
        'Q4_K_M'    { 'cohere-transcribe-2.0-gguf', 'cohere-transcribe-2.0-Q4_K_M.gguf', 1404711296, '27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890' }
        'nano-Q8_0' { 'cohere-transcribe-2.0-nano-gguf', 'cohere-transcribe-2.0-nano-Q8_0.gguf', 527797280, '2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89' }
        'qwen3-asr-1.7b-Q8_0' { 'Qwen3-ASR-1.7B-gguf', 'Qwen3-ASR-1.7B-Q8_0.gguf', 2185030624, '9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7' }
        'qwen3-asr-0.6b-Q8_0' { 'Qwen3-ASR-0.6B-gguf', 'Qwen3-ASR-0.6B-Q8_0.gguf', 850423456, 'f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8' }
        'whisper-large-v3-turbo-Q8_0' { 'whisper-large-v3-turbo-gguf', 'whisper-large-v3-turbo-Q8_0.gguf', 886381728, '257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220' }
    }
    $target = Join-Path $root "models/$file"
    if ((Test-Path $target) -and (Get-Item $target).Length -eq $size) {
        Write-Host "모델: 이미 있음"
    } else {
        Get-RemoteFile "https://huggingface.co/handy-computer/$repo/resolve/main/$file" $target
    }
    $actual = (Get-FileHash -Algorithm SHA256 $target).Hash.ToLower()
    if ($actual -ne $sha256) { throw "모델 파일 검증(SHA-256) 실패: $target" }
    Write-Host "모델: $target"
    Write-Host "기기로 복사: adb push `"$target`" /sdcard/Android/data/dev.verbatim.demo/files/models/"
}

Write-Host '준비 완료. 빌드: pwsh scripts/build.ps1'
