// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
fn resume(context: &mut UnifiedContext, id: u64, slot: usize, frame: UserFrame) {
    context.user_frames[slot] = frame;
    if context.table.syscall_resume(id).is_err() {
        fail("state", id);
    }
}
pub(in crate::execution) fn on_user_event(event: UserEvent) {
    let context = ctx();
    let id = match context.table.current() {
        Some(id) if context.table.kind(id) == Some(um::EntityKind::UserProcess) => id,
        _ => fail("auth", event.vector),
    };
    let slot = (id - context.table.workers() - 1) as usize;
    let pid = context.slot_pid[slot];
    if pid == 0 {
        fail("auth", id);
    }
    let root = context.user_roots[slot];
    if !authorize_event(&event, &context.expect, root) {
        fail("auth", event.vector);
    }
    if event.vector != crate::process::SYSCALL_VECTOR {
        // NV-02: a child fault kills only the child; it
        // becomes a zombie, init is woken if waiting, and
        // the dispatcher reaps its frames before redispatch.
        if context.production && pid != 1 {
            terminate_child(context, pid, Termination::Fault(&event));
            check_queue();
            exceptions::userpreempt::clear_need_resched();
            // SAFETY: dispatcher continuation saved by the
            // entry trampoline; child is terminal.
            unsafe { zyros_uproc_return_to_dispatcher() }
        }
        if context.production && is_authorized_production_kill(&event, pid) {
            context.terminal = 1;
            context.init_faults += 1;
            serial::write_str("[RT-INIT-KILL] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" vector=");
            serial::write_dec_u64(event.vector);
            serial::write_str(" error=");
            serial::write_dec_u64(event.error_code);
            serial::write_str(" cr2=");
            serial::write_hex_u64(event.cr2);
            serial::write_str(" rip=");
            serial::write_hex_u64(event.frame.rip);
            serial::write_str(" dispatches=");
            serial::write_dec_u64(context.table.entity_dispatches(id));
            serial::write_str(" syscalls=");
            serial::write_dec_u64(context.syscalls);
            serial::write_str(" resumed=0 terminal=kill\r\n");
            if context.table.kill_current(id).is_err() {
                fail("state", id);
            }
            check_queue();
            exceptions::userpreempt::clear_need_resched();
            // SAFETY: dispatcher continuation saved by the
            // entry trampoline; init is terminal, never
            // resumed. Kernel stays alive (no restart).
            unsafe { zyros_uproc_return_to_dispatcher() }
        }
        fail("fault", event.cr2);
    }
    context.syscalls += 1;
    if pid == 1 {
        context.init_syscalls += 1;
    }
    let mut frame = event.frame;
    match frame.rax {
        SYS_EXIT => {
            let code = frame.rdi;
            if context.production && pid != 1 {
                context.user_frames[slot] = frame;
                terminate_child(context, pid, Termination::Exit(code));
            } else {
                if context.production {
                    context.terminal = if code == 0 && context.spawn.unreaped_children(1) == 0 {
                        0
                    } else {
                        2
                    };
                } else if code != um::USER_EXIT_CODES[slot] {
                    fail("exit", code);
                }
                context.user_frames[slot] = frame;
                if context.table.exit_current(id, code).is_err() {
                    fail("state", id);
                }
                if context.production {
                    serial::write_str("[RT-INIT-EXIT] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" code=");
                    serial::write_dec_u64(code);
                    serial::write_str(" dispatches=");
                    serial::write_dec_u64(context.table.entity_dispatches(id));
                    serial::write_str(" syscalls=");
                    serial::write_dec_u64(context.syscalls);
                    serial::write_str(" yields=");
                    serial::write_dec_u64(context.table.entity_yields(id));
                    serial::write_str(if context.terminal == 0 {
                        " terminal=clean\r\n"
                    } else {
                        " terminal=fail\r\n"
                    });
                }
            }
        }
        SYS_WRITE if context.production => {
            // NV-03: write is IPC to the console service,
            // except the console service itself, whose
            // write is the serial output path it owns.
            let len = frame.rsi;
            let grants = context.spawn.grants_of(pid);
            let is_console = context.ipc.receiver_live(CHAN_CONSOLE_OUT)
                && context.ipc.receiver(CHAN_CONSOLE_OUT) == pid;
            if len == 0 || len > IPC_MSG_BYTES as u64 {
                context.write_einval += 1;
                frame.rax = (-EINVAL) as u64;
            } else if let Some(buffer) = copyin128(context, root, frame.rdi, len) {
                let bytes = &buffer[..len as usize];
                if is_console {
                    serial::write_bytes(bytes);
                    serial::write_str("[RT-CONSOLE-OUT] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" len=");
                    serial::write_dec_u64(len);
                    serial::write_str(" checksum=");
                    serial::write_hex_u64(checksum_fnv1a64(bytes));
                    serial::write_str("\r\n");
                    context.console_out_msgs += 1;
                    context.console_out_bytes += len;
                    frame.rax = len;
                } else {
                    match context.ipc.console_write(pid, grants, bytes) {
                        Ok(wake) => {
                            record_ipc_send(pid, CHAN_CONSOLE_OUT, bytes, "write");
                            if pid == 1 {
                                serial::write_str("[RT-INIT-WRITE] pid=1 len=");
                                serial::write_dec_u64(len);
                                serial::write_str(" checksum=");
                                serial::write_hex_u64(checksum_fnv1a64(bytes));
                                serial::write_str("\r\n");
                                context.write_ok += 1;
                            }
                            frame.rax = len;
                            context.user_frames[slot] = frame;
                            deliver_woken(context, CHAN_CONSOLE_OUT, wake);
                            frame = context.user_frames[slot];
                        }
                        Err(IpcError::Pipe) => {
                            context.write_epipe += 1;
                            frame.rax = (-EPIPE) as u64;
                        }
                        Err(IpcError::Perm) => frame.rax = (-EPERM) as u64,
                        Err(IpcError::Again) => frame.rax = (-EAGAIN) as u64,
                        Err(_) => {
                            context.write_einval += 1;
                            frame.rax = (-EINVAL) as u64;
                        }
                    }
                }
            } else {
                context.write_efault += 1;
                frame.rax = (-EFAULT) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_YIELD => {
            frame.rax = 0;
            context.user_frames[slot] = frame;
            if context.table.yield_current(id).is_err() {
                fail("state", id);
            }
        }
        SYS_GETPID => {
            context.getpid += 1;
            if pid == 1 {
                context.init_getpid += 1;
            }
            frame.rax = pid;
            resume(context, id, slot, frame);
        }
        SYS_SLEEP => {
            let ticks = frame.rdi;
            if ticks == 0 || ticks > um::SLEEP_MAX_TICKS {
                if !context.production {
                    fail("sleep", ticks);
                }
                context.sleep_einval += 1;
                frame.rax = (-EINVAL) as u64;
                resume(context, id, slot, frame);
            } else {
                frame.rax = 0;
                context.user_frames[slot] = frame;
                let now = u64::from(exceptions::userpreempt::tick_cell());
                if context.table.sleep_current(id, now, ticks).is_err() {
                    fail("state", id);
                }
                maybe_deliver_pending_kill(context, pid);
            }
        }
        SYS_SPAWN if context.production => {
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else if frame.rdx != 0
                && context
                    .supervisor
                    .check_start(
                        frame.rdx,
                        frame.rdi,
                        frame.rsi,
                        u64::from(exceptions::userpreempt::tick_cell()),
                    )
                    .is_err()
            {
                // NV-05: supervised start refused by policy,
                // budget, backoff, order or table mismatch.
                // Classed record, no frames claimed, init
                // survives; errno distinguishes the class.
                let error = context
                    .supervisor
                    .check_start(
                        frame.rdx,
                        frame.rdi,
                        frame.rsi,
                        u64::from(exceptions::userpreempt::tick_cell()),
                    )
                    .unwrap_err();
                context.supervisor.note_reject();
                let errno = match error {
                    ServiceError::NoEnt => EINVAL,
                    ServiceError::Policy => EPERM,
                    ServiceError::Budget
                    | ServiceError::Backoff
                    | ServiceError::Busy
                    | ServiceError::Order => EAGAIN,
                };
                if errno == EAGAIN {
                    context.spawn_eagain += 1;
                }
                serial::write_str("[RT-SVC-REJECT] svc=");
                serial::write_dec_u64(frame.rdx);
                serial::write_str(" name=");
                serial::write_str(Supervisor::def(frame.rdx).map_or("unknown", |def| def.name));
                serial::write_str(" class=");
                serial::write_str(error.as_str());
                serial::write_str(" errno=");
                serial::write_dec_u64(errno as u64);
                serial::write_str(" frames=0\r\n");
                frame.rax = (-errno) as u64;
            } else {
                match context.spawn.check_spawn(frame.rdi, frame.rsi) {
                    Ok(()) => {
                        if context.pending.is_some() {
                            fail("state", pid);
                        }
                        context.pending = Some(Pending::Spawn {
                            image: frame.rdi,
                            grants: frame.rsi,
                            service: frame.rdx,
                        });
                        frame.rax = 0;
                    }
                    Err(SpawnError::NoEnt) => {
                        context.spawn_enoent += 1;
                        frame.rax = (-ENOENT) as u64;
                    }
                    Err(SpawnError::Again) => {
                        context.spawn_eagain += 1;
                        frame.rax = (-EAGAIN) as u64;
                    }
                    Err(SpawnError::InvalidGrant) => {
                        frame.rax = (-EINVAL) as u64;
                    }
                    Err(SpawnError::ReceiverBusy) => {
                        frame.rax = (-EBUSY) as u64;
                    }
                    Err(_) => fail("state", pid),
                }
            }
            resume(context, id, slot, frame);
        }
        SYS_WAIT if context.production => {
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
                resume(context, id, slot, frame);
            } else {
                match context.spawn.wait_status(1, frame.rdi) {
                    Err(_) => {
                        context.wait_echild += 1;
                        frame.rax = (-ECHILD) as u64;
                        resume(context, id, slot, frame);
                    }
                    Ok(Some(status)) => {
                        match context.spawn.reap(1, frame.rdi) {
                            Ok((reaped, child_slot, _)) if reaped == status => {
                                context.wait_ok += 1;
                                context.reaps += 1;
                                if context.pending.is_some() {
                                    fail("state", pid);
                                }
                                context.pending = Some(Pending::Reap {
                                    pid: frame.rdi,
                                    slot: child_slot,
                                    status,
                                });
                            }
                            _ => fail("state", frame.rdi),
                        }
                        frame.rax = status;
                        resume(context, id, slot, frame);
                    }
                    Ok(None) => {
                        context.waiting_for = frame.rdi;
                        context.user_frames[slot] = frame;
                        if context.table.wait_current(id).is_err() {
                            fail("state", id);
                        }
                        maybe_deliver_pending_kill(context, pid);
                    }
                }
            }
        }
        SYS_SEND if context.production => {
            let channel = frame.rdi;
            let len = frame.rdx;
            let grants = context.spawn.grants_of(pid);
            if channel >= 4 || len == 0 || len > IPC_MSG_BYTES as u64 {
                let _ = context.ipc.send(pid, grants, channel, b"");
                frame.rax = (-EINVAL) as u64;
            } else if let Some(buffer) = copyin128(context, root, frame.rsi, len) {
                match context
                    .ipc
                    .send(pid, grants, channel, &buffer[..len as usize])
                {
                    Ok(wake) => {
                        record_ipc_send(pid, channel, &buffer[..len as usize], "send");
                        if channel == CHAN_CONSOLE_IN && buffer[0] == 0xb0 {
                            record_svc_heartbeat(context, pid);
                        }
                        frame.rax = len;
                        context.user_frames[slot] = frame;
                        deliver_woken(context, channel, wake);
                        frame = context.user_frames[slot];
                    }
                    Err(IpcError::Perm) => frame.rax = (-EPERM) as u64,
                    Err(IpcError::Again) => frame.rax = (-EAGAIN) as u64,
                    Err(IpcError::Pipe) => frame.rax = (-EPIPE) as u64,
                    Err(_) => frame.rax = (-EINVAL) as u64,
                }
            } else {
                context.ipc_send_efault += 1;
                frame.rax = (-EFAULT) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_RECV if context.production => {
            let channel = frame.rdi;
            let grants = context.spawn.grants_of(pid);
            if channel >= 4 || frame.rdx != IPC_MSG_BYTES as u64 {
                context.ipc_recv_einval += 1;
                frame.rax = (-EINVAL) as u64;
                resume(context, id, slot, frame);
            } else if !recv_buffer_valid(context, root, frame.rsi) {
                context.ipc_recv_efault += 1;
                frame.rax = (-EFAULT) as u64;
                resume(context, id, slot, frame);
            } else {
                match context.ipc.recv(pid, grants, channel) {
                    Ok(message) => {
                        copyout(context, root, frame.rsi, &message.bytes[..message.len]);
                        record_ipc_recv(
                            pid,
                            channel,
                            message.sender,
                            &message.bytes[..message.len],
                        );
                        if pid == 1 && channel == CHAN_CONSOLE_IN && !context.ack_received {
                            context.ack_received = true;
                        }
                        frame.rax = message.len as u64;
                        resume(context, id, slot, frame);
                    }
                    Err(IpcError::Block) => {
                        context.recv_ptr[slot] = frame.rsi;
                        context.recv_chan[slot] = channel;
                        context.ipc.note_blocked(pid, channel);
                        if pid == 1 && channel == CHAN_CONSOLE_IN && context.ack_received {
                            context.input_armed = true;
                        }
                        context.user_frames[slot] = frame;
                        if context.table.ipc_current(id).is_err() {
                            fail("state", id);
                        }
                        maybe_deliver_pending_kill(context, pid);
                    }
                    Err(IpcError::Perm) => {
                        frame.rax = (-EPERM) as u64;
                        resume(context, id, slot, frame);
                    }
                    Err(_) => {
                        context.ipc_recv_einval += 1;
                        frame.rax = (-EINVAL) as u64;
                        resume(context, id, slot, frame);
                    }
                }
            }
        }
        SYS_SVC_STATUS if context.production => {
            // NV-05 status data source: init only, packed
            // state/restarts/starts/heartbeats/last_status.
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else {
                match context.supervisor.status_word(frame.rdi) {
                    Some(word) => {
                        let def = Supervisor::def(frame.rdi)
                            .unwrap_or_else(|| fail("svc-status", frame.rdi));
                        serial::write_str("[RT-SVC-STATUS] svc=");
                        serial::write_dec_u64(def.id);
                        serial::write_str(" name=");
                        serial::write_str(def.name);
                        serial::write_str(" state=");
                        serial::write_str(match word & 0xff {
                            0 => "idle",
                            1 => "running",
                            2 => "backoff",
                            3 => "stopped",
                            _ => "failed",
                        });
                        for (key, value) in [
                            (" starts=", (word >> 16) & 0xff),
                            (" restarts=", (word >> 8) & 0xff),
                            (" heartbeats=", (word >> 24) & 0xff),
                            (" last_status=", word >> 32),
                        ] {
                            serial::write_str(key);
                            serial::write_dec_u64(value);
                        }
                        serial::write_str("\r\n");
                        frame.rax = word;
                    }
                    None => frame.rax = (-ENOENT) as u64,
                }
            }
            resume(context, id, slot, frame);
        }
        SYS_OPCMD if context.production => {
            // NV-06 operator prompt: init parks until the
            // console line discipline completes a line;
            // poll_console_input copies, parses, records
            // and wakes it with the command code.
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
                resume(context, id, slot, frame);
            } else if frame.rsi != IPC_MSG_BYTES as u64 {
                frame.rax = (-EINVAL) as u64;
                resume(context, id, slot, frame);
            } else if !recv_buffer_valid(context, root, frame.rdi) {
                frame.rax = (-EFAULT) as u64;
                resume(context, id, slot, frame);
            } else if context.operator.power().is_some() || context.opcmd_ptr != 0 {
                frame.rax = (-EAGAIN) as u64;
                resume(context, id, slot, frame);
            } else {
                context.opcmd_ptr = frame.rdi;
                context.user_frames[slot] = frame;
                if context.table.ipc_current(id).is_err() {
                    fail("state", id);
                }
            }
        }
        SYS_KILL if context.production => {
            // NV-06 operator kill: init-only, live child
            // only. Blocked target terminates now; a
            // Ready target defers delivery to its next
            // block and init wait-blocks until then, so
            // the target syscall accounting stays exact.
            let target = frame.rdi;
            if pid != 1 || target == 1 {
                context.kill_eperm += 1;
                frame.rax = (-EPERM) as u64;
                resume(context, id, slot, frame);
            } else if !matches!(
                context.spawn.entry(target),
                Some(entry) if entry.parent == 1 && entry.state == SpawnState::Live
            ) {
                context.kill_esrch += 1;
                frame.rax = (-ESRCH) as u64;
                resume(context, id, slot, frame);
            } else {
                let target_slot = match context.slot_pid.iter().position(|&p| p == target) {
                    Some(target_slot) => target_slot,
                    None => fail("kill", target),
                };
                let target_entity = context.table.workers() + 1 + target_slot as u64;
                if context.table.state(target_entity) == Some(um::EntityState::Blocked) {
                    deliver_operator_kill(context, target, "immediate");
                    frame.rax = 0;
                    resume(context, id, slot, frame);
                } else {
                    if context.kill_pending != 0 {
                        fail("kill", target);
                    }
                    context.kill_pending = target;
                    context.user_frames[slot] = frame;
                    if context.table.wait_current(id).is_err() {
                        fail("state", id);
                    }
                }
            }
        }
        SYS_POWER if context.production => {
            // NV-06 power request: record the request and
            // the reverse-order service stop; init then
            // stops the console service and exits clean,
            // and the mechanism runs in finalize after
            // the controlled tick stop (debug-exit for
            // shutdown, keyboard reset pulse for reboot).
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else if frame.rdi != POWER_SHUTDOWN && frame.rdi != POWER_REBOOT {
                frame.rax = (-EINVAL) as u64;
            } else if !context.supervisor.all_terminal() {
                frame.rax = (-EBUSY) as u64;
            } else if !context.operator.note_power(frame.rdi) {
                frame.rax = (-EAGAIN) as u64;
            } else {
                serial::write_str("[RT-POWER] request=");
                serial::write_str(if frame.rdi == POWER_SHUTDOWN {
                    "shutdown mechanism=debug-exit port=0x501"
                } else {
                    "reboot mechanism=keyboard-reset port=0x64"
                });
                serial::write_str(" deferred=finalize\r\n");
                // Stop services in reverse start order:
                // supervised services are already terminal
                // (checked above); the console service is
                // stopped next by init over IPC.
                for (step, svc) in [(1u64, 4u64), (2, 3), (3, 2), (4, 1)] {
                    let def = Supervisor::def(svc).unwrap_or_else(|| fail("power", svc));
                    serial::write_str("[RT-POWER-STOP] step=");
                    serial::write_dec_u64(step);
                    serial::write_str(" svc=");
                    serial::write_dec_u64(svc);
                    serial::write_str(" name=");
                    serial::write_str(def.name);
                    serial::write_str(" state=");
                    serial::write_str(
                        context
                            .supervisor
                            .state(svc)
                            .map_or("unknown", |state| state.as_str()),
                    );
                    serial::write_str(" class=already-terminal\r\n");
                }
                // NV-07: flush storage in the stop
                // sequence, after the supervised services
                // and before the console stop.
                if !store_execute(
                    &mut context.store_dev,
                    &mut context.store_queue,
                    crate::storage::BlockOp::Flush,
                    0,
                    None,
                    None,
                ) {
                    fail("store-flush", context.store.record.seq);
                }
                context.store.flushes += 1;
                serial::write_str("[RT-STORE-FLUSH] seq=");
                serial::write_dec_u64(context.store.record.seq);
                serial::write_str(" boot_count=");
                serial::write_dec_u64(context.store.record.boot_count);
                serial::write_str(" class=power-stop\r\n");
                serial::write_str("[RT-POWER-STOP] step=6 svc=0 name=console pid=");
                serial::write_dec_u64(context.ipc.receiver(CHAN_CONSOLE_OUT));
                serial::write_str(" state=running class=stop-next\r\n");
                frame.rax = 0;
            }
            resume(context, id, slot, frame);
        }
        SYS_STORE if context.production => {
            // NV-07 note storage: init-only. Write copies
            // the note in, appends a CRC record to the
            // next slot and flushes before returning;
            // read copies the mounted note out (loaded
            // from disk at boot, updated on write) or
            // -ENOENT when no note is stored.
            let op = frame.rdi;
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else if op == STORE_WRITE_NOTE {
                let len = frame.rdx;
                if len == 0 || len > crate::storage::NOTE_MAX_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    check_queue();
                    exceptions::userpreempt::clear_need_resched();
                    // SAFETY: dispatcher continuation, as
                    // at the end of this handler.
                    unsafe { zyros_uproc_return_to_dispatcher() }
                }
                match copyin128(context, root, frame.rsi, len) {
                    Some(buffer) if crate::storage::note_is_valid(&buffer[..len as usize]) => {
                        let note = &buffer[..len as usize];
                        let Some(record) = context.store.note_record(note) else {
                            fail("store-note", len);
                        };
                        // Split the context borrow: the
                        // device, queue and state are
                        // disjoint fields.
                        let UnifiedContext {
                            store_dev,
                            store_queue,
                            store,
                            ..
                        } = &mut *context;
                        if !store_append(store_dev, store_queue, store, record) {
                            fail("store-write", record.seq);
                        }
                        context.store.writes += 1;
                        serial::write_str("[RT-STORE-WRITE] seq=");
                        serial::write_dec_u64(context.store.record.seq);
                        serial::write_str(" boot_count=");
                        serial::write_dec_u64(context.store.record.boot_count);
                        serial::write_str(" note_len=");
                        serial::write_dec_u64(len);
                        serial::write_str(" checksum=");
                        serial::write_hex_u64(checksum_fnv1a64(note));
                        serial::write_str(" flushed=1\r\n");
                        frame.rax = len;
                    }
                    Some(_) => frame.rax = (-EINVAL) as u64,
                    None => frame.rax = (-EFAULT) as u64,
                }
            } else if op == STORE_READ_NOTE {
                if frame.rdx != crate::storage::NOTE_MAX_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                } else if !recv_buffer_valid(context, root, frame.rsi) {
                    frame.rax = (-EFAULT) as u64;
                } else {
                    context.store.reads += 1;
                    let note_len = context.store.record.note_len;
                    if note_len == 0 {
                        serial::write_str("[RT-STORE-READ] result=empty seq=");
                        serial::write_dec_u64(context.store.record.seq);
                        serial::write_str(" boot_count=");
                        serial::write_dec_u64(context.store.record.boot_count);
                        serial::write_str(" note_len=0\r\n");
                        frame.rax = (-ENOENT) as u64;
                    } else {
                        let mut note = [0u8; crate::storage::NOTE_MAX_BYTES];
                        note[..note_len].copy_from_slice(context.store.record.note_bytes());
                        copyout(context, root, frame.rsi, &note[..note_len]);
                        serial::write_str("[RT-STORE-READ] result=ok seq=");
                        serial::write_dec_u64(context.store.record.seq);
                        serial::write_str(" boot_count=");
                        serial::write_dec_u64(context.store.record.boot_count);
                        serial::write_str(" note_len=");
                        serial::write_dec_u64(note_len as u64);
                        serial::write_str(" checksum=");
                        serial::write_hex_u64(checksum_fnv1a64(&note[..note_len]));
                        serial::write_str("\r\n");
                        frame.rax = note_len as u64;
                    }
                }
            } else {
                frame.rax = (-EINVAL) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_NODE if context.production => {
            // NV-08 health: init-only. Sample the tick
            // once; the record and the console line carry
            // the same stamp, so freshness age is 0 by
            // construction at the sample instant.
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else if frame.rsi != IPC_MSG_BYTES as u64 {
                frame.rax = (-EINVAL) as u64;
            } else if !recv_buffer_valid(context, root, frame.rdi) {
                frame.rax = (-EFAULT) as u64;
            } else {
                let now = u64::from(exceptions::userpreempt::tick_cell());
                let mut services = [(crate::process::ServiceState::Idle, 0u64); 4];
                for (index, svc) in services.iter_mut().enumerate() {
                    let (state, _starts, restarts) = context
                        .supervisor
                        .service_health(index as u64 + 1)
                        .unwrap_or_else(|| fail("node-health", index as u64));
                    *svc = (state, restarts);
                }
                let (line, len) = format_health_line(
                    context.store.record.node_id,
                    context.store.record.boot_count,
                    now,
                    services,
                    context.ram_frames,
                );
                copyout(context, root, frame.rdi, &line[..len]);
                context.node_health_queries += 1;
                serial::write_str("[RT-HEALTH] id=");
                serial::write_hex_u64(context.store.record.node_id);
                serial::write_str(" boot_count=");
                serial::write_dec_u64(context.store.record.boot_count);
                serial::write_str(" uptime_ticks=");
                serial::write_dec_u64(now);
                serial::write_str(" sampled_tick=");
                serial::write_dec_u64(now);
                serial::write_str(" age_ticks=0 svc=");
                for (index, (state, restarts)) in services.iter().enumerate() {
                    if index > 0 {
                        serial::write_str(",");
                    }
                    serial::write_str(state.as_str());
                    serial::write_str("/");
                    serial::write_dec_u64(*restarts);
                }
                serial::write_str(" cpu=1 ram_frames=");
                serial::write_dec_u64(context.ram_frames);
                serial::write_str(" dev=blk,com1,lapic\r\n");
                frame.rax = len as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_SEND if context.production => {
            // NW-02 frame pipe TX: only the GRANT_NET
            // holder (the future net service) may send;
            // init and every other process get -EPERM,
            // probed in the script. Grant is checked
            // before any argument validation.
            let grants = context.spawn.grants_of(pid);
            if grants & GRANT_NET == 0 {
                context.net_dev.send_eperm += 1;
                frame.rax = (-EPERM) as u64;
            } else if !context.net_dev.present() {
                frame.rax = (-ENOENT) as u64;
            } else if frame.rsi < crate::net::ETH_HEADER_BYTES as u64
                || frame.rsi > crate::net::MAX_FRAME_BYTES as u64
            {
                frame.rax = (-EINVAL) as u64;
            } else if let Some(buffer) = copyin_frame(context, root, frame.rdi, frame.rsi) {
                let len = frame.rsi;
                frame.rax = match net_tx(&mut context.net_dev, &buffer[..len as usize]) {
                    Ok(()) => len,
                    Err(()) => (-EAGAIN) as u64,
                };
            } else {
                frame.rax = (-EFAULT) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_RECV if context.production => {
            // NW-02 frame pipe RX: grant-gated like TX,
            // non-blocking (-EAGAIN when no completed
            // frame; the service polls/yields).
            let grants = context.spawn.grants_of(pid);
            if grants & GRANT_NET == 0 {
                context.net_dev.recv_eperm += 1;
                frame.rax = (-EPERM) as u64;
                if context.net_dev.send_eperm == 1 && context.net_dev.recv_eperm == 1 {
                    // Scripted probe pair complete
                    // (init net_send + net_recv without
                    // the grant): one exact record.
                    serial::write_str("[RT-NET-PROBE] status_word=");
                    serial::write_hex_u64(net_status_word(
                        context.net_dev.present(),
                        context.net_dev.tx_frames,
                        context.net_dev.rx_frames,
                        context.net_dev.drops,
                    ));
                    serial::write_str(" net_send_eperm=");
                    serial::write_dec_u64(context.net_dev.send_eperm);
                    serial::write_str(" net_recv_eperm=");
                    serial::write_dec_u64(context.net_dev.recv_eperm);
                    serial::write_str(" grant=none\r\n");
                }
            } else if !context.net_dev.present() {
                frame.rax = (-ENOENT) as u64;
            } else if frame.rsi != crate::net::MAX_FRAME_BYTES as u64 {
                frame.rax = (-EINVAL) as u64;
            } else if !frame_buffer_valid(context, root, frame.rdi) {
                frame.rax = (-EFAULT) as u64;
            } else {
                let mut buffer = [0u8; crate::net::MAX_FRAME_BYTES];
                match net_rx(&mut context.net_dev, &mut buffer) {
                    Ok(len) => {
                        copyout(context, root, frame.rdi, &buffer[..len]);
                        frame.rax = len as u64;
                    }
                    Err(()) => frame.rax = (-EAGAIN) as u64,
                }
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_STATUS if context.production => {
            // NW-02 status: init-only packed counters;
            // absent NIC packs present=0, never an
            // error, so the demo passes without a NIC.
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else {
                context.net_dev.status_queries += 1;
                frame.rax = net_status_word(
                    context.net_dev.present(),
                    context.net_dev.tx_frames,
                    context.net_dev.rx_frames,
                    context.net_dev.drops,
                );
            }
            resume(context, id, slot, frame);
        }
        _ => {
            context.enosys += 1;
            frame.rax = (-ENOSYS) as u64;
            resume(context, id, slot, frame);
        }
    }
    check_queue();
    exceptions::userpreempt::clear_need_resched();
    // SAFETY: dispatcher continuation saved by the entry
    // trampoline for this dispatch; frame saved above or
    // terminal. EOI discipline is the tick path's, untouched.
    unsafe { zyros_uproc_return_to_dispatcher() }
}
