#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Mutation tests for the NV-01b..NV-06 runtime replay checker."""

import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

from check_runtime_gate import CheckError, check_runtime, replay

ROOT = Path(__file__).resolve().parent.parent

GOOD = """\
[GATE-ACTIVE] active_root=0x0000000000012000 active_cr3=0x0000000000012000 old_root_retained=1 interrupts_disabled=1
[PMM-CRITICAL-TABLES-RETAINED] capacity=512 used=9 retained=9 returned=503 root_active_production=1
[STACK-CHECKPOINT] phase=post_critical_table_reclaim start=0xffffffff801d0000 end=0xffffffff801e4000 stack_bytes=81920 current_rsp=0xffffffff801e1c68 current_depth_bytes=9112 high_water_bytes=23736 headroom_bytes=57928 canary_bytes=256
[PMM-LATE-CHECK] consistent=1 quiescent=1 allocated=0 total=64911 expected=64911 issued=517 reusable=508 claims_clear=1 interrupts_disabled=1 candidate_table_capacity=512 candidate_table_used=9 candidate_table_available=503 failed_mask=0
[PMM-LATE-QUIESCENCE] consistent=1 quiescent=1 allocated=0 frames=64911 issued=517 reusable=508 claims_clear=1 interrupts_disabled=1
[ OK ] Final PMM token quiescence and Buddy claim cleanup verified after all PMM consumers
[BUDDY-OWNERSHIP-COMMIT] zones=57 frames=64911 claims=57 committed=1 pmm_restoration=forbidden
[STACK-CHECKPOINT] phase=post_buddy_ownership_commit start=0xffffffff801d0000 end=0xffffffff801e4000 stack_bytes=81920 current_rsp=0xffffffff801e1bf8 current_depth_bytes=9224 high_water_bytes=23736 headroom_bytes=57928 canary_bytes=256
[BUDDY-RETAINED-TABLES] retained=9 reserve_exact=1
[BUDDY-RUNTIME-SELFTEST] allocated=1 freed=1 frame=0x0000000000001000 free_frames=64902 committed=1
[BUDDY-RUNTIME-STRESS] orders=0,1,2,3 allocations=4 allocated_frames=15 aligned=1 disjoint=1 freed=4 free_frames=64902 coalesced=1 committed=1
[BUDDY-COMMITTED-ZONE] index=0 base=0x0000000000001000 free=1 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=1 base=0x0000000000002000 free=2 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=2 base=0x0000000000004000 free=4 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=3 base=0x0000000000008000 free=5 allocated=3 class=2
[BUDDY-COMMITTED-ZONE] index=4 base=0x0000000000010000 free=13 allocated=3 class=2
[BUDDY-COMMITTED-ZONE] index=5 base=0x0000000000020000 free=29 allocated=3 class=2
[BUDDY-COMMITTED-ZONE] index=6 base=0x0000000000040000 free=32 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=7 base=0x0000000000060000 free=16 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=8 base=0x0000000000070000 free=8 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=9 base=0x0000000000078000 free=2 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=10 base=0x000000000007a000 free=2 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=11 base=0x000000000007c000 free=4 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=12 base=0x0000000000080000 free=16 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=13 base=0x0000000000090000 free=8 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=14 base=0x0000000000098000 free=4 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=15 base=0x000000000009c000 free=2 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=16 base=0x000000000009e000 free=1 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=17 base=0x0000000000100000 free=256 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=18 base=0x0000000000200000 free=512 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=19 base=0x0000000000400000 free=1024 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=20 base=0x0000000000800000 free=2048 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=21 base=0x0000000001000000 free=4096 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=22 base=0x0000000002000000 free=8192 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=23 base=0x0000000004000000 free=16384 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=24 base=0x0000000008000000 free=16384 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=25 base=0x000000000c000000 free=8192 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=26 base=0x000000000e000000 free=4096 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=27 base=0x000000000f000000 free=2048 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=28 base=0x000000000f800000 free=1024 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=29 base=0x000000000fc00000 free=128 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=30 base=0x000000000fc80000 free=64 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=31 base=0x000000000fcc0000 free=8 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=32 base=0x000000000fcc8000 free=4 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=33 base=0x000000000fccc000 free=4 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=34 base=0x000000000feb4000 free=4 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=35 base=0x000000000feb8000 free=8 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=36 base=0x000000000fec0000 free=64 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=37 base=0x000000000ff00000 free=64 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=38 base=0x000000000ff40000 free=4 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=39 base=0x000000000ff44000 free=2 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=40 base=0x000000000ff46000 free=1 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=41 base=0x000000000ff47000 free=1 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=42 base=0x000000000ff48000 free=8 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=43 base=0x000000000ff50000 free=16 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=44 base=0x000000000ff60000 free=4 allocated=0 class=1
[BUDDY-COMMITTED-ZONE] index=45 base=0x000000000ff64000 free=4 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=46 base=0x000000000ff68000 free=8 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=47 base=0x000000000ff70000 free=2 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=48 base=0x000000000ff72000 free=1 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=49 base=0x000000000ff79000 free=1 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=50 base=0x000000000ff7e000 free=2 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=51 base=0x000000000ff80000 free=64 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=52 base=0x000000000ffc0000 free=16 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=53 base=0x000000000ffd0000 free=8 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=54 base=0x000000000ffd8000 free=4 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=55 base=0x000000000ffdc000 free=2 allocated=0 class=2
[BUDDY-COMMITTED-ZONE] index=56 base=0x000000000ffde000 free=1 allocated=0 class=2
[STACK-CHECKPOINT] phase=post_buddy_runtime start=0xffffffff801d0000 end=0xffffffff801e4000 stack_bytes=81920 current_rsp=0xffffffff801e1bf8 current_depth_bytes=9224 high_water_bytes=23736 headroom_bytes=57928 canary_bytes=256
[RT-BASE] root=0x0000000000012000 gate_retained=9 arena_frames=64 table_frames=5 buddy_free_before=64902 buddy_alloc_before=9 workers=4 users=1 entities=5 quantum=4 tick_cap=1024 init_pid=1 init_frames=10 apic_window=0xfffffe0000000000 stack_window=0xfffffe0200000000 if=0
[RT-APIC] window=0xfffffe0000000000 apic_phys=0x00000000fee00000 aliases=1 pat_uc_index=3 exact_uc=1 calibration_lower=996668664 calibration_upper=1000358210 initial_count=996795 pred_min_pm=3566 pred_max_pm=3580 svr=511 tpr=0 lvtt=65536 unmasked_lvt=0 published=1 retained=1 if=0
[RT-INIT-BASE] pid=1 root=0x000000000ff46000 production_root=0x0000000000012000 frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0
[RT-LOAD] id=1 kind=kernel_worker stack=0xfffffe0200001000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=2 kind=kernel_worker stack=0xfffffe0200006000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=3 kind=kernel_worker stack=0xfffffe020000b000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=4 kind=kernel_worker stack=0xfffffe0200010000 guard=1 frames=4 heap_blocks=16
[RT-LOAD] id=5 kind=user_process pid=1 root=0x000000000ff46000 user_leaves=6 guard=1 frames=10 kernel_half_equal=1
[RT-LIVE] lvtt=131136 vector=64 spurious_vector=255 syscall_vector=128 quantum=4 workers=4 users=1 entities=5 tick_cap=1024 masked_lvt=0 svr_writes=0 gates_permanent=1 retained=1
[RT-SPAWN] pid=2 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=2 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=2 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=3 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=3 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=3 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=4 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=4 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=4 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=5 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=5 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=5 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=6 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=6 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=6 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=7 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=7 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=7 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=8 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=8 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=8 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=9 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-EXIT] pid=9 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=9 parent=1 status=7 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=10 parent=1 image=2 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-CHILD-KILL] pid=10 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-REAP] pid=10 parent=1 status=270 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=11 parent=1 image=1 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-SPAWN] pid=12 parent=1 image=1 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SPAWN] pid=13 parent=1 image=1 slot=3 root=0x000000000fcc9000 frames=10 buddy_free_before=64787 buddy_free_after=64777
[RT-CHILD-EXIT] pid=11 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=14 parent=1 image=1 slot=4 root=0x000000000feb7000 frames=10 buddy_free_before=64777 buddy_free_after=64767
[RT-CHILD-EXIT] pid=12 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=15 parent=1 image=1 slot=5 root=0x000000000ff65000 frames=10 buddy_free_before=64767 buddy_free_after=64757
[RT-CHILD-EXIT] pid=13 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=16 parent=1 image=1 slot=6 root=0x000000000001b000 frames=10 buddy_free_before=64757 buddy_free_after=64747
[RT-CHILD-EXIT] pid=14 parent=1 code=7 status=7 zombie=1
[RT-SPAWN] pid=17 parent=1 image=1 slot=7 root=0x000000000002d000 frames=10 buddy_free_before=64747 buddy_free_after=64737
[RT-CHILD-EXIT] pid=15 parent=1 code=7 status=7 zombie=1
[RT-CHILD-EXIT] pid=16 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=11 parent=1 status=7 slot=1 frames=10 buddy_free_before=64737 buddy_free_after=64747
[RT-CHILD-EXIT] pid=17 parent=1 code=7 status=7 zombie=1
[RT-REAP] pid=12 parent=1 status=7 slot=2 frames=10 buddy_free_before=64747 buddy_free_after=64757
[RT-REAP] pid=13 parent=1 status=7 slot=3 frames=10 buddy_free_before=64757 buddy_free_after=64767
[RT-REAP] pid=14 parent=1 status=7 slot=4 frames=10 buddy_free_before=64767 buddy_free_after=64777
[RT-REAP] pid=15 parent=1 status=7 slot=5 frames=10 buddy_free_before=64777 buddy_free_after=64787
[RT-REAP] pid=16 parent=1 status=7 slot=6 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-REAP] pid=17 parent=1 status=7 slot=7 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-SPAWN] pid=18 parent=1 image=3 slot=1 root=0x000000000007b000 frames=10 buddy_free_before=64807 buddy_free_after=64797
[RT-IPC-SEND] pid=1 chan=0 len=11 checksum=0x4dcbdaaefdc849ad via=write
[RT-INIT-WRITE] pid=1 len=11 checksum=0x4dcbdaaefdc849ad
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0xf530ce69ac9d3075 via=send
[RT-IPC-RECV] pid=18 chan=0 len=11 checksum=0x4dcbdaaefdc849ad sender=1
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0x2fde52df5ac95d9a via=send
ZYROS-INIT
[RT-CONSOLE-OUT] pid=18 len=11 checksum=0x4dcbdaaefdc849ad
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0x6a8bd75508f58abf via=send
[RT-IPC-SEND] pid=1 chan=2 len=8 checksum=0xa5395bcab721b7e4 via=send
[RT-SPAWN] pid=19 parent=1 image=5 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xf530ce69ac9d3075 sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x2fde52df5ac95d9a sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0x6a8bd75508f58abf sender=1
[RT-IPC-RECV] pid=19 chan=2 len=8 checksum=0xa5395bcab721b7e4 sender=1
[RT-IPC-SEND] pid=19 chan=1 len=8 checksum=0x3188ad6cfa86bab9 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x3188ad6cfa86bab9 sender=19
[RT-SPAWN] pid=20 parent=1 image=4 slot=3 root=0x000000000fcc9000 frames=10 buddy_free_before=64787 buddy_free_after=64777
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
[RT-REAP] pid=20 parent=1 status=21 slot=3 frames=10 buddy_free_before=64777 buddy_free_after=64787
[RT-REAP] pid=19 parent=1 status=22 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
t[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
a[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
t[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63f54c86021707 via=input
u[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63f54c86021707 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=3 checksum=0x1e2c321892f2cd87 via=input
x[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63f54c86021707
[RT-IPC-RECV] pid=18 chan=0 len=3 checksum=0x1e2c321892f2cd87 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
 [RT-CONSOLE-OUT] pid=18 len=3 checksum=0x1e2c321892f2cd87
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=1 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=9 serial_bytes=0
[RT-IPC-SEND] pid=0 chan=1 len=6 checksum=0xc4d5696d6cc12c2f via=input
[RT-IPC-RECV] pid=1 chan=1 len=6 checksum=0xc4d5696d6cc12c2f sender=0
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-ELF-REJECT] image=7 class=wx errno=22 frames=0
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-SPAWN] pid=21 parent=1 image=6 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-ELF-LOAD] pid=21 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa frames=10

[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=21 chan=0 len=7 checksum=0xd65f8e4034850d0b via=write
[RT-IPC-RECV] pid=18 chan=0 len=7 checksum=0xd65f8e4034850d0b sender=21
elf-ok
[RT-CONSOLE-OUT] pid=18 len=7 checksum=0xd65f8e4034850d0b
[RT-CHILD-EXIT] pid=21 parent=1 code=42 status=42 zombie=1
[RT-REAP] pid=21 parent=1 status=42 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SPAWN] pid=22 parent=1 image=2 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=22 start=1 restart=0 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=385
[RT-CHILD-KILL] pid=22 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=22 status=270 class=failure action=restart restarts=0 ready_tick=390
[RT-REAP] pid=22 parent=1 status=270 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SPAWN] pid=23 parent=1 image=2 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=23 start=2 restart=1 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=391
[RT-CHILD-KILL] pid=23 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=23 status=270 class=failure action=restart restarts=1 ready_tick=396
[RT-REAP] pid=23 parent=1 status=270 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SPAWN] pid=24 parent=1 image=2 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SVC-START] svc=1 name=faultsvc image=2 pid=24 start=3 restart=2 policy=on-failure max_restarts=2 backoff_ticks=4 health=exit-watch tick=397
[RT-CHILD-KILL] pid=24 parent=1 vector=14 error=5 cr2=0xffffffff80000000 status=270 resumed=0 zombie=1
[RT-SVC-EXIT] svc=1 name=faultsvc pid=24 status=270 class=failure action=failed restarts=2 ready_tick=398
[RT-SVC-FAILED] svc=1 name=faultsvc starts=3 restarts=2 class=budget-exhausted node=up
[RT-REAP] pid=24 parent=1 status=270 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SVC-REJECT] svc=1 name=faultsvc class=budget-exhausted errno=11 frames=0
[RT-SPAWN] pid=25 parent=1 image=8 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SVC-START] svc=2 name=oksvc image=8 pid=25 start=1 restart=0 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=400
[RT-IPC-SEND] pid=25 chan=1 len=8 checksum=0x9bc06cef2d956c32 via=send
[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=25 count=1
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x9bc06cef2d956c32 sender=25
[RT-CHILD-EXIT] pid=25 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=2 name=oksvc pid=25 status=0 class=success action=restart restarts=0 ready_tick=404
[RT-REAP] pid=25 parent=1 status=0 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SPAWN] pid=26 parent=1 image=8 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SVC-START] svc=2 name=oksvc image=8 pid=26 start=2 restart=1 policy=always max_restarts=1 backoff_ticks=2 health=heartbeat tick=405
[RT-IPC-SEND] pid=26 chan=1 len=8 checksum=0xd66df164dbc19957 via=send
[RT-SVC-HEARTBEAT] svc=2 name=oksvc pid=26 count=2
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0xd66df164dbc19957 sender=26
[RT-CHILD-EXIT] pid=26 parent=1 code=0 status=0 zombie=1
[RT-SVC-EXIT] svc=2 name=oksvc pid=26 status=0 class=success action=stopped restarts=1 ready_tick=407
[RT-REAP] pid=26 parent=1 status=0 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SPAWN] pid=27 parent=1 image=1 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-SVC-START] svc=3 name=oncesvc image=1 pid=27 start=1 restart=0 policy=never max_restarts=0 backoff_ticks=0 health=exit-watch tick=408
[RT-CHILD-EXIT] pid=27 parent=1 code=7 status=7 zombie=1
[RT-SVC-EXIT] svc=3 name=oncesvc pid=27 status=7 class=failure action=stopped restarts=0 ready_tick=409
[RT-REAP] pid=27 parent=1 status=7 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-SVC-REJECT] svc=3 name=oncesvc class=policy-never errno=1 frames=0
[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270
[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0
[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63df4c8601f1a5 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63df4c8601f1a5 sender=0
b[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63df4c8601f1a5
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63da4c8601e926 via=input
o[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63da4c8601e926 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
g[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63da4c8601e926
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
u[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=2 len=5 checksum=0x9d5252b2c42bc01b source=injected injected_bytes=15 serial_bytes=0
[RT-OP-CMD] seq=1 cmd=unknown len=5 checksum=0x9d5252b2c42bc01b result=einval
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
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
h[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d84c8601e5c0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
e[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d84c8601e5c0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
l[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=3 len=4 checksum=0x0a9918cc5fa26aba source=injected injected_bytes=20 serial_bytes=0
[RT-OP-CMD] seq=2 cmd=help len=4 checksum=0x0a9918cc5fa26aba result=1
p[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-SEND] pid=1 chan=0 len=49 checksum=0xda20d3375cc3b236 via=write
[RT-INIT-WRITE] pid=1 len=49 checksum=0xda20d3375cc3b236
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0

[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-RECV] pid=18 chan=0 len=49 checksum=0xda20d3375cc3b236 sender=1
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
commands: help status spawn kill reboot shutdown
[RT-CONSOLE-OUT] pid=18 len=49 checksum=0xda20d3375cc3b236
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
t[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
a[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
t[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
u[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=4 len=6 checksum=0xc4d5696d6cc12c2f source=injected injected_bytes=27 serial_bytes=0
[RT-OP-CMD] seq=3 cmd=status len=6 checksum=0xc4d5696d6cc12c2f result=2
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-SVC-STATUS] svc=1 name=faultsvc state=failed starts=3 restarts=2 heartbeats=0 last_status=270
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-SVC-STATUS] svc=2 name=oksvc state=stopped starts=2 restarts=1 heartbeats=2 last_status=0

[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-SVC-STATUS] svc=3 name=oncesvc state=stopped starts=1 restarts=0 heartbeats=0 last_status=7
[RT-IPC-SEND] pid=1 chan=0 len=54 checksum=0x751fa6199961f4bc via=write
[RT-INIT-WRITE] pid=1 len=54 checksum=0x751fa6199961f4bc
[RT-IPC-RECV] pid=18 chan=0 len=54 checksum=0x751fa6199961f4bc sender=1
status: faultsvc=failed oksvc=stopped oncesvc=stopped
[RT-CONSOLE-OUT] pid=18 len=54 checksum=0x751fa6199961f4bc
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ed4c8602096f via=input
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ed4c8602096f sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63dc4c8601ec8c via=input
p[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ed4c8602096f
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63dc4c8601ec8c sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
a[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63dc4c8601ec8c
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
w[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=5 len=5 checksum=0x4328f78ab20e1f98 source=injected injected_bytes=33 serial_bytes=0
[RT-OP-CMD] seq=4 cmd=spawn len=5 checksum=0x4328f78ab20e1f98 result=3
n[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-SPAWN] pid=28 parent=1 image=6 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-ELF-LOAD] pid=28 image=6 entry=0x00000000004000b0 segments=2 filesz=338 memsz=387 checksum=0x0b54c0427f9e91aa frames=10
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0

[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=28 chan=0 len=7 checksum=0xd65f8e4034850d0b via=write
[RT-IPC-RECV] pid=18 chan=0 len=7 checksum=0xd65f8e4034850d0b sender=28
[RT-CHILD-EXIT] pid=28 parent=1 code=42 status=42 zombie=1
[RT-REAP] pid=28 parent=1 status=42 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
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
k[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e64c8601fd8a
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e44c8601fa24 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
i[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e44c8601fa24
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e14c8601f50b via=input
l[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e14c8601f50b sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=6 len=4 checksum=0xef9582d72160f199 source=injected injected_bytes=38 serial_bytes=0
[RT-OP-CMD] seq=5 cmd=kill len=4 checksum=0xef9582d72160f199 result=4
l[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e14c8601f50b
[RT-SPAWN] pid=29 parent=1 image=9 slot=2 root=0x000000000ffdd000 frames=10 buddy_free_before=64797 buddy_free_after=64787
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0

[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=29 chan=1 len=8 checksum=0x8a85404f1692efb6 via=send
[RT-IPC-RECV] pid=1 chan=1 len=8 checksum=0x8a85404f1692efb6 sender=29
[RT-KILL] pid=29 parent=1 signal=9 status=265 mode=immediate zombie=1
[RT-REAP] pid=29 parent=1 status=265 slot=2 frames=10 buddy_free_before=64787 buddy_free_after=64797
[RT-IPC-SEND] pid=1 chan=0 len=17 checksum=0x3fb2ec6013bac30f via=write
[RT-INIT-WRITE] pid=1 len=17 checksum=0x3fb2ec6013bac30f
[RT-IPC-RECV] pid=18 chan=0 len=17 checksum=0x3fb2ec6013bac30f sender=1
kill: status=265
[RT-CONSOLE-OUT] pid=18 len=17 checksum=0x3fb2ec6013bac30f
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ee4c86020b22 via=input
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ee4c86020b22 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e54c8601fbd7 via=input
s[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ee4c86020b22
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e54c8601fbd7 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e84c860200f0 via=input
h[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e54c8601fbd7
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e84c860200f0 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e94c860202a3 via=input
u[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e84c860200f0
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e94c860202a3 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63d94c8601e773 via=input
t[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e94c860202a3
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63d94c8601e773 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e24c8601f6be via=input
d[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63d94c8601e773
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e24c8601f6be sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63ea4c86020456 via=input
o[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e24c8601f6be
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63ea4c86020456 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=1 checksum=0xaf63e34c8601f871 via=input
w[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63ea4c86020456
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf63e34c8601f871 sender=0
[RT-IPC-SEND] pid=0 chan=0 len=2 checksum=0x083cb407b4f40f36 via=input
[RT-CONSOLE-LINE] seq=7 len=8 checksum=0xf87c7eeffc6c020b source=injected injected_bytes=47 serial_bytes=0
[RT-OP-CMD] seq=6 cmd=shutdown len=8 checksum=0xf87c7eeffc6c020b result=6
n[RT-CONSOLE-OUT] pid=18 len=1 checksum=0xaf63e34c8601f871
[RT-POWER] request=shutdown mechanism=debug-exit port=0x501 deferred=finalize
[RT-POWER-STOP] step=1 svc=3 name=oncesvc state=stopped class=already-terminal
[RT-POWER-STOP] step=2 svc=2 name=oksvc state=stopped class=already-terminal
[RT-POWER-STOP] step=3 svc=1 name=faultsvc state=failed class=already-terminal
[RT-POWER-STOP] step=4 svc=0 name=console pid=18 state=running class=stop-next
[RT-IPC-RECV] pid=18 chan=0 len=2 checksum=0x083cb407b4f40f36 sender=0
[RT-IPC-SEND] pid=1 chan=0 len=17 checksum=0xbbe82e431318e959 via=write
[RT-INIT-WRITE] pid=1 len=17 checksum=0xbbe82e431318e959

[RT-CONSOLE-OUT] pid=18 len=2 checksum=0x083cb407b4f40f36
[RT-IPC-SEND] pid=1 chan=0 len=1 checksum=0xaf64724c8602eb6e via=send
[RT-IPC-RECV] pid=18 chan=0 len=17 checksum=0xbbe82e431318e959 sender=1
ZYROS-CONSOLE-OK
[RT-CONSOLE-OUT] pid=18 len=17 checksum=0xbbe82e431318e959
[RT-IPC-RECV] pid=18 chan=0 len=1 checksum=0xaf64724c8602eb6e sender=1
[RT-CHILD-EXIT] pid=18 parent=1 code=0 status=0 zombie=1
[RT-REAP] pid=18 parent=1 status=0 slot=1 frames=10 buddy_free_before=64797 buddy_free_after=64807
[RT-INIT-EXIT] pid=1 code=0 dispatches=137 syscalls=432 yields=1 terminal=clean
[RT-WAKE] seq=1 id=1 source=wake-sequence
[RT-WAKE] seq=2 id=2 source=wake-sequence
[RT-WAKE] seq=3 id=1 source=wake-sequence
[RT-WAKE] seq=4 id=3 source=wake-sequence
[RT-WAKE] seq=5 id=2 source=wake-sequence
[RT-WAKE] seq=6 id=4 source=wake-sequence
[RT-WAKE] seq=7 id=3 source=wake-sequence
[RT-WAKE] seq=8 id=4 source=wake-sequence
[RT-RESULT] terminal=clean ticks=469 eois=469 isr_evidence=469 spurious=0 kernel_worker_ticks=120 user_quantum_ticks=277 user_preempt_ticks=30 idle_ticks=42 dispatcher_ticks=0 irq_ticks=0 preemptions=59 deferred_preemptions=0 preempt_min=7 preempt_max=30 worker_preempt_min=7 dispatches=539 switches=1078 yields=33 sleeps=12 wakes=12 wake_sequence=12132434 sleep_requested=122 sleep_observed=122 sleep_min_slack=0 sleep_max_slack=0 idle_entries=42 idle_dispatches=4 exits=33 resumes=319 first_runs=33 queue_max_len=5 trans_kk=52 trans_ki=43 trans_kc=2 trans_ik=21 trans_ii=52 trans_ic=59 trans_ck=0 trans_ci=42 trans_cc=268 cr3_user_user_loads=161 cr3_loads=328 idle_cr3_loads=4 cr3_setup_loads=20 cr3_total_loads=352 work_total=24000000 lock_acquisitions=128 lock_releases=128 lock_max_depth=1 heap_allocs=64 heap_frees=64 heap_live=0 worker_heap_allocs=64 worker_heap_frees=64 buddy_free_before=64902 buddy_free_after=64807 buddy_delta=95 arena_frames=64 stack_frames=16 table_frames=5 init_frames=10 guard_pages=5 max_watermark=1160 min_headroom=15224 closure_latched=0 masked_lvt=0 svr_writes=0 init_pid=1 init_exit_code=0 init_faults=0 init_preemptions=30 init_dispatches=137 init_syscalls=107 init_yields=1 init_sleeps=4 init_wakes=4 init_sleep_observed=42 init_sleep_slack_max=0 init_write_ok=7 init_write_efault=1 init_write_einval=0 init_enosys=1 init_getpid=1 init_spin=24000000 init_error_mask=3 spawn_ok=28 spawn_enoent=1 spawn_eagain=2 wait_ok=28 wait_echild=1 wait_blocks=19 reaps=28 child_exits=23 child_kills=5 child_preemptions=0 buddy_child_frames=10 ipc_blocks=65 ipc_send_ok=81 ipc_recv_ok=138 ipc_kernel_sends=48 ipc_send_eagain=1 ipc_send_epipe=1 ipc_send_eperm=1 ipc_send_efault=1 ipc_send_einval=2 ipc_recv_efault=1 ipc_recv_einval=1 init_write_epipe=1 console_out_msgs=56 console_out_bytes=249 console_line_len=8 console_lines=7 console_injected_bytes=47 console_serial_bytes=0 console_polls=582 op_cmds=6 op_unknown=1 op_kills=1 kill_esrch=1 kill_eperm=1 power_shutdown=1 power_reboot=0 elf_loads=2 elf_rejects=1 svc_starts=6 svc_restarts=3 svc_failed=1 svc_stopped=2 svc_heartbeats=2 svc_rejects=2 svc_status_queries=6 init_root=0x000000000ff46000 retained=1 if=0
[STACK-CHECKPOINT] phase=post_allocator_pre_transition start=0xffffffff801d0000 end=0xffffffff801e4000 stack_bytes=81920 current_rsp=0xffffffff801e1e98 current_depth_bytes=8552 high_water_bytes=26320 headroom_bytes=55344 canary_bytes=256
[STACK] phase=final_runtime_ready stack_bytes=81920 high_water_bytes=26320 headroom_bytes=55344 canary_bytes=256
[ OK ] ZyrOS is alive. CPU halted safely.
"""

