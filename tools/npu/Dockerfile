# Qualcomm AI Runtime(QAIRT) SDK의 Linux용 도구를 실행하는 환경. cargo npu가 이미지를 만들고 실행한다.
# SDK 자체는 이미지에 넣지 않고 실행할 때 /qairt로 마운트한다.
FROM ubuntu:22.04 AS convert

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
        python3 python3-pip python3-dev \
        clang make libc++-dev libc++abi-dev libunwind-14 libatomic1 \
        ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# QAIRT 2.53의 bin/check-python-dependency가 권장하는 버전.
RUN pip3 install --no-cache-dir \
        numpy==1.26.4 onnx==1.17.0 protobuf==5.29.3 pyyaml==6.0.3 pandas==2.3.3 packaging==24.0 \
        six==1.16.0 lxml==5.2.1 mako==1.2.0 rich==13.9.4 pydantic==2.8.2 absl-py==2.1.0 \
        aenum==3.1.15 attrs==23.2.0 jsonschema==4.19.0 decorator==4.4.2 invoke==1.7.3 \
        joblib==1.4.0 psutil==6.1.1 typing-extensions==4.14.0 tabulate==0.9.0 \
        safetensors==0.4.3 scipy==1.15.3 onnxruntime==1.19.2

ENV QAIRT_SDK_ROOT=/qairt \
    QNN_SDK_ROOT=/qairt \
    SNPE_ROOT=/qairt \
    PATH=/qairt/bin/x86_64-linux-clang:$PATH \
    LD_LIBRARY_PATH=/qairt/lib/x86_64-linux-clang \
    PYTHONPATH=/qairt/lib/python
WORKDIR /work

# HTP 시뮬레이터로 앱의 NPU 실행 코드(engine)를 시험하는 환경. 저장소를 /repo로 마운트한다.
FROM convert AS simulate

RUN apt-get update && apt-get install -y --no-install-recommends \
        cmake ninja-build g++ libclang-dev pkg-config git curl \
    && rm -rf /var/lib/apt/lists/*
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal --default-toolchain stable

# rust-toolchain.toml의 Android와 WASM target은 여기서 쓰지 않으므로 받지 않는다.
# 저장소의 .toolchain에 있는 Android SDK는 다른 OS의 것일 수 있어 쓰지 않게 한다.
ENV PATH=/root/.cargo/bin:$PATH \
    RUSTUP_TOOLCHAIN=stable \
    ANDROID_HOME=/none \
    LIBCLANG_PATH=/usr/lib/llvm-14/lib
WORKDIR /repo
