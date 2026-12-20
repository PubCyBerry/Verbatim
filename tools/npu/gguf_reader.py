"""GGUF 파일에서 설정값과 tensor를 읽는다. 외부 패키지는 numpy만 쓴다.

지원하는 tensor 형식은 F32, F16, BF16, Q8_0이다. transcribe.cpp가 쓰는 GGUF 가운데 F32, F16, Q8_0 파일을
읽을 수 있고, Q4_K_M처럼 K 계열 양자화가 들어간 파일은 읽지 못한다.
"""

import mmap
import struct

import numpy as np

_SCALAR = {0: "<B", 1: "<b", 2: "<H", 3: "<h", 4: "<I", 5: "<i", 6: "<f", 7: "<?", 10: "<Q", 11: "<q", 12: "<d"}
_STRING, _ARRAY = 8, 9
F32, F16, Q8_0, BF16 = 0, 1, 8, 30
_TYPE_NAME = {F32: "F32", F16: "F16", Q8_0: "Q8_0", BF16: "BF16"}


class GGUF:
    def __init__(self, path):
        self._file = open(path, "rb")
        self._map = mmap.mmap(self._file.fileno(), 0, access=mmap.ACCESS_READ)
        self._pos = 0
        magic, version, n_tensors, n_kv = self._unpack("<4sIQQ")
        if magic != b"GGUF" or version < 2:
            raise ValueError(f"{path}: GGUF v2 이상이 아님")
        self.kv = {}
        for _ in range(n_kv):
            key = self._string()
            (kind,) = self._unpack("<I")
            self.kv[key] = self._value(kind)
        self._info = self._pos  # tensor 정보가 시작하는 위치
        self.tensors = {}
        for _ in range(n_tensors):
            name = self._string()
            (n_dims,) = self._unpack("<I")
            dims = self._unpack(f"<{n_dims}Q")
            kind, offset = self._unpack("<IQ")
            self.tensors[name] = (tuple(dims), kind, offset)
        align = self.kv.get("general.alignment", 32)
        self._data = (self._pos + align - 1) // align * align

    def _unpack(self, fmt):
        out = struct.unpack_from(fmt, self._map, self._pos)
        self._pos += struct.calcsize(fmt)
        return out

    def _string(self):
        (n,) = self._unpack("<Q")
        s = self._map[self._pos : self._pos + n].decode("utf-8", "replace")
        self._pos += n
        return s

    def _value(self, kind):
        if kind == _STRING:
            return self._string()
        if kind == _ARRAY:
            item, n = self._unpack("<IQ")
            return [self._value(item) for _ in range(n)]
        return self._unpack(_SCALAR[kind])[0]

    def type_name(self, name):
        kind = self.tensors[name][1]
        return _TYPE_NAME.get(kind, f"type {kind}")

    def tensor(self, name):
        """tensor를 float32 배열로 돌려준다. 축 순서는 torch와 같다(GGUF에 적힌 순서의 반대)."""
        dims, kind, offset = self.tensors[name]
        count = int(np.prod(dims, dtype=np.int64))
        start = self._data + offset
        if kind == F32:
            flat = np.frombuffer(self._map, np.float32, count, start).copy()
        elif kind == F16:
            flat = np.frombuffer(self._map, np.float16, count, start).astype(np.float32)
        elif kind == BF16:
            flat = (np.frombuffer(self._map, np.uint16, count, start).astype(np.uint32) << 16).view(np.float32)
        elif kind == Q8_0:
            # 32개 값마다 fp16 scale 하나와 int8 32개.
            blocks = np.frombuffer(self._map, np.dtype([("d", "<f2"), ("q", "i1", 32)]), count // 32, start)
            flat = (blocks["d"].astype(np.float32)[:, None] * blocks["q"].astype(np.float32)).reshape(-1)
        else:
            raise ValueError(f"{name}: 지원하지 않는 tensor 형식 {kind} (F32, F16, Q8_0 GGUF를 쓸 것)")
        return flat.reshape(tuple(reversed(dims)))


if __name__ == "__main__":
    # python gguf_reader.py model.gguf general.architecture  ->  설정값 하나를 출력
    import sys

    print(GGUF(sys.argv[1]).kv[sys.argv[2]])
