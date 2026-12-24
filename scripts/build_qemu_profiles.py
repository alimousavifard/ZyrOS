#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Batch the independent validation ELFs after the two footprint snapshots."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import shutil
import subprocess
import time
import tomllib

TARGET = "x86_64-unknown-none"
RELEASE = Path(TARGET) / "release"
OUTPUT = Path("build/qemu-kernels")
PROFILES = (
    "ist", "cr3-rollback", "hhdm-nx-rollback",
    "buddy-capacity-free-blocks", "buddy-capacity-bitmap",
    "buddy-capacity-prepared-descriptors", "buddy-capacity-committed-descriptors",
    "apic-publication", "lapic-version", "lapic-isr", "lapic-restore", "lapic-countdown",
    # Split the lighter non-Buddy images across the two build lanes.
    "irq-entry", "ioapic-discovery", "ioapic-mask", "irq-timer", "pm-clock", "lapic-calibration",
    "lapic-prediction",
    "lapic-expiry", "lapic-delivery-prep", "lapic-delivery", "kernel-heap", "kernel-threads",
    "lapic-periodic", "kernel-sched", "kernel-sched-policy", "cr3-sustained", "cr3-scheduler",
    "user-mode", "user-process", "user-preempt", "unified-sched",
)


def lane_env(lane):
    # Cargo's target dir alone does not redirect the fixed --Map in config.toml.
    # Preserve all target flags and give each linker a private map as well.
    with open(".cargo/config.toml", "rb") as config:
        flags = tomllib.load(config)["target"][TARGET]["rustflags"]
    original = f"link-arg=--Map=target/{RELEASE}/zyros-kernel.map"
    if flags.count(original) != 1 or sum("--Map" in f for f in flags) != 1:
        raise ValueError("expected exactly one known ZyrOS linker map")
    directory = Path("target") / f"qemu-worker-{lane}"
    flags[flags.index(original)] = f"link-arg=--Map={directory}/{RELEASE}/zyros-kernel.map"
    return dict(os.environ, CARGO_TARGET_DIR=str(directory),
                CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))


def build_lane(lane, profiles):
    env = lane_env(lane)
    elf = Path(env["CARGO_TARGET_DIR"]) / RELEASE / "zyros-kernel"
    for profile in profiles:
        start = time.monotonic()
        subprocess.run(["cargo", "build", "--locked", "--release", "--jobs", "1",
                        "--features", f"qemu-{profile}-test"], env=env, check=True)
        # Snapshot the completed ELF before the next feature relinks this lane.
        shutil.copyfile(elf, OUTPUT / profile)
        print(f"worker {lane} built {profile} in {time.monotonic()-start:.2f}s", flush=True)


def build(workers):
    start = time.monotonic()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    for profile in PROFILES:
        (OUTPUT / profile).unlink(missing_ok=True)
    with ThreadPoolExecutor(max_workers=workers) as pool:
        jobs = [pool.submit(build_lane, i, PROFILES[i::workers]) for i in range(workers)]
        for job in jobs:
            job.result()  # Any compiler failure blocks every ISO consumer.
    elapsed = time.monotonic() - start
    result = f"Built {len(PROFILES)} QEMU kernels with {workers} worker(s) in {elapsed:.2f}s"
    print(result)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(result, file=summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workers", type=int, choices=(1, 2), default=2)
    build(parser.parse_args().workers)
