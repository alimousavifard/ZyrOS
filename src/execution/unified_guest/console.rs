// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
/// Select the input source for the entire boot. Never splice serial bytes into a test.
fn script() -> Option<&'static [u8]> {
    if cfg!(zyros_demo) {
        Some(CONSOLE_INJECTED)
    } else if cfg!(zyros_reboot) {
        Some(b"reboot\r")
    } else if cfg!(zyros_shutdown) {
        Some(b"shutdown\r")
    } else {
        None
    }
}
/// PERF-06 (ADR-103): send one flushed echo batch as a
/// single console-out IPC message, waking the console
/// service exactly once for the whole burst.
fn send_echo_batch(context: &mut UnifiedContext, batch: ([u8; IPC_MSG_BYTES], usize)) {
    let (bytes, len) = batch;
    let wake = match context.ipc.kernel_send(CHAN_CONSOLE_OUT, &bytes[..len]) {
        Ok(wake) => wake,
        Err(_) => {
            // STB-02 (ADR-109): echo is advisory output.
            // A full console-out queue or a dead console
            // receiver rejects this one echo batch
            // (drop + count + record); operator input,
            // line delivery and every service continue.
            // The batch is not retried, so a wedged
            // console cannot back-pressure the dispatcher.
            record_contained(
                context,
                "console-echo",
                crate::unified::RecoveryAction::RejectRequest,
                len as u64,
            );
            return;
        }
    };
    record_ipc_send(0, CHAN_CONSOLE_OUT, &bytes[..len], "input", 0, 0);
    deliver_woken(context, CHAN_CONSOLE_OUT, wake);
}

fn flush_echo(context: &mut UnifiedContext) {
    if let Some(batch) = context.echo_batch.take() {
        send_echo_batch(context, batch);
    }
}

/// Input bytes consumed per dispatcher pass at most, so
/// a pasted burst cannot monopolize the dispatcher or
/// overrun the bounded console-out queue: a full batch
/// flushes and the poll returns, leaving the rest of
/// the burst for the next pass.
const ECHO_BURST_BYTES: usize = 192;

