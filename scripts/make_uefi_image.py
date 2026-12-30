#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Build a new x86-64 UEFI disk image. Never open an output target for writing."""
import argparse
import filecmp
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
KERNEL = ROOT / "target/x86_64-unknown-none/release/zyros-kernel"
DEFAULT_IMAGE = ROOT / "build/zyros-uefi.img"
MIB = 1024 * 1024
SECTOR = 512
START = MIB // SECTOR
ESP_SIZE = 96 * MIB
END = START + ESP_SIZE // SECTOR - 1
IMAGE_SIZE = ESP_SIZE + 2 * MIB
TOOLS = ("sgdisk", "mkfs.fat", "fsck.fat", "mmd", "mcopy")


def run(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, env=dict(os.environ, LC_ALL="C")).stdout


def check_destination(output):
    # Reject dangling symlinks too. os.link below enforces this at publish time.
    if os.path.lexists(output):
        raise FileExistsError(f"refusing to replace existing path: {output}")


def verify(image, files, scratch):
    report = run("sgdisk", "--verify", image)
    # A damaged primary GPT can be reconstructed in memory by sgdisk,
    # which then exits zero and reports success *after* a warning.
    if not report.strip().startswith(b"No problems found.") or image.stat().st_size != IMAGE_SIZE:
        raise ValueError(f"GPT verification failed: {report!r}")
    info = run("sgdisk", "--info=1", image)
    for field in (b"C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
                  f"First sector: {START} ".encode(),
                  f"Last sector: {END} ".encode()):
        if field not in info:
            raise ValueError(f"unexpected EFI partition: {info!r}")

    # Read through the actual partition offset in the finished disk image.
    volume = f"{image}@@{START * SECTOR}"
    for index, (target, source) in enumerate(files.items()):
        copy = scratch / f"readback-{index}"
        run("mcopy", "-i", volume, f"::/{target}", copy)
        if not filecmp.cmp(source, copy, shallow=False):
            raise ValueError(f"readback mismatch: {target}")


def build_image(output, kernel, loader, config):
    check_destination(output)
    files = {"EFI/BOOT/BOOTX64.EFI": loader,
             "boot/limine/limine.conf": config,
             "boot/zyros-kernel": kernel}
    for source in files.values():
        if not source.is_file() or not source.stat().st_size:
            raise ValueError(f"missing or empty boot input: {source}")
    if sum(p.stat().st_size for p in files.values()) >= ESP_SIZE:
        raise ValueError("boot inputs exceed EFI partition capacity")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        scratch = Path(tmp).resolve()
        image = scratch / "disk.img"
        esp = scratch / "esp.fat"
        with image.open("xb") as disk:
            disk.truncate(IMAGE_SIZE)
        run("sgdisk", "--clear", f"--new=1:{START}:{END}",
            "--typecode=1:ef00", "--change-name=1:ZyrOS EFI", image)
        # Format a separate regular file so FAT tools cannot reach either GPT.
        with esp.open("xb") as part:
            part.truncate(ESP_SIZE)
        run("mkfs.fat", "-F", "32", "-S", str(SECTOR), "-h", str(START),
            "-n", "ZYROS", esp)
        for directory in ("EFI", "EFI/BOOT", "boot", "boot/limine"):
            run("mmd", "-i", esp, f"::/{directory}")
        for target, source in files.items():
            run("mcopy", "-i", esp, source, f"::/{target}")
        run("fsck.fat", "-n", esp)
        with image.open("r+b") as disk, esp.open("rb") as part:
            disk.seek(START * SECTOR)
            shutil.copyfileobj(part, disk, MIB)
            if disk.tell() != (END + 1) * SECTOR:
                raise ValueError("unexpected EFI partition size")
            disk.flush()
            os.fsync(disk.fileno())
        verify(image, files, scratch)
        os.link(image, output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=DEFAULT_IMAGE)
    args = parser.parse_args()
    try:
        check_destination(args.output)
        for tool in TOOLS:
            if not shutil.which(tool):
                raise RuntimeError(f"missing host tool: {tool}")
        subprocess.run(["bash", "scripts/build.sh"], check=True, cwd=ROOT,
                       env=dict(os.environ, ZYROS_SCENARIO="serial"))
        subprocess.run(["bash", "scripts/check-elf-segments.sh", KERNEL],
                       check=True, cwd=ROOT)
        subprocess.run(["bash", "scripts/fetch-limine.sh"], check=True, cwd=ROOT)
        limine = ROOT / os.environ.get("LIMINE_DIR", "tools/limine")
        build_image(args.output, KERNEL, limine / "BOOTX64.EFI",
                    ROOT / "boot/limine.conf")
    except (OSError, RuntimeError, ValueError, subprocess.CalledProcessError) as exc:
        if isinstance(exc, subprocess.CalledProcessError) and exc.stdout:
            print(exc.stdout.decode(errors="replace"))
        parser.exit(1, f"UEFI image failed: {exc}\n")
    print(f"Verified UEFI image: {args.output}")


if __name__ == "__main__":
    main()
