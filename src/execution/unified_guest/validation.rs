// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-01a isolated unified-scheduler experiment (`run_unified`, `qemu-unified-sched-test` only) (ARCH-01 split of `unified_guest/mod.rs`; behavior unchanged).
#[allow(unused_imports)]
use super::*;

/// Run the NV-01a experiment. Returns only on success, with
/// the original root, descriptors, gate, candidate additions,
/// frames, heap and Buddy accounting restored exactly.
#[cfg(feature = "qemu-unified-sched-test")]
#[inline(never)]
pub(in crate::execution) fn run_unified<S: MemoryRegionSource>(
    inputs: UserProcessInputs<'_, '_, '_, '_, '_, S>,
    buffer_physical_base: u64,
    arm_timer: &mut dyn FnMut() -> bool,
    close_timer: &mut dyn FnMut() -> bool,
) -> um::UnifiedSnapshot {
    let UserProcessInputs {
        frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table,
        page_table_inspector,
        hhdm_offset,
    } = inputs;

    // --- Baseline audit (old root, IF=0) -----------------------
    if activation::interrupts_enabled() {
        fail("audit", 0);
    }
    if cpu_paging_state.paging_levels() != 4 {
        fail("audit", u64::from(cpu_paging_state.paging_levels()));
    }
    let mut blocker_mask: u32 = 0;
    for blocker in arch::x86_64::activation_readiness::ActivationBlocker::ALL {
        if readiness.probe_report().has_blocker(blocker) {
            blocker_mask |= 1u32 << (blocker as u32);
        }
    }
    let user_leaves_before = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("audit", 1),
    };
    if blocker_mask != EXPECTED_BLOCKER_MASK
        || user_leaves_before != 0
        || !readiness.is_expected_probe()
    {
        fail("blocker-mask", u64::from(blocker_mask));
    }
    let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
    let candidate_cr3 = readiness.probe_report().candidate_cr3_value();
    let candidate_root = critical_page_table.root_physical_address();
    let capacity = critical_page_table.table_frame_capacity() as u64;
    let used_before = critical_page_table.used_table_frames() as u64;
    let mappings_before = critical_page_table.mapping_count() as u64;
    let guards_before = critical_page_table.guard_count() as u64;
    if candidate_cr3 == 0
        || (candidate_cr3 & !0xfff) != candidate_root
        || candidate_root == cpu_paging_state.active_root_physical_address()
    {
        fail("audit", candidate_cr3);
    }
    let pmm_baseline = frame_allocator.accounting_snapshot();
    if !pmm_baseline.is_consistent()
        || capacity != 512
        || pmm_baseline.allocated_frames() < capacity
    {
        fail("audit", pmm_baseline.allocated_frames());
    }
    if handoff_claim_words
        .iter()
        .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("audit", 2);
    }
    if !descriptor_tables::active_contract_valid() || !exceptions::user_exit_gate_vacant() {
        fail("descriptor", 0);
    }
    for va in [
        CODE_VA,
        DATA_VA,
        GUARD_VA,
        STACK_BASE,
        STACK_TOP - PAGE_BYTES,
        STACK_TOP,
        EXTRA_VA,
        APIC_MMIO_WINDOW_BASE,
    ] {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(None) => {}
            _ => fail("window-mapped", va),
        }
    }
    // Stack window entirely unmapped in both roots.
    let window_pages = um::WORKERS * 5 + 1;
    for page in 0..window_pages {
        let va = STACK_WINDOW_BASE + page * PAGE_BYTES;
        match page_table_inspector.translate(VirtualAddress::new(va)) {
            Ok(None) => {}
            _ => fail("candidate-audit", va),
        }
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(None) => {}
            _ => fail("candidate-audit", va),
        }
    }
    let (smep_advertised, smap_advertised) = activation::smep_smap_advertised();

    serial::write_str("[USCHED-BASE] blocker_mask=");
    serial::write_dec_u64(u64::from(blocker_mask));
    serial::write_str(" blockers=21 levels=4 workers=2 users=2 quantum=4 tick_cap=1024");
    for (key, value) in [
        (" candidate_capacity=", capacity),
        (" candidate_used=", used_before),
        (" mappings=", mappings_before),
        (" guards=", guards_before),
        (" user_leaves=", 0),
        (" pmm_allocated=", pmm_baseline.allocated_frames()),
        (" smep_advertised=", u64::from(smep_advertised)),
        (" smap_advertised=", u64::from(smap_advertised)),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" production_no_go=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_UNIFIED_SCHED_BASE\r\n");

    // --- Buddy zone from the schedpol buffer -------------------
    let zone_base = buffer_physical_base
        .checked_add(ZONE_BYTES - 1)
        .map(|value| value & !(ZONE_BYTES - 1))
        .unwrap_or(0);
    if zone_base == 0
        || zone_base < buffer_physical_base
        || zone_base - buffer_physical_base + ZONE_BYTES > BUFFER_BYTES
    {
        fail("arena-claim", buffer_physical_base);
    }
    let frame_size = match FrameSize::new(PAGE_BYTES) {
        Ok(size) => size,
        Err(_) => fail("arena-claim", 1),
    };
    let source = DedicatedRegion {
        region: MemoryRegion {
            base: zone_base,
            length: ZONE_BYTES,
            kind: MemoryRegionKind::Usable,
        },
    };
    // SAFETY: aligned subrange of the dedicated BSS buffer
    // verified by the probe adapter; KernelImage reservation
    // excludes it from the normal PMM, one-shot owner excludes
    // a second claim.
    let domain = match unsafe { PhysicalMemoryDomain::claim_exclusive(&DOMAIN_OWNER, source) } {
        Ok(domain) => domain,
        Err(_) => fail("arena-claim", 2),
    };
    let mut pmm_reuse = [0u64; 1];
    let pmm = match PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse) {
        Ok(pmm) => pmm,
        Err(_) => fail("arena-claim", 3),
    };
    // SAFETY: quiescent, dedicated pool only.
    let handoff = match unsafe { pmm.into_handoff_domain() } {
        Ok(handoff) => handoff,
        Err(_) => fail("arena-claim", 4),
    };
    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 1];
    let plan_count = match handoff.plan_zones(ZONE_ORDER, classes, &mut plans) {
        Ok(count) => count,
        Err(_) => fail("arena-claim", 5),
    };
    if plan_count != 1
        || plans[0].base_address() != zone_base
        || plans[0].frame_count() != ZONE_FRAMES
        || plans[0].order() != ZONE_ORDER
    {
        fail("arena-claim", 6);
    }
    let mut claim_words = [AtomicUsize::new(0)];
    let claims =
        match handoff.claim_zone_plans(ZONE_ORDER, classes, &plans[..plan_count], &mut claim_words)
        {
            Ok(claims) => claims,
            Err(_) => fail("arena-claim", 7),
        };
    let claim = match claims.claim(0) {
        Ok(claim) => claim,
        Err(_) => fail("arena-claim", 8),
    };
    let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; FREE_BLOCK_SLOTS];
    let mut allocation_bitmap = [0u64; 1];
    let zone = match claim.into_buddy_allocator(&mut free_blocks, &mut allocation_bitmap) {
        Ok(zone) => zone,
        Err(_) => fail("arena-claim", 9),
    };
    let mut zones = [zone];
    let mut manager = match ClaimedBuddyZoneManager::new(&mut zones) {
        Ok(manager) => manager,
        Err(_) => fail("arena-claim", 10),
    };
    let buddy_baseline = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 0),
    };
    if buddy_baseline.total_frames() != ZONE_FRAMES
        || buddy_baseline.free_frames() != ZONE_FRAMES
        || buddy_baseline.allocated_frames() != 0
        || !buddy_baseline.is_quiescent()
        || buddy_baseline.largest_free_order() != Some(ZONE_ORDER)
    {
        fail("audit", buddy_baseline.free_frames());
    }
    let buddy_free_before = buddy_baseline.free_frames();

    let arena_allocation = match manager.allocate(ARENA_ORDER, None) {
        Ok(Some(allocation)) => allocation,
        Ok(None) => fail("arena-claim", 11),
        Err(_) => fail("arena-claim", 12),
    };
    if arena_allocation.frame_count() != ARENA_FRAMES
        || arena_allocation.physical_start() % ARENA_BYTES as u64 != 0
    {
        fail("arena-claim", arena_allocation.physical_start());
    }
    let buffer_virtual = crate::schedpol::buffer_virtual_base();
    let zone_virtual = buffer_virtual + (zone_base - buffer_physical_base);
    let arena_virtual = zone_virtual + (arena_allocation.physical_start() - zone_base);
    // SAFETY: exclusively owned Buddy claim, kernel-alias
    // coverage verified; slice handed to the static heap for
    // exactly the engine lifetime.
    let arena: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, ARENA_BYTES) };
    arena.fill(0);
    ARENA_BASE.store(arena_virtual, Ordering::Relaxed);
    // SAFETY: see SyncCell note.
    unsafe { *HEAP.0.get() = Some(KernelHeap::new(arena)) };

    // Worker stacks: Buddy order-2 claims, painted via the
    // kernel alias, run on the guarded window VA.
    let mut stack_allocations: [Option<_>; 2] = [None, None];
    let mut stack_kernel_bases = [0u64; 2];
    for id in 1..=um::WORKERS {
        let allocation = match manager.allocate(STACK_ORDER, None) {
            Ok(Some(allocation)) => allocation,
            Ok(None) => fail("stack-claim", id),
            Err(_) => fail("stack-claim", id + 100),
        };
        if allocation.frame_count() != (1u64 << STACK_ORDER)
            || allocation.physical_start() % STACK_BYTES as u64 != 0
        {
            fail("stack-claim", allocation.physical_start());
        }
        let stack_kernel = zone_virtual + (allocation.physical_start() - zone_base);
        stack_kernel_bases[(id - 1) as usize] = stack_kernel;
        stack_words(stack_kernel).fill(STACK_FILL_PATTERN);
        let tcb = worker_tcb(id);
        let (saved_rsp, words) = initial_frame(
            stack_base(id),
            unified_trampoline_address(),
            tcb as u64,
            worker_entry as *const () as usize as u64,
            id,
        );
        for (byte_offset, word) in words {
            stack_words(stack_kernel)[byte_offset / 8] = word;
        }
        // SAFETY: static TCB, not running yet.
        unsafe {
            (*tcb).saved_rsp = saved_rsp;
            (*tcb).stack_base = stack_base(id);
            (*tcb).stack_top = stack_top(id);
            (*tcb).entry = worker_entry as *const () as usize as u64;
            (*tcb).arg = id;
            (*tcb).state = ThreadState::Ready.as_u32();
            if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                fail("canary", id);
            }
        }
        stack_allocations[(id - 1) as usize] = Some(allocation);
    }

    // --- Claim user frames, copy blob, seed data/stacks --------
    let mut user_frames: [[Option<PhysicalFrame<'_>>; 10]; 2] = [
        [None, None, None, None, None, None, None, None, None, None],
        [None, None, None, None, None, None, None, None, None, None],
    ];
    for slots in user_frames.iter_mut() {
        claim_frames(frame_allocator, slots);
        for (index, slot) in slots.iter().enumerate() {
            let physical = slot.as_ref().map(|f| f.start_address()).unwrap_or(0);
            if physical == 0 || physical % PAGE_BYTES != 0 {
                fail("frame-claim", index as u64);
            }
            // SAFETY: claimed frame via HHDM, exclusively owned.
            unsafe {
                core::ptr::write_bytes((hhdm_offset + physical) as *mut u8, 0, PAGE_BYTES as usize);
            }
        }
    }
    if frame_allocator.accounting_snapshot().allocated_frames()
        != pmm_baseline.allocated_frames() + FRAMES_CLAIMED
    {
        fail("frame-claim", FRAMES_CLAIMED);
    }
    let blob_start = zyros_unified_blob_start as *const () as u64;
    let blob_end = zyros_unified_blob_end as *const () as u64;
    if blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES {
        fail("blob", blob_end.wrapping_sub(blob_start));
    }
    let blob_len = (blob_end - blob_start) as usize;
    let strings: [&[u8]; 2] = [b"ZYROS-USCHED-A\n", b"ZYROS-USCHED-B\n"];
    let mut data_phys = [0u64; 2];
    for (index, slots) in user_frames.iter().enumerate() {
        let pid = index as u64 + 1;
        let code_physical = frame_phys(slots, 4);
        // SAFETY: blob is a kernel-text byte range; destination
        // is the claimed code frame via HHDM.
        unsafe {
            core::ptr::copy_nonoverlapping(
                blob_start as *const u8,
                (hhdm_offset + code_physical) as *mut u8,
                blob_len,
            );
            for offset in 0..blob_len {
                let byte = *((hhdm_offset + code_physical) as *const u8).add(offset);
                if byte != *(blob_start as *const u8).add(offset) {
                    fail("blob", offset as u64);
                }
            }
        }
        let data = frame_phys(slots, 5);
        data_phys[index] = data;
        hhdm_write_u64(hhdm_offset, data, 0, process_magic(pid));
        // SAFETY: claimed data frame via HHDM.
        unsafe {
            core::ptr::copy_nonoverlapping(
                strings[index].as_ptr(),
                (hhdm_offset + data + 64) as *mut u8,
                strings[index].len(),
            );
        }
        for page in 0..4usize {
            let physical = frame_phys(slots, 6 + page);
            // SAFETY: claimed stack frame via HHDM.
            unsafe {
                core::ptr::write_bytes(
                    (hhdm_offset + physical) as *mut u8,
                    STACK_FILL,
                    PAGE_BYTES as usize,
                );
            }
        }
        hhdm_write_u64(hhdm_offset, frame_phys(slots, 6), 0, CANARY);
    }

    // --- Extend candidate: APIC alias + guarded stack window ---
    let page_size = match PageSize::new(PAGE_BYTES) {
        Ok(size) => size,
        Err(_) => fail("extend", 0),
    };
    let permissions = match PagePermissions::new(true, true, false) {
        Ok(perms) => perms,
        Err(_) => fail("extend", 1),
    };
    let apic_active =
        match page_table_inspector.translate(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
            Ok(Some(t)) => t,
            _ => fail("apic-alias", 0),
        };
    let apic_phys = apic_active.physical_address().value();
    if apic_phys == 0
        || apic_phys % PAGE_BYTES != 0
        || !apic_active.permissions().is_writable()
        || apic_active.permissions().is_user_accessible()
        || apic_active.permissions().is_executable()
    {
        fail("apic-alias", apic_phys);
    }
    let mut aliases = [PageTableLeafRecord::EMPTY; 8];
    let alias_count =
        match page_table_inspector.collect_physical_aliases(apic_phys, PAGE_BYTES, &mut aliases) {
            Ok(count) if count >= 1 => count,
            _ => fail("apic-alias", 1),
        };
    // SAFETY: CPL0 CPUID snapshot; PAT not written in profile.
    let pat = match unsafe { PatSnapshot::capture(CpuInfo::detect().features()) } {
        Ok(pat) => pat,
        Err(_) => fail("apic-alias", 2),
    };
    // SAFETY: complete active-root alias inventory just collected.
    let audit = match unsafe { pat.audit_mmio_page_aliases(apic_phys, &aliases[..alias_count]) } {
        Ok(audit) => audit,
        Err(_) => fail("apic-alias", 3),
    };
    if audit.pat_index().value() != apic_active.pat_index() {
        fail("apic-alias", u64::from(audit.pat_index().value()));
    }
    let mapping = match PageMapping::new(
        VirtualAddress::new(APIC_MMIO_WINDOW_BASE),
        PhysicalAddress::new(apic_phys),
        page_size,
        permissions,
    ) {
        Ok(mapping) => mapping,
        Err(_) => fail("apic-alias", 5),
    };
    // SAFETY: published local-APIC MMIO page, exact-UC audit,
    // exclusively reserved VA; removed after switch-back.
    if unsafe { critical_page_table.map_mmio_4k(mapping, &pat, &audit) }.is_err() {
        fail("apic-alias", 6);
    }
    let apic_aliases = alias_count as u64 + 1;
    for id in 1..=um::WORKERS {
        if critical_page_table
            .reserve_guard_4k(VirtualAddress::new(guard_base(id)))
            .is_err()
        {
            fail("candidate-audit", id);
        }
        for page in 0..4u64 {
            let source_va = stack_kernel_bases[(id - 1) as usize] + page * PAGE_BYTES;
            let borrowed = match BorrowedPhysicalFrame::from_active_mapping(
                page_table_inspector,
                VirtualAddress::new(source_va),
            ) {
                Ok(borrowed) => borrowed,
                Err(_) => fail("candidate-audit", source_va),
            };
            let mapping = match PageMapping::new(
                VirtualAddress::new(stack_base(id) + page * PAGE_BYTES),
                borrowed.physical_start(),
                page_size,
                permissions,
            ) {
                Ok(mapping) => mapping,
                Err(_) => fail("candidate-audit", id + 100),
            };
            // SAFETY: exclusively owned Buddy stack claim in
            // the kernel-image reservation, ordinary RAM,
            // supervisor RW/NX; leaf removed after switch-back
            // before the claim is returned.
            if unsafe { critical_page_table.map_borrowed_4k(mapping, &borrowed) }.is_err() {
                fail("candidate-audit", id + 200);
            }
        }
    }
    if critical_page_table
        .reserve_guard_4k(VirtualAddress::new(trailing_guard_base()))
        .is_err()
    {
        fail("candidate-audit", 300);
    }
    let mappings_after = critical_page_table.mapping_count() as u64;
    let guards_after = critical_page_table.guard_count() as u64;
    let used_after = critical_page_table.used_table_frames() as u64;
    let user_leaves_after = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("extend", 3),
    };
    if mappings_after - mappings_before != MAPPING_ADDITIONS
        || guards_after - guards_before != GUARD_ADDITIONS
        || user_leaves_after != 0
    {
        fail("extend", mappings_after);
    }
    for id in 1..=um::WORKERS {
        for page in [0u64, 3] {
            let va = stack_base(id) + page * PAGE_BYTES;
            let source_va = stack_kernel_bases[(id - 1) as usize] + page * PAGE_BYTES;
            let expected = match page_table_inspector.translate(VirtualAddress::new(source_va)) {
                Ok(Some(t)) => t.physical_address().value(),
                _ => fail("candidate-audit", source_va),
            };
            match critical_page_table.translate(VirtualAddress::new(va)) {
                Ok(Some(t))
                    if t.physical_address().value() == expected
                        && t.is_writable()
                        && !t.is_executable()
                        && !t.is_user_accessible() => {}
                _ => fail("candidate-audit", va),
            }
        }
        match critical_page_table.translate(VirtualAddress::new(guard_base(id))) {
            Err(PageTableBuildError::GuardPageEncountered) => {}
            _ => fail("guard-mapped", guard_base(id)),
        }
    }
    match critical_page_table.translate(VirtualAddress::new(trailing_guard_base())) {
        Err(PageTableBuildError::GuardPageEncountered) => {}
        _ => fail("guard-mapped", trailing_guard_base()),
    }
    match critical_page_table.translate(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
        Ok(Some(t))
            if t.physical_address().value() == apic_phys
                && t.pat_index() == audit.pat_index().value()
                && t.is_writable()
                && !t.is_executable()
                && !t.is_user_accessible() => {}
        _ => fail("apic-alias", 8),
    }

    // --- Build and audit cloned user roots ----------------------
    let entry_stack_base = core::ptr::addr_of_mut!(ENTRY_STACK) as u64;
    let entry_stack_top = entry_stack_base + ENTRY_STACK_BYTES as u64;
    let (tss_base, _) = descriptor_tables::tss_range();
    // SAFETY: read-only descriptor observations at CPL0.
    let idtr = unsafe { activation::read_current_idtr() };
    let gdtr = unsafe { activation::read_current_gdtr() };
    let rsp = unsafe { activation::read_current_stack_pointer() };
    let kernel_samples = [
        idtr.base(),
        gdtr.base(),
        tss_base,
        entry_stack_base,
        entry_stack_top - PAGE_BYTES,
        blob_start,
        zone_virtual,
        arena_virtual,
        stack_base(1),
        stack_base(2),
        APIC_MMIO_WINDOW_BASE,
        rsp & !(PAGE_BYTES - 1),
    ];
    for va in kernel_samples {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(Some(t)) if !t.is_user_accessible() => {}
            _ => fail("kernel-audit", va),
        }
    }
    let mut user_roots = [0u64; 2];
    for (index, slots) in user_frames.iter().enumerate() {
        if !build_clone(hhdm_offset, candidate_root, slots, None) {
            fail("clone-audit", 0);
        }
        audit_clone(hhdm_offset, slots, None, &kernel_samples);
        user_roots[index] = frame_phys(slots, 0);
    }
    for id in 1..=um::WORKERS {
        serial::write_str("[USCHED-LOAD] id=");
        serial::write_dec_u64(id);
        serial::write_str(" kind=kernel_worker stack=");
        serial::write_hex_u64(stack_base(id));
        serial::write_str(" guard=1 frames=4 heap_blocks=8\r\n");
    }
    for (index, root) in user_roots.into_iter().enumerate() {
        serial::write_str("[USCHED-LOAD] id=");
        serial::write_dec_u64(index as u64 + 3);
        serial::write_str(" kind=user_process pid=");
        serial::write_dec_u64(index as u64 + 1);
        serial::write_str(" root=");
        serial::write_hex_u64(root);
        serial::write_str(" user_leaves=6 guard=1 frames=10 kernel_half_equal=1\r\n");
    }
    debugcon_write_str("[DEBUG] ZYROS_UNIFIED_SCHED_LOAD\r\n");

    // --- Descriptors, gate, entry stack, context ----------------
    // SAFETY: profile-only static, exclusively owned by this run.
    unsafe {
        core::ptr::write_bytes(entry_stack_base as *mut u8, ENTRY_FILL, ENTRY_STACK_BYTES);
        core::ptr::write_volatile(entry_stack_base as *mut u64, CANARY);
    }
    let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top) {
        Some(selectors) => selectors,
        None => fail("descriptor", 1),
    };
    if !exceptions::install_user_exit_gate() {
        fail("gate", 0);
    }
    if !descriptor_tables::active_contract_valid() {
        fail("descriptor", 2);
    }
    let mut table = um::UnifiedTable::new();
    for kind in [
        um::EntityKind::KernelWorker,
        um::EntityKind::KernelWorker,
        um::EntityKind::UserProcess,
        um::EntityKind::UserProcess,
    ] {
        if table.create(kind).is_err() {
            fail("capacity", table.created() as u64);
        }
    }
    if table.create(um::EntityKind::KernelWorker).is_ok() || !table.validate() {
        fail("capacity", 5);
    }
    // SAFETY: see SyncCell note.
    unsafe {
        *CONTEXT.0.get() = Some(UnifiedContext {
            table,
            lock: IrqLock::new(),
            expect: Expectations {
                user_cs: u64::from(user_cs),
                user_ss: u64::from(user_ss),
                probe_rip: CODE_VA,
                wx_rip: CODE_VA,
                entry_stack_base,
                entry_stack_top,
                expect_if: true,
            },
            user_frames: [
                UserFrame::first_entry_preempt(1),
                UserFrame::first_entry_preempt(2),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
            ],
            user_roots: [user_roots[0], user_roots[1], 0, 0, 0, 0, 0, 0],
            slot_pid: [1, 2, 0, 0, 0, 0, 0, 0],
            spawn: SpawnTable::new(),
            supervisor: Supervisor::new(),
            pending: None,
            waiting_for: 0,
            ipc: IpcTable::new(),
            recv_ptr: [0; 8],
            recv_chan: [0; 8],
            ipc_send_efault: 0,
            ipc_recv_efault: 0,
            ipc_recv_einval: 0,
            write_epipe: 0,
            console_out_msgs: 0,
            console_out_bytes: 0,
            elf_loads: 0,
            elf_rejects: 0,
            line: LineDiscipline::new(),
            echo_batch: EchoBatch::new(),
            input_armed: false,
            injected_index: 0,
            injected_bytes: 0,
            serial_bytes: 0,
            #[cfg(zyros_keyboard)]
            keyboard: crate::drivers::ps2::Keyboard::default(),
            console_polls: 0,
            console_line_len: 0,
            console_lines: 0,
            ack_received: false,
            operator: OperatorState::new(),
            opcmd_ptr: 0,
            contained_events: 0,
            quotas: QuotaTable::new(),
            perf_console_tick: 0,
            perf_console_dispatches: 0,
            perf_console_trace_bytes: 0,
            perf_spawn_frames: 0,
            perf_spawn_zero_bytes: 0,
            perf_spawn_zero_skipped_bytes: 0,
            perf_frames_freed: 0,
            perf_child_frames_live: 0,
            perf_child_frames_max: 0,
            io_tracker: crate::unified::IoTracker::new(),
            phase: crate::unified::PhaseTracker::new(),
            store: crate::storage::StoreState::mount(&crate::storage::MountScan {
                best: None,
                valid_slots: 0,
                empty_slots: 0,
                corrupt_slots: 0,
                unsupported_slots: 0,
            }),
            install_plan: None,
            install_state: crate::install::FormatState::Blocked,
            install_attempts: 0,
            io: None,
            store_dev: VirtioBlk::absent(),
            net_dev: VirtioNet::absent(),
            net_recv_ptr: 0,
            net_recv_pid: 0,
            net_recv_deadline: 0,
            net_recv_park_tick: 0,
            store_queue: crate::storage::RequestQueue::new(),
            ram_frames: 0,
            node_health_queries: 0,
            kill_pending: 0,
            kill_esrch: 0,
            kill_eperm: 0,
            init_syscalls: 0,
            init_getpid: 0,
            spawn_ok: 0,
            spawn_enoent: 0,
            spawn_eagain: 0,
            wait_ok: 0,
            wait_echild: 0,
            reaps: 0,
            child_exits: 0,
            child_kills: 0,
            reap_cr3_loads: 0,
            kernel_root: candidate_root,
            production: false,
            validation: false,
            hhdm_offset,
            getpid: 0,
            syscalls: 0,
            enosys: 0,
            write_ok: 0,
            write_efault: 0,
            write_einval: 0,
            sleep_einval: 0,
            terminal: 0,
            init_faults: 0,
            actual_cr3_loads: 0,
            setup_loads: 0,
            worker_heap_allocs: 0,
            worker_heap_frees: 0,
        });
        (*boot_tcb()).state = ThreadState::Running.as_u32();
    }
    BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);

    // --- Switch to kernel root, arm, dispatch loop --------------
    // SAFETY: audits prove every root preserves kernel
    // text/data/stack/descriptors/IDT/HHDM/serial; SMEP/SMAP
    // only if advertised; kernel never dereferences a user VA.
    let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    let cr4_under = activation::current_cr4();
    // SAFETY: extended candidate audited above; IF=0; timer
    // still masked.
    unsafe { activation::load_cr3_sustained(candidate_cr3) };
    with_context(|c| c.actual_cr3_loads += 1);
    with_context(|c| c.setup_loads += 1);
    if activation::observed_cr3() != candidate_root || activation::interrupts_enabled() {
        fail("switch", activation::observed_cr3());
    }
    // LVTT readback through the candidate APIC alias: masked.
    // SAFETY: exact-UC alias audited; aligned LVTT, read-only.
    let lvtt = unsafe {
        core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
            (APIC_MMIO_WINDOW_BASE + 0x320) as usize,
        ))
    };
    if lvtt & (1 << 16) == 0 {
        fail("switch", u64::from(lvtt));
    }
    if !arm_timer() {
        fail("arm", 0);
    }
    dispatch_loop(candidate_root, candidate_cr3, user_cs, user_ss, &mut || {
        true
    });
    if !close_timer() {
        fail("close", 0);
    }

    // --- Exact outcome audit -------------------------------------
    let ticks = exceptions::userpreempt::tick_cell();
    with_context(|context| {
        if !context.table.is_clean(ticks)
            || context.getpid != um::GETPID_TOTAL
            || context.syscalls != um::USER_SYSCALLS_TOTAL
            || context.enosys != 0
            || context.worker_heap_allocs != um::WORKERS * um::WORKER_HEAP_BLOCKS
            || context.worker_heap_frees != um::WORKERS * um::WORKER_HEAP_BLOCKS
            || context.lock.depth() != 0
            || context.lock.acquisitions() != context.lock.releases()
            || context.lock.max_depth() != 1
        {
            fail("accounting", context.table.dispatches());
        }
        for id in 1..=4u64 {
            let (yields, sleeps) = if id <= um::WORKERS {
                (um::WORKER_YIELDS, um::WORKER_SLEEPS)
            } else {
                (um::USER_YIELDS, um::USER_SLEEPS)
            };
            if context.table.entity_yields(id) != yields
                || context.table.entity_sleeps(id) != sleeps
                || context.table.entity_wakes(id) != sleeps
                || context.table.entity_preemptions(id) < um::MIN_PREEMPTIONS
                || context.table.entity_dispatches(id)
                    != context.table.entity_preemptions(id)
                        + yields
                        + sleeps
                        + u64::from(id > um::WORKERS)
                        + 1
            {
                fail("accounting", id + 100);
            }
        }
        if context.table.entity_exit_code(3) != um::USER_EXIT_CODES[0]
            || context.table.entity_exit_code(4) != um::USER_EXIT_CODES[1]
        {
            fail("accounting", 200);
        }
    });
    let mut worker_watermark_max = 0u64;
    let mut worker_headroom_min = STACK_BYTES as u64;
    let mut work_total = 0u64;
    let mut results_sum = 0u64;
    for id in 1..=um::WORKERS {
        let tcb = worker_tcb(id);
        // SAFETY: exited worker TCB, not running, IF clear.
        unsafe {
            if !(*tcb).canary_intact()
                || (*tcb).pattern_errors != 0
                || (*tcb).work_count != um::WORKER_WORK_UNITS
                || (*tcb).result != (id << 32) | um::WORKER_WORK_UNITS
                || (*tcb).preempt_count != with_context(|c| c.table.entity_preemptions(id))
                || (*tcb).run_count != with_context(|c| c.table.entity_dispatches(id))
            {
                fail("accounting", id + 300);
            }
            work_total += (*tcb).work_count;
            results_sum += (*tcb).result;
        }
        let words = stack_words(stack_kernel_bases[(id - 1) as usize]);
        if words[..STACK_CANARY_BYTES / 8]
            .iter()
            .any(|&word| word != STACK_FILL_PATTERN)
        {
            fail("canary", id + 100);
        }
        let first_changed = words
            .iter()
            .position(|&word| word != STACK_FILL_PATTERN)
            .unwrap_or(words.len());
        let headroom = (first_changed * 8) as u64;
        let watermark = STACK_BYTES as u64 - headroom;
        if watermark == 0
            || watermark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
            || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
        {
            fail("headroom", headroom);
        }
        worker_watermark_max = worker_watermark_max.max(watermark);
        worker_headroom_min = worker_headroom_min.min(headroom);
    }
    for (index, physical) in data_phys.into_iter().enumerate() {
        let pid = index as u64 + 1;
        if hhdm_read_u64(hhdm_offset, physical, 0) != process_magic(pid)
            || hhdm_read_u64(hhdm_offset, physical, 8) != pid
            || hhdm_read_u64(hhdm_offset, physical, 16) != um::USER_YIELDS
            || hhdm_read_u64(hhdm_offset, physical, 32) != um::USER_COMPUTE_ITERS
            || hhdm_read_u64(hhdm_offset, physical, 40)
                != um::initial_sleep_ticks(pid + um::WORKERS)
        {
            fail("evidence", pid);
        }
        if hhdm_read_u64(hhdm_offset, frame_phys(&user_frames[index], 6), 0) != CANARY {
            fail("user-stack", pid);
        }
    }
    // SAFETY: entry stack exclusively owned; read-only.
    let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
    let mut entry_watermark = 0u64;
    for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
        // SAFETY: inside the entry stack range.
        let word =
            unsafe { core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64) };
        if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
            entry_watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
            break;
        }
    }
    if entry_canary != CANARY || entry_watermark == 0 || entry_watermark >= ENTRY_STACK_BYTES as u64
    {
        fail("entry-stack", entry_watermark);
    }
    let heap_accounting = with_heap(|h| h.accounting());
    if heap_accounting.live_blocks != 0
        || heap_accounting.live_bytes != 0
        || heap_accounting.allocations != um::WORKERS * um::WORKER_HEAP_BLOCKS
        || heap_accounting.frees != um::WORKERS * um::WORKER_HEAP_BLOCKS
    {
        fail("accounting", heap_accounting.live_blocks);
    }

    // --- Switch back and restore ---------------------------------
    // SAFETY: rollback root audited reachable; IF=0; all user
    // roots dead before shared kernel-half frames reclaim.
    unsafe { activation::load_cr3_sustained(old_cr3) };
    with_context(|c| c.actual_cr3_loads += 1);
    with_context(|c| c.setup_loads += 1);
    // SAFETY: prior_cr4 captured before SMEP/SMAP enable.
    unsafe { activation::restore_cr4(prior_cr4) };
    if activation::observed_cr3() != old_cr3
        || activation::interrupts_enabled()
        || activation::current_cr4() != prior_cr4
        || with_context(|c| {
            c.actual_cr3_loads != c.table.cr3_loads() + c.table.idle_cr3_loads() + c.setup_loads
                || c.setup_loads != 2
        })
    {
        fail("switch-back", activation::observed_cr3());
    }
    if !exceptions::remove_user_exit_gate() {
        fail("gate", 1);
    }
    if !descriptor_tables::remove_user_descriptors() {
        fail("descriptor", 3);
    }
    if descriptor_tables::rsp0() != descriptor_tables::bootstrap_rsp0()
        || !descriptor_tables::active_contract_valid()
    {
        fail("descriptor", 4);
    }
    match critical_page_table.unmap_4k(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
        Ok(Some(t)) if !t.is_user_accessible() => {}
        _ => fail("remove", APIC_MMIO_WINDOW_BASE),
    }
    for id in 1..=um::WORKERS {
        for page in 0..4u64 {
            match critical_page_table
                .unmap_4k(VirtualAddress::new(stack_base(id) + page * PAGE_BYTES))
            {
                Ok(Some(t)) if !t.is_user_accessible() => {}
                _ => fail("remove", stack_base(id) + page * PAGE_BYTES),
            }
        }
        match critical_page_table.release_guard_4k(VirtualAddress::new(guard_base(id))) {
            Ok(true) => {}
            _ => fail("remove", guard_base(id)),
        }
    }
    match critical_page_table.release_guard_4k(VirtualAddress::new(trailing_guard_base())) {
        Ok(true) => {}
        _ => fail("remove", trailing_guard_base()),
    }
    let mappings_final = critical_page_table.mapping_count() as u64;
    let guards_final = critical_page_table.guard_count() as u64;
    let used_final = critical_page_table.used_table_frames() as u64;
    let user_leaves_final = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("remove", 0),
    };
    if mappings_final != mappings_before
        || guards_final != guards_before
        || used_final != used_before
        || user_leaves_final != 0
    {
        fail("baseline", mappings_final);
    }
    let mut frames_returned = 0u64;
    for slots in user_frames.iter_mut() {
        for slot in slots.iter_mut() {
            let frame = slot.take().expect("claimed frame");
            if frame_allocator.free_frame(frame).is_err() {
                fail("frame-return", frames_returned);
            }
            frames_returned += 1;
        }
    }
    let pmm_after = frame_allocator.accounting_snapshot();
    if frames_returned != FRAMES_CLAIMED
        || !pmm_after.is_consistent()
        || pmm_after.allocated_frames() != pmm_baseline.allocated_frames()
        || handoff_claim_words
            .iter()
            .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("baseline", pmm_after.allocated_frames());
    }
    // Buddy teardown: stacks then arena, exact equality.
    for slot in stack_allocations.iter_mut() {
        let allocation = match slot.take() {
            Some(allocation) => allocation,
            None => fail("accounting", 400),
        };
        if manager.free(allocation).is_err() {
            fail("accounting", 401);
        }
    }
    // SAFETY: drop heap before its arena claim is returned.
    unsafe { *HEAP.0.get() = None };
    if manager.free(arena_allocation).is_err() {
        fail("accounting", 402);
    }
    let buddy_after = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 1),
    };
    if buddy_after.free_frames() != buddy_free_before
        || buddy_after.allocated_frames() != 0
        || !buddy_after.is_quiescent()
        || buddy_after.largest_free_order() != buddy_baseline.largest_free_order()
    {
        fail("accounting", buddy_after.free_frames());
    }

    let snapshot = with_context(|context| {
        let table = &context.table;
        let preempts = [
            table.entity_preemptions(1),
            table.entity_preemptions(2),
            table.entity_preemptions(3),
            table.entity_preemptions(4),
        ];
        um::UnifiedSnapshot {
            dispatches: table.dispatches(),
            switches: 2 * table.dispatches(),
            preemptions: table.preemptions(),
            deferred_preemptions: table.deferred_preemptions(),
            preempts,
            preempt_min: preempts.iter().copied().min().unwrap_or(0),
            yields: table.yields(),
            sleeps: table.sleeps_total(),
            wakes: table.wakes_total(),
            sleep_switches: table.sleep_switches(),
            sleep_requested: table.sleep_requested_total(),
            sleep_observed: table.sleep_observed_total(),
            sleep_slack_max: table.sleep_slack_max(),
            exits: table.exits(),
            exit_code1: table.entity_exit_code(3),
            exit_code2: table.entity_exit_code(4),
            syscalls: context.syscalls,
            resumes: table.resumes(),
            getpid: context.getpid,
            kernel_worker_ticks: table.kernel_worker_ticks(),
            user_quantum_ticks: table.user_quantum_ticks(),
            user_preempt_ticks: table.user_preempt_ticks(),
            idle_ticks: table.idle_ticks(),
            dispatcher_ticks: table.dispatcher_ticks(),
            irq_ticks: table.irq_ticks(),
            idle_entries: table.idle_entries(),
            idle_dispatches: table.idle_dispatches(),
            first_runs: table.first_runs(),
            queue_max_len: table.queue_max_len() as u64,
            queue_final_len: table.queue_final_len(),
            transitions: table.transitions(),
            cr3_loads: table.cr3_loads(),
            idle_cr3_loads: table.idle_cr3_loads(),
            cr3_setup_loads: context.setup_loads,
            cr3_total_loads: context.actual_cr3_loads,
            worker_heap_allocs: context.worker_heap_allocs,
            worker_heap_frees: context.worker_heap_frees,
            heap_allocs: heap_accounting.allocations,
            heap_frees: heap_accounting.frees,
            heap_live_blocks: heap_accounting.live_blocks,
            heap_live_bytes: heap_accounting.live_bytes,
            lock_acquisitions: context.lock.acquisitions(),
            lock_releases: context.lock.releases(),
            lock_max_depth: u64::from(context.lock.max_depth()),
            lock_final_depth: u64::from(context.lock.depth()),
            buddy_free_before,
            buddy_free_after: buddy_after.free_frames(),
            buddy_alloc_after: buddy_after.allocated_frames(),
            frames_claimed: FRAMES_CLAIMED,
            frames_returned,
            blocker_mask: u64::from(blocker_mask),
            old_cr3,
            kernel_cr3: candidate_cr3,
            user_root1: user_roots[0],
            user_root2: user_roots[1],
            mappings_before,
            mappings_after,
            mappings_final,
            guards_before,
            guards_after,
            guards_final,
            used_before,
            used_after,
            used_final,
            candidate_capacity: capacity,
            apic_phys,
            apic_aliases,
            smep_advertised: u64::from(smep_advertised),
            smap_advertised: u64::from(smap_advertised),
            smep_enabled: u64::from(cr4_under & (1 << 20) != 0),
            smap_enabled: u64::from(cr4_under & (1 << 21) != 0),
            additions_removed: 1,
            switch_back_verified: 1,
            entry_watermark,
            worker_watermark_max,
            worker_headroom_min,
            work_total,
            results_sum,
            abort: 0,
        }
    });
    // SAFETY: handler unreachable (gate removed, all entities
    // exited); clear the cell.
    unsafe { *CONTEXT.0.get() = None };
    snapshot
}
