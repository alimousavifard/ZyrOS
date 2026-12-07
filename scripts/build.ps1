# SPDX-License-Identifier: MIT OR Apache-2.0
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) {
    throw "rustup is required. Install Rust from https://rustup.rs/"
}

rustup target add x86_64-unknown-none
if ($LASTEXITCODE -ne 0) { throw "Could not install the x86_64-unknown-none target." }

cargo build --locked --release
if ($LASTEXITCODE -ne 0) { throw "ZyrOS kernel build failed." }

Write-Host "Kernel built: target/x86_64-unknown-none/release/zyros-kernel" -ForegroundColor Green
