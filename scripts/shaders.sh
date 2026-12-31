#!/usr/bin/env bash
# nn/src/gpu/shaders의 HLSL을 DXIL로 컴파일한다. Windows의 Git Bash에서 실행한다.
#
#   bash scripts/shaders.sh          다시 컴파일해 저장소의 .dxil을 바꾼다
#   bash scripts/shaders.sh --check  다시 컴파일한 것이 저장소의 .dxil과 바이트까지 같은지 본다
#
# 컴파일러의 버전이 다르면 같은 소스에서도 바이트가 달라지므로 아래 버전의 Windows SDK만 쓴다.
set -euo pipefail

sdk=10.0.26100.0
version=1.7.2308.16
dxc="/c/Program Files (x86)/Windows Kits/10/bin/$sdk/x64/dxc.exe"

cd "$(dirname "$0")/../nn/src/gpu/shaders"
[ -x "$dxc" ] || { echo "Windows SDK $sdk is not installed" >&2; exit 1; }
found=$("$dxc" --version)
[[ $found == *"$version"* ]] || { echo "expected dxc $version, found: $found" >&2; exit 1; }

check=false
[ "${1:-}" = --check ] && check=true
out=$(mktemp -d)
trap 'rm -rf "${out:?}"' EXIT

failed=false
compile() {
  local name=$1 source=$2
  shift 2
  "$dxc" -nologo -O3 -WX -T cs_6_4 -E main -Qstrip_debug "$@" "$source" -Fo "$(cygpath -w "$out/$name.dxil")"
  if ! $check; then
    cp "$out/$name.dxil" "$name.dxil"
    echo "compiled: $name.dxil"
  elif cmp -s "$out/$name.dxil" "$name.dxil"; then
    echo "same: $name.dxil"
  else
    echo "different: $name.dxil" >&2
    failed=true
  fi
}

compile quantize quantize.hlsl
compile many8 many.hlsl -D FOUR=0
compile many4 many.hlsl -D FOUR=1
compile few8 few.hlsl -D FOUR=0
compile few4 few.hlsl -D FOUR=1
compile attend4 attend.hlsl -D LANES=4
compile attend1 attend.hlsl -D LANES=1
for name in norm gate sum heads taps image flip side pick best; do compile "$name" "$name.hlsl"; done
if $failed; then exit 1; fi
