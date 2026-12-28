// SPDX-License-Identifier: MIT OR Apache-2.0
//! Extra assertions for the scripted Node v0 integration trace.
use super::*;
pub(super) fn verify(context: &UnifiedContext, ticks: u64) {
    let table = &context.table;
    let clean = table.is_clean_production(ticks, context.net_dev.present())
        && context.getpid == 32
        && context.init_syscalls == um::PROD_INIT_SYSCALLS_TOTAL
        && context.syscalls
            == if context.net_dev.present() {
                um::PROD_SYSCALLS_TOTAL
            } else {
                um::PROD_SYSCALLS_TOTAL_ABSENT
            }
        && context.spawn_ok == 31
        && context.spawn_enoent == 1
        && context.spawn_eagain == 2
        && context.wait_ok == 31
        && context.wait_echild == 1
        && context.reaps == 31
        && context.child_exits == 23
        && context.child_kills == 8
        && context.enosys == 1
        && context.write_ok == 19
        && context.write_efault == 1
        && context.write_einval == 0
        && context.write_epipe == 1
        && context.sleep_einval == 0
        && context.init_faults == 0
        && context.ipc.send_ok() == 93
        && context.ipc.recv_ok() == 133
        && context.ipc.kernel_sends() == 18
        && context.ipc.send_eagain() == 1
        && context.ipc.send_epipe() == 1
        && context.ipc.send_eperm() == 1
        && context.ipc.send_einval() == 2
        && context.ipc_send_efault == 1
        && context.ipc_recv_efault == 1
        && context.ipc_recv_einval == 1
        && context.ipc.all_queues_empty()
        && context.console_out_msgs == 39
        && ((context.store.note_at_boot && context.console_out_bytes == 1007)
            || (!context.store.note_at_boot && context.console_out_bytes == 1001)
            || (context.store.io_failures == 1 && context.console_out_bytes < 1001))
        && context.console_line_len == 8
        && context.console_lines == 17
        && context.echo_batch.batches() == 17
        && context.echo_batch.bytes() == 172
        && context.injected_bytes == CONSOLE_INJECTED.len() as u64
        && context.serial_bytes == 0
        && context.console_polls > 0
        && context.operator.commands() == 16
        && context.operator.unknown() == 1
        && context.operator.kills() == 4
        && context.operator.power() == Some(POWER_SHUTDOWN)
        && context.kill_esrch == 1
        && context.kill_eperm == 1
        && context.kill_pending == 0
        && context.opcmd_ptr == 0
        && context.elf_loads == 6
        && context.elf_rejects == 2
        && context.supervisor.starts() == 9
        && context.supervisor.restarts() == 4
        && context.supervisor.failed() == 2
        && context.supervisor.stopped() == 3
        && context.supervisor.heartbeats() == 1
        && context.supervisor.rejects() == 2
        && context.supervisor.status_queries() == 8
        && context.supervisor.all_terminal()
        && context.store_dev.present()
        && context.store.record.boot_count >= 1
        && ((context.store.io_failures == 0
            && context.store.record.seq > context.store.record.boot_count
            && context.store.record.seq <= 2 * context.store.record.boot_count
            && context.store.record.note_len == 11
            && context.store.record.note_bytes() == b"hello-zyros"
            && context.store.writes == 1
            && context.store.flushes == 3
            && context.store_queue.submitted() == 21
            && context.store_queue.completed() == 21
            && context.store_queue.abandoned() == 0)
            // REC-01 degraded demo shape (storage fault
            // injection): the note write/flush failed
            // contained, nothing was acknowledged or
            // committed, and the demo still shut down
            // clean. Exact degraded accounting.
            || (context.store.io_failures == 1
                && context.store.record.seq == context.store.record.boot_count
                && context.store.record.note_len == 0
                && context.store.writes <= 1
                && context.store.flushes == 2
                && (20..=21).contains(&context.store_queue.submitted())
                && context.store_queue.completed()
                    == context.store_queue.submitted() - 1
                && context.store_queue.abandoned() == 1))
        && context.store.reads == 2
        && context.store_queue.refused() == 0
        && context.store_queue.is_empty()
        && context.store.record.node_id != 0
        && context.node_health_queries == 1
        && context.net_dev.send_eperm == 1
        && context.net_dev.recv_eperm == 1
        && context.net_dev.mac_eperm == 0
        && context.net_dev.status_queries == 4
        && context.net_dev.mac_queries == 2
        && context.net_dev.drops == 0
        && context.net_recv_pid == 0
        && ((context.net_dev.present()
            && context.net_dev.tx_frames == 21
            && context.net_dev.rx_frames == 27)
            || (!context.net_dev.present()
                && context.net_dev.tx_frames == 0
                && context.net_dev.rx_frames == 0))
        && context.ram_frames > 0;
    if !clean {
        // Classed detail per failed exact total, so a
        // count drift names its counter in the record.
        for (ok, code) in [
            (
                table.is_clean_production(ticks, context.net_dev.present()),
                1u64,
            ),
            (
                table.net_switches() == if context.net_dev.present() { 26 } else { 0 },
                25,
            ),
            (table.net_wakes() == table.net_switches(), 26),
            (table.killed_nonrunning() == 4, 27),
            (
                table.resumes()
                    + table.wait_switches()
                    + table.ipc_switches()
                    + table.net_switches()
                    == if context.net_dev.present() {
                        um::PROD_RESUMES_PLUS_WAIT_BLOCKS
                    } else {
                        um::PROD_RESUMES_PLUS_WAIT_BLOCKS_ABSENT
                    },
                28,
            ),
            (table.exits() == um::PROD_EXITS_TOTAL, 29),
            (context.getpid == 32, 2),
            (context.init_syscalls == um::PROD_INIT_SYSCALLS_TOTAL, 3),
            (
                context.syscalls
                    == if context.net_dev.present() {
                        um::PROD_SYSCALLS_TOTAL
                    } else {
                        um::PROD_SYSCALLS_TOTAL_ABSENT
                    },
                4,
            ),
            (
                context.spawn_ok == 31 && context.wait_ok == 31 && context.reaps == 31,
                5,
            ),
            (context.child_exits == 23 && context.child_kills == 8, 6),
            (context.write_ok == 19, 7),
            (
                context.ipc.send_ok() == 93 && context.ipc.recv_ok() == 133,
                8,
            ),
            (context.ipc.kernel_sends() == 18, 9),
            (
                context.console_out_msgs == 39
                    && ((context.store.note_at_boot && context.console_out_bytes == 1007)
                        || (!context.store.note_at_boot && context.console_out_bytes == 1001)
                        || (context.store.io_failures == 1 && context.console_out_bytes < 1001)),
                10,
            ),
            (
                context.console_lines == 17 && context.console_line_len == 8,
                11,
            ),
            (
                context.operator.commands() == 16 && context.operator.kills() == 4,
                12,
            ),
            (context.elf_loads == 6 && context.elf_rejects == 2, 13),
            (context.supervisor.status_queries() == 8, 14),
            (context.spawn_enoent == 1 && context.spawn_eagain == 2, 15),
            (context.wait_echild == 1 && context.enosys == 1, 16),
            (
                context.write_efault == 1
                    && context.write_einval == 0
                    && context.write_epipe == 1
                    && context.sleep_einval == 0
                    && context.init_faults == 0,
                17,
            ),
            (
                context.ipc.send_eagain() == 1
                    && context.ipc.send_epipe() == 1
                    && context.ipc.send_eperm() == 1
                    && context.ipc.send_einval() == 2
                    && context.ipc_send_efault == 1
                    && context.ipc_recv_efault == 1
                    && context.ipc_recv_einval == 1,
                18,
            ),
            (context.ipc.all_queues_empty(), 19),
            (
                context.injected_bytes == CONSOLE_INJECTED.len() as u64
                    && context.serial_bytes == 0
                    && context.console_polls > 0,
                20,
            ),
            (
                context.operator.unknown() == 1
                    && context.operator.power() == Some(POWER_SHUTDOWN)
                    && context.kill_esrch == 1
                    && context.kill_eperm == 1
                    && context.kill_pending == 0
                    && context.opcmd_ptr == 0,
                21,
            ),
            (
                context.store.reads == 2
                    && ((context.store.io_failures == 0
                        && context.store.writes == 1
                        && context.store.flushes == 3
                        && context.store_queue.submitted() == 21
                        && context.store.record.note_bytes() == b"hello-zyros")
                        || (context.store.io_failures == 1
                            && context.store.writes <= 1
                            && context.store.flushes == 2)),
                23,
            ),
            (
                context.net_dev.send_eperm == 1
                    && context.net_dev.recv_eperm == 1
                    && context.net_dev.mac_eperm == 0
                    && context.net_dev.status_queries == 4
                    && context.net_dev.mac_queries == 2
                    && context.net_dev.drops == 0
                    && ((context.net_dev.present()
                        && context.net_dev.tx_frames == 21
                        && context.net_dev.rx_frames == 27)
                        || (!context.net_dev.present()
                            && context.net_dev.tx_frames == 0
                            && context.net_dev.rx_frames == 0)),
                24,
            ),
            (
                context.echo_batch.batches() == 17 && context.echo_batch.bytes() == 172,
                30,
            ),
            (
                context.store_queue.completed() + context.store_queue.abandoned()
                    == context.store_queue.submitted()
                    && context.store_queue.refused() == 0
                    && context.store_queue.is_empty()
                    && context.store_dev.present()
                    && ((context.store.io_failures == 0
                        && context.store.record.note_len == 11
                        && context.store.record.seq > context.store.record.boot_count
                        && context.store.record.seq <= 2 * context.store.record.boot_count)
                        || (context.store.io_failures == 1 && context.store.record.note_len == 0)),
                31,
            ),
            (
                context.node_health_queries == 1
                    && context.net_recv_pid == 0
                    && context.ram_frames > 0
                    && context.store.record.node_id != 0
                    && context.store.record.boot_count >= 1,
                32,
            ),
            (context.console_out_msgs == 39, 33),
            (
                context.store.record.note_len == 11 || context.store.io_failures == 1,
                36,
            ),
            (
                context.operator.power() == Some(POWER_SHUTDOWN)
                    && context.kill_pending == 0
                    && context.opcmd_ptr == 0,
                35,
            ),
            (
                (context.store.record.seq > context.store.record.boot_count
                    && context.store.record.seq <= 2 * context.store.record.boot_count)
                    || context.store.io_failures == 1,
                34,
            ),
            (
                context.supervisor.starts() == 9
                    && context.supervisor.restarts() == 4
                    && context.supervisor.failed() == 2
                    && context.supervisor.stopped() == 3
                    && context.supervisor.heartbeats() == 1
                    && context.supervisor.rejects() == 2
                    && context.supervisor.all_terminal(),
                22,
            ),
            (
                context.store.io_failures == 0
                    || (context.store.writes <= 1
                        && context.store.flushes == 2
                        && context.store_queue.abandoned() == 1
                        && context.store.record.note_len == 0),
                37,
            ),
            (
                context.console_out_bytes == 1001
                    || context.console_out_bytes == 1007
                    || context.store.io_failures == 1,
                38,
            ),
            (
                context.supervisor.starts() == 9
                    && context.supervisor.restarts() == 4
                    && context.supervisor.failed() == 2
                    && context.supervisor.stopped() == 3
                    && context.supervisor.heartbeats() == 1
                    && context.supervisor.rejects() == 2
                    && context.supervisor.all_terminal(),
                39,
            ),
            (
                context.console_line_len == 8 && context.console_polls > 0,
                40,
            ),
            (
                context.store.reads == 2 && context.store.record.boot_count >= 1,
                41,
            ),
            (context.getpid == 32, 50),
            (context.init_syscalls == um::PROD_INIT_SYSCALLS_TOTAL, 51),
            (
                context.syscalls
                    == if context.net_dev.present() {
                        um::PROD_SYSCALLS_TOTAL
                    } else {
                        um::PROD_SYSCALLS_TOTAL_ABSENT
                    },
                52,
            ),
            (context.spawn_ok == 31 && context.reaps == 31, 53),
            (
                context.ipc.send_ok() == 93 && context.ipc.recv_ok() == 133,
                54,
            ),
            (context.console_out_msgs == 39, 55),
            (
                context.echo_batch.batches() == 17 && context.echo_batch.bytes() == 172,
                56,
            ),
            (context.operator.commands() == 16, 57),
            (context.elf_loads == 6 && context.elf_rejects == 2, 58),
            (
                context.store_dev.present() && context.store.record.node_id != 0,
                59,
            ),
            (
                context.node_health_queries == 1 && context.net_recv_pid == 0,
                60,
            ),
            (context.ram_frames > 0, 61),
            (context.kill_pending == 0 && context.opcmd_ptr == 0, 62),
            (
                context.store.io_failures == 0
                    || (context.store.record.seq == context.store.record.boot_count
                        && (20..=21).contains(&context.store_queue.submitted())
                        && context.store_queue.completed() == context.store_queue.submitted() - 1),
                63,
            ),
            (context.operator.power() == Some(POWER_SHUTDOWN), 64),
            (context.supervisor.all_terminal(), 65),
            (
                context.store_queue.refused() == 0 && context.store_queue.is_empty(),
                66,
            ),
        ] {
            if !ok {
                fail(
                    "accounting",
                    if code == 1 {
                        1000 + table.clean_production_fail_mask(ticks, context.net_dev.present())
                    } else {
                        code
                    },
                );
            }
        }
        fail("accounting", table.dispatches());
    }
}
