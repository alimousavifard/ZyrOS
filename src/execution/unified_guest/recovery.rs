// SPDX-License-Identifier: MIT OR Apache-2.0
//! Contained-failure recording, quota accounting keys, IPC/net record paths, child termination, operator-kill delivery and service stop-escalation/auto-restart checks (ARCH-01 split of `unified_guest/mod.rs`; behavior unchanged).
use super::*;

/// STB-02 (ADR-109): record one contained recoverable
/// failure and continue. `domain=` is the prefix
/// classification of `class`; `action=` is the action
/// actually taken (never wider than the domain's
/// recovery action). Counted in the context so the
/// total is auditable, and emitted at Info level so
/// production logs show every containment.
pub(super) fn record_contained(
    context: &mut UnifiedContext,
    class: &str,
    action: crate::unified::RecoveryAction,
    detail: u64,
) {
    context.contained_events += 1;
    serial::write_str("[RT-CONTAINED] class=");
    serial::write_str(class);
    serial::write_str(" domain=");
    serial::write_str(crate::unified::classify_fail_class(class).as_str());
    serial::write_str(" action=");
    serial::write_str(action.as_str());
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" count=");
    serial::write_dec_u64(context.contained_events);
    serial::write_str("\r\n");
}
/// RES-01 (ADR-110): stable quota principal for a user
/// process. Supervised services key on (service id,
/// generation); init and the console service are the
/// critical principals; unsupervised children key on
/// their entity slot so a respawn inherits at most one
/// short window of usage.
pub(super) fn quota_key(context: &UnifiedContext, pid: u64, slot: usize) -> ServiceKey {
    if pid == 1 {
        ServiceKey::INIT
    } else if let Some(key) = context.supervisor.service_key_of_pid(pid) {
        key
    } else if context.ipc.receiver_live(CHAN_CONSOLE_OUT)
        && context.ipc.receiver(CHAN_CONSOLE_OUT) == pid
    {
        ServiceKey::CONSOLE
    } else {
        ServiceKey::unsupervised(slot as u64)
    }
}

/// RES-01: CPU window budget for a user process: the
/// service table value for supervised services, the
/// default for unsupervised children. Critical
/// principals ignore the budget (`cpu_eligible`).
pub(super) fn quota_cpu_budget(context: &UnifiedContext, pid: u64) -> u64 {
    context
        .supervisor
        .service_of_pid(pid)
        .and_then(Supervisor::def)
        .map_or(crate::process::quotas::CPU_BUDGET_DEFAULT_TICKS, |def| {
            def.cpu_budget_ticks
        })
}

/// RES-01: whether a queued entity may dispatch at
/// `now`. Kernel workers, the isolated profile and
/// critical principals always dispatch; a supervised or
/// unsupervised user process whose CPU budget is
/// exhausted in this window is skipped (throttled),
/// never killed, until the window resets.
pub(super) fn quota_eligible(context: &UnifiedContext, entity: u64, now: u64) -> bool {
    if !context.production || context.table.kind(entity) != Some(um::EntityKind::UserProcess) {
        return true;
    }
    let slot = (entity - context.table.workers() - 1) as usize;
    let pid = context.slot_pid[slot];
    if pid == 0 {
        return true;
    }
    context.quotas.cpu_eligible(
        quota_key(context, pid, slot),
        now,
        quota_cpu_budget(context, pid),
    )
}