SKIP_LOG = "[RT-SKIP] class=buddy-capacity retained=1\n[ OK ] alive\n"


class RuntimeGateCheckerTests(unittest.TestCase):
    def test_good_log_passes(self):
        evidence = check_runtime(GOOD)
        self.assertEqual(evidence["ticks"], 469)
        self.assertEqual(evidence["buddy_delta"], 95)
        self.assertEqual(evidence["dispatches"], 539)
        self.assertEqual(evidence["init_preemptions"], 30)
        self.assertEqual(evidence["root"], "0x0000000000012000")

    def test_identity_mutations_rejected(self):
        mutations = [
            ("ticks=469 eois=469", "ticks=469 eois=468"),
            ("isr_evidence=469", "isr_evidence=470"),
            ("spurious=0", "spurious=1"),
            ("dispatcher_ticks=0", "dispatcher_ticks=1"),
            ("irq_ticks=0", "irq_ticks=1"),
            ("kernel_worker_ticks=120", "kernel_worker_ticks=121"),
            ("user_preempt_ticks=30", "user_preempt_ticks=29"),
            ("idle_ticks=42", "idle_ticks=0"),
            ("preempt_min=7", "preempt_min=3"),
            ("worker_preempt_min=7", "worker_preempt_min=3"),
            ("ticks=469", "ticks=1024"),
            ("dispatches=539", "dispatches=540"),
            ("switches=1078", "switches=1077"),
            ("yields=33", "yields=32"),
            ("exits=33", "exits=32"),
            ("wakes=12", "wakes=11"),
            ("resumes=319", "resumes=318"),
            ("queue_max_len=5", "queue_max_len=4"),
            ("trans_ki=43", "trans_ki=42"),
            ("cr3_loads=328", "cr3_loads=327"),
            ("cr3_total_loads=352", "cr3_total_loads=351"),
            ("cr3_setup_loads=20", "cr3_setup_loads=30"),
            ("buddy_delta=95", "buddy_delta=94"),
            ("buddy_free_after=64807", "buddy_free_after=64808"),
            ("heap_live=0", "heap_live=1"),
            ("heap_allocs=64", "heap_allocs=72"),
            ("lock_releases=128", "lock_releases=127"),
            ("terminal=clean", "terminal=fail"),
            ("root=0x0000000000012000", "root=0x0000000000013000"),
            ("aliases=1", "aliases=2"),
            ("tpr=0", "tpr=64"),
            ("wake_sequence=12132434", "wake_sequence=12132443"),
            ("seq=8 id=4", "seq=8 id=3"),
            ("guard_pages=5", "guard_pages=4"),
            ("closure_latched=0", "closure_latched=2"),
            ("init_preemptions=30", "init_preemptions=3"),
            ("init_sleep_observed=42", "init_sleep_observed=41"),
            ("spawn_ok=28", "spawn_ok=27"),
            ("spawn_eagain=2", "spawn_eagain=1"),
            ("wait_blocks=19", "wait_blocks=18"),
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
            ("ipc_send_ok=81", "ipc_send_ok=80"),
            ("ipc_recv_ok=138", "ipc_recv_ok=137"),
            ("ipc_blocks=65", "ipc_blocks=64"),
            ("console_out_msgs=56", "console_out_msgs=55"),
            ("console_line_len=8", "console_line_len=7"),
            ("console_injected_bytes=47", "console_injected_bytes=46"),
            ("source=injected", "source=serial"),
            ("[RT-IPC-SEND] pid=20 chan=2", "[RT-IPC-SEND] pid=19 chan=2"),
            ("[RT-CONSOLE-OUT] pid=18", "[RT-CONSOLE-OUT] pid=1"),
            ("ZYROS-CONSOLE-OK", "ZYROS-CONSOLE-NO"),
            ("elf_loads=2", "elf_loads=1"),
            ("elf_rejects=1", "elf_rejects=0"),
            ("[RT-ELF-REJECT] image=7 class=wx",
             "[RT-ELF-REJECT] image=7 class=magic"),
            ("[RT-ELF-LOAD] pid=21 image=6",
             "[RT-ELF-LOAD] pid=21 image=7"),
            ("[RT-ELF-LOAD] pid=28 image=6",
             "[RT-ELF-LOAD] pid=28 image=7"),
            ("svc_starts=6", "svc_starts=5"),
            ("svc_restarts=3", "svc_restarts=2"),
            ("svc_failed=1", "svc_failed=0"),
            ("svc_heartbeats=2", "svc_heartbeats=1"),
            ("svc_rejects=2", "svc_rejects=1"),
            ("svc_status_queries=6", "svc_status_queries=5"),
            ("[RT-SVC-START] svc=1 name=faultsvc image=2 pid=23",
             "[RT-SVC-START] svc=1 name=faultsvc image=2 pid=29"),
            ("action=failed restarts=2", "action=restart restarts=2"),
            ("class=budget-exhausted node=up", "class=budget-exhausted node=down"),
            ("[RT-SVC-REJECT] svc=3 name=oncesvc class=policy-never",
             "[RT-SVC-REJECT] svc=3 name=oncesvc class=backoff"),
            ("state=failed starts=3", "state=stopped starts=3"),
            ("terminal=clean", "terminal=watchdog"),
            ("op_cmds=6", "op_cmds=5"),
            ("op_unknown=1", "op_unknown=0"),
            ("op_kills=1", "op_kills=0"),
            ("power_shutdown=1", "power_shutdown=0"),
            ("power_reboot=0", "power_reboot=1"),
            ("console_lines=7", "console_lines=6"),
            ("[RT-OP-CMD] seq=6 cmd=shutdown", "[RT-OP-CMD] seq=6 cmd=reboot"),
            ("[RT-KILL] pid=29 parent=1 signal=9 status=265",
             "[RT-KILL] pid=29 parent=1 signal=9 status=270"),
            ("mechanism=debug-exit", "mechanism=acpi-s5"),
            ("[RT-POWER-STOP] step=1 svc=3", "[RT-POWER-STOP] step=1 svc=1"),
            ("unknown command", "unknown commanx"),
            ("kill: status=265", "kill: status=270"),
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
        # The cfg text itself must name exactly the excluded set.
        orchestrator = (ROOT / "src/boot/orchestrator/mod.rs").read_text()
        for name in excluded:
            self.assertIn(f'feature = "{name}"', orchestrator)


if __name__ == "__main__":
    unittest.main()
