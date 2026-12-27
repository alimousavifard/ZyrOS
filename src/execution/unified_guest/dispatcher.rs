// SPDX-License-Identifier: MIT OR Apache-2.0
//! Timer tick classification and the shared boot dispatcher loop (ARCH-01 split of `unified_guest/mod.rs`; behavior unchanged).
use super::*;

/// Tick classification, called after exactly one EOI (the
/// UM-02b gate handler owns ownership, ISR evidence, cap stop
/// and EOI). Wake-before-decision inside the model, then
/// exactly one class. Returns true to resume the interrupted
/// frame via iretq; preemption switches to boot (worker stack
/// switch, or user frame save + dispatcher return) and this
/// handler resumes only when the entity is redispatched.
pub(in crate::execution) fn on_timer(event: UserEvent, now: u64, stop: bool) -> bool {
    exceptions::userpreempt::clear_need_resched();
    // RES-01: the serial overall log quota windows on
    // this tick; updating it here keeps the serial layer
    // free of a tick-source dependency across profiles.
    serial::note_tick(now);
    if stop {
        ABORT.store(1, Ordering::SeqCst);
        if with_context(|c| c.production && c.validation) {
            // Validation watchdog: the bounded demo phase did
            // not finish inside the tick cap. Recorded as
            // terminal=watchdog, a checker failure for the
            // demo script, never clean. Operational scenarios
            // never reach `stop` (uncapped gate, ADR-098).
            // PERF-05: name where it stalled and separate
            // network wait from kernel time. IRQ context:
            // read context fields only (serial write is
            // already done here).
            let (last_phase, last_phase_tick, last_success, net_wait) = with_context(|c| {
                (
                    c.phase.last_phase().map_or("none", |phase| phase.as_str()),
                    c.phase.last_phase_tick(),
                    c.io_tracker.last_success_any_tick(),
                    c.phase.net_wait_ticks(),
                )
            });
            serial::write_str("[RT-RESULT] terminal=watchdog ticks=");
            serial::write_dec_u64(now);
            serial::write_str(" tick_cap=1024 class=tick-cap last_phase=");
            serial::write_str(last_phase);
            serial::write_str(" last_phase_tick=");
            serial::write_dec_u64(last_phase_tick);
            serial::write_str(" last_success_tick=");
            serial::write_dec_u64(last_success);
            serial::write_str(" net_wait_ticks=");
            serial::write_dec_u64(net_wait);
            serial::write_str(" kernel_ticks=");
            serial::write_dec_u64(now.saturating_sub(net_wait));
            serial::write_str(" retained=1\r\n");
        }
        fail("tick-cap", now);
    }
    if BSP.in_handler.swap(true, Ordering::SeqCst) {
        with_context(|c| c.table.note_irq_tick());
        fail("irq-tick", now);
    }
    let action = with_context(|context| {
        // Authorize the interrupted context before classification.
        match context.table.current() {
            Some(id) if context.table.kind(id) == Some(um::EntityKind::UserProcess) => {
                let slot = (id - context.table.workers() - 1) as usize;
                let root = context.user_roots[slot];
                if event.cs & 0x3 != 0x3 || !authorize_event(&event, &context.expect, root) {
                    fail("tick-auth", event.vector);
                }
                // RES-01 (ADR-110): charge this tick to the
                // interrupted service principal. Kernel
                // workers and idle charge nobody; critical
                // principals are accounted, never throttled.
                if context.production {
                    let pid = context.slot_pid[slot];
                    if pid != 0 {
                        let key = quota_key(context, pid, slot);
                        context.quotas.charge_cpu_tick(key, now);
                    }
                }
            }
            Some(id) => {
                if event.cs & 0x3 != 0
                    || event.observed_cr3 != context.kernel_root
                    || event.frame_ptr < stack_base(id)
                    || event.frame_ptr + 160 > stack_top(id)
                    || event.frame.rip < 0xffff_8000_0000_0000
                {
                    fail("tick-auth", event.vector);
                }
                context.lock.set_in_irq(true);
            }
            None => {
                if event.cs & 0x3 != 0 || event.observed_cr3 != context.kernel_root {
                    fail("tick-auth", event.vector);
                }
            }
        }
        let action = context.table.on_tick(now);
        context.lock.set_in_irq(false);
        action
    });
    match action {
        um::TickAction::Resume { .. } | um::TickAction::Idle { .. } => {
            BSP.in_handler.store(false, Ordering::SeqCst);
            true
        }
        um::TickAction::Dispatcher => fail("dispatcher-tick", now),
        um::TickAction::PreemptToBoot { id } => {
            check_queue();
            BSP.in_handler.store(false, Ordering::SeqCst);
            if event.cs & 0x3 == 0x3 {
                with_context(|context| {
                    let slot = (id - context.table.workers() - 1) as usize;
                    context.user_frames[slot] = event.frame;
                });
                // SAFETY: frame saved bit-exact, EOI sent,
                // dispatcher continuation saved by trampoline.
                unsafe { zyros_uproc_return_to_dispatcher() }
            }
            write_preempt_count(id);
            switch_worker_to_boot(id, "quantum");
            // Redispatched: resume the interrupted worker frame
            // through the IRQ exit path.
            true
        }
    }
}

