// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
/// Console input step, run by the boot dispatcher before
/// each dispatch (production only): poll COM1 (counted);
/// consume one byte only while init is parked waiting for
/// that line -- the NV-03 first-line recv, then each
/// NV-06 `opcmd` prompt -- and the console-out queue is
/// empty (echo can never overflow). A real serial byte is
/// preferred; otherwise one deterministic injected byte,
/// labelled as such. Echo goes through IPC to the console
/// service; the first completed line goes to init on
/// channel 1, later lines are copied into the parked
/// opcmd buffer, parsed, recorded and returned as a
/// command code (ack-based script, never sleep-based).
pub(super) fn poll_console_input(context: &mut UnifiedContext) {
    if !context.production {
        return;
    }
    context.console_polls += 1;
    let ready = serial::data_ready();
    let waiting_for_line = if context.console_lines == 0 {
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
    let byte = if ready {
        match serial::read_byte_nonblocking() {
            Some(byte) => {
                context.serial_bytes += 1;
                byte
            }
            None => return,
        }
    } else if context.injected_index < CONSOLE_INJECTED.len() {
        let byte = CONSOLE_INJECTED[context.injected_index];
        context.injected_index += 1;
        context.injected_bytes += 1;
        byte
    } else {
        return;
    };
    match context.line.feed(byte) {
        LineEvent::Ignored => {}
        LineEvent::Echo(bytes, len) => {
            let wake = match context.ipc.kernel_send(CHAN_CONSOLE_OUT, &bytes[..len]) {
                Ok(wake) => wake,
                Err(_) => fail("console-echo", byte as u64),
            };
            record_ipc_send(0, CHAN_CONSOLE_OUT, &bytes[..len], "input");
            deliver_woken(context, CHAN_CONSOLE_OUT, wake);
        }
        LineEvent::Complete => {
            let wake = match context.ipc.kernel_send(CHAN_CONSOLE_OUT, b"\r\n") {
                Ok(wake) => wake,
                Err(_) => fail("console-echo", byte as u64),
            };
            record_ipc_send(0, CHAN_CONSOLE_OUT, b"\r\n", "input");
            deliver_woken(context, CHAN_CONSOLE_OUT, wake);
            let mut line_bytes = [0u8; IPC_MSG_BYTES];
            let line_len = context.line.line().len();
            line_bytes[..line_len].copy_from_slice(context.line.line());
            context.line.reset();
            context.console_line_len = line_len as u64;
            context.console_lines += 1;
            serial::write_str("[RT-CONSOLE-LINE] seq=");
            serial::write_dec_u64(context.console_lines);
            serial::write_str(" len=");
            serial::write_dec_u64(line_len as u64);
            serial::write_str(" checksum=");
            serial::write_hex_u64(checksum_fnv1a64(&line_bytes[..line_len]));
            serial::write_str(" source=");
            serial::write_str(if context.serial_bytes == 0 {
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
            serial::write_str("\r\n");
            if context.console_lines == 1 {
                // NV-03 first line: IPC to init on
                // channel 1, exactly as before.
                if line_len > 0 {
                    let wake = match context
                        .ipc
                        .kernel_send(CHAN_CONSOLE_IN, &line_bytes[..line_len])
                    {
                        Ok(wake) => wake,
                        Err(_) => fail("console-line", line_len as u64),
                    };
                    record_ipc_send(0, CHAN_CONSOLE_IN, &line_bytes[..line_len], "input");
                    deliver_woken(context, CHAN_CONSOLE_IN, wake);
                }
            } else {
                // NV-06 operator line: copy into the
                // parked opcmd buffer, parse with the
                // pure model, record, wake init with the
                // command code (or -EINVAL unknown/empty).
                let ptr = context.opcmd_ptr;
                if ptr == 0 {
                    fail("opcmd", line_len as u64);
                }
                context.opcmd_ptr = 0;
                // Zero-padded full frame: init scans for
                // the NUL terminator to size `write note`
                // text (NV-07).
                copyout(context, context.user_roots[0], ptr, &line_bytes);
                let command = parse_operator_command(&line_bytes[..line_len]);
                if !context.operator.note_command(command) {
                    fail("opcmd", command.code());
                }
                serial::write_str("[RT-OP-CMD] seq=");
                serial::write_dec_u64(context.operator.commands());
                serial::write_str(" cmd=");
                serial::write_str(command.as_str());
                serial::write_str(" len=");
                serial::write_dec_u64(line_len as u64);
                serial::write_str(" checksum=");
                serial::write_hex_u64(checksum_fnv1a64(&line_bytes[..line_len]));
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
        }
    }
}
