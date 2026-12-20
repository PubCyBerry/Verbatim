#!/usr/bin/env python3
"""Qualcomm AI Runtime(QAIRT) SDK에서 QNN header만 내려받는다.

NPU 실행 코드(app/src/main/cpp/npu)는 QNN C API header로 컴파일한다. header는 Qualcomm의 license를
따르는 비공개 저작물이라 저장소에 넣지 않는다. SDK 압축 파일은 약 3 GB이므로 통째로 받지 않고,
HTTP Range 요청으로 압축 파일의 목록과 include/QNN 아래 항목만 읽는다.

    python fetch_qnn_headers.py <출력 디렉터리>

<출력 디렉터리>/QNN/QnnInterface.h 처럼 놓인다. 받은 파일 전체의 해시가 MANIFEST_SHA256과 다르면 실패한다.
"""

import hashlib
import io
import pathlib
import shutil
import sys
import time
import urllib.request
import zipfile

# 앱에 넣는 com.qualcomm.qti:qnn-runtime(app/build.gradle.kts)과 같은 판이어야 한다.
VERSION = "2.53.0.261127"
URL = (
    "https://softwarecenter.qualcomm.com/api/download/software/sdks/"
    f"Qualcomm_AI_Runtime_Community/All/{VERSION}/v{VERSION}.zip"
)
PREFIX = f"qairt/{VERSION}/include/QNN/"
# 정렬한 "상대 경로\0파일의 sha256\n" 줄 전체의 sha256.
MANIFEST_SHA256 = "fc90b12c41147fae16a97cd33407366110dd9191008f12149a32f7091b02ef9f"

BLOCK = 1 << 20
RETRIES = 4


class RangeReader(io.RawIOBase):
    """원격 파일을 Range 요청으로 읽는 읽기 전용 파일. 읽은 블록은 메모리에 둔다."""

    def __init__(self, url):
        self.url = url
        self.pos = 0
        self.blocks = {}
        # 서버가 HEAD를 받지 않으므로 첫 바이트를 요청해 전체 크기와 redirect된 주소를 얻는다.
        with self._open(0, 0) as r:
            self.url = r.geturl()
            self.size = int(r.headers["Content-Range"].rsplit("/", 1)[1])
            r.read()

    def _open(self, first, last):
        req = urllib.request.Request(self.url, headers={"Range": f"bytes={first}-{last}", "User-Agent": "curl/8"})
        for attempt in range(RETRIES):
            try:
                r = urllib.request.urlopen(req, timeout=120)
                break
            except OSError:
                # 연결이 끊기거나 서버가 잠시 거절한 경우다. 마지막 시도의 오류는 그대로 올린다.
                if attempt == RETRIES - 1:
                    raise
                time.sleep(2 ** attempt)
        if r.status != 206:
            raise OSError(f"server ignored the Range request (HTTP {r.status})")
        return r

    def _fetch(self, first_block, last_block):
        first = first_block * BLOCK
        last = min((last_block + 1) * BLOCK, self.size) - 1
        with self._open(first, last) as r:
            data = r.read()
        if len(data) != last - first + 1:
            raise OSError("short read")
        for i in range(first_block, last_block + 1):
            self.blocks[i] = data[(i - first_block) * BLOCK : (i - first_block + 1) * BLOCK]

    def readable(self):
        return True

    def seekable(self):
        return True

    def tell(self):
        return self.pos

    def seek(self, offset, whence=io.SEEK_SET):
        base = {io.SEEK_SET: 0, io.SEEK_CUR: self.pos, io.SEEK_END: self.size}[whence]
        self.pos = base + offset
        return self.pos

    def read(self, n=-1):
        if n < 0:
            n = self.size - self.pos
        n = max(0, min(n, self.size - self.pos))
        if n == 0:
            return b""
        first, last = self.pos // BLOCK, (self.pos + n - 1) // BLOCK
        missing = [i for i in range(first, last + 1) if i not in self.blocks]
        if missing:
            # 빠진 블록을 한 번의 요청으로 받는다.
            self._fetch(missing[0], missing[-1])
        out = b"".join(self.blocks[i] for i in range(first, last + 1))
        start = self.pos - first * BLOCK
        self.pos += n
        return out[start : start + n]

    def readinto(self, b):
        data = self.read(len(b))
        b[: len(data)] = data
        return len(data)


def manifest_digest(files):
    h = hashlib.sha256()
    for rel in sorted(files):
        h.update(rel.encode() + b"\0" + hashlib.sha256(files[rel]).hexdigest().encode() + b"\n")
    return h.hexdigest()


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    out = pathlib.Path(sys.argv[1]).resolve()
    stamp = out / "QNN" / ".verbatim-qnn-headers"
    want = f"{VERSION} {MANIFEST_SHA256}\n"
    if stamp.is_file() and stamp.read_text() == want:
        print(f"QNN header {VERSION}: 이미 있음")
        return

    reader = RangeReader(URL)
    files = {}
    with zipfile.ZipFile(reader) as z:
        for info in z.infolist():
            if info.is_dir() or not info.filename.startswith(PREFIX):
                continue
            rel = info.filename[len(PREFIX) :]
            if rel.startswith("/") or ".." in rel.split("/"):
                sys.exit(f"압축 파일에 예상하지 못한 경로가 있음: {info.filename}")
            files[rel] = z.read(info)
    digest = manifest_digest(files)
    if digest != MANIFEST_SHA256:
        sys.exit(f"QNN header {VERSION}의 해시가 다름: {digest} (기대한 값 {MANIFEST_SHA256})")

    target = out / "QNN"
    if target.exists():
        shutil.rmtree(target)
    for rel, data in files.items():
        path = target / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    stamp.write_text(want)
    print(f"QNN header {VERSION}: 파일 {len(files)}개, {sum(map(len, files.values())) // 1024} KiB")


if __name__ == "__main__":
    main()
