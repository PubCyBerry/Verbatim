#!/usr/bin/env python3
"""Qualcomm AI Runtime(QAIRT) SDK를 내려받아 모델 변환에 쓰는 부분만 푼다.

tools/npu/convert.ps1이 Docker 컨테이너 안에서 실행한다. SDK는 Qualcomm의 license를 따르는 비공개
소프트웨어라 저장소와 Docker 이미지에 넣지 않는다. 내려받으면 그 license에 동의하는 것이다.

    python3 fetch_sdk.py <디렉터리>

<디렉터리>/sdk-dl 에 압축 파일(약 3.1 GB)을 받고 <디렉터리>/sdk/qairt/<판> 에 푼다.
"""

import hashlib
import os
import pathlib
import shutil
import sys
import urllib.request
import zipfile

# scripts/fetch_qnn_headers.py, gradle/libs.versions.toml의 qnnRuntime과 같은 판이어야 한다.
VERSION = "2.53.0.261127"
URL = (
    "https://softwarecenter.qualcomm.com/api/download/software/sdks/"
    f"Qualcomm_AI_Runtime_Community/All/{VERSION}/v{VERSION}.zip"
)
ZIP_SIZE = 3_122_799_471
ZIP_SHA256 = "8984f54e1404afc04678dabb6cf4ee04d983143753061889da831f7ebadba580"
ROOT = f"qairt/{VERSION}/"
# 변환 도구, 그 도구가 쓰는 라이브러리와 Python 모듈, 시뮬레이터 시험 프로그램을 컴파일하는 header.
PARTS = ("bin/", "lib/x86_64-linux-clang/", "lib/python/", "include/QNN/", "LICENSE.pdf", "QNN_NOTICE.txt")


def download(path):
    """끊긴 자리부터 이어 받는다."""
    have = path.stat().st_size if path.is_file() else 0
    if have > ZIP_SIZE:
        path.unlink()
        have = 0
    while have < ZIP_SIZE:
        req = urllib.request.Request(URL, headers={"Range": f"bytes={have}-", "User-Agent": "curl/8"})
        with urllib.request.urlopen(req, timeout=120) as r, open(path, "ab") as f:
            if r.status != 206:
                sys.exit(f"서버가 Range 요청을 받지 않음 (HTTP {r.status})")
            while chunk := r.read(1 << 22):
                f.write(chunk)
                have += len(chunk)
                print(f"\r  {have / 1e6:8.0f} / {ZIP_SIZE / 1e6:.0f} MB", end="", flush=True)
    print()


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 22):
            h.update(chunk)
    return h.hexdigest()


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    base = pathlib.Path(sys.argv[1]).resolve()
    sdk = base / "sdk" / "qairt" / VERSION
    stamp = sdk / ".verbatim-qairt-tools"
    if stamp.is_file() and stamp.read_text() == ZIP_SHA256:
        print(f"QAIRT SDK {VERSION}: 이미 있음")
        return

    archive = base / "sdk-dl" / f"v{VERSION}.zip"
    archive.parent.mkdir(parents=True, exist_ok=True)
    if not archive.is_file() or archive.stat().st_size != ZIP_SIZE:
        print(f"QAIRT SDK {VERSION} 받는 중 ({URL})")
        download(archive)
    print("압축 파일 검증 중 (SHA-256)")
    if sha256(archive) != ZIP_SHA256:
        sys.exit(f"SDK 압축 파일의 해시가 다름. {archive}를 지우고 다시 실행할 것")

    print("푸는 중")
    count = 0
    with zipfile.ZipFile(archive) as z:
        for info in z.infolist():
            rel = info.filename[len(ROOT):] if info.filename.startswith(ROOT) else None
            if info.is_dir() or rel is None or not rel.startswith(PARTS):
                continue
            if rel.startswith("/") or ".." in rel.split("/"):
                sys.exit(f"압축 파일에 예상하지 못한 경로가 있음: {info.filename}")
            out = sdk / rel
            if not (out.is_file() and out.stat().st_size == info.file_size):
                out.parent.mkdir(parents=True, exist_ok=True)
                with z.open(info) as src, open(out, "wb") as dst:
                    shutil.copyfileobj(src, dst, 1 << 20)
                count += 1
            # 실행 권한은 zip의 Unix mode에 들어 있다.
            mode = info.external_attr >> 16
            if mode & 0o111:
                os.chmod(out, 0o755)
    stamp.write_text(ZIP_SHA256)
    print(f"QAIRT SDK {VERSION}: 파일 {count}개를 {sdk}에 풂")


if __name__ == "__main__":
    main()
