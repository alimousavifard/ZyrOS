FROM mcr.microsoft.com/devcontainers/base:ubuntu-24.04

USER root
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
       binutils \
       build-essential \
       ca-certificates \
       coreutils \
       curl \
       file \
       git \
       make \
       xorriso \
       qemu-system-x86 \
    && rm -rf /var/lib/apt/lists/*

USER vscode
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal \
    && . "$HOME/.cargo/env" \
    && rustup toolchain install stable --profile minimal \
       --component rustfmt --component clippy \
       --target x86_64-unknown-none \
    && rustup default stable

ENV PATH="/home/vscode/.cargo/bin:${PATH}"
