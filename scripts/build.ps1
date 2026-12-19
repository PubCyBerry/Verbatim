<#
.SYNOPSIS
    Visual Studio C++ 환경을 불러온 뒤 gradlew를 실행한다.

.DESCRIPTION
    GPU 백엔드(Vulkan)의 shader를 컴파일하는 도구는 빌드하는 PC에서 실행되므로 host C++ 컴파일러가 필요하다.
    Windows에서는 MSVC(cl.exe)를 쓰는데, cl.exe는 Visual Studio 환경 변수가 있어야 동작한다.
    이 스크립트는 그 환경 변수를 현재 프로세스에 불러온 뒤 gradlew에 인자를 그대로 넘긴다.
    GPU 백엔드(OpenCL)는 kernel 소스를 넣는 데 Python을 쓴다. PATH에 python이 없으면 uv가 관리하는 Python을 찾아 넘긴다.
    인자가 없으면 release APK를 빌드한다.

.EXAMPLE
    pwsh scripts/build.ps1
    pwsh scripts/build.ps1 :app:testDebugUnitTest :app:assembleRelease
#>
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$GradleArgs
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (-not (Test-Path $vswhere)) {
        throw 'Visual Studio를 찾지 못했습니다. "C++를 사용한 데스크톱 개발" 워크로드를 설치하거나 -Pverbatim.vulkan=false로 빌드하세요.'
    }
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vs) {
        throw 'MSVC C++ 도구가 설치된 Visual Studio를 찾지 못했습니다. -Pverbatim.vulkan=false로 빌드하면 필요하지 않습니다.'
    }
    $vcvars = Join-Path $vs 'VC/Auxiliary/Build/vcvars64.bat'
    foreach ($line in (& cmd /c "`"$vcvars`" >nul 2>&1 && set")) {
        if ($line -match '^([^=]+)=(.*)$') {
            Set-Item -Path "env:$($Matches[1])" -Value $Matches[2]
        }
    }
    Write-Host "Visual Studio 환경: $vs"
}

if (-not $env:VERBATIM_PYTHON -and -not (Get-Command python3, python -ErrorAction SilentlyContinue)) {
    if (Get-Command uv -ErrorAction SilentlyContinue) {
        $python = (& uv python find 2>$null | Select-Object -First 1)
        if ($python -and (Test-Path $python)) {
            $env:VERBATIM_PYTHON = $python
            Write-Host "Python: $python"
        }
    }
    if (-not $env:VERBATIM_PYTHON) {
        Write-Warning 'Python을 찾지 못했습니다. OpenCL 백엔드를 빼려면 -Pverbatim.opencl=false로 빌드하세요.'
    }
}

if (-not $GradleArgs) { $GradleArgs = @(':app:assembleRelease') }
& (Join-Path $root 'gradlew.bat') @GradleArgs
exit $LASTEXITCODE
