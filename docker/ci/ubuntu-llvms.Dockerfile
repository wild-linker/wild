ARG BASE_IMAGE=ghcr.io/wild-linker/wild/ci-ubuntu-base-amd64:latest
FROM ${BASE_IMAGE}

# Ubuntu 26.04 provides LLVM 19–22; apt.llvm.org provides LLVM 23.
RUN eatmydata apt-get update \
    && eatmydata apt-get install -y --no-install-recommends \
        lsb-release wget software-properties-common gnupg \
    && wget https://apt.llvm.org/llvm.sh \
    && chmod +x llvm.sh \
    && ./llvm.sh 23 \
    && rm llvm.sh \
    && apt-get update \
    && eatmydata apt-get install -y --no-install-recommends \
        llvm-19-dev \
        llvm-20-dev \
        llvm-21-dev \
        llvm-22-dev \
        llvm-23-dev \
    && apt-get clean \
    && rm -rf /var/lib/apt/lists/*
