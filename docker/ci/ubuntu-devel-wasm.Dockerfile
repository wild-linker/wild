ARG BASE_IMAGE=ghcr.io/wild-linker/wild/ci-ubuntu-devel-base-amd64:latest
FROM ${BASE_IMAGE}

RUN eatmydata apt-get update \
    && eatmydata apt-get -y install \
        gcc-multilib \
        lld-23 \
        llvm-23 \
        wabt \
        wasi-libc \
    && update-alternatives --install /usr/bin/wasm-ld wasm-ld /usr/bin/wasm-ld-23 23 \
    && update-alternatives --set wasm-ld /usr/bin/wasm-ld-23 \
    && wasm-ld --version \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*

RUN eatmydata rustup target add wasm32-wasip1