pub(super) fn record_ipc_send(pid: u64, channel: u64, bytes: &[u8], via: &str, uid: u16, gid: u16) {
    serial::write_str("[RT-IPC-SEND] pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" chan=");
    serial::write_dec_u64(channel);
    serial::write_str(" len=");
    serial::write_dec_u64(bytes.len() as u64);
    serial::write_str(" checksum=");
    serial::write_hex_u64(checksum_fnv1a64(bytes));
    serial::write_str(" via=");
    serial::write_str(via);
    serial::write_str(" uid=");
    serial::write_dec_u64(u64::from(uid));
    serial::write_str(" gid=");
    serial::write_dec_u64(u64::from(gid));
    serial::write_str("\r\n");
}

pub(super) fn record_ipc_recv(
    pid: u64,
    channel: u64,
    sender: u64,
    bytes: &[u8],
    suid: u16,
    sgid: u16,
) {
    serial::write_str("[RT-IPC-RECV] pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" chan=");
    serial::write_dec_u64(channel);
    serial::write_str(" len=");
    serial::write_dec_u64(bytes.len() as u64);
    serial::write_str(" checksum=");
    serial::write_hex_u64(checksum_fnv1a64(bytes));
    serial::write_str(" sender=");
    serial::write_dec_u64(sender);
    serial::write_str(" suid=");
    serial::write_dec_u64(u64::from(suid));
    serial::write_str(" sgid=");
    serial::write_dec_u64(u64::from(sgid));
    serial::write_str("\r\n");
}

/// Deliver the head message on `channel` to its parked
/// receiver, if a send just woke one: copyout, set the
/// saved rax to the message length, wake exactly once.
pub(super) fn deliver_woken(context: &mut UnifiedContext, channel: u64, wake_pid: u64) {
    if wake_pid == 0 {
        return;
    }
    let Some((pid, message)) = context.ipc.deliver_blocked(channel) else {
        fail("ipc-deliver", channel);
    };
    if pid != wake_pid {
        fail("ipc-deliver", pid);
    }
    let slot = match context.slot_pid.iter().position(|&p| p == pid) {
        Some(slot) => slot,
        None => fail("ipc-deliver", pid),
    };
    let ptr = context.recv_ptr[slot];
    if ptr == 0 || context.recv_chan[slot] != channel {
        fail("ipc-deliver", pid);
    }
    copyout(
        context,
        context.user_roots[slot],
        ptr,
        &message.bytes[..message.len],
    );
    context.user_frames[slot].rax = message.len as u64;
    context.recv_ptr[slot] = 0;
    record_ipc_recv(
        pid,
        channel,
        message.sender,
        &message.bytes[..message.len],
        message.sender_uid,
        message.sender_gid,
    );
    if pid == 1 && channel == CHAN_CONSOLE_IN && !context.ack_received {
        context.ack_received = true;
    }
    let entity = context.table.workers() + 1 + slot as u64;
    if context.table.wake_ipc(entity).is_err() {
        fail("ipc-wake", entity);
    }
}

/// Operator kill delivery (NV-06): terminate a blocked
/// child as a zombie with status 256 + 9, exactly like a
/// fault kill but classed as operator action. The caller
/// (init) reaps it with wait; a supervised target goes
/// through the supervisor termination decision as well.
pub(super) enum Termination<'a> {
    Exit(u64),
    Fault(&'a UserEvent),
    Operator(&'a str),
    /// REC-01: watchdog stall kill of a heartbeat
    /// service. Like an operator kill (265, zombie)
    /// but not counted as an operator kill; the
    /// supervisor class is heartbeat-missing and
    /// kernel auto-restart is armed by `terminate`.
    Stall,
}
pub(super) fn terminate_child(context: &mut UnifiedContext, pid: u64, cause: Termination<'_>) {
    let slot = context
        .slot_pid
        .iter()
        .position(|&p| p == pid)
        .unwrap_or_else(|| fail("child-slot", pid));
    let entity = context.table.workers() + 1 + slot as u64;
    let status = match cause {
        Termination::Exit(code) => code,
        Termination::Fault(event) => WAIT_KILL_BASE + event.vector,
        Termination::Operator(_) | Termination::Stall => WAIT_KILL_BASE + KILL_SIGNAL,
    };
    let killed = !matches!(cause, Termination::Exit(_));
    if context.spawn.terminate(pid, status, killed).is_err() {
        fail("child-state", pid)
    }
    context.ipc.terminate(pid);
    context.recv_ptr[slot] = 0;
    if context.net_recv_pid == pid {
        context.phase.add_net_wait(
            exceptions::userpreempt::tick_cell().saturating_sub(context.net_recv_park_tick),
        );
        context.net_recv_pid = 0;
        context.net_recv_ptr = 0;
        context.net_recv_deadline = 0;
        context.net_recv_park_tick = 0;
    }
    if killed {
        context.child_kills += 1;
    } else {
        context.child_exits += 1;
    }
    let transition = match cause {
        Termination::Operator(mode) => {
            context.operator.note_kill();
            serial::write_str("[RT-KILL] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" parent=1 signal=");
            serial::write_dec_u64(KILL_SIGNAL);
            serial::write_str(" status=");
            serial::write_dec_u64(status);
            serial::write_str(" mode=");
            serial::write_str(mode);
            serial::write_str(" zombie=1\r\n");
            context.table.kill_entity(entity)
        }
        Termination::Stall => {
            serial::write_str("[RT-KILL] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" parent=1 signal=");
            serial::write_dec_u64(KILL_SIGNAL);
            serial::write_str(" status=");
            serial::write_dec_u64(status);
            serial::write_str(" mode=stall zombie=1\r\n");
            context.table.kill_entity(entity)
        }
        Termination::Fault(event) => {
            serial::write_str("[RT-CHILD-KILL] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" parent=1 vector=");
            serial::write_dec_u64(event.vector);
            serial::write_str(" error=");
            serial::write_dec_u64(event.error_code);
            serial::write_str(" cr2=");
            serial::write_hex_u64(event.cr2);
            serial::write_str(" status=");
            serial::write_dec_u64(status);
            serial::write_str(" resumed=0 zombie=1\r\n");
            context.table.kill_current(entity)
        }
        Termination::Exit(code) => {
            serial::write_str("[RT-CHILD-EXIT] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" parent=1 code=");
            serial::write_dec_u64(code);
            serial::write_str(" status=");
            serial::write_dec_u64(code);
            serial::write_str(" zombie=1\r\n");
            context.table.exit_current(entity, code)
        }
    };
    if transition.is_err() {
        fail("child-transition", entity);
    }
    record_svc_exit(context, pid, status, killed);
    // Operator delivery has its own pending-kill acknowledgement.
    // REC-01 stall kill: init is not waiting on the
    // heartbeat service (it parks in opcmd); the kernel
    // reaps the zombie itself, so no parent wake.
    if !matches!(cause, Termination::Operator(_) | Termination::Stall) {
        wake_waiting_parent(context, pid, status);
    }
}
/// NW-03 frame-pipe record: the kernel records the
/// mechanism only (direction, length, service pid);
/// protocol semantics are validated by the ring-3 net
/// service, never parsed in ring 0 for the record.
pub(super) fn record_net_frame(pid: u64, dir: &str, len: u64) {
    serial::write_str("[RT-NET-FRAME] pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" dir=");
    serial::write_str(dir);
    serial::write_str(" len=");
    serial::write_dec_u64(len);
    serial::write_str("\r\n");
}

/// NW-03 dispatcher net poll, run before each dispatch
/// (console-input / storage-service precedent), NET-01
/// independent RX: reap TX completions, poll link
/// state (throttled, transitions recorded once), and
/// harvest inbound frames into the bounded kernel ring
/// whether or not the net service is parked, so frames
/// arriving while netsvc is busy or stopped are queued
/// (or dropped classed ring-full), never stranded in
/// DMA buffers. If the service is parked in blocking
/// net_recv, deliver at most one queued frame or wake
/// it with -EAGAIN at its tick deadline. Bounded per
/// pass; only the single parked waiter is served.
pub(super) fn poll_net_input(context: &mut UnifiedContext) {
    if !context.production || !context.net_dev.present() {
        return;
    }
    net_reap_tx(&mut context.net_dev);
    let now = exceptions::userpreempt::tick_cell();
    if let Some(up) = net_link_poll(&mut context.net_dev, now) {
        serial::write_str("[RT-NET-LINK] state=");
        serial::write_str(if up { "up" } else { "down" });
        serial::write_str(" source=");
        serial::write_str(context.net_dev.link.source().as_str());
        serial::write_str(" transitions=");
        serial::write_dec_u64(context.net_dev.link.transitions());
        serial::write_str(" tick=");
        serial::write_dec_u64(now);
        serial::write_str("\r\n");
    }
    net_harvest_rx(&mut context.net_dev);
    if context.net_recv_pid == 0 {
        return;
    }
    let queued = net_rx_peek_len(&context.net_dev);
    if queued.is_none() && now < context.net_recv_deadline {
        return;
    }
    let pid = context.net_recv_pid;
    let ptr = context.net_recv_ptr;
    context
        .phase
        .add_net_wait(now.saturating_sub(context.net_recv_park_tick));
    context.net_recv_pid = 0;
    context.net_recv_ptr = 0;
    context.net_recv_deadline = 0;
    context.net_recv_park_tick = 0;
    let slot = match context.slot_pid.iter().position(|&p| p == pid) {
        Some(slot) => slot,
        None => fail("net-deliver", pid),
    };
    match queued {
        Some(len) => {
            // RES-01 (ADR-110): RX packet quota. Exhaustion
            // drops the frame classed and wakes the service
            // with -EAGAIN, exactly the deadline outcome it
            // already handles; the queued frame is still
            // consumed so ring accounting stays exact, and
            // the drop joins the device drop counter as
            // well as the quota counter.
            if context.quotas.admit_net_rx(now) {
                let mut frame = [0u8; crate::net::MAX_FRAME_BYTES];
                if net_rx_pop_into(&mut context.net_dev, &mut frame) != Some(len) {
                    fail("net-deliver", pid);
                }
                copyout(context, context.user_roots[slot], ptr, &frame[..len]);
                context.phase.mark(crate::unified::Phase::NetFirstRx, now);
                record_net_frame(pid, "rx", len as u64);
                context.user_frames[slot].rax = len as u64;
            } else {
                if net_rx_discard(&mut context.net_dev) != Some(len) {
                    fail("net-deliver", pid);
                }
                context.net_dev.drops += 1;
                serial::write_str("[RT-NET-QUOTA] dir=rx class=quota-net errno=");
                serial::write_dec_u64(EAGAIN as u64);
                serial::write_str(" drops=");
                serial::write_dec_u64(context.quotas.net_rx_drops());
                serial::write_str("\r\n");
                context.user_frames[slot].rax = (-EAGAIN) as u64;
            }
        }
        None => {
            context.user_frames[slot].rax = (-EAGAIN) as u64;
        }
    }
    let entity = context.table.workers() + 1 + slot as u64;
    if context.table.wake_net(entity).is_err() {
        fail("net-wake", entity);
    }
}
pub(super) fn deliver_operator_kill(context: &mut UnifiedContext, pid: u64, mode: &str) {
    terminate_child(context, pid, Termination::Operator(mode));
}
/// Deferred kill delivery: the target just blocked
/// (recv/sleep/wait), so a pending operator kill lands
/// now and the blocked caller (init) wakes with 0.
pub(super) fn maybe_deliver_pending_kill(context: &mut UnifiedContext, pid: u64) {
    if context.kill_pending != pid {
        return;
    }
    context.kill_pending = 0;
    deliver_operator_kill(context, pid, "deferred");
    if context.waiting_for == pid {
        // SVC-01 stop escalation of a Ready target: init
        // is wait-blocked on it, so deliver the wait
        // status (265), not the kill-syscall result.
        wake_waiting_parent(context, pid, WAIT_KILL_BASE + KILL_SIGNAL);
        return;
    }
    context.user_frames[0].rax = 0;
    let init_id = context.table.workers() + 1;
    if context.table.wake_waiter(init_id).is_err() {
        fail("kill", init_id);
    }
}

/// SVC-01 graceful-stop timeout escalation, run on
/// every dispatcher pass in both scenarios: a service
/// still `Stopping` at its deadline is killed through
/// the existing operator-kill machinery (blocked target
/// immediately, Ready target deferred to its next
/// block), recorded once per stop. The termination
/// class stays operator-stop/operator-restart, and a
/// wait-blocked init wakes with status 265. This is
/// the live path for oksvc/killsvc, which have no
/// clean-stop channel, and the backstop for netsvc.
pub(super) fn svc_stop_escalation_check(context: &mut UnifiedContext) {
    if !context.production {
        return;
    }
    let now = exceptions::userpreempt::tick_cell();
    while let Some((svc, pid, timeout)) = context.supervisor.stop_escalation(now) {
        serial::write_str("[RT-SVC-STOP-TIMEOUT] svc=");
        serial::write_dec_u64(svc);
        serial::write_str(" name=");
        serial::write_str(Supervisor::def(svc).map_or("unknown", |def| def.name));
        serial::write_str(" pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" timeout_ticks=");
        serial::write_dec_u64(timeout);
        serial::write_str(
            " class=stop-timeout action=kill
",
        );
        let slot = match context.slot_pid.iter().position(|&p| p == pid) {
            Some(slot) => slot,
            None => fail("svc-stop-timeout", pid),
        };
        let entity = context.table.workers() + 1 + slot as u64;
        if context.table.state(entity) == Some(um::EntityState::Blocked) {
            deliver_operator_kill(context, pid, "stop-timeout");
            wake_waiting_parent(context, pid, WAIT_KILL_BASE + KILL_SIGNAL);
        } else if context.kill_pending == 0 {
            context.kill_pending = pid;
        } else {
            // One lifecycle operation at a time by
            // construction (init executes each stop to
            // completion); a second pending kill would
            // be a kernel-state bug, not a service one.
            fail("svc-stop-timeout", pid);
        }
    }
}

/// REC-01 (ADR-115) kernel auto-restart, run on every
/// dispatcher pass in the operational scenario only:
/// reap a heartbeat-service failure zombie immediately
/// (freeing its slot/frames; init's tracked pid then
/// waits -ECHILD), and once the supervisor backoff
/// elapses queue the respawn through the ordinary
/// pending-spawn machinery as an `auto` spawn. One
/// pending operation at a time: a busy pending slot
/// defers to the next pass, never overwrites init's
/// request. Budget-exhausted services stay Failed
/// with the node up; operator control disarms.
pub(super) fn svc_auto_restart_check(context: &mut UnifiedContext) {
    if !context.production || context.validation || context.pending.is_some() {
        return;
    }
    // Zombie reap first, for any heartbeat service.
    for def in crate::process::SERVICE_TABLE {
        let zombie = context.supervisor.zombie_pid(def.id);
        if zombie == 0 {
            continue;
        }
        match context.spawn.reap(1, zombie) {
            Ok((status, slot, _)) => {
                context.supervisor.note_zombie_reaped(def.id);
                // Kernel wait on init's behalf: the
                // wait_ok == reaps identity stays exact.
                context.wait_ok += 1;
                context.reaps += 1;
                serial::write_str("[RT-SVC-AUTO-REAP] svc=");
                serial::write_dec_u64(def.id);
                serial::write_str(" name=");
                serial::write_str(def.name);
                serial::write_str(" pid=");
                serial::write_dec_u64(zombie);
                serial::write_str(" status=");
                serial::write_dec_u64(status);
                serial::write_str("\r\n");
                context.pending = Some(Pending::Reap {
                    pid: zombie,
                    slot,
                    status,
                });
                return;
            }
            Err(_) => {
                // Already reaped by init (it was waiting
                // after all): clear and continue.
                context.supervisor.note_zombie_reaped(def.id);
            }
        }
    }
    let now = exceptions::userpreempt::tick_cell();
    if let Some(def) = context.supervisor.auto_restart_due(now) {
        serial::write_str("[RT-SVC-AUTO-RESTART] svc=");
        serial::write_dec_u64(def.id);
        serial::write_str(" name=");
        serial::write_str(def.name);
        serial::write_str(" image=");
        serial::write_dec_u64(def.image);
        serial::write_str(" tick=");
        serial::write_dec_u64(now);
        serial::write_str("\r\n");
        context.pending = Some(Pending::Spawn {
            image: def.image,
            grants: def.grants,
            service: def.id,
            uid: 0,
            auto: true,
        });
    }
}