pub(super) fn poll_console_input(context: &mut UnifiedContext) {
    if !context.production {
        return;
    }
    context.console_polls += 1;

    let waiting_for_line = if cfg!(zyros_demo) && context.console_lines == 0 {
        context.input_armed
    } else {
        context.opcmd_ptr != 0
    };
    if !waiting_for_line {
        return;
    }
    if context.ipc.queue_len(CHAN_CONSOLE_OUT) != 0 {
        return;
    }
    // PERF-06 ordering (ADR-103): an empty queue is not
    // drained -- the console service may hold a received
    // reply it has not written yet. Batched input now
    // consumes a whole line in one pass, so without this
    // gate the next [RT-OP-CMD] could be recorded before
    // the previous reply reaches the serial stream (CI
    // #494 demo replay). Consume input only once the
    // console receiver is parked in recv again, i.e.
    // echo and reply are fully output; this restores the
    // ordering byte-wise echo used to pace implicitly.
    let console_pid = context.ipc.receiver(CHAN_CONSOLE_OUT);
    if console_pid != 0 && context.ipc.blocked_receiver(CHAN_CONSOLE_OUT) != console_pid {
        return;
    }
    #[cfg(zyros_keyboard)]
    if !context.keyboard.armed {
        if context.keyboard.arm(crate::arch::x86_64::port_io::port_in8) {
            serial::write_str("[INFO] Keyboard ready: PS/2 set 1, US layout\r\n");
        }
        return;
    }
    // PERF-06: consume the whole available burst,
    // coalescing echo into one bounded batch flushed
    // at safe points only (line completion, full
    // batch, burst bound, or input exhausted -- a lone
    // typed byte still echoes immediately).
    #[cfg(zyros_keyboard)]
    let mut scans = crate::drivers::ps2::SCAN_BUDGET;
    let mut consumed = 0usize;
    loop {
        let byte = match script() {
            Some(bytes) => {
                let Some(&byte) = bytes.get(context.injected_index) else {
                    flush_echo(context);
                    return;
                };
                context.injected_index += 1;
                context.injected_bytes += 1;
                byte
            }
            #[cfg(zyros_keyboard)]
            None => {
                use crate::drivers::ps2::Event;
                match context
                    .keyboard
                    .poll(&mut scans, crate::arch::x86_64::port_io::port_in8)
                {
                    Event::Byte(byte) => byte,
                    Event::Pending => {
                        flush_echo(context);
                        return;
                    }
                    Event::Cancel => {
                        context.line.reset();
                        flush_echo(context);
                        serial::write_str("\r\n[WARN] Keyboard line cancelled\r\n");
                        return;
                    }
                }
            }
            #[cfg(not(zyros_keyboard))]
            None => {
                let Some(byte) = serial::read_byte_nonblocking() else {
                    flush_echo(context);
                    return;
                };
                context.serial_bytes += 1;
                byte
            }
        };
        consumed += 1;
        match context.line.feed(byte) {
            LineEvent::Ignored => {}
            LineEvent::Echo(bytes, len) => {
                // USR-04: a secret (password) line is
                // never echoed.
                if context.secret_next_line {
                    continue;
                }
                if let Some(batch) = context.echo_batch.push(&bytes[..len]) {
                    send_echo_batch(context, batch);
                    return;
                }
            }
            LineEvent::Complete => {
                let secret = context.secret_next_line;
                context.secret_next_line = false;
                if let Some(batch) = context.echo_batch.push(b"\r\n") {
                    send_echo_batch(context, batch);
                }
                flush_echo(context);
                let mut line_bytes = [0u8; IPC_MSG_BYTES];
                let line_len = context.line.line().len();
                line_bytes[..line_len].copy_from_slice(context.line.line());
                context.line.reset();
                context.console_line_len = line_len as u64;
                context.console_lines += 1;
                serial::write_str("[RT-CONSOLE-LINE] seq=");
                serial::write_dec_u64(context.console_lines);
                if secret {
                    // USR-04: no length, no checksum:
                    // nothing about the password is
                    // logged.
                    serial::write_str(" class=secret");
                } else {
                    serial::write_str(" len=");
                    serial::write_dec_u64(line_len as u64);
                    serial::write_str(" checksum=");
                    serial::write_hex_u64(checksum_fnv1a64(&line_bytes[..line_len]));
                }
                serial::write_str(" source=");
                serial::write_str(if cfg!(zyros_keyboard) {
                    "ps2"
                } else if context.serial_bytes == 0 {
                    "injected"
                } else if context.injected_bytes == 0 {
                    "serial"
                } else {
                    "mixed"
                });
                serial::write_str(" injected_bytes=");
                serial::write_dec_u64(context.injected_bytes);
                serial::write_str(" serial_bytes=");
                serial::write_dec_u64(context.serial_bytes);
                #[cfg(zyros_keyboard)]
                {
                    serial::write_str(" keyboard_bytes=");
                    serial::write_dec_u64(context.keyboard.bytes);
                }
                serial::write_str("\r\n");
                if cfg!(zyros_demo) && context.console_lines == 1 {
                    // NV-03 first line: IPC to init on
                    // channel 1, exactly as before.
                    if line_len > 0 {
                        let wake = match context
                            .ipc
                            .kernel_send(CHAN_CONSOLE_IN, &line_bytes[..line_len])
                        {
                            Ok(wake) => wake,
                            Err(_) => {
                                // REC-01: first-line IPC
                                // refused (full/dead inbox):
                                // drop the one line classed
                                // instead of halting.
                                record_contained(
                                    context,
                                    "console-line",
                                    crate::unified::RecoveryAction::RejectRequest,
                                    line_len as u64,
                                );
                                return;
                            }
                        };
                        record_ipc_send(0, CHAN_CONSOLE_IN, &line_bytes[..line_len], "input", 0, 0);
                        deliver_woken(context, CHAN_CONSOLE_IN, wake);
                    }
                } else {
                    // NV-06 operator line: copy into the
                    // parked opcmd buffer, parse with the
                    // pure model, record, wake init with the
                    // command code (or -EINVAL unknown/empty).
                    let ptr = context.opcmd_ptr;
                    if ptr == 0 {
                        // STB-02 (ADR-109): no init receiver
                        // is parked for this line, so there
                        // is nobody to deliver to. Refuse
                        // the one line (count + record) and
                        // keep polling; the operator can
                        // retype once init parks again.
                        record_contained(
                            context,
                            "opcmd",
                            crate::unified::RecoveryAction::RejectRequest,
                            line_len as u64,
                        );
                        return;
                    }
                    context.opcmd_ptr = 0;
                    // Zero-padded full frame: init scans for
                    // the NUL terminator to size `write note`
                    // text (NV-07).
                    let input = crate::process::operator_line(&line_bytes[..line_len]);
                    let parsed = if secret {
                        crate::process::OperatorCommand::SecretLine
                    } else {
                        parse_operator_command(input)
                    };
                    // FIX-08 (ADR-113): net requests while
                    // netsvc is not running are answered
                    // `net: stopped` from live supervisor
                    // state instead of being sent to a
                    // service that cannot reply (which
                    // faulted init on the EPIPE/timeout).
                    let command = if matches!(
                        parsed,
                        crate::process::OperatorCommand::NetStatus
                            | crate::process::OperatorCommand::Ping
                            | crate::process::OperatorCommand::Udp
                            | crate::process::OperatorCommand::KillNet
                            | crate::process::OperatorCommand::Fabric
                            | crate::process::OperatorCommand::TcpServer
                            | crate::process::OperatorCommand::TcpClient
                            | crate::process::OperatorCommand::Dhcp
                            | crate::process::OperatorCommand::Dns
                    ) && context
                        .supervisor
                        .service_health(4)
                        .map(|(state, _, _)| state)
                        != Some(crate::process::ServiceState::Running)
                    {
                        crate::process::OperatorCommand::NetStopped
                    } else {
                        parsed
                    };
                    let mut canonical = [0u8; IPC_MSG_BYTES];
                    canonical[..input.len()].copy_from_slice(input);
                    if !context.operator.note_command(command) {
                        // STB-02 (ADR-109): a power request
                        // is already recorded, so this line
                        // arrived after the final command.
                        // Refuse it without writing init's
                        // buffer or waking init; shutdown
                        // already in progress continues.
                        record_contained(
                            context,
                            "opcmd",
                            crate::unified::RecoveryAction::RejectRequest,
                            command.code(),
                        );
                        return;
                    }
                    copyout(context, context.user_roots[0], ptr, &canonical);
                    if secret {
                        canonical.fill(0);
                        line_bytes.fill(0);
                        core::hint::black_box(&canonical);
                        core::hint::black_box(&line_bytes);
                    }
                    serial::write_str("[RT-OP-CMD] seq=");
                    serial::write_dec_u64(context.operator.commands());
                    serial::write_str(" cmd=");
                    serial::write_str(command.as_str());
                    if secret {
                        serial::write_str(" class=secret");
                    } else {
                        serial::write_str(" len=");
                        serial::write_dec_u64(line_len as u64);
                        serial::write_str(" checksum=");
                        serial::write_hex_u64(checksum_fnv1a64(&line_bytes[..line_len]));
                    }
                    serial::write_str(" result=");
                    if command.is_known() {
                        serial::write_dec_u64(command.code());
                    } else {
                        serial::write_str("einval");
                    }
                    serial::write_str("\r\n");
                    context.user_frames[0].rax = if command.is_known() {
                        command.code()
                    } else {
                        (-EINVAL) as u64
                    };
                    let init_id = context.table.workers() + 1;
                    if context.table.wake_ipc(init_id).is_err() {
                        fail("opcmd", init_id);
                    }
                }
                return;
            }
        }
        if consumed >= ECHO_BURST_BYTES {
            flush_echo(context);
            return;
        }
    }
}