pub(super) fn stack_words(base: u64) -> &'static mut [u64] {
    // SAFETY: kernel-alias base of an exclusively owned Buddy
    // order-2 claim; exactly one context accesses it at a time.
    unsafe { core::slice::from_raw_parts_mut(base as *mut u64, STACK_BYTES / 8) }
}

/// Boot dispatcher loop shared by both geometries: pop the
/// FIFO head, load CR3 only on a required root transition,
/// context-switch workers / enter users, idle (`sti;hlt`
/// on the kernel root) when every live entity is blocked.
/// Returns when every entity is terminal, IF clear, on
/// whichever root the last dispatch/idle left active.
pub(super) fn dispatch_loop(
    kernel_root: u64,
    kernel_cr3: u64,
    user_cs: u16,
    user_ss: u16,
    service: &mut dyn FnMut() -> bool,
) {
    // AD-05/06 progress watchdog (operational normal boot
    // only): bounds wedges, never uptime or operator idle.
    // Scenario geometry is immutable for the loop; resolve it
    // once so validation pays no per-dispatch watchdog cost
    // against its bounded tick cap.
    #[cfg(zyros_runtime)]
    let mut watchdog = crate::runtime::OperationalWatchdog::new();
    let operational = with_context(|c| c.production && !c.validation);
    let bounded = !operational;
    loop {
        // PERF-03 (ADR-101): drain the log ring outside
        // entity execution, once per dispatcher pass, so
        // syscall/IPC paths only enqueue bytes.
        serial::drain();
        // NV-02 dispatcher service: execute a pending
        // spawn/reap (Buddy claim/free + root construction)
        // before any further dispatch, IF clear.
        if with_context(|c| c.pending.is_some()) && !service() {
            fail("spawn-service", 0);
        }
        with_context(io::service);
        with_context(svc_auto_restart_check);
        with_context(agent_check);
        with_context(poll_console_input);
        with_context(poll_net_input);
        with_context(svc_stop_escalation_check);
        if ABORT.load(Ordering::Relaxed) != 0 {
            fail("tick-cap", exceptions::userpreempt::tick_cell());
        }
        #[cfg(zyros_runtime)]
        if operational {
            progress_watchdog_check(&mut watchdog);
        }
        if with_context(|c| c.table.all_exited()) {
            break;
        }
        // RES-01 (ADR-110): dispatch the first queued
        // entity whose CPU budget admits it at this tick.
        // Throttled entities stay Ready in place (counted
        // skips); when every queued entity is throttled
        // the dispatcher throttle-idles until the window
        // resets instead of spinning with IF clear.
        let now = exceptions::userpreempt::tick_cell();
        serial::note_tick(now);
        let (dispatch, throttle_idle) = with_context(|c| {
            let (ids, len) = c.table.ready_queue();
            let mut chosen = None;
            let mut skipped = 0u64;
            for id in ids[..len].iter().copied() {
                if quota_eligible(c, id, now) {
                    chosen = Some(id);
                    break;
                }
                skipped += 1;
            }
            match chosen {
                Some(id) => {
                    for _ in 0..skipped {
                        c.quotas.note_cpu_throttled_skip();
                    }
                    (c.table.dispatch_entity(id).map(Some), false)
                }
                None if len > 0 => {
                    c.quotas.note_cpu_throttle_idle();
                    (Ok(None), true)
                }
                None => (Ok(None), false),
            }
        });
        let dispatch = match dispatch {
            Ok(dispatch) => dispatch,
            Err(_) => fail("state", 1),
        };
        match dispatch {
            None => {
                // All live entities blocked: idle on kernel root.
                let cr3_load = match with_context(|c| {
                    if throttle_idle {
                        c.table.begin_throttle_idle()
                    } else {
                        c.table.begin_idle()
                    }
                }) {
                    Ok(load) => load,
                    Err(_) => fail("idle", 0),
                };
                if cr3_load {
                    // SAFETY: kernel root audited; IF=0.
                    unsafe { activation::load_cr3_sustained(kernel_cr3) };
                    with_context(|c| c.actual_cr3_loads += 1);
                }
                if activation::observed_cr3() != kernel_root || activation::interrupts_enabled() {
                    fail("idle", activation::observed_cr3());
                }
                check_queue();
                // SAFETY: sti;hlt architected pair; tick handler
                // wakes due sleepers and iretq returns here.
                unsafe {
                    core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack));
                }
                if activation::interrupts_enabled() || with_context(|c| c.table.end_idle()).is_err()
                {
                    fail("idle", 1);
                }
            }
            Some(dispatch) => {
                check_queue();
                // Dispatch bound is validation/isolated only;
                // operational dispatch counts are unbounded
                // (ADR-098).
                if bounded && with_context(|c| c.table.dispatches()) > 1024 {
                    fail("dispatch-bound", with_context(|c| c.table.dispatches()));
                }
                let root = match dispatch.kind {
                    um::EntityKind::KernelWorker => kernel_root,
                    um::EntityKind::UserProcess => with_context(|c| {
                        c.user_roots[(dispatch.id - c.table.workers() - 1) as usize]
                    }),
                };
                if dispatch.cr3_load {
                    // SAFETY: root audited; IF=0; no PCID.
                    unsafe { activation::load_cr3_sustained(root) };
                    with_context(|c| c.actual_cr3_loads += 1);
                }
                if activation::observed_cr3() != root || activation::interrupts_enabled() {
                    fail("switch", activation::observed_cr3());
                }
                match dispatch.kind {
                    um::EntityKind::KernelWorker => {
                        let tcb = worker_tcb(dispatch.id);
                        // SAFETY: Ready worker TCB, IF clear.
                        unsafe {
                            if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                                fail("canary", dispatch.id);
                            }
                            (*tcb).state = ThreadState::Running.as_u32();
                            (*tcb).run_count += 1;
                            BSP.current.store(tcb as u64, Ordering::Relaxed);
                            context_switch(
                                core::ptr::addr_of_mut!((*boot_tcb()).saved_rsp),
                                (*tcb).saved_rsp,
                            );
                        }
                        BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);
                        if with_context(|c| c.table.current()).is_some()
                            || activation::observed_cr3() != kernel_root
                            || activation::interrupts_enabled()
                        {
                            fail("dispatch-return", dispatch.id);
                        }
                    }
                    um::EntityKind::UserProcess => {
                        let slot = (dispatch.id - with_context(|c| c.table.workers()) - 1) as usize;
                        let args = EnterArgs {
                            frame: with_context(|c| c.user_frames[slot]),
                            user_cs: u64::from(user_cs),
                            user_ss: u64::from(user_ss),
                        };
                        // SAFETY: root active, descriptors/gate/
                        // rsp0 installed, blob audited, handler
                        // armed. Returns via handler switch back.
                        unsafe { zyros_uproc_enter(&args) };
                        if with_context(|c| c.table.current()).is_some()
                            || activation::observed_cr3() != root
                            || activation::interrupts_enabled()
                        {
                            fail("dispatch-return", dispatch.id);
                        }
                    }
                }
            }
        }
    }
}
