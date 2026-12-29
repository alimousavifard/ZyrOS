# SPDX-License-Identifier: MIT OR Apache-2.0
"""File-only UEFI media preflight, publication and readback tests."""
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import make_uefi_image as media


class ImageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.image = self.root / "new.img"
        self.inputs = [self.root / name for name in ("kernel", "loader", "config")]
        for path in self.inputs:
            path.write_bytes(path.name.encode() * 512)

    def build(self):
        media.build_image(self.image, *self.inputs)

    def test_refuses_existing_output_and_symlinks(self):
        self.image.write_bytes(b"keep")
        with self.assertRaises(FileExistsError):
            self.build()
        self.assertEqual(self.image.read_bytes(), b"keep")
        self.image.unlink()
        for target in [self.inputs[0], self.root / "missing"]:
            self.image.symlink_to(target)
            with self.assertRaises(FileExistsError):
                self.build()
            self.assertTrue(self.image.is_symlink())
            self.image.unlink()
        self.assertFalse((self.root / "missing").exists())

    def test_bad_inputs_fail_before_packaging(self):
        for size in (0, media.ESP_SIZE):
            with self.inputs[0].open("wb") as kernel:
                kernel.truncate(size)
            with self.assertRaises(ValueError):
                self.build()
        self.inputs[0].unlink()
        with self.assertRaises(ValueError):
            self.build()
        self.assertFalse(self.image.exists())

    def test_failure_cleans_scratch(self):
        with patch.object(media, "run", side_effect=OSError("tool failed")):
            with self.assertRaises(OSError):
                self.build()
        self.assertCountEqual(self.root.iterdir(), self.inputs)

    @unittest.skipUnless(all(shutil.which(t) for t in media.TOOLS),
                         "requires gdisk, mtools and dosfstools")
    def test_partition_and_file_readback(self):
        self.build()
        self.assertEqual(self.image.stat().st_size, media.IMAGE_SIZE)
        with self.image.open("rb") as disk:
            disk.seek(media.SECTOR)
            self.assertEqual(disk.read(8), b"EFI PART")
            disk.seek(-media.SECTOR, 2)
            self.assertEqual(disk.read(8), b"EFI PART")
            disk.seek(media.START * media.SECTOR + 82)
            self.assertEqual(disk.read(8), b"FAT32   ")
        with self.assertRaisesRegex(ValueError, "readback mismatch"):
            media.verify(self.image, {"boot/zyros-kernel": self.inputs[1]}, self.root)
        with self.image.open("r+b") as disk:
            disk.seek(media.SECTOR)
            disk.write(b"broken")
        with self.assertRaisesRegex(ValueError, "GPT verification failed"):
            media.verify(self.image, {}, self.root)

    @unittest.skipUnless(all(shutil.which(t) for t in media.TOOLS),
                         "requires gdisk, mtools and dosfstools")
    def test_concurrent_target_is_preserved(self):
        def create_competing_output(*args):
            self.image.write_bytes(b"someone else's image")

        with patch.object(media, "verify", side_effect=create_competing_output):
            with self.assertRaises(FileExistsError):
                self.build()
        self.assertEqual(self.image.read_bytes(), b"someone else's image")
        self.assertCountEqual(self.root.iterdir(), [self.image, *self.inputs])
