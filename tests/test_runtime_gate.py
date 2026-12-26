#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the NV-01b..AD-07 runtime replay checker.

GOOD/GOOD_BOOT1 are filtered captures of the two scripted
boots on one fresh disk (boot 1 stores the note, boot 2
reads it back with boot_count incremented), transformed
for AD-07: hello pid 22 inserted (quota reject, 16-frame
claim, rust-ok, exit 43), later pids shifted by one and
result identities adjusted by the derived deltas.
"""

import sys
import re
import tempfile
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_runtime_gate import (RESULT_FIELDS, CheckError,
                                check_operational,
                                check_runtime, replay)

ROOT = Path(__file__).resolve().parent.parent

GOOD = """\
[GATE-ACTIVE] active_root=0x0000000000012000 active_cr3=0x0000000000012000 old_root_retained=1 interrupts_disabled=1
[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64899 buddy_alloc_before=9 workers=4 users=1 entities=5 quantum=4 tick_cap=1024 init_pid=1 init_frames=10 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 mode=validation watchdog=bounded if=0
[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=992395819 calibration_upper=1000772541 initial_count=992521 pred_min_pm=3550 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0
[RT-INIT-BASE] pid=1 root=0x000000000fcb2000 production_root=0x0000000000012000 frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0
[RT-STORE-BASE] pci_device=2 io_base=0x000000000000c000 capacity_sectors=32768 queue_size=256 dma_frames=5 buddy_free_before=64804 buddy_free_after=64799 slots=16 valid_slots=2 corrupt_slots=0 boot_count=2 seq=3 note_len=11 note_at_boot=1 flush=virtio retained=1
node: id=0x0123456789abcdef boot_count=2
[RT-NODE-ID] id=0x0123456789abcdef boot_count=2 generated=0 persisted=1
[RT-NET-BASE] present=1 pci_device=3 io_base=0x000000000000c0c0 mac=52:54:00:12:34:56 rx_queue_size=256 tx_queue_size=256 rx_buffers=8 tx_buffers=8 dma_frames=16 buddy_free_before=64799 buddy_free_after=64783 features=mac retained=1
[RT-NET-SELFTEST] result=ok tx=1 rx=1 arp_reply=1 gateway=10.0.2.2 gateway_mac=52:55:0a:00:02:02 tx_len=60 rx_len=64 drops=0
[RT-LOAD] id=1 kind=kernel_worker stack=0xfffffe0200001000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=2 kind=kernel_worker stack=0xfffffe0200006000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=3 kind=kernel_worker stack=0xfffffe020000b000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=4 kind=kernel_worker stack=0xfffffe0200010000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=5 kind=user_process pid=1 root=0x000000000fcb2000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1
[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 syscall_vector=128 quantum=4 workers=4 users=1 entities=5 tick_cap=1024 mode=validation watchdog=bounded masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1
[RT-NET-PROBE] status_word=0x0200000000000001 version=2 tx=1 rx=1 drops=0 net_send_eperm=1 net_recv_eperm=1 grant=none
[RT-SPAWN] pid=2 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=2 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=2 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=3 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=3 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=3 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=4 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=4 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=4 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=5 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=5 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=5 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=6 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=6 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=6 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=7 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=7 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=7 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=8 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=8 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=8 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=9 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=9 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=9 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=10 parent=1 image=2 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-KILL] pid=10 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-REAP] pid=10 parent=1 status=270 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=11 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-SPAWN] pid=12 parent=1 image=1 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SPAWN] pid=13 parent=1 image=1 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-CHILD-EXIT] pid=11 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=14 parent=1 image=1 slot=4 root=0x000000000ffdb000 frames=10 buddy_free_before=64753 buddy_free_after=64743
[RT-CHILD-EXIT] pid=12 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=15 parent=1 image=1 slot=5 root=0x0000000000071000 frames=10 buddy_free_before=64743 buddy_free_after=64733
[RT-CHILD-EXIT] pid=13 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=16 parent=1 image=1 slot=6 root=0x0000000000093000 frames=10 buddy_free_before=64733 buddy_free_after=64723
[RT-CHILD-EXIT] pid=14 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=17 parent=1 image=1 slot=7 root=0x000000000ff35000 frames=10 buddy_free_before=64723 buddy_free_after=64713
[RT-CHILD-EXIT] pid=15 parent=1 code=7 status=7 zombie=1
[RT-CHILD-EXIT] pid=16 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=11 parent=1 status=7 slot=1 frames=10 buddy_free_before=64713 buddy_free_after=64723
[RT-CHILD-EXIT] pid=17 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=12 parent=1 status=7 slot=2 frames=10 buddy_free_before=64723 buddy_free_after=64733
[RT-REAP] pid=13 parent=1 status=7 slot=3 frames=10 buddy_free_before=64733 buddy_free_after=64743
[RT-REAP] pid=14 parent=1 status=7 slot=4 frames=10 buddy_free_before=64743 buddy_free_after=64753
[RT-REAP] pid=15 parent=1 status=7 slot=5 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-REAP] pid=16 parent=1 status=7 slot=6 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-REAP] pid=17 parent=1 status=7 slot=7 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=18 parent=1 image=3 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-IPC-SEND] pid=1 chan=0 len=11 checksum=0x4dcbdaaefdc849ad via=write
[RT-INIT-WRITE] pid=1 len=11 checksum=0x4dcbdaaefdc849ad
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0xf530ce69ac9d3075 via=send
[RT-IPC-RECV] pid=18 chan=0 len=11 checksum=0x4dcbdaaefdc849ad sender=1
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0x2fde52df5ac95d9a via=send
ZYROS-INIT
[RT-CONSOLE-OUT] pid=18 len=11 checksum=0x4dcbdaaefdc849ad
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0x6a8bd75508f58abf via=send
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0xa5395bcab721b7e4 via=send
[RT-SPAWN] pid=19 parent=1 image=5 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf530ce69ac9d3075 sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x2fde52df5ac95d9a sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6a8bd75508f58abf sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa5395bcab721b7e4 sender=1
[RT-IPC-SEND] pid=19 chan=1 len=8 checksum=0x3188ad6cfa86bab9 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x3188ad6cfa86bab9 sender=19
[RT-SPAWN] pid=20 parent=1 image=4 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x57262b0592e16415 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x57262b0592e16415 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x382b63fc87f219f4 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x382b63fc87f219f4 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xdb49f4c7cb0a0a2a via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xdb49f4c7cb0a0a2a sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x41ae096e98025afb via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x41ae096e98025afb sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xed142dbe4b6b975b via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xed142dbe4b6b975b sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xfad2031fec9773fa via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xfad2031fec9773fa sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd527215b78354de8 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd527215b78354de8 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x54b35452b822dd09 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x54b35452b822dd09 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x311b953d52a05ff9 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x311b953d52a05ff9 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x48ba8b056894b248 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x48ba8b056894b248 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6c9d138d2699c3ce via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6c9d138d2699c3ce sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xbc60cb27ceb7a6ef via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xbc60cb27ceb7a6ef sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xb0693ae9e650258f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xb0693ae9e650258f sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x3eeb08080269237e via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x3eeb08080269237e sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xe73e37dd4eb228dc via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xe73e37dd4eb228dc sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x8deb670900eb88dd via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x8deb670900eb88dd sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xaa46677d937b694d via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xaa46677d937b694d sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x642aa44016404e4c via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x642aa44016404e4c sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd0af783a3874a212 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd0af783a3874a212 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x2c329aaf3863ef33 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x2c329aaf3863ef33 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x79de05f9589dbe43 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x79de05f9589dbe43 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xb815da4843442cd2 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xb815da4843442cd2 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x926af883cee206c0 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x926af883cee206c0 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xd2046bf116bd3861 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xd2046bf116bd3861 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x843bd1b5533a6531 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x843bd1b5533a6531 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xdedd65f94cf59a40 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xdedd65f94cf59a40 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x8f435117ddb93716 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x8f435117ddb93716 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x3fd1a0aa04bb0cc7 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x3fd1a0aa04bb0cc7 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6a73cd3d3d3727d7 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6a73cd3d3d3727d7 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xfc2edf305915dc56 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xfc2edf305915dc56 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xf8e3c552615f8df4 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf8e3c552615f8df4 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x20fe630af997eb95 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x20fe630af997eb95 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xab8a75209811b7ac via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xab8a75209811b7ac sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x3527ee94ebf6c3ee via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x3527ee94ebf6c3ee sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x05989fa363f843be via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x05989fa363f843be sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6ec32385b16ba1c4 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6ec32385b16ba1c4 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x5e12aeaaeddb3caa via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x5e12aeaaeddb3caa sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x4459ebbd9f6d0198 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x4459ebbd9f6d0198 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xcdf76531f3520dda via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xcdf76531f3520dda sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd501d3118c372a1a via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd501d3118c372a1a sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x48788546c5aa4828 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x48788546c5aa4828 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x2f3fc3216e213db1 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x2f3fc3216e213db1 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x91f748e3ade52f04 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x91f748e3ade52f04 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x77c78be49f1f65f6 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x77c78be49f1f65f6 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x936a566a10040246 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x936a566a10040246 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x8f6160aa1bb0276c via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x8f6160aa1bb0276c sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x7c58765b9e98e5b7 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x7c58765b9e98e5b7 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xa8fae9389b79c000 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa8fae9389b79c000 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x9fcbdc4f31260522 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x9fcbdc4f31260522 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x996d46a959268512 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x996d46a959268512 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x04fa7f6337e98d73 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x04fa7f6337e98d73 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x0253715b25fbca3e via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x0253715b25fbca3e sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xf5de2603b65cbb7f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf5de2603b65cbb7f sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x124825d5c87a8ee1 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x124825d5c87a8ee1 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x04ba370f89602b11 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x04ba370f89602b11 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6de4baf1d6d38917 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6de4baf1d6d38917 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x364c951c67c39a85 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x364c951c67c39a85 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x47132fb9f8625acb via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x47132fb9f8625acb sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xab179c72cfd5d8cd via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xab179c72cfd5d8cd sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x667c5417745b27a4 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x667c5417745b27a4 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xc17c797faa28d2be via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xc17c797faa28d2be sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xb6e1707bcda64988 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xb6e1707bcda64988 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x7bc6634f07b8645a via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x7bc6634f07b8645a sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xe3a9002f0ad1d540 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xe3a9002f0ad1d540 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x68e797c689f03890 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x68e797c689f03890 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xa7e0be6b3bb6e385 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa7e0be6b3bb6e385 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x1682c344986a425e via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x1682c344986a425e sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x32456d2c30d526d9 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x32456d2c30d526d9 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x638e4d3b130afb4f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x638e4d3b130afb4f sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xeffc3df2f944425f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xeffc3df2f944425f sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd5df703d929a9eec via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd5df703d929a9eec sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x806a4b5740422ca9 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x806a4b5740422ca9 sender=19
[RT-CHILD-EXIT] pid=19 parent=1 code=22 status=22 zombie=1
[RT-CHILD-EXIT] pid=20 parent=1 code=21 status=21 zombie=1
[RT-REAP] pid=20 parent=1 status=21 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-REAP] pid=19 parent=1 status=22 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f54c86021707 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f54c86021707 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=3 checksum=0x1e2c321892f2cd87 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f54c86021707
[RT-IPC-RECV] pid=18 chan=0 len=3 checksum=0x1e2c321892f2cd87 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=3 checksum=0x1e2c321892f2cd87
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=1 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=9 serial_bytes=0
[RT-IPC-SEND] pid=0 chan=1 len=6 checksum=0xc4d5696d6cc12c2f via=input
[RT-IPC-RECV] pid=1 chan=1 len=6 checksum=0xc4d5696d6cc12c2f sender=0
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-ELF-REJECT] image=7 class=wx errno=22 frames=0
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-SPAWN] pid=21 parent=1 image=6 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-ELF-LOAD] pid=21 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa pages=2 frames=10
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=21 chan=0 len=7 checksum=0xd65f8e4034850d0b via=write
[RT-IPC-RECV] pid=18 chan=0 len=7 checksum=0xd65f8e4034850d0b sender=21
elf-ok
[RT-CONSOLE-OUT] pid=18 len=7 checksum=0xd65f8e4034850d0b
[RT-CHILD-EXIT] pid=21 parent=1 code=42 status=42 zombie=1
[RT-REAP] pid=21 parent=1 status=42 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-ELF-REJECT] image=12 class=quota errno=12 frames=0
[RT-SPAWN] pid=22 parent=1 image=11 slot=2 root=0x000000000ff39000 frames=16 buddy_free_before=64773 buddy_free_after=64757
[RT-ELF-LOAD] pid=22 image=11 entry=0x0000000000410000 segments=3 filesz=20655 memsz=20655 checksum=0xa9877dc817f5f15c pages=7 frames=16
[RT-IPC-SEND] pid=22 chan=0 len=8 checksum=0x197c57100ca5dc16 via=write
[RT-IPC-RECV] pid=18 chan=0 len=8 checksum=0x197c57100ca5dc16 sender=22
rust-ok
[RT-CONSOLE-OUT] pid=18 len=8 checksum=0x197c57100ca5dc16
[RT-CHILD-EXIT] pid=22 parent=1 code=43 status=43 zombie=1
[RT-REAP] pid=22 parent=1 status=43 slot=2 frames=16 buddy_free_before=64757 buddy_free_after=64773
[RT-SPAWN] pid=23 parent=1 image=2 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=23 start=1 restart=0 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=399
[RT-CHILD-KILL] pid=23 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=23 status=270 class=failure action=restart restarts=0 ready_tick=404
[RT-REAP] pid=23 parent=1 status=270 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=24 parent=1 image=2 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=24 start=2 restart=1 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=405
[RT-CHILD-KILL] pid=24 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=24 status=270 class=failure action=restart restarts=1 ready_tick=410
[RT-REAP] pid=24 parent=1 status=270 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=25 parent=1 image=2 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=25 start=3 restart=2 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=411
[RT-CHILD-KILL] pid=25 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=25 status=270 class=failure action=failed restarts=2 ready_tick=412
[RT-SVC-FAILED] svc=1 name=faultsvc starts=3 restarts=2 class=budget-exhausted node=up
[RT-REAP] pid=25 parent=1 status=270 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SVC-REJECT] svc=1 name=faultsvc class=budget-exhausted errno=11 frames=0
[RT-SPAWN] pid=26 parent=1 image=8 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=2 name=oksvc image=8 pid=26 start=1 restart=0 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=414
[RT-IPC-SEND] pid=26 chan=1 len=8 checksum=0xd66df164dbc19957 via=send
[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=26 count=1
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xd66df164dbc19957 sender=26
[RT-CHILD-EXIT] pid=26 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=2 name=oksvc pid=26 status=0 class=success action=restart restarts=0 ready_tick=418
[RT-REAP] pid=26 parent=1 status=0 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=27 parent=1 image=8 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=2 name=oksvc image=8 pid=27 start=2 restart=1 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=419
[RT-IPC-SEND] pid=27 chan=1 len=8 checksum=0x111b75da89edc67c via=send
[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=27 count=2
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x111b75da89edc67c sender=27
[RT-CHILD-EXIT] pid=27 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=2 name=oksvc pid=27 status=0 class=success action=stopped restarts=1 ready_tick=421
[RT-REAP] pid=27 parent=1 status=0 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=28 parent=1 image=1 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=3 name=oncesvc image=1 pid=28 start=1 restart=0 policy=never max_restarts=0 backoff_ticks=0 health=exit-watch tick=422
[RT-CHILD-EXIT] pid=28 parent=1 code=7 status=7 zombie=1
[RT-SVC-EXIT] svc=3 name=oncesvc pid=28 status=7 class=failure action=stopped restarts=0 ready_tick=423
[RT-REAP] pid=28 parent=1 status=7 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SVC-REJECT] svc=3 name=oncesvc class=policy-never errno=1 frames=0
[RT-SPAWN] pid=29 parent=1 image=10 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=4 name=netsvc image=10 pid=29 start=1 restart=0 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=424
[RT-NET-FRAME] pid=29 dir=tx len=60
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x0117865cedf3b35f via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x0117865cedf3b35f sender=29
[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270
[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0
[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7
[RT-SVC-STATUS] svc=4 name=netsvc state=running starts=1 restarts=0 heartbeats=0 last_status=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63df4c8601f1a5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63df4c8601f1a5 sender=0
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63df4c8601f1a5
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=2 len=5 checksum=0x9d5252b2c42bc01b source=injected injected_bytes=15 serial_bytes=0
[RT-OP-CMD] seq=1 cmd=unknown len=5 checksum=0x9d5252b2c42bc01b result=einval
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=1 chan=0 len=16 checksum=0xccd0ef4301b15d76 via=write
[RT-INIT-WRITE] pid=1 len=16 checksum=0xccd0ef4301b15d76
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=16 checksum=0xccd0ef4301b15d76 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
unknown command
[RT-CONSOLE-OUT] pid=18 len=16 checksum=0xccd0ef4301b15d76
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=3 len=4 checksum=0x0a9918cc5fa26aba source=injected injected_bytes=20 serial_bytes=0
[RT-OP-CMD] seq=2 cmd=help len=4 checksum=0x0a9918cc5fa26aba result=1
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=80 checksum=0xbb90053f7de25257 via=write
[RT-INIT-WRITE] pid=1 len=80 checksum=0xbb90053f7de25257
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=80 checksum=0xbb90053f7de25257 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
commands: help health status spawn kill net ping udp read write reboot shutdown
[RT-CONSOLE-OUT] pid=18 len=80 checksum=0xbb90053f7de25257
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=4 len=6 checksum=0x7f69d4b5288ba9cf source=injected injected_bytes=27 serial_bytes=0
[RT-OP-CMD] seq=3 cmd=health len=6 checksum=0x7f69d4b5288ba9cf result=9
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-HEALTH] id=0x0123456789abcdef boot_count=2 uptime_ticks=123 sampled_tick=123 age_ticks=0 svc=failed/2,stopped/1,stopped/0,running/0,idle/0 cpu=1 ram_frames=64899 dev=blk,com1,lapic,net1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=127 checksum=0xb674c4fa953a6c13 via=write
[RT-INIT-WRITE] pid=1 len=127 checksum=0xb674c4fa953a6c13
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=127 checksum=0xb674c4fa953a6c13 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
health: id=0123456789abcdef boot=0002 up=000123 svc=fail/2,stop/1,stop/0,run/0,idle/0 cpu=1 ram=064899 dev=blk,com1,lapic,net1
[RT-CONSOLE-OUT] pid=18 len=127 checksum=0xb674c4fa953a6c13
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=5 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=34 serial_bytes=0
[RT-OP-CMD] seq=4 cmd=status len=6 checksum=0xc4d5696d6cc12c2f result=2
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7
[RT-SVC-STATUS] svc=4 name=netsvc state=running starts=1 restarts=0 heartbeats=0 last_status=0
[RT-IPC-SEND] pid=1 chan=0 len=82 checksum=0x248da868b10f63dc via=write
[RT-INIT-WRITE] pid=1 len=82 checksum=0x248da868b10f63dc
[RT-IPC-RECV] pid=18 chan=0 len=82 checksum=0x248da868b10f63dc sender=1
status: faultsvc=failed oksvc=stopped oncesvc=stopped netsvc=running killsvc=idle
[RT-CONSOLE-OUT] pid=18 len=82 checksum=0x248da868b10f63dc
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=6 len=5 checksum=0x4328f78ab20e1f98 source=injected injected_bytes=40 serial_bytes=0
[RT-OP-CMD] seq=5 cmd=spawn len=5 checksum=0x4328f78ab20e1f98 result=3
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-SPAWN] pid=30 parent=1 image=6 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-ELF-LOAD] pid=30 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa pages=2 frames=10
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=30 chan=0 len=7 checksum=0xd65f8e4034850d0b via=write
[RT-IPC-RECV] pid=18 chan=0 len=7 checksum=0xd65f8e4034850d0b sender=30
[RT-CHILD-EXIT] pid=30 parent=1 code=42 status=42 zombie=1
[RT-REAP] pid=30 parent=1 status=42 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
elf-ok
[RT-CONSOLE-OUT] pid=18 len=7 checksum=0xd65f8e4034850d0b
[RT-IPC-SEND] pid=1 chan=0 len=15 checksum=0xd96d13104c4fe23b via=write
[RT-INIT-WRITE] pid=1 len=15 checksum=0xd96d13104c4fe23b
[RT-IPC-RECV] pid=18 chan=0 len=15 checksum=0xd96d13104c4fe23b sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e64c8601fd8a via=input
spawn: exit=42
[RT-CONSOLE-OUT] pid=18 len=15 checksum=0xd96d13104c4fe23b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e64c8601fd8a sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e64c8601fd8a
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=7 len=4 checksum=0xef9582d72160f199 source=injected injected_bytes=45 serial_bytes=0
[RT-OP-CMD] seq=6 cmd=kill len=4 checksum=0xef9582d72160f199 result=4
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-SPAWN] pid=31 parent=1 image=9 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-SVC-START] svc=5 name=killsvc image=9 pid=31 start=1 restart=0 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=482
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=31 chan=1 len=8 checksum=0xffe0493a72eb4a00 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xffe0493a72eb4a00 sender=31
[RT-KILL] pid=31 parent=1 signal=9 status=265 mode=immediate zombie=1
[RT-SVC-EXIT] svc=5 name=killsvc pid=31 status=265 class=failure action=restart restarts=0 ready_tick=487
[RT-REAP] pid=31 parent=1 status=265 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-SPAWN] pid=32 parent=1 image=9 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-SVC-START] svc=5 name=killsvc image=9 pid=32 start=2 restart=1 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=489
[RT-IPC-SEND] pid=32 chan=1 len=8 checksum=0x8f2cb044960c2de5 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x8f2cb044960c2de5 sender=32
[RT-KILL] pid=32 parent=1 signal=9 status=265 mode=deferred zombie=1
[RT-SVC-EXIT] svc=5 name=killsvc pid=32 status=265 class=failure action=failed restarts=1 ready_tick=491
[RT-SVC-FAILED] svc=5 name=killsvc starts=2 restarts=1 class=budget-exhausted node=up
[RT-REAP] pid=32 parent=1 status=265 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-IPC-SEND] pid=1 chan=0 len=29 checksum=0x1363880618ffd773 via=write
[RT-INIT-WRITE] pid=1 len=29 checksum=0x1363880618ffd773
[RT-IPC-RECV] pid=18 chan=0 len=29 checksum=0x1363880618ffd773 sender=1
kill: status=265 restarted=1
[RT-CONSOLE-OUT] pid=18 len=29 checksum=0x1363880618ffd773
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=8 len=10 checksum=0xa45f0321de30a4aa source=injected injected_bytes=56 serial_bytes=0
[RT-OP-CMD] seq=7 cmd=net-status len=10 checksum=0xa45f0321de30a4aa result=10
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0x4031e24eabd4bb8a via=send
[RT-IPC-RECV] pid=29 chan=3 len=8 checksum=0x4031e24eabd4bb8a sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0xf6e6beced4eb5e39 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xf6e6beced4eb5e39 sender=29
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=1 chan=0 len=62 checksum=0x1d61cb65748a661b via=write
[RT-INIT-WRITE] pid=1 len=62 checksum=0x1d61cb65748a661b
[RT-IPC-RECV] pid=18 chan=0 len=62 checksum=0x1d61cb65748a661b sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
net: mac=52:54:00:12:34:56 ip=10.0.2.15 gw=10.0.2.2 present=1
[RT-CONSOLE-OUT] pid=18 len=62 checksum=0x1d61cb65748a661b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ac4c86019afc via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ac4c86019afc sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ac4c86019afc
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=9 len=13 checksum=0x5fadc100d2b3dd04 source=injected injected_bytes=70 serial_bytes=0
[RT-OP-CMD] seq=8 cmd=ping len=13 checksum=0x5fadc100d2b3dd04 result=11
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf7ae0e06a3e7047d via=send
[RT-IPC-RECV] pid=29 chan=3 len=8 checksum=0xf7ae0e06a3e7047d sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-NET-FRAME] pid=29 dir=tx len=60
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-NET-FRAME] pid=29 dir=rx len=64
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x5199998ede461102 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x5199998ede461102 sender=29
[RT-IPC-SEND] pid=1 chan=0 len=33 checksum=0x05d01ffa4267b27e via=write
[RT-INIT-WRITE] pid=1 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-RECV] pid=18 chan=0 len=33 checksum=0x05d01ffa4267b27e sender=1
ping: replies=4/4 arp=ok drops=0
[RT-CONSOLE-OUT] pid=18 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=10 len=3 checksum=0x4c8ba3193dfc9564 source=injected injected_bytes=74 serial_bytes=0
[RT-OP-CMD] seq=9 cmd=udp len=3 checksum=0x4c8ba3193dfc9564 result=13
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=32 checksum=0xc656fe2f5f8fb205 via=write
[RT-INIT-WRITE] pid=1 len=32 checksum=0xc656fe2f5f8fb205
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf03a6fafb65942f9 via=send
[RT-IPC-RECV] pid=29 chan=3 len=8 checksum=0xf03a6fafb65942f9 sender=1
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=32 checksum=0xc656fe2f5f8fb205 sender=1
udp: waiting port=7777 echoes=4
[RT-CONSOLE-OUT] pid=18 len=32 checksum=0xc656fe2f5f8fb205
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x491b03e8331693b7 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x491b03e8331693b7 sender=29
[RT-IPC-SEND] pid=1 chan=0 len=24 checksum=0x0c5f8ee103601074 via=write
[RT-INIT-WRITE] pid=1 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-RECV] pid=18 chan=0 len=24 checksum=0x0c5f8ee103601074 sender=1
udp: echoes=4/4 drops=4
[RT-CONSOLE-OUT] pid=18 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e64c8601fd8a via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e64c8601fd8a sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e64c8601fd8a
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=11 len=8 checksum=0xb6acb86a9151391e source=injected injected_bytes=83 serial_bytes=0
[RT-OP-CMD] seq=10 cmd=kill-net len=8 checksum=0xb6acb86a9151391e result=12
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-KILL] pid=29 parent=1 signal=9 status=265 mode=immediate zombie=1
[RT-SVC-EXIT] svc=4 name=netsvc pid=29 status=265 class=failure action=restart restarts=0 ready_tick=551
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-REAP] pid=29 parent=1 status=265 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-SPAWN] pid=33 parent=1 image=10 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=4 name=netsvc image=10 pid=33 start=2 restart=1 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=555
[RT-NET-FRAME] pid=33 dir=tx len=60
[RT-IPC-SEND] pid=33 chan=1 len=8 checksum=0x961d097de11ec353 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x961d097de11ec353 sender=33
[RT-IPC-SEND] pid=1 chan=0 len=33 checksum=0x04946d73cbe2d612 via=write
[RT-INIT-WRITE] pid=1 len=33 checksum=0x04946d73cbe2d612
[RT-IPC-RECV] pid=18 chan=0 len=33 checksum=0x04946d73cbe2d612 sender=1
kill net: status=265 restarted=1
[RT-CONSOLE-OUT] pid=18 len=33 checksum=0x04946d73cbe2d612
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ac4c86019afc via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ac4c86019afc sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ac4c86019afc
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=12 len=13 checksum=0x5fadc100d2b3dd04 source=injected injected_bytes=97 serial_bytes=0
[RT-OP-CMD] seq=11 cmd=ping len=13 checksum=0x5fadc100d2b3dd04 result=11
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf7ae0e06a3e7047d via=send
[RT-IPC-RECV] pid=33 chan=3 len=8 checksum=0xf7ae0e06a3e7047d sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-NET-FRAME] pid=33 dir=tx len=60
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-NET-FRAME] pid=33 dir=rx len=64
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-IPC-SEND] pid=33 chan=1 len=8 checksum=0x5199998ede461102 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x5199998ede461102 sender=33
[RT-IPC-SEND] pid=1 chan=0 len=33 checksum=0x05d01ffa4267b27e via=write
[RT-INIT-WRITE] pid=1 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-RECV] pid=18 chan=0 len=33 checksum=0x05d01ffa4267b27e sender=1
ping: replies=4/4 arp=ok drops=0
[RT-CONSOLE-OUT] pid=18 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=13 len=3 checksum=0x4c8ba3193dfc9564 source=injected injected_bytes=101 serial_bytes=0
[RT-OP-CMD] seq=12 cmd=udp len=3 checksum=0x4c8ba3193dfc9564 result=13
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=32 checksum=0xc656fe2f5f8fb205 via=write
[RT-INIT-WRITE] pid=1 len=32 checksum=0xc656fe2f5f8fb205
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf03a6fafb65942f9 via=send
[RT-IPC-RECV] pid=33 chan=3 len=8 checksum=0xf03a6fafb65942f9 sender=1
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=32 checksum=0xc656fe2f5f8fb205 sender=1
udp: waiting port=7777 echoes=4
[RT-CONSOLE-OUT] pid=18 len=32 checksum=0xc656fe2f5f8fb205
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-IPC-SEND] pid=33 chan=1 len=8 checksum=0x491b03e8331693b7 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x491b03e8331693b7 sender=33
[RT-IPC-SEND] pid=1 chan=0 len=24 checksum=0x0c5f8ee103601074 via=write
[RT-INIT-WRITE] pid=1 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-RECV] pid=18 chan=0 len=24 checksum=0x0c5f8ee103601074 sender=1
udp: echoes=4/4 drops=4
[RT-CONSOLE-OUT] pid=18 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=14 len=9 checksum=0x34de395045274b4f source=injected injected_bytes=111 serial_bytes=0
[RT-OP-CMD] seq=13 cmd=read-note len=9 checksum=0x34de395045274b4f result=8
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-STORE-READ] result=ok seq=3 boot_count=2 note_len=11 checksum=0x8cc66a09e4cd8cc5
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=18 checksum=0xc9738f799427bf3f via=write
[RT-INIT-WRITE] pid=1 len=18 checksum=0xc9738f799427bf3f
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=18 checksum=0xc9738f799427bf3f sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
note: hello-zyros
[RT-CONSOLE-OUT] pid=18 len=18 checksum=0xc9738f799427bf3f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a04c86018698 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a04c86018698 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f74c86021a6d via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a04c86018698
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f74c86021a6d sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f44c86021554 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f74c86021a6d
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f44c86021554 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f44c86021554
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=15 len=22 checksum=0x86ebcd7f20f7d25a source=injected injected_bytes=134 serial_bytes=0
[RT-OP-CMD] seq=14 cmd=write-note len=22 checksum=0x86ebcd7f20f7d25a result=7
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-STORE-WRITE] seq=4 boot_count=2 note_len=11 checksum=0x8cc66a09e4cd8cc5 flushed=1
[RT-IPC-SEND] pid=1 chan=0 len=13 checksum=0x191000f617be5fba via=write
[RT-INIT-WRITE] pid=1 len=13 checksum=0x191000f617be5fba
[RT-IPC-RECV] pid=18 chan=0 len=13 checksum=0x191000f617be5fba sender=1
note: stored
[RT-CONSOLE-OUT] pid=18 len=13 checksum=0x191000f617be5fba
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=16 len=9 checksum=0x34de395045274b4f source=injected injected_bytes=144 serial_bytes=0
[RT-OP-CMD] seq=15 cmd=read-note len=9 checksum=0x34de395045274b4f result=8
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-STORE-READ] result=ok seq=4 boot_count=2 note_len=11 checksum=0x8cc66a09e4cd8cc5
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=18 checksum=0xc9738f799427bf3f via=write
[RT-INIT-WRITE] pid=1 len=18 checksum=0xc9738f799427bf3f
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=18 checksum=0xc9738f799427bf3f sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
note: hello-zyros
[RT-CONSOLE-OUT] pid=18 len=18 checksum=0xc9738f799427bf3f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=17 len=8 checksum=0xf87c7eeffc6c020b source=injected injected_bytes=153 serial_bytes=0
[RT-OP-CMD] seq=16 cmd=shutdown len=8 checksum=0xf87c7eeffc6c020b result=6
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xb58ceb3a082d15d4 via=send
[RT-IPC-RECV] pid=33 chan=3 len=8 checksum=0xb58ceb3a082d15d4 sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CHILD-EXIT] pid=33 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=4 name=netsvc pid=33 status=0 class=success action=stopped restarts=1 ready_tick=674
[RT-REAP] pid=33 parent=1 status=0 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-POWER] request=shutdown mechanism=debug-exit port=0x501 deferred=finalize
[RT-POWER-STOP] step=1 svc=5 name=killsvc state=failed class=already-terminal
[RT-POWER-STOP] step=2 svc=4 name=netsvc state=stopped class=already-terminal
[RT-POWER-STOP] step=3 svc=3 name=oncesvc state=stopped class=already-terminal
[RT-POWER-STOP] step=4 svc=2 name=oksvc state=stopped class=already-terminal
[RT-POWER-STOP] step=5 svc=1 name=faultsvc state=failed class=already-terminal
[RT-STORE-FLUSH] seq=4 boot_count=2 class=power-stop
[RT-POWER-STOP] step=7 svc=0 name=console pid=18 state=running class=stop-next
[RT-IPC-SEND] pid=1 chan=0 len=17 checksum=0xbbe82e431318e959 via=write
[RT-INIT-WRITE] pid=1 len=17 checksum=0xbbe82e431318e959
[RT-IPC-RECV] pid=18 chan=0 len=17 checksum=0xbbe82e431318e959 sender=1
ZYROS-CONSOLE-OK
[RT-CONSOLE-OUT] pid=18 len=17 checksum=0xbbe82e431318e959
[RT-IPC-SEND] pid=1 chan=0 len=1 checksum=0xaf64724c8602eb6e via=send
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf64724c8602eb6e sender=1
[RT-CHILD-EXIT] pid=18 parent=1 code=0 status=0 zombie=1
[RT-REAP] pid=18 parent=1 status=0 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-INIT-EXIT] pid=1 code=0 dispatches=197 syscalls=805 yields=1 terminal=clean
[RT-WAKE] seq=1 id=1 source=wake-sequence
[RT-WAKE] seq=2 id=2 source=wake-sequence
[RT-WAKE] seq=3 id=3 source=wake-sequence
[RT-WAKE] seq=4 id=1 source=wake-sequence
[RT-WAKE] seq=5 id=4 source=wake-sequence
[RT-WAKE] seq=6 id=2 source=wake-sequence
[RT-WAKE] seq=7 id=3 source=wake-sequence
[RT-WAKE] seq=8 id=4 source=wake-sequence
[RT-PHASE] mode=validation console_tick=100 net_first_rx_tick=250 store_write_tick=400 shutdown_tick=550 console_ticks=100 net_ticks=150 store_ticks=150 shutdown_ticks=150 console_over_budget=0 net_over_budget=0 store_over_budget=0 shutdown_over_budget=0 net_present=1 net_wait_ticks=120 ticks=680 kernel_ticks=560
[RT-PERF] mode=validation console_tick=100 console_dispatches=500 console_trace_bytes=30000 trace_bytes=67000 dispatches=912 ticks=680 log_suppressed_records=0 log_suppressed_bytes=0 log_ring_drains=42 io_timeouts=0 io_last_success_tick=600
[RT-RESULT] terminal=clean ticks=680 eois=680 isr_evidence=680 spurious=0 kernel_worker_ticks=130 user_quantum_ticks=455 user_preempt_ticks=28 idle_ticks=67 dispatcher_ticks=0 irq_ticks=0 preemptions=59 deferred_preemptions=0 preempt_min=7 preempt_max=28 worker_preempt_min=7 dispatches=912 switches=1824 yields=33 sleeps=14 wakes=14 wake_sequence=12314234 sleep_requested=126 sleep_observed=126 sleep_min_slack=0 sleep_max_slack=0 idle_entries=67 idle_dispatches=9 exits=37 resumes=629 first_runs=37 queue_max_len=5 trans_kk=53 trans_ki=47 trans_kc=4 trans_ik=22 trans_ii=69 trans_ic=105 trans_ck=0 trans_ci=86 trans_cc=526 cr3_user_user_loads=187 cr3_loads=451 idle_cr3_loads=9 cr3_setup_loads=21 cr3_total_loads=481 work_total=24000000 lock_acquisitions=128 lock_releases=128 lock_max_depth=1 heap_allocs=64 heap_frees=64 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64899 buddy_free_after=64783 buddy_delta=116 arena_frames=64 stack_frames=16 table_frames=5 init_frames=10 guard_pages=5 max_watermark=1368 min_headroom=15016 closure_latched=1 masked_lvt=0 svr_writes=0 init_pid=1 init_exit_code=0 init_faults=0 init_preemptions=28 init_dispatches=197 init_syscalls=169 init_yields=1 init_sleeps=6 init_wakes=6 init_sleep_observed=46 init_sleep_slack_max=0 init_write_ok=19 init_write_efault=1 init_write_einval=0 init_enosys=1 init_getpid=1 init_spin=24000000 init_error_mask=3 spawn_ok=32 spawn_enoent=1 spawn_eagain=2 wait_ok=32 wait_echild=1 wait_blocks=20 reaps=32 child_exits=25 child_kills=7 child_preemptions=0 buddy_child_frames=10 ipc_blocks=97 net_blocks=26 ipc_send_ok=95 ipc_recv_ok=271 ipc_kernel_sends=154 ipc_send_eagain=1 ipc_send_epipe=1 ipc_send_eperm=1 ipc_send_efault=1 ipc_send_einval=2 ipc_recv_efault=1 ipc_recv_einval=1 init_write_epipe=1 console_out_msgs=175 console_out_bytes=893 console_line_len=8 console_lines=17 console_injected_bytes=153 console_serial_bytes=0 console_polls=972 op_cmds=16 op_unknown=1 op_kills=3 kill_esrch=1 kill_eperm=1 power_shutdown=1 power_reboot=0 elf_loads=3 elf_rejects=2 svc_starts=10 svc_restarts=5 svc_failed=2 svc_stopped=3 svc_heartbeats=2 svc_rejects=2 svc_status_queries=8 store_boot_count=2 store_seq=4 store_note_len=11 store_note_at_boot=1 store_reads=2 store_writes=1 store_flushes=3 store_corrupt_slots=0 store_dma_frames=5 store_requests=21 node_health=1 net_present=1 net_tx=21 net_rx=27 net_drops=0 net_eperm=2 net_status=4 net_mac=2 net_dma_frames=16 mode=validation watchdog=bounded node_id=0x0123456789abcdef init_root=0x000000000fcb2000 retained=1 if=0
"""

GOOD_BOOT1 = """\
[GATE-ACTIVE] active_root=0x0000000000012000 active_cr3=0x0000000000012000 old_root_retained=1 interrupts_disabled=1
[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64899 buddy_alloc_before=9 workers=4 users=1 entities=5 quantum=4 tick_cap=1024 init_pid=1 init_frames=10 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 mode=validation watchdog=bounded if=0
[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=996964818 calibration_upper=1000376959 initial_count=997091 pred_min_pm=3567 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0
[RT-INIT-BASE] pid=1 root=0x000000000fcb2000 production_root=0x0000000000012000 frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0
[RT-STORE-BASE] pci_device=2 io_base=0x000000000000c000 capacity_sectors=32768 queue_size=256 dma_frames=5 buddy_free_before=64804 buddy_free_after=64799 slots=16 valid_slots=0 corrupt_slots=0 boot_count=1 seq=1 note_len=0 note_at_boot=0 flush=virtio retained=1
node: id=0x0123456789abcdef boot_count=1
[RT-NODE-ID] id=0x0123456789abcdef boot_count=1 generated=1 persisted=1
[RT-NET-BASE] present=1 pci_device=3 io_base=0x000000000000c0c0 mac=52:54:00:12:34:56 rx_queue_size=256 tx_queue_size=256 rx_buffers=8 tx_buffers=8 dma_frames=16 buddy_free_before=64799 buddy_free_after=64783 features=mac retained=1
[RT-NET-SELFTEST] result=ok tx=1 rx=1 arp_reply=1 gateway=10.0.2.2 gateway_mac=52:55:0a:00:02:02 tx_len=60 rx_len=64 drops=0
[RT-LOAD] id=1 kind=kernel_worker stack=0xfffffe0200001000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=2 kind=kernel_worker stack=0xfffffe0200006000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=3 kind=kernel_worker stack=0xfffffe020000b000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=4 kind=kernel_worker stack=0xfffffe0200010000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=5 kind=user_process pid=1 root=0x000000000fcb2000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1
[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 syscall_vector=128 quantum=4 workers=4 users=1 entities=5 tick_cap=1024 mode=validation watchdog=bounded masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1
[RT-NET-PROBE] status_word=0x0200000000000001 version=2 tx=1 rx=1 drops=0 net_send_eperm=1 net_recv_eperm=1 grant=none
[RT-SPAWN] pid=2 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=2 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=2 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=3 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=3 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=3 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=4 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=4 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=4 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=5 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=5 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=5 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=6 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=6 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=6 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=7 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=7 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=7 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=8 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=8 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=8 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=9 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-EXIT] pid=9 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=9 parent=1 status=7 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=10 parent=1 image=2 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-CHILD-KILL] pid=10 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-REAP] pid=10 parent=1 status=270 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=11 parent=1 image=1 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-SPAWN] pid=12 parent=1 image=1 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SPAWN] pid=13 parent=1 image=1 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-CHILD-EXIT] pid=11 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=14 parent=1 image=1 slot=4 root=0x000000000ffdb000 frames=10 buddy_free_before=64753 buddy_free_after=64743
[RT-CHILD-EXIT] pid=12 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=15 parent=1 image=1 slot=5 root=0x0000000000071000 frames=10 buddy_free_before=64743 buddy_free_after=64733
[RT-CHILD-EXIT] pid=13 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=16 parent=1 image=1 slot=6 root=0x0000000000093000 frames=10 buddy_free_before=64733 buddy_free_after=64723
[RT-CHILD-EXIT] pid=14 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=17 parent=1 image=1 slot=7 root=0x000000000ff35000 frames=10 buddy_free_before=64723 buddy_free_after=64713
[RT-CHILD-EXIT] pid=15 parent=1 code=7 status=7 zombie=1
[RT-CHILD-EXIT] pid=16 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=11 parent=1 status=7 slot=1 frames=10 buddy_free_before=64713 buddy_free_after=64723
[RT-CHILD-EXIT] pid=17 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=12 parent=1 status=7 slot=2 frames=10 buddy_free_before=64723 buddy_free_after=64733
[RT-REAP] pid=13 parent=1 status=7 slot=3 frames=10 buddy_free_before=64733 buddy_free_after=64743
[RT-REAP] pid=14 parent=1 status=7 slot=4 frames=10 buddy_free_before=64743 buddy_free_after=64753
[RT-REAP] pid=15 parent=1 status=7 slot=5 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-REAP] pid=16 parent=1 status=7 slot=6 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-REAP] pid=17 parent=1 status=7 slot=7 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-SPAWN] pid=18 parent=1 image=3 slot=1 root=0x0000000000079000 frames=10 buddy_free_before=64783 buddy_free_after=64773
[RT-IPC-SEND] pid=1 chan=0 len=11 checksum=0x4dcbdaaefdc849ad via=write
[RT-INIT-WRITE] pid=1 len=11 checksum=0x4dcbdaaefdc849ad
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0xf530ce69ac9d3075 via=send
[RT-IPC-RECV] pid=18 chan=0 len=11 checksum=0x4dcbdaaefdc849ad sender=1
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0x2fde52df5ac95d9a via=send
ZYROS-INIT
[RT-CONSOLE-OUT] pid=18 len=11 checksum=0x4dcbdaaefdc849ad
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0x6a8bd75508f58abf via=send
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0xa5395bcab721b7e4 via=send
[RT-SPAWN] pid=19 parent=1 image=5 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf530ce69ac9d3075 sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x2fde52df5ac95d9a sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6a8bd75508f58abf sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa5395bcab721b7e4 sender=1
[RT-IPC-SEND] pid=19 chan=1 len=8 checksum=0x3188ad6cfa86bab9 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x3188ad6cfa86bab9 sender=19
[RT-SPAWN] pid=20 parent=1 image=4 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x57262b0592e16415 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x57262b0592e16415 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x382b63fc87f219f4 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x382b63fc87f219f4 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xdb49f4c7cb0a0a2a via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xdb49f4c7cb0a0a2a sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x41ae096e98025afb via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x41ae096e98025afb sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xed142dbe4b6b975b via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xed142dbe4b6b975b sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xfad2031fec9773fa via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xfad2031fec9773fa sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd527215b78354de8 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd527215b78354de8 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x54b35452b822dd09 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x54b35452b822dd09 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x311b953d52a05ff9 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x311b953d52a05ff9 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x48ba8b056894b248 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x48ba8b056894b248 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6c9d138d2699c3ce via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6c9d138d2699c3ce sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xbc60cb27ceb7a6ef via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xbc60cb27ceb7a6ef sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xb0693ae9e650258f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xb0693ae9e650258f sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x3eeb08080269237e via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x3eeb08080269237e sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xe73e37dd4eb228dc via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xe73e37dd4eb228dc sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x8deb670900eb88dd via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x8deb670900eb88dd sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xaa46677d937b694d via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xaa46677d937b694d sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x642aa44016404e4c via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x642aa44016404e4c sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd0af783a3874a212 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd0af783a3874a212 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x2c329aaf3863ef33 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x2c329aaf3863ef33 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x79de05f9589dbe43 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x79de05f9589dbe43 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xb815da4843442cd2 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xb815da4843442cd2 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x926af883cee206c0 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x926af883cee206c0 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xd2046bf116bd3861 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xd2046bf116bd3861 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x843bd1b5533a6531 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x843bd1b5533a6531 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xdedd65f94cf59a40 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xdedd65f94cf59a40 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x8f435117ddb93716 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x8f435117ddb93716 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x3fd1a0aa04bb0cc7 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x3fd1a0aa04bb0cc7 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6a73cd3d3d3727d7 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6a73cd3d3d3727d7 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xfc2edf305915dc56 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xfc2edf305915dc56 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xf8e3c552615f8df4 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf8e3c552615f8df4 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x20fe630af997eb95 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x20fe630af997eb95 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xab8a75209811b7ac via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xab8a75209811b7ac sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x3527ee94ebf6c3ee via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x3527ee94ebf6c3ee sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x05989fa363f843be via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x05989fa363f843be sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6ec32385b16ba1c4 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6ec32385b16ba1c4 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x5e12aeaaeddb3caa via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x5e12aeaaeddb3caa sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x4459ebbd9f6d0198 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x4459ebbd9f6d0198 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xcdf76531f3520dda via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xcdf76531f3520dda sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd501d3118c372a1a via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd501d3118c372a1a sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x48788546c5aa4828 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x48788546c5aa4828 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x2f3fc3216e213db1 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x2f3fc3216e213db1 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x91f748e3ade52f04 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x91f748e3ade52f04 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x77c78be49f1f65f6 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x77c78be49f1f65f6 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x936a566a10040246 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x936a566a10040246 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x8f6160aa1bb0276c via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x8f6160aa1bb0276c sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x7c58765b9e98e5b7 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x7c58765b9e98e5b7 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xa8fae9389b79c000 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa8fae9389b79c000 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x9fcbdc4f31260522 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x9fcbdc4f31260522 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x996d46a959268512 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x996d46a959268512 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x04fa7f6337e98d73 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x04fa7f6337e98d73 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x0253715b25fbca3e via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x0253715b25fbca3e sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xf5de2603b65cbb7f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf5de2603b65cbb7f sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x124825d5c87a8ee1 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x124825d5c87a8ee1 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x04ba370f89602b11 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x04ba370f89602b11 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x6de4baf1d6d38917 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6de4baf1d6d38917 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x364c951c67c39a85 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x364c951c67c39a85 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x47132fb9f8625acb via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x47132fb9f8625acb sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xab179c72cfd5d8cd via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xab179c72cfd5d8cd sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x667c5417745b27a4 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x667c5417745b27a4 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xc17c797faa28d2be via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xc17c797faa28d2be sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0xb6e1707bcda64988 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0xb6e1707bcda64988 sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x7bc6634f07b8645a via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x7bc6634f07b8645a sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xe3a9002f0ad1d540 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xe3a9002f0ad1d540 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x68e797c689f03890 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x68e797c689f03890 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xa7e0be6b3bb6e385 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa7e0be6b3bb6e385 sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x1682c344986a425e via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x1682c344986a425e sender=19
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x32456d2c30d526d9 via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x32456d2c30d526d9 sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0x638e4d3b130afb4f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x638e4d3b130afb4f sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xeffc3df2f944425f via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xeffc3df2f944425f sender=20
[RT-IPC-SEND] pid=20 chan=2 len=8 checksum=0xd5df703d929a9eec via=send
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xd5df703d929a9eec sender=20
[RT-IPC-SEND] pid=19 chan=3 len=8 checksum=0x806a4b5740422ca9 via=send
[RT-IPC-RECV] pid=20 chan=3 len=8 checksum=0x806a4b5740422ca9 sender=19
[RT-CHILD-EXIT] pid=19 parent=1 code=22 status=22 zombie=1
[RT-CHILD-EXIT] pid=20 parent=1 code=21 status=21 zombie=1
[RT-REAP] pid=20 parent=1 status=21 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-REAP] pid=19 parent=1 status=22 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f54c86021707 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f54c86021707 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=3 checksum=0x1e2c321892f2cd87 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f54c86021707
[RT-IPC-RECV] pid=18 chan=0 len=3 checksum=0x1e2c321892f2cd87 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=3 checksum=0x1e2c321892f2cd87
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=1 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=9 serial_bytes=0
[RT-IPC-SEND] pid=0 chan=1 len=6 checksum=0xc4d5696d6cc12c2f via=input
[RT-IPC-RECV] pid=1 chan=1 len=6 checksum=0xc4d5696d6cc12c2f sender=0
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-ELF-REJECT] image=7 class=wx errno=22 frames=0
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-SPAWN] pid=21 parent=1 image=6 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-ELF-LOAD] pid=21 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa pages=2 frames=10
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=21 chan=0 len=7 checksum=0xd65f8e4034850d0b via=write
[RT-IPC-RECV] pid=18 chan=0 len=7 checksum=0xd65f8e4034850d0b sender=21
elf-ok
[RT-CONSOLE-OUT] pid=18 len=7 checksum=0xd65f8e4034850d0b
[RT-CHILD-EXIT] pid=21 parent=1 code=42 status=42 zombie=1
[RT-REAP] pid=21 parent=1 status=42 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-ELF-REJECT] image=12 class=quota errno=12 frames=0
[RT-SPAWN] pid=22 parent=1 image=11 slot=2 root=0x000000000ff39000 frames=16 buddy_free_before=64773 buddy_free_after=64757
[RT-ELF-LOAD] pid=22 image=11 entry=0x0000000000410000 segments=3 filesz=20655 memsz=20655 checksum=0xa9877dc817f5f15c pages=7 frames=16
[RT-IPC-SEND] pid=22 chan=0 len=8 checksum=0x197c57100ca5dc16 via=write
[RT-IPC-RECV] pid=18 chan=0 len=8 checksum=0x197c57100ca5dc16 sender=22
rust-ok
[RT-CONSOLE-OUT] pid=18 len=8 checksum=0x197c57100ca5dc16
[RT-CHILD-EXIT] pid=22 parent=1 code=43 status=43 zombie=1
[RT-REAP] pid=22 parent=1 status=43 slot=2 frames=16 buddy_free_before=64757 buddy_free_after=64773
[RT-SPAWN] pid=23 parent=1 image=2 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=23 start=1 restart=0 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=379
[RT-CHILD-KILL] pid=23 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=23 status=270 class=failure action=restart restarts=0 ready_tick=385
[RT-REAP] pid=23 parent=1 status=270 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=24 parent=1 image=2 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=24 start=2 restart=1 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=386
[RT-CHILD-KILL] pid=24 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=24 status=270 class=failure action=restart restarts=1 ready_tick=392
[RT-REAP] pid=24 parent=1 status=270 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=25 parent=1 image=2 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=25 start=3 restart=2 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=393
[RT-CHILD-KILL] pid=25 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=25 status=270 class=failure action=failed restarts=2 ready_tick=394
[RT-SVC-FAILED] svc=1 name=faultsvc starts=3 restarts=2 class=budget-exhausted node=up
[RT-REAP] pid=25 parent=1 status=270 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SVC-REJECT] svc=1 name=faultsvc class=budget-exhausted errno=11 frames=0
[RT-SPAWN] pid=26 parent=1 image=8 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=2 name=oksvc image=8 pid=26 start=1 restart=0 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=396
[RT-IPC-SEND] pid=26 chan=1 len=8 checksum=0xd66df164dbc19957 via=send
[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=26 count=1
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xd66df164dbc19957 sender=26
[RT-CHILD-EXIT] pid=26 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=2 name=oksvc pid=26 status=0 class=success action=restart restarts=0 ready_tick=400
[RT-REAP] pid=26 parent=1 status=0 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=27 parent=1 image=8 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=2 name=oksvc image=8 pid=27 start=2 restart=1 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=401
[RT-IPC-SEND] pid=27 chan=1 len=8 checksum=0x111b75da89edc67c via=send
[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=27 count=2
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x111b75da89edc67c sender=27
[RT-CHILD-EXIT] pid=27 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=2 name=oksvc pid=27 status=0 class=success action=stopped restarts=1 ready_tick=403
[RT-REAP] pid=27 parent=1 status=0 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SPAWN] pid=28 parent=1 image=1 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=3 name=oncesvc image=1 pid=28 start=1 restart=0 policy=never max_restarts=0 backoff_ticks=0 health=exit-watch tick=404
[RT-CHILD-EXIT] pid=28 parent=1 code=7 status=7 zombie=1
[RT-SVC-EXIT] svc=3 name=oncesvc pid=28 status=7 class=failure action=stopped restarts=0 ready_tick=405
[RT-REAP] pid=28 parent=1 status=7 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-SVC-REJECT] svc=3 name=oncesvc class=policy-never errno=1 frames=0
[RT-SPAWN] pid=29 parent=1 image=10 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=4 name=netsvc image=10 pid=29 start=1 restart=0 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=406
[RT-NET-FRAME] pid=29 dir=tx len=60
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x0117865cedf3b35f via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x0117865cedf3b35f sender=29
[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270
[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0
[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7
[RT-SVC-STATUS] svc=4 name=netsvc state=running starts=1 restarts=0 heartbeats=0 last_status=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63df4c8601f1a5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63df4c8601f1a5 sender=0
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63df4c8601f1a5
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=2 len=5 checksum=0x9d5252b2c42bc01b source=injected injected_bytes=15 serial_bytes=0
[RT-OP-CMD] seq=1 cmd=unknown len=5 checksum=0x9d5252b2c42bc01b result=einval
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=1 chan=0 len=16 checksum=0xccd0ef4301b15d76 via=write
[RT-INIT-WRITE] pid=1 len=16 checksum=0xccd0ef4301b15d76
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=16 checksum=0xccd0ef4301b15d76 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
unknown command
[RT-CONSOLE-OUT] pid=18 len=16 checksum=0xccd0ef4301b15d76
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=3 len=4 checksum=0x0a9918cc5fa26aba source=injected injected_bytes=20 serial_bytes=0
[RT-OP-CMD] seq=2 cmd=help len=4 checksum=0x0a9918cc5fa26aba result=1
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=80 checksum=0xbb90053f7de25257 via=write
[RT-INIT-WRITE] pid=1 len=80 checksum=0xbb90053f7de25257
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=80 checksum=0xbb90053f7de25257 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
commands: help health status spawn kill net ping udp read write reboot shutdown
[RT-CONSOLE-OUT] pid=18 len=80 checksum=0xbb90053f7de25257
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=4 len=6 checksum=0x7f69d4b5288ba9cf source=injected injected_bytes=27 serial_bytes=0
[RT-OP-CMD] seq=3 cmd=health len=6 checksum=0x7f69d4b5288ba9cf result=9
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-HEALTH] id=0x0123456789abcdef boot_count=1 uptime_ticks=123 sampled_tick=123 age_ticks=0 svc=failed/2,stopped/1,stopped/0,running/0,idle/0 cpu=1 ram_frames=64899 dev=blk,com1,lapic,net1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=127 checksum=0xc80d4daafeaf1ff6 via=write
[RT-INIT-WRITE] pid=1 len=127 checksum=0xc80d4daafeaf1ff6
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=127 checksum=0xc80d4daafeaf1ff6 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
health: id=0123456789abcdef boot=0001 up=000123 svc=fail/2,stop/1,stop/0,run/0,idle/0 cpu=1 ram=064899 dev=blk,com1,lapic,net1
[RT-CONSOLE-OUT] pid=18 len=127 checksum=0xc80d4daafeaf1ff6
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=5 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=34 serial_bytes=0
[RT-OP-CMD] seq=4 cmd=status len=6 checksum=0xc4d5696d6cc12c2f result=2
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7
[RT-SVC-STATUS] svc=4 name=netsvc state=running starts=1 restarts=0 heartbeats=0 last_status=0
[RT-IPC-SEND] pid=1 chan=0 len=82 checksum=0x248da868b10f63dc via=write
[RT-INIT-WRITE] pid=1 len=82 checksum=0x248da868b10f63dc
[RT-IPC-RECV] pid=18 chan=0 len=82 checksum=0x248da868b10f63dc sender=1
status: faultsvc=failed oksvc=stopped oncesvc=stopped netsvc=running killsvc=idle
[RT-CONSOLE-OUT] pid=18 len=82 checksum=0x248da868b10f63dc
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=6 len=5 checksum=0x4328f78ab20e1f98 source=injected injected_bytes=40 serial_bytes=0
[RT-OP-CMD] seq=5 cmd=spawn len=5 checksum=0x4328f78ab20e1f98 result=3
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-SPAWN] pid=30 parent=1 image=6 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-ELF-LOAD] pid=30 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa pages=2 frames=10
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=30 chan=0 len=7 checksum=0xd65f8e4034850d0b via=write
[RT-IPC-RECV] pid=18 chan=0 len=7 checksum=0xd65f8e4034850d0b sender=30
[RT-CHILD-EXIT] pid=30 parent=1 code=42 status=42 zombie=1
[RT-REAP] pid=30 parent=1 status=42 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
elf-ok
[RT-CONSOLE-OUT] pid=18 len=7 checksum=0xd65f8e4034850d0b
[RT-IPC-SEND] pid=1 chan=0 len=15 checksum=0xd96d13104c4fe23b via=write
[RT-INIT-WRITE] pid=1 len=15 checksum=0xd96d13104c4fe23b
[RT-IPC-RECV] pid=18 chan=0 len=15 checksum=0xd96d13104c4fe23b sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e64c8601fd8a via=input
spawn: exit=42
[RT-CONSOLE-OUT] pid=18 len=15 checksum=0xd96d13104c4fe23b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e64c8601fd8a sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e64c8601fd8a
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=7 len=4 checksum=0xef9582d72160f199 source=injected injected_bytes=45 serial_bytes=0
[RT-OP-CMD] seq=6 cmd=kill len=4 checksum=0xef9582d72160f199 result=4
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-SPAWN] pid=31 parent=1 image=9 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-SVC-START] svc=5 name=killsvc image=9 pid=31 start=1 restart=0 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=458
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=31 chan=1 len=8 checksum=0xffe0493a72eb4a00 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xffe0493a72eb4a00 sender=31
[RT-KILL] pid=31 parent=1 signal=9 status=265 mode=immediate zombie=1
[RT-SVC-EXIT] svc=5 name=killsvc pid=31 status=265 class=failure action=restart restarts=0 ready_tick=463
[RT-REAP] pid=31 parent=1 status=265 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-SPAWN] pid=32 parent=1 image=9 slot=3 root=0x000000000ff61000 frames=10 buddy_free_before=64763 buddy_free_after=64753
[RT-SVC-START] svc=5 name=killsvc image=9 pid=32 start=2 restart=1 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=465
[RT-IPC-SEND] pid=32 chan=1 len=8 checksum=0x8f2cb044960c2de5 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x8f2cb044960c2de5 sender=32
[RT-KILL] pid=32 parent=1 signal=9 status=265 mode=deferred zombie=1
[RT-SVC-EXIT] svc=5 name=killsvc pid=32 status=265 class=failure action=failed restarts=1 ready_tick=467
[RT-SVC-FAILED] svc=5 name=killsvc starts=2 restarts=1 class=budget-exhausted node=up
[RT-REAP] pid=32 parent=1 status=265 slot=3 frames=10 buddy_free_before=64753 buddy_free_after=64763
[RT-IPC-SEND] pid=1 chan=0 len=29 checksum=0x1363880618ffd773 via=write
[RT-INIT-WRITE] pid=1 len=29 checksum=0x1363880618ffd773
[RT-IPC-RECV] pid=18 chan=0 len=29 checksum=0x1363880618ffd773 sender=1
kill: status=265 restarted=1
[RT-CONSOLE-OUT] pid=18 len=29 checksum=0x1363880618ffd773
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=8 len=10 checksum=0xa45f0321de30a4aa source=injected injected_bytes=56 serial_bytes=0
[RT-OP-CMD] seq=7 cmd=net-status len=10 checksum=0xa45f0321de30a4aa result=10
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0x4031e24eabd4bb8a via=send
[RT-IPC-RECV] pid=29 chan=3 len=8 checksum=0x4031e24eabd4bb8a sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0xf6e6beced4eb5e39 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xf6e6beced4eb5e39 sender=29
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=1 chan=0 len=62 checksum=0x1d61cb65748a661b via=write
[RT-INIT-WRITE] pid=1 len=62 checksum=0x1d61cb65748a661b
[RT-IPC-RECV] pid=18 chan=0 len=62 checksum=0x1d61cb65748a661b sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
net: mac=52:54:00:12:34:56 ip=10.0.2.15 gw=10.0.2.2 present=1
[RT-CONSOLE-OUT] pid=18 len=62 checksum=0x1d61cb65748a661b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ac4c86019afc via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ac4c86019afc sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ac4c86019afc
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=9 len=13 checksum=0x5fadc100d2b3dd04 source=injected injected_bytes=70 serial_bytes=0
[RT-OP-CMD] seq=8 cmd=ping len=13 checksum=0x5fadc100d2b3dd04 result=11
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf7ae0e06a3e7047d via=send
[RT-IPC-RECV] pid=29 chan=3 len=8 checksum=0xf7ae0e06a3e7047d sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-NET-FRAME] pid=29 dir=tx len=60
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-NET-FRAME] pid=29 dir=rx len=64
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x5199998ede461102 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x5199998ede461102 sender=29
[RT-IPC-SEND] pid=1 chan=0 len=33 checksum=0x05d01ffa4267b27e via=write
[RT-INIT-WRITE] pid=1 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-RECV] pid=18 chan=0 len=33 checksum=0x05d01ffa4267b27e sender=1
ping: replies=4/4 arp=ok drops=0
[RT-CONSOLE-OUT] pid=18 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=10 len=3 checksum=0x4c8ba3193dfc9564 source=injected injected_bytes=74 serial_bytes=0
[RT-OP-CMD] seq=9 cmd=udp len=3 checksum=0x4c8ba3193dfc9564 result=13
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=32 checksum=0xc656fe2f5f8fb205 via=write
[RT-INIT-WRITE] pid=1 len=32 checksum=0xc656fe2f5f8fb205
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf03a6fafb65942f9 via=send
[RT-IPC-RECV] pid=29 chan=3 len=8 checksum=0xf03a6fafb65942f9 sender=1
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=32 checksum=0xc656fe2f5f8fb205 sender=1
udp: waiting port=7777 echoes=4
[RT-CONSOLE-OUT] pid=18 len=32 checksum=0xc656fe2f5f8fb205
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=rx len=74
[RT-NET-FRAME] pid=29 dir=tx len=74
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x491b03e8331693b7 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x491b03e8331693b7 sender=29
[RT-IPC-SEND] pid=1 chan=0 len=24 checksum=0x0c5f8ee103601074 via=write
[RT-INIT-WRITE] pid=1 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-RECV] pid=18 chan=0 len=24 checksum=0x0c5f8ee103601074 sender=1
udp: echoes=4/4 drops=4
[RT-CONSOLE-OUT] pid=18 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e64c8601fd8a via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e64c8601fd8a sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e64c8601fd8a
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=11 len=8 checksum=0xb6acb86a9151391e source=injected injected_bytes=83 serial_bytes=0
[RT-OP-CMD] seq=10 cmd=kill-net len=8 checksum=0xb6acb86a9151391e result=12
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-KILL] pid=29 parent=1 signal=9 status=265 mode=immediate zombie=1
[RT-SVC-EXIT] svc=4 name=netsvc pid=29 status=265 class=failure action=restart restarts=0 ready_tick=533
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-REAP] pid=29 parent=1 status=265 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-SPAWN] pid=33 parent=1 image=10 slot=2 root=0x000000000ff39000 frames=10 buddy_free_before=64773 buddy_free_after=64763
[RT-SVC-START] svc=4 name=netsvc image=10 pid=33 start=2 restart=1 policy=on-failure max_restarts=1 backoff_ticks=2 health=exit-watch tick=536
[RT-NET-FRAME] pid=33 dir=tx len=60
[RT-IPC-SEND] pid=33 chan=1 len=8 checksum=0x961d097de11ec353 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x961d097de11ec353 sender=33
[RT-IPC-SEND] pid=1 chan=0 len=33 checksum=0x04946d73cbe2d612 via=write
[RT-INIT-WRITE] pid=1 len=33 checksum=0x04946d73cbe2d612
[RT-IPC-RECV] pid=18 chan=0 len=33 checksum=0x04946d73cbe2d612 sender=1
kill net: status=265 restarted=1
[RT-CONSOLE-OUT] pid=18 len=33 checksum=0x04946d73cbe2d612
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ac4c86019afc via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ac4c86019afc sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ac4c86019afc
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ad4c86019caf via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ad4c86019caf sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ad4c86019caf
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a34c86018bb1 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a34c86018bb1 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63af4c8601a015 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a34c86018bb1
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63af4c8601a015 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=12 len=13 checksum=0x5fadc100d2b3dd04 source=injected injected_bytes=97 serial_bytes=0
[RT-OP-CMD] seq=11 cmd=ping len=13 checksum=0x5fadc100d2b3dd04 result=11
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63af4c8601a015
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf7ae0e06a3e7047d via=send
[RT-IPC-RECV] pid=33 chan=3 len=8 checksum=0xf7ae0e06a3e7047d sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-NET-FRAME] pid=33 dir=tx len=60
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-NET-FRAME] pid=33 dir=rx len=64
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-IPC-SEND] pid=33 chan=1 len=8 checksum=0x5199998ede461102 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x5199998ede461102 sender=33
[RT-IPC-SEND] pid=1 chan=0 len=33 checksum=0x05d01ffa4267b27e via=write
[RT-INIT-WRITE] pid=1 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-RECV] pid=18 chan=0 len=33 checksum=0x05d01ffa4267b27e sender=1
ping: replies=4/4 arp=ok drops=0
[RT-CONSOLE-OUT] pid=18 len=33 checksum=0x05d01ffa4267b27e
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=13 len=3 checksum=0x4c8ba3193dfc9564 source=injected injected_bytes=101 serial_bytes=0
[RT-OP-CMD] seq=12 cmd=udp len=3 checksum=0x4c8ba3193dfc9564 result=13
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=32 checksum=0xc656fe2f5f8fb205 via=write
[RT-INIT-WRITE] pid=1 len=32 checksum=0xc656fe2f5f8fb205
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xf03a6fafb65942f9 via=send
[RT-IPC-RECV] pid=33 chan=3 len=8 checksum=0xf03a6fafb65942f9 sender=1
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=32 checksum=0xc656fe2f5f8fb205 sender=1
udp: waiting port=7777 echoes=4
[RT-CONSOLE-OUT] pid=18 len=32 checksum=0xc656fe2f5f8fb205
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=rx len=74
[RT-NET-FRAME] pid=33 dir=tx len=74
[RT-IPC-SEND] pid=33 chan=1 len=8 checksum=0x491b03e8331693b7 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x491b03e8331693b7 sender=33
[RT-IPC-SEND] pid=1 chan=0 len=24 checksum=0x0c5f8ee103601074 via=write
[RT-INIT-WRITE] pid=1 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-RECV] pid=18 chan=0 len=24 checksum=0x0c5f8ee103601074 sender=1
udp: echoes=4/4 drops=4
[RT-CONSOLE-OUT] pid=18 len=24 checksum=0x0c5f8ee103601074
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=14 len=9 checksum=0x34de395045274b4f source=injected injected_bytes=111 serial_bytes=0
[RT-OP-CMD] seq=13 cmd=read-note len=9 checksum=0x34de395045274b4f result=8
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-STORE-READ] result=empty seq=1 boot_count=1 note_len=0
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=12 checksum=0x1f0332c64045dd22 via=write
[RT-INIT-WRITE] pid=1 len=12 checksum=0x1f0332c64045dd22
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=12 checksum=0x1f0332c64045dd22 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
note: empty
[RT-CONSOLE-OUT] pid=18 len=12 checksum=0x1f0332c64045dd22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e44c8601fa24 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63a04c86018698 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63a04c86018698 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f74c86021a6d via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63a04c86018698
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f74c86021a6d sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f44c86021554 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f74c86021a6d
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f44c86021554 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f44c86021554
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=15 len=22 checksum=0x86ebcd7f20f7d25a source=injected injected_bytes=134 serial_bytes=0
[RT-OP-CMD] seq=14 cmd=write-note len=22 checksum=0x86ebcd7f20f7d25a result=7
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-STORE-WRITE] seq=2 boot_count=1 note_len=11 checksum=0x8cc66a09e4cd8cc5 flushed=1
[RT-IPC-SEND] pid=1 chan=0 len=13 checksum=0x191000f617be5fba via=write
[RT-INIT-WRITE] pid=1 len=13 checksum=0x191000f617be5fba
[RT-IPC-RECV] pid=18 chan=0 len=13 checksum=0x191000f617be5fba sender=1
note: stored
[RT-CONSOLE-OUT] pid=18 len=13 checksum=0x191000f617be5fba
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ef4c86020cd5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ef4c86020cd5 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ef4c86020cd5
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf639d4c8601817f via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf639d4c8601817f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf639d4c8601817f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d84c8601e5c0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=16 len=9 checksum=0x34de395045274b4f source=injected injected_bytes=144 serial_bytes=0
[RT-OP-CMD] seq=15 cmd=read-note len=9 checksum=0x34de395045274b4f result=8
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-STORE-READ] result=ok seq=2 boot_count=1 note_len=11 checksum=0x8cc66a09e4cd8cc5
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=18 checksum=0xc9738f799427bf3f via=write
[RT-INIT-WRITE] pid=1 len=18 checksum=0xc9738f799427bf3f
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=18 checksum=0xc9738f799427bf3f sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
note: hello-zyros
[RT-CONSOLE-OUT] pid=18 len=18 checksum=0xc9738f799427bf3f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=17 len=8 checksum=0xf87c7eeffc6c020b source=injected injected_bytes=153 serial_bytes=0
[RT-OP-CMD] seq=16 cmd=shutdown len=8 checksum=0xf87c7eeffc6c020b result=6
[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-IPC-SEND] pid=1 chan=3 len=8 checksum=0xb58ceb3a082d15d4 via=send
[RT-IPC-RECV] pid=33 chan=3 len=8 checksum=0xb58ceb3a082d15d4 sender=1
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-CHILD-EXIT] pid=33 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=4 name=netsvc pid=33 status=0 class=success action=stopped restarts=1 ready_tick=651
[RT-REAP] pid=33 parent=1 status=0 slot=2 frames=10 buddy_free_before=64763 buddy_free_after=64773
[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-POWER] request=shutdown mechanism=debug-exit port=0x501 deferred=finalize
[RT-POWER-STOP] step=1 svc=5 name=killsvc state=failed class=already-terminal
[RT-POWER-STOP] step=2 svc=4 name=netsvc state=stopped class=already-terminal
[RT-POWER-STOP] step=3 svc=3 name=oncesvc state=stopped class=already-terminal
[RT-POWER-STOP] step=4 svc=2 name=oksvc state=stopped class=already-terminal
[RT-POWER-STOP] step=5 svc=1 name=faultsvc state=failed class=already-terminal
[RT-STORE-FLUSH] seq=2 boot_count=1 class=power-stop
[RT-POWER-STOP] step=7 svc=0 name=console pid=18 state=running class=stop-next
[RT-IPC-SEND] pid=1 chan=0 len=17 checksum=0xbbe82e431318e959 via=write
[RT-INIT-WRITE] pid=1 len=17 checksum=0xbbe82e431318e959
[RT-IPC-RECV] pid=18 chan=0 len=17 checksum=0xbbe82e431318e959 sender=1
ZYROS-CONSOLE-OK
[RT-CONSOLE-OUT] pid=18 len=17 checksum=0xbbe82e431318e959
[RT-IPC-SEND] pid=1 chan=0 len=1 checksum=0xaf64724c8602eb6e via=send
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf64724c8602eb6e sender=1
[RT-CHILD-EXIT] pid=18 parent=1 code=0 status=0 zombie=1
[RT-REAP] pid=18 parent=1 status=0 slot=1 frames=10 buddy_free_before=64773 buddy_free_after=64783
[RT-INIT-EXIT] pid=1 code=0 dispatches=194 syscalls=805 yields=1 terminal=clean
[RT-WAKE] seq=1 id=1 source=wake-sequence
[RT-WAKE] seq=2 id=1 source=wake-sequence
[RT-WAKE] seq=3 id=2 source=wake-sequence
[RT-WAKE] seq=4 id=3 source=wake-sequence
[RT-WAKE] seq=5 id=2 source=wake-sequence
[RT-WAKE] seq=6 id=4 source=wake-sequence
[RT-WAKE] seq=7 id=3 source=wake-sequence
[RT-WAKE] seq=8 id=4 source=wake-sequence
[RT-PHASE] mode=validation console_tick=100 net_first_rx_tick=240 store_write_tick=380 shutdown_tick=530 console_ticks=100 net_ticks=140 store_ticks=140 shutdown_ticks=150 console_over_budget=0 net_over_budget=0 store_over_budget=0 shutdown_over_budget=0 net_present=1 net_wait_ticks=110 ticks=656 kernel_ticks=546
[RT-PERF] mode=validation console_tick=100 console_dispatches=500 console_trace_bytes=30000 trace_bytes=67000 dispatches=909 ticks=656 log_suppressed_records=0 log_suppressed_bytes=0 log_ring_drains=42 io_timeouts=0 io_last_success_tick=580
[RT-RESULT] terminal=clean ticks=656 eois=656 isr_evidence=656 spurious=0 kernel_worker_ticks=132 user_quantum_ticks=430 user_preempt_ticks=25 idle_ticks=69 dispatcher_ticks=0 irq_ticks=0 preemptions=56 deferred_preemptions=0 preempt_min=7 preempt_max=25 worker_preempt_min=7 dispatches=909 switches=1818 yields=33 sleeps=14 wakes=14 wake_sequence=11232434 sleep_requested=126 sleep_observed=126 sleep_min_slack=0 sleep_max_slack=0 idle_entries=69 idle_dispatches=12 exits=37 resumes=629 first_runs=37 queue_max_len=5 trans_kk=54 trans_ki=46 trans_kc=7 trans_ik=21 trans_ii=67 trans_ic=105 trans_ck=0 trans_ci=86 trans_cc=523 cr3_user_user_loads=187 cr3_loads=452 idle_cr3_loads=12 cr3_setup_loads=21 cr3_total_loads=485 work_total=24000000 lock_acquisitions=128 lock_releases=128 lock_max_depth=1 heap_allocs=64 heap_frees=64 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64899 buddy_free_after=64783 buddy_delta=116 arena_frames=64 stack_frames=16 table_frames=5 init_frames=10 guard_pages=5 max_watermark=1432 min_headroom=14952 closure_latched=1 masked_lvt=0 svr_writes=0 init_pid=1 init_exit_code=0 init_faults=0 init_preemptions=25 init_dispatches=194 init_syscalls=169 init_yields=1 init_sleeps=6 init_wakes=6 init_sleep_observed=46 init_sleep_slack_max=0 init_write_ok=19 init_write_efault=1 init_write_einval=0 init_enosys=1 init_getpid=1 init_spin=24000000 init_error_mask=3 spawn_ok=32 spawn_enoent=1 spawn_eagain=2 wait_ok=32 wait_echild=1 wait_blocks=20 reaps=32 child_exits=25 child_kills=7 child_preemptions=0 buddy_child_frames=10 ipc_blocks=97 net_blocks=26 ipc_send_ok=95 ipc_recv_ok=271 ipc_kernel_sends=154 ipc_send_eagain=1 ipc_send_epipe=1 ipc_send_eperm=1 ipc_send_efault=1 ipc_send_einval=2 ipc_recv_efault=1 ipc_recv_einval=1 init_write_epipe=1 console_out_msgs=175 console_out_bytes=887 console_line_len=8 console_lines=17 console_injected_bytes=153 console_serial_bytes=0 console_polls=971 op_cmds=16 op_unknown=1 op_kills=3 kill_esrch=1 kill_eperm=1 power_shutdown=1 power_reboot=0 elf_loads=3 elf_rejects=2 svc_starts=10 svc_restarts=5 svc_failed=2 svc_stopped=3 svc_heartbeats=2 svc_rejects=2 svc_status_queries=8 store_boot_count=1 store_seq=2 store_note_len=11 store_note_at_boot=0 store_reads=2 store_writes=1 store_flushes=3 store_corrupt_slots=0 store_dma_frames=5 store_requests=21 node_health=1 net_present=1 net_tx=21 net_rx=27 net_drops=0 net_eperm=2 net_status=4 net_mac=2 net_dma_frames=16 mode=validation watchdog=bounded node_id=0x0123456789abcdef init_root=0x000000000fcb2000 retained=1 if=0
"""

SKIP_LOG = "[RT-SKIP] class=buddy-capacity retained=1\n[ OK ] alive\n"


class RuntimeGateCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["ticks"], 680)
        self.assertEqual(evidence["buddy_delta"], 116)
        self.assertEqual(evidence["dispatches"], 912)
        self.assertEqual(evidence["init_preemptions"], 28)
        self.assertEqual(evidence["root"], "0x0000000000012000")
        self.assertEqual(evidence["store_boot_count"], 2)
        self.assertEqual(evidence["store_note_at_boot"], 1)
        boot1 = check_runtime(GOOD_BOOT1)
        self.assertEqual(boot1["store_boot_count"], 1)
        self.assertEqual(boot1["store_note_at_boot"], 0)

    def test_identity_mutations_rejected(self):
        mutations = [
            ("ticks=680 eois=680", "ticks=680 eois=679"),
            ("isr_evidence=680", "isr_evidence=681"),
            ("spurious=0", "spurious=1"),
            ("dispatcher_ticks=0", "dispatcher_ticks=1"),
            ("irq_ticks=0", "irq_ticks=1"),
            ("kernel_worker_ticks=130", "kernel_worker_ticks=131"),
            ("user_preempt_ticks=28", "user_preempt_ticks=27"),
            ("idle_ticks=67", "idle_ticks=0"),
            ("preempt_min=7", "preempt_min=3"),
            ("worker_preempt_min=7", "worker_preempt_min=3"),
            ("ticks=680", "ticks=1024"),
            ("dispatches=912", "dispatches=913"),
            ("switches=1824", "switches=1823"),
            ("yields=33", "yields=32"),
            ("exits=37", "exits=36"),
            ("wakes=14", "wakes=13"),
            ("resumes=629", "resumes=628"),
            ("queue_max_len=5", "queue_max_len=4"),
            ("trans_ki=47", "trans_ki=46"),
            ("cr3_loads=451", "cr3_loads=450"),
            ("cr3_total_loads=481", "cr3_total_loads=480"),
            ("cr3_setup_loads=21", "cr3_setup_loads=40"),
            ("buddy_delta=116", "buddy_delta=115"),
            ("buddy_free_after=64783", "buddy_free_after=64784"),
            ("heap_live=0", "heap_live=1"),
            ("heap_allocs=64", "heap_allocs=72"),
            ("lock_releases=128", "lock_releases=127"),
            ("terminal=clean", "terminal=fail"),
            ("root=0x0000000000012000", "root=0x0000000000013000"),
            ("aliases=1", "aliases=2"),
            ("tpr=0", "tpr=64"),
            ("wake_sequence=12314234", "wake_sequence=12314243"),
            ("seq=8 id=4", "seq=8 id=3"),
            ("guard_pages=5", "guard_pages=4"),
            ("closure_latched=1", "closure_latched=2"),
            ("init_preemptions=28", "init_preemptions=3"),
            ("init_sleep_observed=46", "init_sleep_observed=45"),
            ("spawn_ok=32", "spawn_ok=31"),
            ("spawn_eagain=2", "spawn_eagain=1"),
            ("wait_blocks=20", "wait_blocks=19"),
            ("[RT-REAP] pid=10 parent=1 status=270", "[RT-REAP] pid=10 parent=1 status=7"),
            ("[RT-SPAWN] pid=2 parent=1 image=1", "[RT-SPAWN] pid=2 parent=1 image=2"),
            ("init_exit_code=0", "init_exit_code=1"),
            ("init_faults=0", "init_faults=1"),
            ("init_write_efault=1", "init_write_efault=0"),
            ("init_enosys=1", "init_enosys=0"),
            ("init_getpid=1", "init_getpid=2"),
            ("checksum=0x4dcbdaaefdc849ad", "checksum=0x4dcbdaaefdc849ae"),
            ("terminal=clean", "terminal=kill"),
            ("entities=5", "entities=4"),
            ("[RT-LOAD] id=5", "[RT-LOAD] id=6"),
            ("ipc_send_ok=95", "ipc_send_ok=94"),
            ("ipc_recv_ok=271", "ipc_recv_ok=270"),
            ("ipc_blocks=97", "ipc_blocks=96"),
            ("console_out_msgs=175", "console_out_msgs=174"),
            ("console_line_len=8", "console_line_len=7"),
            ("console_injected_bytes=153", "console_injected_bytes=152"),
            ("source=injected", "source=serial"),
            ("[RT-IPC-SEND] pid=20 chan=2", "[RT-IPC-SEND] pid=19 chan=2"),
            ("[RT-CONSOLE-OUT] pid=18", "[RT-CONSOLE-OUT] pid=1"),
            ("ZYROS-CONSOLE-OK", "ZYROS-CONSOLE-NO"),
            ("elf_loads=3", "elf_loads=2"),
            ("elf_rejects=2", "elf_rejects=1"),
            ("[RT-ELF-REJECT] image=7 class=wx",
             "[RT-ELF-REJECT] image=7 class=magic"),
            ("[RT-ELF-REJECT] image=12 class=quota errno=12",
             "[RT-ELF-REJECT] image=12 class=quota errno=22"),
            ("[RT-ELF-LOAD] pid=22 image=11",
             "[RT-ELF-LOAD] pid=22 image=6"),
            ("pages=7 frames=16", "pages=7 frames=10"),
            ("rust-ok", "rust-no"),
            ("[RT-ELF-LOAD] pid=21 image=6",
             "[RT-ELF-LOAD] pid=21 image=7"),
            ("[RT-ELF-LOAD] pid=30 image=6",
             "[RT-ELF-LOAD] pid=30 image=7"),
            ("svc_starts=10", "svc_starts=9"),
            ("svc_restarts=5", "svc_restarts=4"),
            ("svc_failed=2", "svc_failed=1"),
            ("svc_heartbeats=2", "svc_heartbeats=1"),
            ("svc_rejects=2", "svc_rejects=1"),
            ("svc_status_queries=8", "svc_status_queries=7"),
            ("[RT-SVC-START] svc=1 name=faultsvc image=2 pid=24",
             "[RT-SVC-START] svc=1 name=faultsvc image=2 pid=30"),
            ("action=failed restarts=2", "action=restart restarts=2"),
            ("class=budget-exhausted node=up", "class=budget-exhausted node=down"),
            ("[RT-SVC-REJECT] svc=3 name=oncesvc class=policy-never",
             "[RT-SVC-REJECT] svc=3 name=oncesvc class=backoff"),
            ("state=failed starts=3", "state=stopped starts=3"),
            ("terminal=clean", "terminal=watchdog"),
            ("op_cmds=16", "op_cmds=15"),
            ("op_unknown=1", "op_unknown=0"),
            ("op_kills=3", "op_kills=2"),
            ("power_shutdown=1", "power_shutdown=0"),
            ("power_reboot=0", "power_reboot=1"),
            ("console_lines=17", "console_lines=16"),
            ("[RT-OP-CMD] seq=16 cmd=shutdown", "[RT-OP-CMD] seq=16 cmd=reboot"),
            ("[RT-KILL] pid=31 parent=1 signal=9 status=265",
             "[RT-KILL] pid=31 parent=1 signal=9 status=270"),
            ("mechanism=debug-exit", "mechanism=acpi-s5"),
            ("[RT-POWER-STOP] step=1 svc=5", "[RT-POWER-STOP] step=1 svc=1"),
            ("unknown command", "unknown commanx"),
            ("kill: status=265 restarted=1", "kill: status=270 restarted=1"),
            ("store_boot_count=2", "store_boot_count=3"),
            ("store_seq=4", "store_seq=5"),
            ("store_note_at_boot=1", "store_note_at_boot=0"),
            ("store_reads=2", "store_reads=1"),
            ("store_writes=1", "store_writes=2"),
            ("store_flushes=3", "store_flushes=2"),
            ("store_dma_frames=5", "store_dma_frames=4"),
            ("store_requests=21", "store_requests=20"),
            ("[RT-STORE-READ] result=ok seq=3",
             "[RT-STORE-READ] result=empty seq=3"),
            ("[RT-STORE-WRITE] seq=4", "[RT-STORE-WRITE] seq=5"),
            ("note: stored", "note: storex"),
            ("dma_frames=5 buddy_free_before=", "dma_frames=4 buddy_free_before="),
            ("[RT-NODE-ID] id=0x0123456789abcdef",
             "[RT-NODE-ID] id=0x0123456789abcdee"),
            ("node_health=1", "node_health=0"),
            ("age_ticks=0", "age_ticks=1"),
            ("cmd=health", "cmd=healtx"),
            ("svc=5 name=killsvc image=9 pid=32 start=2 restart=1",
             "svc=5 name=killsvc image=9 pid=32 start=2 restart=0"),
            ("net_blocks=26", "net_blocks=25"),
            ("net_mac=2", "net_mac=1"),
            ("net_tx=21", "net_tx=20"),
            ("net_rx=27", "net_rx=26"),
            ("[RT-NET-FRAME] pid=29 dir=tx len=60",
             "[RT-NET-FRAME] pid=29 dir=tx len=61"),
            ("ping: replies=4/4 arp=ok drops=0",
             "ping: replies=3/4 arp=ok drops=0"),
            ("kill net: status=265 restarted=1",
             "kill net: status=270 restarted=1"),
            ("udp: echoes=4/4 drops=4",
             "udp: echoes=3/4 drops=4"),
            ("net_status=4", "net_status=1"),
        ]
        for old, new in mutations:
            with self.subTest(old=old):
                with self.assertRaises(CheckError):
                    check_runtime(GOOD.replace(old, new, 1))

    def test_missing_duplicate_and_skip_rejected(self):
        with self.assertRaises(CheckError):
            check_runtime(GOOD.replace("[RT-LIVE]", "[RT-LIVE-X]", 1))
        with self.assertRaises(CheckError):
            check_runtime(GOOD + [line for line in GOOD.splitlines()
                                  if line.startswith("[RT-BASE]")][0] + "\n")
        with self.assertRaises(CheckError):
            check_runtime(GOOD + SKIP_LOG)
        with self.assertRaises(CheckError):
            check_runtime(GOOD + "[RT-FAIL] class=x detail=0 retained=1\n")
        with self.assertRaises(CheckError):
            check_runtime(GOOD.replace("[RT-INIT-EXIT]", "[RT-INIT-KILL]", 1))

    def test_replay_isolation(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            (directory / "qemu-normal-serial.log").write_text(GOOD)
            (directory / "qemu-normal-boot1.log").write_text(GOOD_BOOT1)
            (directory / "qemu-kernel-heap-serial.log").write_text(
                "[HEAP-RESULT] ok\n")
            (directory / "qemu-buddy-capacity-bitmap-serial.log"
             ).write_text(SKIP_LOG)
            replay(directory, require_runtime=True)

            (directory / "qemu-kernel-heap-serial.log").write_text(
                "[RT-BASE] contaminated\n")
            with self.assertRaises(CheckError):
                replay(directory, require_runtime=True)

    def test_replay_capacity_requires_exact_skip(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            (directory / "qemu-normal-serial.log").write_text(GOOD)
            (directory / "qemu-normal-boot1.log").write_text(GOOD_BOOT1)
            capacity = directory / "qemu-buddy-capacity-bitmap-serial.log"
            capacity.write_text("[ OK ] alive\n")
            with self.assertRaises(CheckError):
                replay(directory, require_runtime=True)
            capacity.write_text(SKIP_LOG + SKIP_LOG)
            with self.assertRaises(CheckError):
                replay(directory, require_runtime=True)

    def test_runtime_cfg_covers_every_test_feature(self):
        """The normal-profile cfg excludes three features; every
        other QEMU test feature must imply one of them, so no
        isolated profile can compile the runtime. Telemetry is
        the only feature allowed alongside it."""
        with open(ROOT / "Cargo.toml", "rb") as handle:
            features = tomllib.load(handle)["features"]
        excluded = {
            "qemu-buddy-page-table-test",
            "qemu-irq-entry-test",
            "qemu-pm-clock-test",
        }

        def closure(name, seen=None):
            seen = set() if seen is None else seen
            for dep in features.get(name, []):
                dep = dep.split("/")[0]
                if dep in features and dep not in seen:
                    seen.add(dep)
                    closure(dep, seen)
            return seen

        for name in features:
            if name in ("default", "qemu-runtime-memory-telemetry"):
                continue
            self.assertTrue(
                name in excluded or closure(name) & excluded,
                f"{name} does not imply an excluded feature; the "
                "runtime cfg would leak into its profile",
            )
        selection = (ROOT / "build.rs").read_text()
        roots = set(re.findall(r'"QEMU_[A-Z_]+_TEST"', selection))
        self.assertEqual(roots, {'"' + name.upper().replace("-", "_") + '"'
                                 for name in excluded | {"qemu-unified-sched-test"}})
        for file in ("src/main.rs", "src/boot/orchestrator/mod.rs"):
            self.assertIn("#[cfg(zyros_runtime)]\nmod runtime;", (ROOT / file).read_text())




class OperationalCheckerTests(unittest.TestCase):
    """ADR-098: production/diagnostic geometry, unbounded."""

    def operational_log(self, mode="production", **overrides):
        fields = {name: 0 for name in RESULT_FIELDS}
        fields.update(
            ticks=5000, eois=5000, isr_evidence=5000,
            user_quantum_ticks=100, user_preempt_ticks=50,
            idle_ticks=4850, dispatches=2000, switches=4000,
            exits=28, first_runs=28, spawn_ok=27, reaps=27,
            buddy_child_frames=10, buddy_free_before=64899,
            buddy_free_after=64815, buddy_delta=84,
            arena_frames=64, table_frames=5, init_frames=10,
            guard_pages=1, init_pid=1, store_dma_frames=5,
            power_shutdown=1)
        fields.update(overrides)
        result = " ".join(f"{name}={fields[name]}"
                           for name in RESULT_FIELDS)
        return (
            "[RT-BASE] root=0x0000000000012000 gate_retained=9 "
            "arena_frames=64 table_frames=5 buddy_free_before=64899 "
            "buddy_alloc_before=9 workers=0 users=1 entities=1 "
            "quantum=4 tick_cap=0 init_pid=1 init_frames=10 "
            "apic_window=0xfffffe0000000000 "
            "stack_window=0xfffffe0200000000 "
            f"mode={mode} watchdog=progress if=0\n"
            "[RT-LOAD] id=1 kind=user_process pid=1 "
            "root=0x000000000fcb2000 user_leaves=6 guard=1 "
            "frames=10 kernel_half_equal=1\n"
            "[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 "
            "syscall_vector=128 quantum=4 workers=0 users=1 "
            "entities=1 tick_cap=0 "
            f"mode={mode} watchdog=progress masked_lvt=0 "
            "svr_writes=0 gates_permanent=1 retained=1\n"
            f"[RT-PHASE] mode={mode} console_tick=100 "
            "net_first_rx_tick=0 store_write_tick=0 "
            "shutdown_tick=4000 console_ticks=100 net_ticks=0 "
            "store_ticks=0 shutdown_ticks=3900 "
            "console_over_budget=0 net_over_budget=0 "
            "store_over_budget=0 shutdown_over_budget=1 "
            "net_present=0 net_wait_ticks=0 ticks=5000 "
            "kernel_ticks=5000\n"
            f"[RT-PERF] mode={mode} console_tick=100 "
            "console_dispatches=500 console_trace_bytes=3000 "
            "trace_bytes=9000 dispatches=2000 ticks=5000 "
            "log_suppressed_records=300 log_suppressed_bytes=58000 "
            "log_ring_drains=25 io_timeouts=0 "
            "io_last_success_tick=4500\n"
            f"[RT-RESULT] terminal=clean {result} mode={mode} "
            "watchdog=progress node_id=0x0123456789abcdef "
            "init_root=0x000000000fcb2000 retained=1 if=0\n"
            "[RT-POWER] request=shutdown mechanism=debug-exit "
            "port=0x501 deferred=finalize\n")

    def test_production_unbounded_passes(self):
        evidence = check_operational(
            self.operational_log(), "production", "shutdown")
        self.assertEqual(evidence["ticks"], 5000)
        self.assertEqual(evidence["dispatches"], 2000)
        self.assertEqual(evidence["buddy_delta"], 84)

    def test_validation_geometry_rejected(self):
        log = self.operational_log().replace("workers=0", "workers=4")
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_kernel_worker_ticks_rejected(self):
        log = self.operational_log(kernel_worker_ticks=1,
                                   idle_ticks=4849)
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_validation_buddy_delta_rejected(self):
        log = self.operational_log(buddy_delta=100,
                                   buddy_free_after=64799)
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_wake_record_rejected(self):
        log = self.operational_log() + \
            "[RT-WAKE] seq=1 id=1 source=wake-sequence\n"
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_validation_service_leakage_rejected(self):
        # PERF-02: faultsvc must never start operationally.
        log = self.operational_log() + \
            "[RT-SVC-START] svc=1 name=faultsvc image=2 pid=9\n"
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_missing_perf_record_rejected(self):
        log = "\n".join(
            line for line in self.operational_log().splitlines()
            if "[RT-PERF]" not in line) + "\n"
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_missing_phase_record_rejected(self):
        log = "\n".join(
            line for line in self.operational_log().splitlines()
            if "[RT-PHASE]" not in line) + "\n"
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_io_timeout_rejected(self):
        log = self.operational_log().replace(
            "io_timeouts=0", "io_timeouts=1")
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")
        log = self.operational_log() + \
            "[RT-IO-TIMEOUT] class=store-write age_ticks=2048 " \
            "deadline_ticks=2048 last_success_tick=10 seq=2 " \
            "retained=1\n"
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_phase_kernel_split_rejected(self):
        log = self.operational_log().replace(
            "kernel_ticks=5000", "kernel_ticks=4999")
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_validation_phase_not_monotonic_rejected(self):
        log = GOOD.replace("net_first_rx_tick=250",
                           "net_first_rx_tick=90").replace(
            "net_ticks=150", "net_ticks=0")
        with self.assertRaises(CheckError):
            check_runtime(log)

    def test_debug_leakage_rejected(self):
        # PERF-03: Debug/Trace records never reach an
        # operational log past the Info cap.
        log = self.operational_log() + "[DEBUG] leaked detail\n"
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")

    def test_injected_production_input_rejected(self):
        log = self.operational_log(console_injected_bytes=9)
        with self.assertRaises(CheckError):
            check_operational(log, "production", "shutdown")


if __name__ == "__main__":
    unittest.main()
