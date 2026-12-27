// SPDX-License-Identifier: MIT OR Apache-2.0
// GATE-02b embedded init blob (pid 1): getpid, write banner,
// compute with register canary + spin counter across preemptions,
// sleep(32), yield, -EFAULT and -ENOSYS probes, exit(0). Data
// slots: +0 magic, +8 pid, +16 yield counter, +24 error mask,
// +32 spin counter, +40 sleep requested, +64 banner.
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_init_blob,"ax"
    .global zyros_init_blob_start
    .type zyros_init_blob_start, @function
zyros_init_blob_start:
        mov r12d, 0x401000
        mov rbx, rsi
        mov r13, rdi
        mov r14, rsi
        mov rax, 0xc0ffee123456789a
        xor r14, rax
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        mov qword ptr [r12 + 8], rdi
        cmp r13, 1
        jne zyros_init_blob_bad
        // getpid must return 1.
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, 1
        jne zyros_init_blob_bad
        .if {DEMO}
        // PERF-02 (ADR-100): everything in this block is
        // validation evidence, never production load:
        // error probes, compute/sleep/yield script, net
        // probes, spawn/wait/cap proofs. Production and
        // diagnostic boots skip straight to starting the
        // console service below.
        // NV-03: write before the console service exists
        // -> -EPIPE (write is IPC to console, no ambient sink).
        mov eax, {SYS_WRITE}
        mov edi, 0x401040
        mov esi, 11
        int 0x80
        cmp rax, -32
        jne zyros_init_blob_bad
        // compute 24M iterations across preemptions.
        mov r15, 24000000
        call zyros_init_blob_compute
        // sleep 32 ticks, expect 0 on wake.
        mov qword ptr [r12 + 40], 32
        mov edi, 32
        call zyros_init_blob_sleep
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        // yield once, verified resume.
        inc qword ptr [r12 + 16]
        mov eax, {SYS_YIELD}
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        cmp qword ptr [r12 + 16], 1
        jne zyros_init_blob_bad
        // -EFAULT bad-pointer write, must return and continue.
        xor r15d, r15d
        mov eax, {SYS_WRITE}
        mov rdi, 0xffffffff80000000
        mov esi, 11
        int 0x80
        cmp rax, -14
        jne zyros_init_blob_bad
        or r15, 1
        // -ENOSYS unknown syscall, must return and continue.
        mov eax, 99
        int 0x80
        cmp rax, -38
        jne zyros_init_blob_bad
        or r15, 2
        mov qword ptr [r12 + 24], r15
        // NW-04 ABI v0.10 versioned net_status probes
        // (init-only): header (version 2 | present),
        // then the full 64-bit tx/rx/drops counters.
        // After the demo kernel ARP self-test tx=rx=1
        // with a NIC; serial present and absent boots
        // read zero counters (absent still passes). An
        // unknown version is -EINVAL. net_send/net_recv
        // without GRANT_NET (init never touches frames)
        // -> -EPERM. Present flag at +192, expected
        // tx/rx at +200.
        mov eax, {SYS_NET_STATUS}
        mov edi, 2
        xor esi, esi
        int 0x80
        mov rcx, rax
        and rax, 1
        mov qword ptr [r12 + 192], rax
        shr rcx, 1
        mov rax, 0x0100000000000000
        cmp rcx, rax
        jne zyros_init_blob_bad
        .if {DEMO}
        mov rax, qword ptr [r12 + 192]
        .else
        xor eax, eax
        .endif
        mov qword ptr [r12 + 200], rax
        mov eax, {SYS_NET_STATUS}
        mov edi, 2
        mov esi, 1
        int 0x80
        cmp rax, qword ptr [r12 + 200]
        jne zyros_init_blob_bad
        mov eax, {SYS_NET_STATUS}
        mov edi, 2
        mov esi, 2
        int 0x80
        cmp rax, qword ptr [r12 + 200]
        jne zyros_init_blob_bad
        mov eax, {SYS_NET_STATUS}
        mov edi, 2
        mov esi, 3
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        mov eax, {SYS_NET_STATUS}
        mov edi, 99
        xor esi, esi
        int 0x80
        cmp rax, -22
        jne zyros_init_blob_bad
        mov eax, {SYS_NET_SEND}
        lea rdi, [r12 + 768]
        mov esi, 60
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
        mov eax, {SYS_NET_RECV}
        lea rdi, [r12 + 768]
        mov esi, 1514
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        // NV-02: spawn unknown image -> -ENOENT.
        xor edx, edx
        mov eax, {SYS_SPAWN}
        mov edi, 99
        xor esi, esi
        int 0x80
        cmp rax, -2
        jne zyros_init_blob_bad
        // wait unknown pid -> -ECHILD.
        mov eax, {SYS_WAIT}
        mov edi, 999
        int 0x80
        cmp rax, -10
        jne zyros_init_blob_bad
        // 8 spawn/exit-7/wait cycles.
        mov qword ptr [r12 + 56], 8
zyros_init_blob_cycle:
        mov edi, 1
        xor esi, esi
        xor edx, edx
        mov ecx, 7
        call zyros_init_blob_spawn_wait
        dec qword ptr [r12 + 56]
        jne zyros_init_blob_cycle
        // Fault child: killed, status 256+14.
        mov edi, 2
        xor esi, esi
        xor edx, edx
        mov ecx, 270
        call zyros_init_blob_spawn_wait
        // Cap: 7 concurrent children (init + 7 = 8), next spawn
        // -> -EAGAIN, then wait all 7 for status 7.
        mov qword ptr [r12 + 56], 0
zyros_init_blob_cap_spawn:
        mov edi, 1
        xor esi, esi
        xor edx, edx
        call zyros_init_blob_spawn_child
        mov rcx, qword ptr [r12 + 56]
        mov qword ptr [r12 + rcx*8 + 128], rax
        inc rcx
        mov qword ptr [r12 + 56], rcx
        cmp rcx, 7
        jne zyros_init_blob_cap_spawn
        xor edx, edx
        mov eax, {SYS_SPAWN}
        mov edi, 1
        xor esi, esi
        int 0x80
        cmp rax, -11
        jne zyros_init_blob_bad
        mov qword ptr [r12 + 56], 0
zyros_init_blob_cap_wait:
        mov rcx, qword ptr [r12 + 56]
        mov rdi, qword ptr [r12 + rcx*8 + 128]
        mov eax, {SYS_WAIT}
        int 0x80
        cmp rax, 7
        jne zyros_init_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 7
        jne zyros_init_blob_cap_wait
        .endif
        // NV-03: spawn console service (image 3, recv grant
        // channel 0 = mask 16), then banner write is IPC to it.
        mov edi, 3
        mov esi, 16
        xor edx, edx
        call zyros_init_blob_spawn_child
        mov qword ptr [r12 + 128], rax
        mov eax, {SYS_WRITE}
        mov edi, 0x401040
        mov esi, 11
        int 0x80
        cmp rax, 11
        jne zyros_init_blob_bad
        .if {DEMO}
        // PERF-02: IPC scenarios, malformed/quota/hello ELF
        // proofs and the faultsvc/oksvc/oncesvc supervised
        // phase are validation-only. Production starts
        // netsvc directly after the console banner.
        // Fill channel 2 queue (depth 4) before its receiver
        // exists; the fifth send is -EAGAIN.
        mov qword ptr [r12 + 56], 0
zyros_init_blob_fill:
        mov rax, qword ptr [r12 + 56]
        mov byte ptr [r12 + 256], 0xf0
        mov byte ptr [r12 + 257], al
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, {SYS_SEND}
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 4
        jne zyros_init_blob_fill
        mov eax, {SYS_SEND}
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -11
        jne zyros_init_blob_bad
        // Spawn pong/consumer (image 5: send ch1+ch3, recv
        // ch2 = mask 74); it drains the fill and acks on ch1.
        mov edi, 5
        mov esi, 74
        xor edx, edx
        call zyros_init_blob_spawn_child
        mov qword ptr [r12 + 136], rax
        mov al, 0xa0
        call zyros_init_blob_recv8
        cmp byte ptr [r12 + 513], 4
        jne zyros_init_blob_bad
        // Spawn ping/producer (image 4: send ch2, recv ch3 =
        // mask 132); ping-pong + producer/consumer run, then
        // reap both with exact statuses 21/22.
        mov edi, 4
        mov esi, 132
        xor edx, edx
        call zyros_init_blob_spawn_child
        mov qword ptr [r12 + 144], rax
        mov rdi, rax
        mov eax, {SYS_WAIT}
        int 0x80
        cmp rax, 21
        jne zyros_init_blob_bad
        mov rdi, qword ptr [r12 + 136]
        mov eax, {SYS_WAIT}
        int 0x80
        cmp rax, 22
        jne zyros_init_blob_bad
        // Receiver of channel 2 is dead: send -> -EPIPE.
        mov eax, {SYS_SEND}
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -32
        jne zyros_init_blob_bad
        .if {DEMO}
        // Console input line (COM1 polling + labelled
        // injected script) arrives on channel 1: "status".
        mov eax, {SYS_RECV}
        mov edi, 1
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 6
        jne zyros_init_blob_bad
        cmp dword ptr [r12 + 512], 0x74617473
        jne zyros_init_blob_bad
        cmp word ptr [r12 + 516], 0x7375
        jne zyros_init_blob_bad
        .endif
        // NV-04: malformed ELF image 7 (RWX text) -> -EINVAL,
        // init survives; ELF workload image 6 (send grant
        // channel 0 = mask 1) writes through the console and
        // exits 42 computed.
        xor edx, edx
        mov eax, {SYS_SPAWN}
        mov edi, 7
        xor esi, esi
        int 0x80
        cmp rax, -22
        jne zyros_init_blob_bad
        mov edi, 6
        mov esi, 1
        xor edx, edx
        mov ecx, 42
        call zyros_init_blob_spawn_wait
        // AD-07: over-quota ELF image 12 -> -ENOMEM, init
        // survives, no frames claimed; then the independent
        // Rust userspace program image 11 (multi-page ELF,
        // send grant channel 0 = mask 1) writes rust-ok
        // through the console and exits 43.
        xor edx, edx
        mov eax, {SYS_SPAWN}
        mov edi, 12
        xor esi, esi
        int 0x80
        cmp rax, -12
        jne zyros_init_blob_bad
        mov edi, 11
        mov esi, 1
        xor edx, edx
        mov ecx, 43
        call zyros_init_blob_spawn_wait
        // NV-05 bounded supervised phase (ADR-090). Init is
        // the supervisor: spawn with rdx = service id, wait
        // (exit watch), sleep the table backoff, restart
        // within budget. faultsvc (svc 1, on-failure, max 2,
        // backoff 4) faults every run: 3 starts, then failed;
        // a 4th start is refused -EAGAIN and the node stays up.
        mov qword ptr [r12 + 280], 4
        mov qword ptr [r12 + 288], 8
        call zyros_init_blob_fault_all
        mov eax, {SYS_SPAWN}
        mov edi, 2
        xor esi, esi
        mov edx, 1
        int 0x80
        cmp rax, -11
        jne zyros_init_blob_bad
        // oksvc (svc 2, SVC-01 production heartbeat
        // service): spawn once and leave it running.
        // The heartbeat is kernel-consumed (never queued
        // to init), so init sleeps 64 ticks to let the
        // boot heartbeat land before the exact status
        // words below pin heartbeats=1; the 1024-tick
        // period means no second beat in the demo.
        call zyros_init_blob_spawn_ok
        mov edi, 64
        call zyros_init_blob_sleep
        // oncesvc (svc 3, never): one run exits 7, restart
        // refused -EPERM (policy-never).
        mov edi, 1
        xor esi, esi
        mov edx, 3
        mov ecx, 7
        call zyros_init_blob_spawn_wait
        mov eax, {SYS_SPAWN}
        mov edi, 1
        xor esi, esi
        mov edx, 3
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
        .endif
        // SVC-01: production starts the heartbeat
        // service before netsvc (table order); the demo
        // already started it in the supervised phase.
        .if {DEMO}
        .else
        call zyros_init_blob_spawn_ok
        .endif
        // netsvc (svc 4, NW-03): supervised ring-3 net
        // service, image 10, mask 386 (send ch1, recv ch3,
        // GRANT_NET), on-failure max 1 backoff 2. It acks
        // [0xd0, pid, present] and stays running for the
        // operator net commands; pid at +184.
        call zyros_init_blob_spawn_net
        cmp byte ptr [r12 + 514], 1
        ja zyros_init_blob_bad
        // Status data source: exact packed words (state |
        // restarts<<8 | starts<<16 | heartbeats<<24 |
        // last_status<<32). Validation only: production
        // never started svc 1-3 and must not pin their
        // words (or netsvc's, after a kill-net restart).
        .if {DEMO}
        call zyros_init_blob_svc_status_exact
        .endif
        // NV-06/NV-07/NV-08/NW-03 operator phase
        // (ADR-091/092/093/096). The boot is
        // non-terminating here: init parks in opcmd for
        // one console line at a time and executes the
        // parsed command until shutdown/reboot. Scripted
        // demo sequence: bogus, help, health, status,
        // spawn, kill, net status, ping, udp, kill net,
        // ping, udp, read note, write note hello-zyros,
        // read note,
        // shutdown. Serial takes the same commands live.
zyros_init_blob_op_loop:
        mov eax, {SYS_OPCMD}
        lea rdi, [r12 + 512]
        mov esi, 128
        int 0x80
        cmp rax, -22
        je zyros_init_blob_op_unknown
        cmp rax, 14
        jae zyros_init_blob_op_svc_check
        test rax, rax
        je zyros_init_blob_bad
        // SVC-01 blob-space factoring: command codes
        // 1..13 dispatch through a word-offset table
        // instead of a compare chain (same handlers,
        // same exact checks in each).
        lea rcx, [rip + zyros_init_blob_op_table]
        movzx eax, word ptr [rcx + rax*2 - 2]
        add rax, rcx
        jmp rax
zyros_init_blob_op_table:
        .word zyros_init_blob_op_help - zyros_init_blob_op_table
        .word zyros_init_blob_op_status - zyros_init_blob_op_table
        .word zyros_init_blob_op_spawn - zyros_init_blob_op_table
        .word zyros_init_blob_op_kill - zyros_init_blob_op_table
        .word zyros_init_blob_op_reboot - zyros_init_blob_op_table
        .word zyros_init_blob_op_shutdown - zyros_init_blob_op_table
        .word zyros_init_blob_op_write_note - zyros_init_blob_op_table
        .word zyros_init_blob_op_read_note - zyros_init_blob_op_table
        .word zyros_init_blob_op_health - zyros_init_blob_op_table
        .word zyros_init_blob_op_net_status - zyros_init_blob_op_table
        .word zyros_init_blob_op_ping - zyros_init_blob_op_table
        .word zyros_init_blob_op_kill_net - zyros_init_blob_op_table
        .word zyros_init_blob_op_udp - zyros_init_blob_op_table
zyros_init_blob_op_svc_check:
        cmp rax, 28
        ja zyros_init_blob_bad
        jmp zyros_init_blob_op_svc
zyros_init_blob_op_unknown:
        mov al, 0
        mov esi, 16
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_help:
        mov al, 1
        mov esi, 84
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_health:
        // Node health (NV-08): kernel formats the line
        // into +768; write it through the console service.
        mov eax, {SYS_NODE}
        lea rdi, [r12 + 768]
        mov esi, 128
        int 0x80
        // SVC-01: health length varies with service
        // state names (run/stop/idle/fail/stpg), so
        // accept the bounded line and write it exact.
        cmp rax, 120
        jb zyros_init_blob_bad
        cmp rax, 128
        ja zyros_init_blob_bad
        mov rsi, rax
        call zyros_init_blob_write_buf
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_status:
        // Validation re-verifies the exact packed status
        // words; production reports the operational line
        // (svc 1-3 idle, never started) without pinning.
        .if {DEMO}
        call zyros_init_blob_svc_status_exact
        mov esi, 82
        .else
        mov esi, 77
        .endif
        mov al, 2
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_spawn:
        // Operator-launched ELF workload, reaped exact.
        mov edi, 6
        mov esi, 1
        xor edx, edx
        mov ecx, 42
        call zyros_init_blob_spawn_wait
        mov al, 3
        mov esi, 15
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_kill:
        // Kill a supervised service (NV-08): killsvc
        // (svc 5, waiter image 9, mask 66, on-failure,
        // max 1 restart, backoff 2). Two cycles: spawn,
        // ack, kill, reap 265; sleep the backoff; the
        // supervisor restart runs and is killed again,
        // exhausting the budget (failed, node stays up).
        // Kill error probes run on the first cycle only.
        mov qword ptr [r12 + 176], 0
zyros_init_blob_op_kill_cycle:
        call zyros_init_blob_spawn_kill
        cmp qword ptr [r12 + 176], 0
        jne zyros_init_blob_op_kill_now
        mov eax, {SYS_KILL}
        mov edi, 999
        int 0x80
        cmp rax, -3
        jne zyros_init_blob_bad
        mov eax, {SYS_KILL}
        mov edi, 1
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
zyros_init_blob_op_kill_now:
        mov eax, {SYS_KILL}
        mov rdi, qword ptr [r12 + 160]
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        mov edi, 160
        call zyros_init_blob_wait_slot
        inc qword ptr [r12 + 176]
        cmp qword ptr [r12 + 176], 2
        je zyros_init_blob_op_kill_done
        call zyros_init_blob_sleep2
        jmp zyros_init_blob_op_kill_cycle
zyros_init_blob_op_kill_done:
        mov qword ptr [r12 + 232], 0
        mov al, 4
        mov esi, 29
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_net_status:
        // Net status (NW-03): request op 1 on channel 3,
        // reply [0xe1, present, mac0..mac5] on channel 1;
        // format the template at +1920 into +768 with the
        // exact MAC hex and present digit, write it out.
        mov dword ptr [r12 + 258], 0
        mov al, 1
        call zyros_init_blob_net_req
        mov al, 0xe1
        call zyros_init_blob_recv8
        cmp byte ptr [r12 + 513], 1
        ja zyros_init_blob_bad
        lea rsi, [r12 + 1920]
        lea rdi, [r12 + 768]
        mov ecx, 62
        rep movsb
        xor ecx, ecx
zyros_init_blob_net_mac:
        movzx eax, byte ptr [r12 + rcx + 514]
        mov edx, eax
        shr edx, 4
        call zyros_init_blob_hex_digit
        lea r8, [rcx + rcx*2]
        mov byte ptr [r12 + r8 + 777], dl
        and eax, 15
        mov edx, eax
        call zyros_init_blob_hex_digit
        mov byte ptr [r12 + r8 + 778], dl
        inc rcx
        cmp rcx, 6
        jne zyros_init_blob_net_mac
        mov al, byte ptr [r12 + 513]
        add al, 48
        mov byte ptr [r12 + 828], al
        mov esi, 62
        call zyros_init_blob_write_buf
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_ping:
        // Ping (NW-03): parse the dotted quad after
        // "ping " in the opcmd line at +512 (the kernel
        // model already validated the exact shape), send
        // request op 2 on channel 3, reply
        // [0xe2, replies, arp_ok, drops] on channel 1.
        lea r8, [r12 + 517]
        xor ecx, ecx
zyros_init_blob_ping_octet:
        xor eax, eax
zyros_init_blob_ping_digit:
        movzx edx, byte ptr [r8]
        cmp edx, 48
        jb zyros_init_blob_ping_octet_done
        cmp edx, 57
        ja zyros_init_blob_ping_octet_done
        imul eax, eax, 10
        lea eax, [rax + rdx - 48]
        inc r8
        jmp zyros_init_blob_ping_digit
zyros_init_blob_ping_octet_done:
        cmp eax, 255
        ja zyros_init_blob_bad
        mov byte ptr [r12 + rcx + 258], al
        inc rcx
        cmp rcx, 4
        je zyros_init_blob_ping_send
        cmp byte ptr [r8], 46
        jne zyros_init_blob_bad
        inc r8
        jmp zyros_init_blob_ping_octet
zyros_init_blob_ping_send:
        mov al, 2
        call zyros_init_blob_net_req
        mov al, 0xe2
        call zyros_init_blob_recv8
        cmp byte ptr [r12 + 515], 0
        jne zyros_init_blob_bad
        cmp byte ptr [r12 + 513], 4
        je zyros_init_blob_ping_ok
        cmp byte ptr [r12 + 513], 0
        jne zyros_init_blob_bad
        cmp byte ptr [r12 + 514], 0
        jne zyros_init_blob_bad
        mov al, 9
        mov esi, 33
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_ping_ok:
        cmp byte ptr [r12 + 514], 1
        jne zyros_init_blob_bad
        mov al, 8
        mov esi, 33
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_kill_net:
        // Kill netsvc (NW-03): terminate, reap 265, sleep
        // the 2-tick backoff, supervisor restart with a
        // clean ARP cache, ack, report. Ping works again
        // on the restarted service (next command).
        mov eax, {SYS_KILL}
        mov rdi, qword ptr [r12 + 184]
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        mov edi, 184
        call zyros_init_blob_wait_slot
        call zyros_init_blob_sleep2
        call zyros_init_blob_spawn_net
        mov al, 10
        mov esi, 33
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_svc:
        // SVC-01 generic lifecycle command, codes
        // 14..28: sel = (code-14)/3 in net/fault/ok/
        // once/kill order, op = (code-14)%3 in
        // start/stop/restart order. svc_control decides
        // legality first (classed record either way);
        // init then executes the accepted intent.
        // Net replies stay exact; other services reply
        // the generic svc: ok / svc: error lines.
        sub rax, 14
        mov qword ptr [r12 + 264], rax
        xor edx, edx
        mov ecx, 3
        div ecx
        mov qword ptr [r12 + 240], rdx
        lea rcx, [rip + zyros_init_blob_svc_ids]
        movzx esi, byte ptr [rcx + rax]
zyros_init_blob_op_svc_control:
        mov rdi, qword ptr [r12 + 240]
        call zyros_init_blob_svc_control
        test rax, rax
        jne zyros_init_blob_op_svc_error
        // Execution dispatch by command index through
        // a word-offset table (fault/once stop/restart
        // entries are unreachable: svc_control refused
        // them above because those services are never
        // running at the operator phase).
        mov rax, qword ptr [r12 + 264]
        lea rcx, [rip + zyros_init_blob_svc_table]
        movzx eax, word ptr [rcx + rax*2]
        add rax, rcx
        jmp rax
zyros_init_blob_svc_table:
        .word zyros_init_blob_op_svc_start_net - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_stop_net - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_restart_net - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_start_fault - zyros_init_blob_svc_table
        .word zyros_init_blob_bad - zyros_init_blob_svc_table
        .word zyros_init_blob_bad - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_start_ok - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_stop_ok - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_restart_ok - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_start_once - zyros_init_blob_svc_table
        .word zyros_init_blob_bad - zyros_init_blob_svc_table
        .word zyros_init_blob_bad - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_start_kill - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_stop_kill - zyros_init_blob_svc_table
        .word zyros_init_blob_op_svc_restart_kill - zyros_init_blob_svc_table
zyros_init_blob_svc_ids:
        .byte 4, 1, 2, 3, 5
zyros_init_blob_op_svc_start_net:
        call zyros_init_blob_spawn_net
        mov al, 14
        mov esi, 23
        jmp zyros_init_blob_op_reply_loop
zyros_init_blob_op_svc_start_ok:
        call zyros_init_blob_spawn_ok
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_start_kill:
        call zyros_init_blob_spawn_kill
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_start_once:
        mov edi, 1
        xor esi, esi
        mov edx, 3
        mov ecx, 7
        call zyros_init_blob_spawn_wait
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_start_fault:
        // Validation-only execution (production was
        // refused by svc_control above): three fault
        // runs sleeping 16 between, covering the
        // manual-start exponential backoffs 8 then 16;
        // the service ends failed/terminal again.
        mov qword ptr [r12 + 280], 16
        mov qword ptr [r12 + 288], 16
        call zyros_init_blob_fault_all
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_stop_net:
        call zyros_init_blob_stop_net
        mov qword ptr [r12 + 216], 0
        mov al, 13
        mov esi, 22
        jmp zyros_init_blob_op_reply_loop
zyros_init_blob_op_svc_stop_ok:
        // No clean-stop channel: the stop deadline
        // escalates to a kill, wait returns 265.
        mov edi, 152
        call zyros_init_blob_wait_slot
        mov qword ptr [r12 + 224], 0
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_stop_kill:
        mov edi, 160
        call zyros_init_blob_wait_slot
        mov qword ptr [r12 + 232], 0
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_restart_net:
        call zyros_init_blob_stop_net
        call zyros_init_blob_sleep2
        call zyros_init_blob_spawn_net
        mov al, 15
        mov esi, 25
        jmp zyros_init_blob_op_reply_loop
zyros_init_blob_op_svc_restart_ok:
        mov edi, 152
        call zyros_init_blob_wait_slot
        call zyros_init_blob_sleep2
        call zyros_init_blob_spawn_ok
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_restart_kill:
        mov edi, 160
        call zyros_init_blob_wait_slot
        call zyros_init_blob_sleep2
        call zyros_init_blob_spawn_kill
        jmp zyros_init_blob_op_svc_ok
zyros_init_blob_op_svc_ok:
        mov al, 18
        mov esi, 8
        jmp zyros_init_blob_op_reply_loop
zyros_init_blob_op_svc_error:
        mov al, 16
        mov esi, 11
        jmp zyros_init_blob_op_reply_loop
zyros_init_blob_op_udp:
        // UDP echo (NW-04): announce readiness first so
        // a host peer knows the service is about to
        // wait on port 7777, then request op 4 on
        // channel 3; reply [0xe3, echoes, present,
        // drops] on channel 1. The result line patches
        // the echoes/drops digits into the template at
        // +2560 (drops saturate at 9 in the line; the
        // demo checker pins the exact 4/4 drops=4
        // present and 0/4 drops=0 absent shapes).
        mov al, 11
        mov esi, 32
        call zyros_init_blob_reply
        mov dword ptr [r12 + 258], 0
        mov al, 4
        call zyros_init_blob_net_req
        mov al, 0xe3
        call zyros_init_blob_recv8
        cmp byte ptr [r12 + 513], 4
        ja zyros_init_blob_bad
        cmp byte ptr [r12 + 514], 1
        ja zyros_init_blob_bad
        lea rsi, [r12 + 2560]
        lea rdi, [r12 + 768]
        mov ecx, 24
        rep movsb
        mov al, byte ptr [r12 + 513]
        add al, 48
        mov byte ptr [r12 + 780], al
        movzx eax, byte ptr [r12 + 515]
        cmp eax, 9
        jbe zyros_init_blob_udp_drops
        mov eax, 9
zyros_init_blob_udp_drops:
        add al, 48
        mov byte ptr [r12 + 790], al
        mov esi, 24
        call zyros_init_blob_write_buf
        jmp zyros_init_blob_op_loop
zyros_init_blob_hex_digit:
        // edx nibble -> ASCII hex digit in edx.
        cmp edx, 10
        jb zyros_init_blob_hex_digit_num
        add edx, 87
        ret
zyros_init_blob_hex_digit_num:
        add edx, 48
        ret
zyros_init_blob_fault_all:
        // Three faultsvc runs (image 2, svc 1, wait
        // 270) sleeping the parked backoffs between
        // restarts. Shared by the supervised demo phase
        // (4 then 8: SVC-01 exponential) and the
        // operator fault start (16 then 16, covering
        // the manual-start backoffs 8 then 16).
        mov qword ptr [r12 + 56], 3
zyros_init_blob_fault_all_loop:
        mov edi, 2
        xor esi, esi
        mov edx, 1
        mov ecx, 270
        call zyros_init_blob_spawn_wait
        dec qword ptr [r12 + 56]
        je zyros_init_blob_fault_all_done
        cmp qword ptr [r12 + 56], 1
        je zyros_init_blob_fault_all_sleep2
        mov rdi, qword ptr [r12 + 280]
        jmp zyros_init_blob_fault_all_sleep
zyros_init_blob_fault_all_sleep2:
        mov rdi, qword ptr [r12 + 288]
zyros_init_blob_fault_all_sleep:
        call zyros_init_blob_sleep
        jmp zyros_init_blob_fault_all_loop
zyros_init_blob_fault_all_done:
        ret
zyros_init_blob_spawn_child:
        // Spawn image edi, mask esi, service edx;
        // exact pid>=2 check (SVC-01 factoring).
        mov eax, {SYS_SPAWN}
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        ret
zyros_init_blob_spawn_wait:
        // Spawn (edi/esi/edx) and wait exact status
        // ecx. The expected status is parked at +272
        // across the spawn syscall.
        mov qword ptr [r12 + 272], rcx
        call zyros_init_blob_spawn_child
        mov rdi, rax
        mov eax, {SYS_WAIT}
        int 0x80
        cmp rax, qword ptr [r12 + 272]
        jne zyros_init_blob_bad
        ret
zyros_init_blob_sleep2:
        // The 2-tick first-restart backoff sleep shared
        // by operator kill/restart paths.
        mov edi, 2
        jmp zyros_init_blob_sleep
zyros_init_blob_sleep:
        // sleep(edi ticks), fail closed on error.
        mov eax, {SYS_SLEEP}
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        ret
zyros_init_blob_svc_control:
        // svc_control(op=edi, svc=esi) -> rax.
        mov eax, {SYS_SVC_CONTROL}
        int 0x80
        ret
zyros_init_blob_spawn_ok:
        // Spawn oksvc (svc 2, image 8, mask 2), store
        // pid at +152, mark running at +224. The boot
        // heartbeat is kernel-consumed; no ack to read.
        mov edi, 8
        mov esi, 2
        mov edx, 2
        call zyros_init_blob_spawn_child
        mov qword ptr [r12 + 152], rax
        mov qword ptr [r12 + 224], 1
        ret
zyros_init_blob_spawn_kill:
        // Spawn killsvc (svc 5, image 9, mask 66),
        // store pid at +160, verify the [0xc0, pid]
        // ack, mark running at +232.
        mov edi, 9
        mov esi, 66
        mov edx, 5
        call zyros_init_blob_spawn_child
        mov qword ptr [r12 + 160], rax
        mov al, 0xc0
        call zyros_init_blob_recv8
        mov rax, qword ptr [r12 + 160]
        cmp byte ptr [r12 + 513], al
        jne zyros_init_blob_bad
        mov qword ptr [r12 + 232], 1
        ret
zyros_init_blob_wait_slot:
        // Wait the pid parked at data offset edi for
        // the exact killed status 265 (stop escalation
        // or operator kill).
        mov rax, rdi
        mov rdi, qword ptr [r12 + rax]
        mov eax, {SYS_WAIT}
        int 0x80
        cmp rax, 265
        jne zyros_init_blob_bad
        ret
zyros_init_blob_op_reply_loop:
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_write_buf:
        // Exact write of the +768 reply buffer, length
        // in rsi (health/net/udp/note lines).
        lea rdi, [r12 + 768]
        jmp zyros_init_blob_write_exact
zyros_init_blob_reply:
        // Reply template by index: slots of 128 bytes
        // from +1024 (SVC-01 blob-space factoring; the
        // write itself is still exact-length checked).
        movzx eax, al
        shl rax, 7
        lea rdi, [r12 + rax + 1024]
        jmp zyros_init_blob_write_exact
zyros_init_blob_spawn_net:
        // Spawn netsvc (svc 4, image 10, mask 386), store
        // pid at +184, verify the [0xd0, pid, present]
        // ack, mark running at +216.
        mov edi, 10
        mov esi, 386
        mov edx, 4
        call zyros_init_blob_spawn_child
        mov qword ptr [r12 + 184], rax
        mov al, 0xd0
        call zyros_init_blob_recv8
        mov rax, qword ptr [r12 + 184]
        cmp byte ptr [r12 + 513], al
        jne zyros_init_blob_bad
        mov qword ptr [r12 + 216], 1
        ret
zyros_init_blob_stop_net:
        // Netsvc stop: request op 3 on channel 3, reap
        // exit 0 (clean) or 265 (SVC-01 stop deadline
        // escalated while a frame wait was in flight).
        mov dword ptr [r12 + 258], 0
        mov al, 3
        call zyros_init_blob_net_req
        mov rdi, qword ptr [r12 + 184]
        mov eax, {SYS_WAIT}
        int 0x80
        test rax, rax
        je zyros_init_blob_stop_net_done
        cmp rax, 265
        jne zyros_init_blob_bad
zyros_init_blob_stop_net_done:
        ret
zyros_init_blob_stop_all:
        // SVC-01 shutdown order for tracked running
        // services: killsvc (dependent) first, then
        // netsvc (clean stop), then oksvc (escalation
        // wait) -- the supervisor shutdown_order
        // restricted to services that can be running
        // at the operator phase. Each stop records the
        // svc_control intent first, arming the graceful
        // deadline; a refusal skips the wait and the
        // SYS_POWER quiescence gate fails closed if the
        // service is actually non-terminal.
        mov esi, 5
        mov edx, 232
        mov ecx, 160
        xor r8d, r8d
        call zyros_init_blob_stop_one
        mov esi, 4
        mov edx, 216
        mov ecx, 184
        mov r8d, 1
        call zyros_init_blob_stop_one
        mov esi, 2
        mov edx, 224
        mov ecx, 152
        xor r8d, r8d
        jmp zyros_init_blob_stop_one
zyros_init_blob_stop_one:
        // stop_one(svc esi, flag offset edx, pid
        // offset ecx, mode r8d: 1 = netsvc clean stop,
        // 0 = wait the escalation kill 265).
        cmp qword ptr [r12 + rdx], 0
        je zyros_init_blob_stop_one_done
        mov qword ptr [r12 + 280], rdx
        mov qword ptr [r12 + 288], rcx
        mov qword ptr [r12 + 296], r8
        mov edi, 1
        call zyros_init_blob_svc_control
        test rax, rax
        jne zyros_init_blob_stop_one_clear
        cmp qword ptr [r12 + 296], 1
        je zyros_init_blob_stop_one_net
        mov rdi, qword ptr [r12 + 288]
        call zyros_init_blob_wait_slot
        jmp zyros_init_blob_stop_one_clear
zyros_init_blob_stop_one_net:
        call zyros_init_blob_stop_net
zyros_init_blob_stop_one_clear:
        mov rax, qword ptr [r12 + 280]
        mov qword ptr [r12 + rax], 0
zyros_init_blob_stop_one_done:
        ret
zyros_init_blob_op_write_note:
        // Note text follows "write note " (11 bytes) in the
        // zero-padded opcmd line buffer at +512; scan for
        // the NUL terminator, then store-write it.
        xor ecx, ecx
zyros_init_blob_note_len:
        cmp byte ptr [r12 + rcx + 523], 0
        je zyros_init_blob_note_store
        inc rcx
        cmp rcx, 64
        ja zyros_init_blob_bad
        jmp zyros_init_blob_note_len
zyros_init_blob_note_store:
        test rcx, rcx
        je zyros_init_blob_bad
        mov qword ptr [r12 + 168], rcx
        mov eax, {SYS_STORE}
        xor edi, edi
        lea rsi, [r12 + 523]
        mov rdx, rcx
        int 0x80
        cmp rax, -1
        je zyros_init_blob_note_refused
        cmp rax, qword ptr [r12 + 168]
        jne zyros_init_blob_bad
        mov al, 5
        mov esi, 13
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_note_refused:
        // FIX-02: read-only/recovery mount refused the
        // append (-EPERM); report and keep serving.
        mov al, 17
        mov esi, 14
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_read_note:
        // Reply buffer at +768: "note: " prefix, note bytes
        // from store-read at +774, newline appended.
        mov dword ptr [r12 + 768], 0x65746f6e
        mov word ptr [r12 + 772], 0x203a
        mov eax, {SYS_STORE}
        mov edi, 1
        lea rsi, [r12 + 774]
        mov edx, 64
        int 0x80
        cmp rax, -2
        je zyros_init_blob_note_empty
        cmp rax, 1
        jb zyros_init_blob_bad
        cmp rax, 64
        ja zyros_init_blob_bad
        mov byte ptr [r12 + rax + 774], 10
        lea rsi, [rax + 7]
        call zyros_init_blob_write_buf
        jmp zyros_init_blob_op_loop
zyros_init_blob_note_empty:
        mov al, 6
        mov esi, 12
        call zyros_init_blob_reply
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_reboot:
        call zyros_init_blob_stop_all
zyros_init_blob_op_reboot_power:
        mov eax, {SYS_POWER}
        mov edi, 1
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_stop
zyros_init_blob_op_shutdown:
        call zyros_init_blob_stop_all
zyros_init_blob_op_shutdown_power:
        mov eax, {SYS_POWER}
        xor edi, edi
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
zyros_init_blob_op_stop:
        // Final console write, shutdown message, reap console.
        lea rdi, [r12 + 96]
        mov esi, 17
        call zyros_init_blob_write_exact
        mov byte ptr [r12 + 256], 0xff
        mov eax, {SYS_SEND}
        xor edi, edi
        lea rsi, [r12 + 256]
        mov edx, 1
        int 0x80
        cmp rax, 1
        jne zyros_init_blob_bad
        mov rdi, qword ptr [r12 + 128]
        mov eax, {SYS_WAIT}
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        // exit(0) clean.
        xor eax, eax
        xor edi, edi
        int 0x80
        ud2
// NW-04 blob-space work: the demo init blob had only
// single-digit spare bytes in its one code page, so
// the repeated exact-write and svc_status sequences
// are subroutines instead of inline copies. This is
// the honest fix: same syscalls, same exact checks,
// one copy each, and the UDP handler fits the page
// with spare bytes to spare (measured in ADR-097).
// write_exact: rdi = ptr, esi = len; the write must
// return exactly len (rsi survives the syscall frame).
zyros_init_blob_write_exact:
        mov eax, {SYS_WRITE}
        int 0x80
        cmp rax, rsi
        jne zyros_init_blob_bad
        ret
// svc_status_exact: the four exact packed status
// words (state | restarts<<8 | starts<<16 |
// heartbeats<<24 | last_status<<32).
zyros_init_blob_svc_status_exact:
        mov eax, {SYS_SVC_STATUS}
        mov edi, 1
        int 0x80
        mov rcx, 0x10e00030204
        cmp rax, rcx
        jne zyros_init_blob_bad
        mov eax, {SYS_SVC_STATUS}
        mov edi, 2
        int 0x80
        // oksvc running(1) | starts 1<<16 |
        // heartbeats 1<<24 (SVC-01 boot heartbeat).
        cmp rax, 0x1010001
        jne zyros_init_blob_bad
        mov eax, {SYS_SVC_STATUS}
        mov edi, 3
        int 0x80
        mov rcx, 0x700010003
        cmp rax, rcx
        jne zyros_init_blob_bad
        mov eax, {SYS_SVC_STATUS}
        mov edi, 4
        int 0x80
        cmp rax, 0x10001
        jne zyros_init_blob_bad
        ret
// recv8: al = expected tag; receive one exact
// 8-byte message on channel 1 into +512 and verify
// its tag byte. The tag rides in a data slot across
// the syscall.
zyros_init_blob_recv8:
        mov byte ptr [r12 + 208], al
        mov eax, {SYS_RECV}
        mov edi, 1
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        mov al, byte ptr [r12 + 208]
        cmp byte ptr [r12 + 512], al
        jne zyros_init_blob_bad
        ret
// net_req: al = netsvc request op; send the exact
// 8-byte [0xe0, op, ..] request on channel 3 (the
// caller sets bytes +258..+261: ping target or zero).
zyros_init_blob_net_req:
        mov byte ptr [r12 + 256], 0xe0
        mov byte ptr [r12 + 257], al
        mov word ptr [r12 + 262], 0
        mov eax, {SYS_SEND}
        mov edi, 3
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        ret
zyros_init_blob_compute:
        mov rcx, r15
zyros_init_blob_chunk:
        mov rdx, 65536
        cmp rcx, rdx
        jae zyros_init_blob_inner
        mov rdx, rcx
zyros_init_blob_inner:
        sub rcx, rdx
        add qword ptr [r12 + 32], rdx
zyros_init_blob_spin:
        dec rdx
        jne zyros_init_blob_spin
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        mov rax, rbx
        mov rdx, 0xc0ffee123456789a
        xor rax, rdx
        cmp rax, r14
        jne zyros_init_blob_bad
        test rcx, rcx
        jne zyros_init_blob_chunk
        ret
zyros_init_blob_bad:
        ud2
    .global zyros_init_blob_end
zyros_init_blob_end:
    .size zyros_init_blob_start, .-zyros_init_blob_start
    .previous
    "#,
    DEMO = const cfg!(zyros_demo) as u8,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_KILL = const zyros_abi::SYS_KILL,
    SYS_NET_RECV = const zyros_abi::SYS_NET_RECV,
    SYS_NET_SEND = const zyros_abi::SYS_NET_SEND,
    SYS_NET_STATUS = const zyros_abi::SYS_NET_STATUS,
    SYS_NODE = const zyros_abi::SYS_NODE,
    SYS_OPCMD = const zyros_abi::SYS_OPCMD,
    SYS_POWER = const zyros_abi::SYS_POWER,
    SYS_RECV = const zyros_abi::SYS_RECV,
    SYS_SEND = const zyros_abi::SYS_SEND,
    SYS_SLEEP = const zyros_abi::SYS_SLEEP,
    SYS_SPAWN = const zyros_abi::SYS_SPAWN,
    SYS_STORE = const zyros_abi::SYS_STORE,
    SYS_SVC_STATUS = const zyros_abi::SYS_SVC_STATUS,
    SYS_SVC_CONTROL = const zyros_abi::SYS_SVC_CONTROL,
    SYS_WAIT = const zyros_abi::SYS_WAIT,
    SYS_WRITE = const zyros_abi::SYS_WRITE,
    SYS_YIELD = const zyros_abi::SYS_YIELD,
);

// NV-02 child blobs: exit-7 (getpid verified, exit 7) and fault
// (getpid verified, read a supervisor kernel page -> #PF error 5,
// killed as zombie; init survives and reaps status 270).
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_child_exit7_blob,"ax"
    .global zyros_child_exit7_blob_start
    .type zyros_child_exit7_blob_start, @function
zyros_child_exit7_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_child_exit7_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_child_exit7_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_child_exit7_blob_bad
        xor eax, eax
        mov edi, 7
        int 0x80
zyros_child_exit7_blob_bad:
        ud2
    .global zyros_child_exit7_blob_end
zyros_child_exit7_blob_end:
    .size zyros_child_exit7_blob_start, .-zyros_child_exit7_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
);
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_child_fault_blob,"ax"
    .global zyros_child_fault_blob_start
    .type zyros_child_fault_blob_start, @function
zyros_child_fault_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_child_fault_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_child_fault_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_child_fault_blob_bad
        mov rax, qword ptr [0xffffffff80000000]
        xor eax, eax
        xor edi, edi
        int 0x80
zyros_child_fault_blob_bad:
        ud2
    .global zyros_child_fault_blob_end
zyros_child_fault_blob_end:
    .size zyros_child_fault_blob_start, .-zyros_child_fault_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
);

// NV-05 heartbeat service blob (image 8, oksvc): verify
// magic/pid, getpid, send one 8-byte heartbeat [0xb0, pid]
// on channel 1 (console-in; init is the receiver), exit 0.
// Spawned only under supervision (svc 2, send grant ch1).
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_svc_ok_blob,"ax"
    .global zyros_svc_ok_blob_start
    .type zyros_svc_ok_blob_start, @function
zyros_svc_ok_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_svc_ok_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_svc_ok_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_svc_ok_blob_bad
        mov byte ptr [r12 + 256], 0xb0
        mov rax, r13
        mov byte ptr [r12 + 257], al
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_svc_ok_blob_bad
        xor eax, eax
        xor edi, edi
        int 0x80
zyros_svc_ok_blob_bad:
        ud2
    .global zyros_svc_ok_blob_end
zyros_svc_ok_blob_end:
    .size zyros_svc_ok_blob_start, .-zyros_svc_ok_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_SEND = const zyros_abi::SYS_SEND,
);

// NV-06 waiter blob (image 9): verify magic/pid, getpid,
// ack [0xc0, pid] on channel 1, then block in recv on
// channel 2 until the operator kill terminates it (status
// 265). It never exits on its own in the script.
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_waiter_blob,"ax"
    .global zyros_waiter_blob_start
    .type zyros_waiter_blob_start, @function
zyros_waiter_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_waiter_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_waiter_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_waiter_blob_bad
        mov byte ptr [r12 + 256], 0xc0
        mov rax, r13
        mov byte ptr [r12 + 257], al
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_waiter_blob_bad
        mov eax, {SYS_RECV}
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        // Only reached if a message ever arrives: exit 9.
        xor eax, eax
        mov edi, 9
        int 0x80
zyros_waiter_blob_bad:
        ud2
    .global zyros_waiter_blob_end
zyros_waiter_blob_end:
    .size zyros_waiter_blob_start, .-zyros_waiter_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_RECV = const zyros_abi::SYS_RECV,
    SYS_SEND = const zyros_abi::SYS_SEND,
);

// NW-03/NW-04 net service blob (image 10, netsvc):
// supervised ring-3 ARP + ICMP + UDP echo stack over
// the NW-02 frame pipe. Data slots: +0 magic, +8 pid,
// +56 seq, +64 replies, +72 drops, +80 present, +88
// MAC, +96 cached gateway MAC, +104 target IP, +112
// arp_ok, +128 cached IP, +136 cache valid, +144 rx
// len, +152/+160 swap temps, +168 net_recv deadline,
// +176 udp echoes, +184 drops at op start, +256 IPC
// send / UDP pseudo-header scratch, +512 IPC recv,
// +1024 frame buffer. Bring-up: net_recv deadline
// bound probe (-EINVAL above 512 ticks, both NIC
// classes), net_mac (absent is a classed -ENOENT),
// gratuitous ARP when present, ack [0xd0, pid,
// present] on channel 1. Requests on channel 3: op 1
// status -> [0xe1, present, mac..], op 2 ping -> ARP
// resolve (4-entry model cache reduced to the single
// gateway slot this service needs, exact counters)
// plus 4 ICMP echoes with id/seq/payload/checksum
// validation, reply [0xe2, replies, arp_ok,
// drops_delta]; op 4 udp -> echo 4 exact datagrams
// addressed to port 7777, reply [0xe3, echoes,
// present, drops_delta]; op 3 stop -> exit 0. Inbound
// ARP/ICMP echo requests addressed to the node are
// answered while a ping or udp wait is in flight;
// other frames are classed drops counted in the
// reply delta. Frame waits block in net_recv
// (dispatcher poll + deadline: 64 ticks ping, 512
// udp), never poll/yield.
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_net_blob,"ax"
    .global zyros_net_blob_start
    .type zyros_net_blob_start, @function
zyros_net_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_net_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_net_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_net_blob_bad
        // ABI v0.10 deadline bound probe: 513 ticks is
        // -EINVAL for the grant holder in both NIC
        // classes (argument validation precedes the
        // absent class); no park, no frame consumed.
        mov eax, {SYS_NET_RECV}
        lea rdi, [r12 + 1024]
        mov esi, 1514
        mov edx, 513
        int 0x80
        cmp rax, -22
        jne zyros_net_blob_bad
        // net_mac: packed MAC, or -ENOENT when zyros_net_blob_absent.
        mov eax, {SYS_NET_MAC}
        int 0x80
        cmp rax, -2
        je zyros_net_blob_absent
        test rax, rax
        js zyros_net_blob_bad
        mov qword ptr [r12 + 88], rax
        mov qword ptr [r12 + 80], 1
        // Gratuitous ARP announcement (sender = target).
        lea rdi, [r12 + 1024]
        mov ecx, 60
        xor eax, eax
        rep stosb
        lea rdi, [r12 + 1024]
        mov dword ptr [rdi], 0xffffffff
        mov word ptr [rdi + 4], 0xffff
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 6], rax
        mov word ptr [rdi + 12], 0x0608
        mov dword ptr [rdi + 14], 0x00080100
        mov word ptr [rdi + 18], 0x0406
        mov word ptr [rdi + 20], 0x0100
        mov qword ptr [rdi + 22], rax
        mov dword ptr [rdi + 28], 0x0f02000a
        mov dword ptr [rdi + 38], 0x0f02000a
        mov eax, {SYS_NET_SEND}
        lea rdi, [r12 + 1024]
        mov esi, 60
        int 0x80
        cmp rax, 60
        jne zyros_net_blob_bad
zyros_net_blob_absent:
        // Ack [0xd0, pid, present] on channel 1.
        mov byte ptr [r12 + 256], 0xd0
        mov rax, r13
        mov byte ptr [r12 + 257], al
        mov rax, qword ptr [r12 + 80]
        mov byte ptr [r12 + 258], al
        mov dword ptr [r12 + 259], 0
        mov byte ptr [r12 + 263], 0
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_net_blob_bad
zyros_net_blob_req_loop:
        mov eax, {SYS_RECV}
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_net_blob_bad
        cmp byte ptr [r12 + 512], 0xe0
        jne zyros_net_blob_bad
        cmp byte ptr [r12 + 513], 1
        je zyros_net_blob_op_status
        cmp byte ptr [r12 + 513], 2
        je zyros_net_blob_op_ping
        cmp byte ptr [r12 + 513], 3
        je zyros_net_blob_op_stop
        cmp byte ptr [r12 + 513], 4
        je zyros_net_blob_op_udp
        jmp zyros_net_blob_bad
zyros_net_blob_op_stop:
        xor eax, eax
        xor edi, edi
        int 0x80
        ud2
zyros_net_blob_op_status:
        mov byte ptr [r12 + 256], 0xe1
        mov rax, qword ptr [r12 + 80]
        mov byte ptr [r12 + 257], al
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [r12 + 258], rax
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_net_blob_bad
        jmp zyros_net_blob_req_loop
zyros_net_blob_op_ping:
        mov eax, dword ptr [r12 + 514]
        mov dword ptr [r12 + 104], eax
        mov qword ptr [r12 + 64], 0
        mov qword ptr [r12 + 112], 0
        mov qword ptr [r12 + 168], 64
        mov rax, qword ptr [r12 + 72]
        mov qword ptr [r12 + 184], rax
        cmp qword ptr [r12 + 80], 0
        je zyros_net_blob_ping_reply
        // ARP cache hit for this target?
        cmp qword ptr [r12 + 136], 0
        je zyros_net_blob_arp_resolve
        mov eax, dword ptr [r12 + 104]
        cmp eax, dword ptr [r12 + 128]
        je zyros_net_blob_arp_cached
zyros_net_blob_arp_resolve:
        lea rdi, [r12 + 1024]
        mov ecx, 60
        xor eax, eax
        rep stosb
        lea rdi, [r12 + 1024]
        mov dword ptr [rdi], 0xffffffff
        mov word ptr [rdi + 4], 0xffff
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 6], rax
        mov word ptr [rdi + 12], 0x0608
        mov dword ptr [rdi + 14], 0x00080100
        mov word ptr [rdi + 18], 0x0406
        mov word ptr [rdi + 20], 0x0100
        mov qword ptr [rdi + 22], rax
        mov dword ptr [rdi + 28], 0x0f02000a
        mov eax, dword ptr [r12 + 104]
        mov dword ptr [rdi + 38], eax
        mov eax, {SYS_NET_SEND}
        lea rdi, [r12 + 1024]
        mov esi, 60
        int 0x80
        cmp rax, 60
        jne zyros_net_blob_bad
zyros_net_blob_arp_recv:
        call zyros_net_blob_net_recv_frame
        cmp rax, -11
        je zyros_net_blob_ping_reply
        test rax, rax
        js zyros_net_blob_bad
        mov qword ptr [r12 + 144], rax
        call zyros_net_blob_handle_arp_reply
        test rax, rax
        jne zyros_net_blob_arp_cached
        call zyros_net_blob_handle_inbound
        jmp zyros_net_blob_arp_recv
zyros_net_blob_arp_cached:
        mov qword ptr [r12 + 112], 1
        mov qword ptr [r12 + 56], 1
zyros_net_blob_ping_seq:
        cmp qword ptr [r12 + 56], 4
        ja zyros_net_blob_ping_reply
        call zyros_net_blob_build_echo
        mov eax, {SYS_NET_SEND}
        lea rdi, [r12 + 1024]
        mov esi, 74
        int 0x80
        cmp rax, 74
        jne zyros_net_blob_bad
zyros_net_blob_echo_recv:
        call zyros_net_blob_net_recv_frame
        cmp rax, -11
        je zyros_net_blob_ping_reply
        test rax, rax
        js zyros_net_blob_bad
        mov qword ptr [r12 + 144], rax
        call zyros_net_blob_handle_echo_reply
        test rax, rax
        jne zyros_net_blob_echo_ok
        call zyros_net_blob_handle_inbound
        jmp zyros_net_blob_echo_recv
zyros_net_blob_echo_ok:
        inc qword ptr [r12 + 64]
        inc qword ptr [r12 + 56]
        jmp zyros_net_blob_ping_seq
zyros_net_blob_ping_reply:
        mov byte ptr [r12 + 256], 0xe2
        mov rax, qword ptr [r12 + 64]
        mov byte ptr [r12 + 257], al
        mov rax, qword ptr [r12 + 112]
        mov byte ptr [r12 + 258], al
        mov rax, qword ptr [r12 + 72]
        sub rax, qword ptr [r12 + 184]
        mov byte ptr [r12 + 259], al
        mov dword ptr [r12 + 260], 0
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_net_blob_bad
        jmp zyros_net_blob_req_loop

zyros_net_blob_op_udp:
        // UDP echo (NW-04): wait for 4 exact datagrams
        // to port 7777 (payload magic + seq digit +
        // pattern, checksums verified) and echo each
        // byte-exact. The 512-tick deadline lets a host
        // peer react to the operator ready line; each
        // frame wait is still one net-block transition.
        // Malformed datagrams and other frames are
        // classed drops in the reply delta; inbound
        // ARP/ICMP requests are answered meanwhile.
        mov qword ptr [r12 + 176], 0
        mov qword ptr [r12 + 168], 512
        mov rax, qword ptr [r12 + 72]
        mov qword ptr [r12 + 184], rax
        cmp qword ptr [r12 + 80], 0
        je zyros_net_blob_udp_reply
        mov qword ptr [r12 + 56], 1
zyros_net_blob_udp_recv:
        call zyros_net_blob_net_recv_frame
        cmp rax, -11
        je zyros_net_blob_udp_reply
        test rax, rax
        js zyros_net_blob_bad
        mov qword ptr [r12 + 144], rax
        call zyros_net_blob_handle_udp_echo
        test rax, rax
        jne zyros_net_blob_udp_echoed
        call zyros_net_blob_handle_inbound
        jmp zyros_net_blob_udp_recv
zyros_net_blob_udp_echoed:
        inc qword ptr [r12 + 176]
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 4
        jbe zyros_net_blob_udp_recv
zyros_net_blob_udp_reply:
        mov byte ptr [r12 + 256], 0xe3
        mov rax, qword ptr [r12 + 176]
        mov byte ptr [r12 + 257], al
        mov rax, qword ptr [r12 + 80]
        mov byte ptr [r12 + 258], al
        mov rax, qword ptr [r12 + 72]
        sub rax, qword ptr [r12 + 184]
        mov byte ptr [r12 + 259], al
        mov dword ptr [r12 + 260], 0
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_net_blob_bad
        jmp zyros_net_blob_req_loop

// Blocking net_recv into frame buffer with the
// deadline at +168; rax = len or errno.
zyros_net_blob_net_recv_frame:
        mov eax, {SYS_NET_RECV}
        lea rdi, [r12 + 1024]
        mov esi, 1514
        mov rdx, qword ptr [r12 + 168]
        int 0x80
        ret

// Awaited UDP echo datagram for the current seq?
// Validate the exact 74-byte frame (Ethernet, IPv4,
// UDP port 7777, both checksums, magic/seq/pattern
// payload) before mutating anything; on success swap
// MAC/IP/ports in place (payload untouched, so the
// echo is byte-exact), recompute checksums and send.
// rax=1 echoed, 0 not the awaited datagram (caller
// classifies it through the inbound path).
zyros_net_blob_handle_udp_echo:
        lea rdi, [r12 + 1024]
        cmp qword ptr [r12 + 144], 74
        jne zyros_net_blob_udp_no
        cmp word ptr [rdi + 12], 0x0008
        jne zyros_net_blob_udp_no
        mov rax, qword ptr [rdi]
        mov rcx, qword ptr [r12 + 88]
        shl rax, 16
        shl rcx, 16
        cmp rax, rcx
        jne zyros_net_blob_udp_no
        test byte ptr [rdi + 6], 1
        jne zyros_net_blob_udp_no
        cmp byte ptr [rdi + 14], 0x45
        jne zyros_net_blob_udp_no
        cmp word ptr [rdi + 16], 0x3c00
        jne zyros_net_blob_udp_no
        test byte ptr [rdi + 20], 0xbf
        jne zyros_net_blob_udp_no
        cmp byte ptr [rdi + 21], 0
        jne zyros_net_blob_udp_no
        cmp byte ptr [rdi + 22], 0
        je zyros_net_blob_udp_no
        cmp byte ptr [rdi + 23], 17
        jne zyros_net_blob_udp_no
        cmp dword ptr [rdi + 30], 0x0f02000a
        jne zyros_net_blob_udp_no
        cmp byte ptr [rdi + 26], 0
        je zyros_net_blob_udp_no
        cmp byte ptr [rdi + 26], 224
        jae zyros_net_blob_udp_no
        cmp dword ptr [rdi + 26], 0x0f02000a
        je zyros_net_blob_udp_no
        cmp word ptr [rdi + 34], 0
        je zyros_net_blob_udp_no
        cmp word ptr [rdi + 36], 0x611e
        jne zyros_net_blob_udp_no
        cmp word ptr [rdi + 38], 0x2800
        jne zyros_net_blob_udp_no
        // Payload: "ZYROS-UDP-ECHO-" + seq digit +
        // pattern bytes 16..31 at +42.
        mov rax, 0x44552d534f52595a
        cmp qword ptr [rdi + 42], rax
        jne zyros_net_blob_udp_no
        mov rax, 0x2d4f4843452d50
        mov rcx, qword ptr [rdi + 50]
        shl rcx, 8
        shr rcx, 8
        cmp rcx, rax
        jne zyros_net_blob_udp_no
        mov rax, qword ptr [r12 + 56]
        add rax, 48
        cmp byte ptr [rdi + 57], al
        jne zyros_net_blob_udp_no
        xor ecx, ecx
zyros_net_blob_udp_pattern:
        lea rax, [rcx + 16]
        cmp byte ptr [rdi + rcx + 58], al
        jne zyros_net_blob_udp_no
        inc rcx
        cmp rcx, 16
        jne zyros_net_blob_udp_pattern
        // IPv4 header checksum must verify.
        lea rsi, [rdi + 14]
        mov ecx, 20
        call zyros_net_blob_checksum
        test rax, rax
        jne zyros_net_blob_udp_no
        lea rdi, [r12 + 1024]
        // UDP checksum must verify when present (zero
        // is accepted per RFC 768, NW-01 model). The
        // pseudo-header scratch lives at +256.
        cmp word ptr [rdi + 40], 0
        je zyros_net_blob_udp_swap
        call zyros_net_blob_udp_pseudo
        lea rsi, [r12 + 256]
        mov ecx, 52
        call zyros_net_blob_checksum
        test rax, rax
        jne zyros_net_blob_udp_no
        lea rdi, [r12 + 1024]
zyros_net_blob_udp_swap:
        mov eax, dword ptr [rdi + 6]
        mov dword ptr [rdi], eax
        mov ax, word ptr [rdi + 10]
        mov word ptr [rdi + 4], ax
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 6], rax
        mov word ptr [rdi + 12], 0x0008
        mov eax, dword ptr [rdi + 26]
        mov dword ptr [r12 + 152], eax
        mov eax, dword ptr [rdi + 30]
        mov dword ptr [rdi + 26], eax
        mov eax, dword ptr [r12 + 152]
        mov dword ptr [rdi + 30], eax
        mov ax, word ptr [rdi + 34]
        mov cx, word ptr [rdi + 36]
        mov word ptr [rdi + 34], cx
        mov word ptr [rdi + 36], ax
        mov byte ptr [rdi + 22], 64
        mov word ptr [rdi + 24], 0
        lea rsi, [rdi + 14]
        mov ecx, 20
        call zyros_net_blob_checksum
        xchg al, ah
        lea rdi, [r12 + 1024]
        mov word ptr [rdi + 24], ax
        mov word ptr [rdi + 40], 0
        call zyros_net_blob_udp_pseudo
        lea rsi, [r12 + 256]
        mov ecx, 52
        call zyros_net_blob_checksum
        xchg al, ah
        test ax, ax
        jne zyros_net_blob_udp_csum
        mov ax, 0xffff
zyros_net_blob_udp_csum:
        lea rdi, [r12 + 1024]
        mov word ptr [rdi + 40], ax
        mov eax, {SYS_NET_SEND}
        mov esi, 74
        int 0x80
        cmp rax, 74
        jne zyros_net_blob_bad
        mov eax, 1
        ret
zyros_net_blob_udp_no:
        xor eax, eax
        ret

// Build the UDP pseudo-header + segment copy at +256
// (52 bytes) from the frame at +1024 for checksum
// verification/computation. Clobbers rax, rcx, rsi,
// rdi.
zyros_net_blob_udp_pseudo:
        lea rdi, [r12 + 1024]
        mov eax, dword ptr [rdi + 26]
        mov dword ptr [r12 + 256], eax
        mov eax, dword ptr [rdi + 30]
        mov dword ptr [r12 + 260], eax
        mov byte ptr [r12 + 264], 0
        mov byte ptr [r12 + 265], 17
        mov word ptr [r12 + 266], 0x2800
        xor ecx, ecx
zyros_net_blob_udp_pseudo_copy:
        mov al, byte ptr [rdi + rcx + 34]
        mov byte ptr [r12 + rcx + 268], al
        inc rcx
        cmp rcx, 40
        jne zyros_net_blob_udp_pseudo_copy
        ret

// Inbound frame that is not the awaited reply: answer an
// ARP request or ICMP echo request addressed to us, else
// count a classed drop. Frame at +1024, len at +144.
zyros_net_blob_handle_inbound:
        lea rdi, [r12 + 1024]
        cmp qword ptr [r12 + 144], 42
        jb zyros_net_blob_drop_frame
        cmp word ptr [rdi + 12], 0x0608
        je zyros_net_blob_inbound_arp
        cmp word ptr [rdi + 12], 0x0008
        je zyros_net_blob_inbound_ip
        jmp zyros_net_blob_drop_frame
zyros_net_blob_inbound_arp:
        cmp dword ptr [rdi + 14], 0x00080100
        jne zyros_net_blob_drop_frame
        cmp word ptr [rdi + 18], 0x0406
        jne zyros_net_blob_drop_frame
        cmp word ptr [rdi + 20], 0x0100
        jne zyros_net_blob_drop_frame
        cmp dword ptr [rdi + 38], 0x0f02000a
        jne zyros_net_blob_drop_frame
        // Build the ARP reply in place from the request.
        mov rax, qword ptr [rdi + 22]
        mov qword ptr [rdi], rax
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 6], rax
        mov word ptr [rdi + 20], 0x0200
        mov eax, dword ptr [rdi + 28]
        mov dword ptr [rdi + 38], eax
        mov rax, qword ptr [rdi]
        mov qword ptr [rdi + 32], rax
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 22], rax
        mov dword ptr [rdi + 28], 0x0f02000a
        mov eax, {SYS_NET_SEND}
        mov esi, 60
        int 0x80
        cmp rax, 60
        jne zyros_net_blob_bad
        ret
zyros_net_blob_inbound_ip:
        call check_ipv4_icmp
        test rax, rax
        je zyros_net_blob_drop_frame
        cmp byte ptr [rdi + 34], 8
        jne zyros_net_blob_drop_frame
        cmp byte ptr [rdi + 35], 0
        jne zyros_net_blob_drop_frame
        // Echo reply in place: swap MAC/IP, type 0, fix sums.
        mov rax, qword ptr [rdi + 6]
        mov qword ptr [r12 + 152], rax
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 6], rax
        mov rax, qword ptr [r12 + 152]
        mov qword ptr [rdi], rax
        mov eax, dword ptr [rdi + 26]
        mov dword ptr [r12 + 160], eax
        mov dword ptr [rdi + 26], 0x0f02000a
        mov eax, dword ptr [r12 + 160]
        mov dword ptr [rdi + 30], eax
        mov word ptr [rdi + 24], 0
        lea rsi, [rdi + 14]
        mov ecx, 20
        call zyros_net_blob_checksum
        xchg al, ah
        mov word ptr [rdi + 24], ax
        mov byte ptr [rdi + 34], 0
        mov word ptr [rdi + 36], 0
        lea rsi, [rdi + 34]
        mov rcx, qword ptr [r12 + 144]
        sub rcx, 34
        call zyros_net_blob_checksum
        xchg al, ah
        mov word ptr [rdi + 36], ax
        mov eax, {SYS_NET_SEND}
        mov rsi, qword ptr [r12 + 144]
        int 0x80
        cmp rax, qword ptr [r12 + 144]
        jne zyros_net_blob_bad
        ret
zyros_net_blob_drop_frame:
        inc qword ptr [r12 + 72]
        ret

// Validate IPv4/ICMP frame addressed to us: ethertype,
// dst MAC, version/IHL, total length, proto, dst IP and
// both checksums. rax=1 valid, 0 invalid. rdi preserved.
check_ipv4_icmp:
        cmp qword ptr [r12 + 144], 42
        jb zyros_net_blob_check_bad
        cmp word ptr [rdi + 12], 0x0008
        jne zyros_net_blob_check_bad
        mov rax, qword ptr [rdi]
        mov rcx, qword ptr [r12 + 88]
        shl rax, 16
        shl rcx, 16
        cmp rax, rcx
        jne zyros_net_blob_check_bad
        cmp byte ptr [rdi + 14], 0x45
        jne zyros_net_blob_check_bad
        movzx eax, word ptr [rdi + 16]
        xchg al, ah
        movzx eax, ax
        lea rcx, [rax + 14]
        cmp rcx, qword ptr [r12 + 144]
        ja zyros_net_blob_check_bad
        cmp eax, 28
        jb zyros_net_blob_check_bad
        cmp byte ptr [rdi + 23], 1
        jne zyros_net_blob_check_bad
        cmp dword ptr [rdi + 30], 0x0f02000a
        jne zyros_net_blob_check_bad
        push rdi
        lea rsi, [rdi + 14]
        mov ecx, 20
        call zyros_net_blob_checksum
        pop rdi
        test rax, rax
        jne zyros_net_blob_check_bad
        movzx eax, word ptr [rdi + 16]
        xchg al, ah
        movzx ecx, ax
        sub ecx, 20
        push rdi
        lea rsi, [rdi + 34]
        call zyros_net_blob_checksum
        pop rdi
        test rax, rax
        jne zyros_net_blob_check_bad
        mov eax, 1
        ret
zyros_net_blob_check_bad:
        xor eax, eax
        ret

// Awaited ARP reply? Validate and cache sender MAC.
zyros_net_blob_handle_arp_reply:
        lea rdi, [r12 + 1024]
        cmp qword ptr [r12 + 144], 42
        jb zyros_net_blob_arp_no
        cmp word ptr [rdi + 12], 0x0608
        jne zyros_net_blob_arp_no
        cmp dword ptr [rdi + 14], 0x00080100
        jne zyros_net_blob_arp_no
        cmp word ptr [rdi + 18], 0x0406
        jne zyros_net_blob_arp_no
        cmp word ptr [rdi + 20], 0x0200
        jne zyros_net_blob_arp_no
        mov eax, dword ptr [r12 + 104]
        cmp dword ptr [rdi + 28], eax
        jne zyros_net_blob_arp_no
        cmp dword ptr [rdi + 38], 0x0f02000a
        jne zyros_net_blob_arp_no
        mov rax, qword ptr [rdi + 22]
        mov qword ptr [r12 + 96], rax
        mov eax, dword ptr [r12 + 104]
        mov dword ptr [r12 + 128], eax
        mov qword ptr [r12 + 136], 1
        mov eax, 1
        ret
zyros_net_blob_arp_no:
        xor eax, eax
        ret

// Awaited ICMP echo reply for current seq?
zyros_net_blob_handle_echo_reply:
        lea rdi, [r12 + 1024]
        cmp qword ptr [r12 + 144], 74
        jne zyros_net_blob_echo_no
        call check_ipv4_icmp
        test rax, rax
        je zyros_net_blob_echo_no
        mov eax, dword ptr [r12 + 104]
        cmp dword ptr [rdi + 26], eax
        jne zyros_net_blob_echo_no
        cmp byte ptr [rdi + 34], 0
        jne zyros_net_blob_echo_no
        cmp byte ptr [rdi + 35], 0
        jne zyros_net_blob_echo_no
        cmp word ptr [rdi + 38], 0x3412
        jne zyros_net_blob_echo_no
        mov rax, qword ptr [r12 + 56]
        xchg al, ah
        cmp word ptr [rdi + 40], ax
        jne zyros_net_blob_echo_no
        // Payload pattern bytes 0..31 at +42.
        xor ecx, ecx
zyros_net_blob_echo_payload:
        cmp byte ptr [rdi + rcx + 42], cl
        jne zyros_net_blob_echo_no
        inc rcx
        cmp rcx, 32
        jne zyros_net_blob_echo_payload
        mov eax, 1
        ret
zyros_net_blob_echo_no:
        xor eax, eax
        ret

// Build ICMP echo request frame (74 bytes) for seq.
zyros_net_blob_build_echo:
        lea rdi, [r12 + 1024]
        mov ecx, 74
        xor eax, eax
        rep stosb
        lea rdi, [r12 + 1024]
        mov rax, qword ptr [r12 + 96]
        mov qword ptr [rdi], rax
        mov rax, qword ptr [r12 + 88]
        mov qword ptr [rdi + 6], rax
        mov word ptr [rdi + 12], 0x0008
        mov byte ptr [rdi + 14], 0x45
        mov word ptr [rdi + 16], 0x3c00
        mov rax, qword ptr [r12 + 56]
        add rax, 0x5a00
        xchg al, ah
        mov word ptr [rdi + 18], ax
        mov byte ptr [rdi + 22], 64
        mov byte ptr [rdi + 23], 1
        mov dword ptr [rdi + 26], 0x0f02000a
        mov eax, dword ptr [r12 + 104]
        mov dword ptr [rdi + 30], eax
        lea rsi, [rdi + 14]
        mov ecx, 20
        call zyros_net_blob_checksum
        xchg al, ah
        mov word ptr [rdi + 24], ax
        mov byte ptr [rdi + 34], 8
        mov word ptr [rdi + 38], 0x3412
        mov rax, qword ptr [r12 + 56]
        xchg al, ah
        mov word ptr [rdi + 40], ax
        xor ecx, ecx
zyros_net_blob_echo_fill:
        mov byte ptr [rdi + rcx + 42], cl
        inc rcx
        cmp rcx, 32
        jne zyros_net_blob_echo_fill
        lea rsi, [rdi + 34]
        mov ecx, 40
        call zyros_net_blob_checksum
        xchg al, ah
        mov word ptr [rdi + 36], ax
        ret

// RFC 1071 zyros_net_blob_checksum: rsi=ptr, rcx=len -> rax (0..0xffff).
// Clobbers rax, rcx, rdx, rsi, r8, r9, r10.
zyros_net_blob_checksum:
        xor eax, eax
        xor r8d, r8d
zyros_net_blob_csum_loop:
        cmp r8, rcx
        jae zyros_net_blob_csum_fold
        movzx r9d, byte ptr [rsi + r8]
        shl r9, 8
        lea r10, [r8 + 1]
        cmp r10, rcx
        jae zyros_net_blob_csum_add
        movzx edx, byte ptr [rsi + r10]
        add r9, rdx
zyros_net_blob_csum_add:
        add rax, r9
        add r8, 2
        jmp zyros_net_blob_csum_loop
zyros_net_blob_csum_fold:
        mov r9, rax
        shr r9, 16
        and rax, 0xffff
        add rax, r9
        mov r9, rax
        shr r9, 16
        and rax, 0xffff
        add rax, r9
        not rax
        and rax, 0xffff
        ret
zyros_net_blob_bad:
        ud2
    .global zyros_net_blob_end
zyros_net_blob_end:
    .size zyros_net_blob_start, .-zyros_net_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_NET_MAC = const zyros_abi::SYS_NET_MAC,
    SYS_NET_RECV = const zyros_abi::SYS_NET_RECV,
    SYS_NET_SEND = const zyros_abi::SYS_NET_SEND,
    SYS_RECV = const zyros_abi::SYS_RECV,
    SYS_SEND = const zyros_abi::SYS_SEND,
);

// NV-03 service blobs. Data slots: +0 magic, +8 pid, +56
// counter, +72 accumulator, +256 send buffer, +512 recv
// buffer. Console (image 3) owns serial output: recv ch0,
// write bytes out (its write is the serial path), exit 0 on
// the 0xff shutdown message. Ping/producer (image 4) and
// pong/consumer (image 5) prove directed-channel IPC:
// capability probes, 16 ping-pong rounds, then 32 producer
// messages in 8 acked batches of 4 (queue depth), exact
// checksum sum 11440, exit 21/22.
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_console_blob,"ax"
    .global zyros_console_blob_start
    .type zyros_console_blob_start, @function
zyros_console_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_console_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_console_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_console_blob_bad
zyros_console_blob_loop:
        mov eax, {SYS_RECV}
        xor edi, edi
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 1
        jb zyros_console_blob_bad
        cmp rax, 128
        ja zyros_console_blob_bad
        cmp rax, 1
        jne zyros_console_blob_write
        cmp byte ptr [r12 + 512], 0xff
        je zyros_console_blob_exit
zyros_console_blob_write:
        mov r14, rax
        mov eax, {SYS_WRITE}
        lea rdi, [r12 + 512]
        mov rsi, r14
        int 0x80
        cmp rax, r14
        jne zyros_console_blob_bad
        jmp zyros_console_blob_loop
zyros_console_blob_exit:
        xor eax, eax
        xor edi, edi
        int 0x80
zyros_console_blob_bad:
        ud2
    .global zyros_console_blob_end
zyros_console_blob_end:
    .size zyros_console_blob_start, .-zyros_console_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_RECV = const zyros_abi::SYS_RECV,
    SYS_WRITE = const zyros_abi::SYS_WRITE,
);
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_ping_blob,"ax"
    .global zyros_ping_blob_start
    .type zyros_ping_blob_start, @function
zyros_ping_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_ping_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_ping_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_ping_blob_bad
        // Probes: ungranted send ch0 -> -EPERM.
        mov eax, {SYS_SEND}
        xor edi, edi
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -1
        jne zyros_ping_blob_bad
        // Bad source pointer -> -EFAULT.
        mov eax, {SYS_SEND}
        mov edi, 2
        mov rsi, 0xffffffff80000000
        mov edx, 8
        int 0x80
        cmp rax, -14
        jne zyros_ping_blob_bad
        // Oversize message -> -EINVAL.
        mov eax, {SYS_SEND}
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 129
        int 0x80
        cmp rax, -22
        jne zyros_ping_blob_bad
        // Unknown channel -> -EINVAL.
        mov eax, {SYS_SEND}
        mov edi, 99
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -22
        jne zyros_ping_blob_bad
        // Recv cap not the fixed frame size -> -EINVAL.
        mov eax, {SYS_RECV}
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 64
        int 0x80
        cmp rax, -22
        jne zyros_ping_blob_bad
        // 16 ping-pong rounds on ch2/ch3.
        mov qword ptr [r12 + 56], 0
zyros_ping_blob_round:
        mov rax, qword ptr [r12 + 56]
        mov byte ptr [r12 + 256], 0x50
        mov byte ptr [r12 + 257], al
        lea rcx, [rax + rax*2]
        mov byte ptr [r12 + 258], cl
        lea rcx, [rax*4 + rax]
        mov byte ptr [r12 + 259], cl
        mov dword ptr [r12 + 260], 0
        mov eax, {SYS_SEND}
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        mov eax, {SYS_RECV}
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        cmp byte ptr [r12 + 512], 0x51
        jne zyros_ping_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_ping_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 16
        jne zyros_ping_blob_round
        // Producer: 8 batches of 4 messages (queue depth),
        // value (i+1)^2 for i=0..31, ack per batch on ch3.
        mov qword ptr [r12 + 56], 0
        mov qword ptr [r12 + 72], 0
zyros_ping_blob_batch:
        mov qword ptr [r12 + 64], 0
zyros_ping_blob_item:
        mov rax, qword ptr [r12 + 56]
        shl rax, 2
        add rax, qword ptr [r12 + 64]
        mov byte ptr [r12 + 256], 0x60
        mov byte ptr [r12 + 257], al
        lea rcx, [rax + 1]
        imul rcx, rcx
        mov word ptr [r12 + 258], cx
        mov dword ptr [r12 + 260], 0
        mov eax, {SYS_SEND}
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        inc qword ptr [r12 + 64]
        cmp qword ptr [r12 + 64], 4
        jne zyros_ping_blob_item
        mov eax, {SYS_RECV}
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        cmp byte ptr [r12 + 512], 0x61
        jne zyros_ping_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_ping_blob_bad
        movzx rax, word ptr [r12 + 514]
        add qword ptr [r12 + 72], rax
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 8
        jne zyros_ping_blob_batch
        cmp qword ptr [r12 + 72], 11440
        jne zyros_ping_blob_bad
        xor eax, eax
        mov edi, 21
        int 0x80
zyros_ping_blob_bad:
        ud2
    .global zyros_ping_blob_end
zyros_ping_blob_end:
    .size zyros_ping_blob_start, .-zyros_ping_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_RECV = const zyros_abi::SYS_RECV,
    SYS_SEND = const zyros_abi::SYS_SEND,
);
#[cfg(zyros_runtime)]
core::arch::global_asm!(
    r#"
    .section .text.zyros_pong_blob,"ax"
    .global zyros_pong_blob_start
    .type zyros_pong_blob_start, @function
zyros_pong_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_pong_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_pong_blob_bad
        mov r13, rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_pong_blob_bad
        // Bad recv buffer -> -EFAULT, message stays queued.
        mov eax, {SYS_RECV}
        mov edi, 2
        mov rsi, 0xffffffff80000000
        mov edx, 128
        int 0x80
        cmp rax, -14
        jne zyros_pong_blob_bad
        // Drain the 4 queue-fill messages in FIFO order.
        mov qword ptr [r12 + 56], 0
zyros_pong_blob_fill:
        mov eax, {SYS_RECV}
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        cmp byte ptr [r12 + 512], 0xf0
        jne zyros_pong_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_pong_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 4
        jne zyros_pong_blob_fill
        // Ack the drain to init on ch1.
        mov byte ptr [r12 + 256], 0xa0
        mov byte ptr [r12 + 257], 4
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, {SYS_SEND}
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        // 16 pong replies on ch3.
        mov qword ptr [r12 + 56], 0
zyros_pong_blob_round:
        mov eax, {SYS_RECV}
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        cmp byte ptr [r12 + 512], 0x50
        jne zyros_pong_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_pong_blob_bad
        mov byte ptr [r12 + 256], 0x51
        mov byte ptr [r12 + 257], al
        lea rcx, [rax + rax*2]
        mov byte ptr [r12 + 258], cl
        lea rcx, [rax*4 + rax]
        mov byte ptr [r12 + 259], cl
        mov dword ptr [r12 + 260], 0
        mov eax, {SYS_SEND}
        mov edi, 3
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 16
        jne zyros_pong_blob_round
        // Consumer: 8 batches of 4, verify value (i+1)^2,
        // ack each batch sum on ch3.
        mov qword ptr [r12 + 56], 0
zyros_pong_blob_batch:
        mov qword ptr [r12 + 64], 0
        mov qword ptr [r12 + 72], 0
zyros_pong_blob_item:
        mov eax, {SYS_RECV}
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        cmp byte ptr [r12 + 512], 0x60
        jne zyros_pong_blob_bad
        mov rax, qword ptr [r12 + 56]
        shl rax, 2
        add rax, qword ptr [r12 + 64]
        cmp byte ptr [r12 + 513], al
        jne zyros_pong_blob_bad
        lea rcx, [rax + 1]
        imul rcx, rcx
        cmp word ptr [r12 + 514], cx
        jne zyros_pong_blob_bad
        add qword ptr [r12 + 72], rcx
        inc qword ptr [r12 + 64]
        cmp qword ptr [r12 + 64], 4
        jne zyros_pong_blob_item
        mov byte ptr [r12 + 256], 0x61
        mov rax, qword ptr [r12 + 56]
        mov byte ptr [r12 + 257], al
        mov rax, qword ptr [r12 + 72]
        mov word ptr [r12 + 258], ax
        mov dword ptr [r12 + 260], 0
        mov eax, {SYS_SEND}
        mov edi, 3
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 8
        jne zyros_pong_blob_batch
        xor eax, eax
        mov edi, 22
        int 0x80
zyros_pong_blob_bad:
        ud2
    .global zyros_pong_blob_end
zyros_pong_blob_end:
    .size zyros_pong_blob_start, .-zyros_pong_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_RECV = const zyros_abi::SYS_RECV,
    SYS_SEND = const zyros_abi::SYS_SEND,
);

// NV-01a blob (pid 1/2): getpid, yield, initial sleep
// (96/128 ticks), compute 24M with register canary + spin
// counter, yield, exit 42/7. Data slots: +0 magic, +8 pid,
// +16 yield counter, +32 spin counter, +40 sleep requested,
// +64 string. No write syscall: no [USCHED-WRITE] record exists.
#[cfg(feature = "qemu-unified-sched-test")]
core::arch::global_asm!(
    r#"
    .section .text.zyros_unified_blob,"ax"
    .global zyros_unified_blob_start
    .type zyros_unified_blob_start, @function
zyros_unified_blob_start:
        mov r12d, 0x401000
        mov rbx, rsi
        mov r13, rdi
        mov r14, rsi
        mov rax, 0xc0ffee123456789a
        xor r14, rax
        cmp qword ptr [r12], rbx
        jne zyros_unified_blob_bad
        mov qword ptr [r12 + 8], rdi
        mov eax, {SYS_GETPID}
        int 0x80
        cmp rax, r13
        jne zyros_unified_blob_bad
        inc qword ptr [r12 + 16]
        mov eax, {SYS_YIELD}
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp r13, 1
        je zyros_unified_blob_a
        cmp r13, 2
        je zyros_unified_blob_b
        ud2
zyros_unified_blob_a:
        mov edi, 96
        call zyros_unified_blob_sleep
        mov r15, 24000000
        call zyros_unified_blob_compute
        inc qword ptr [r12 + 16]
        mov eax, {SYS_YIELD}
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp qword ptr [r12 + 16], 2
        jne zyros_unified_blob_bad
        xor eax, eax
        mov edi, 42
        int 0x80
        ud2
zyros_unified_blob_b:
        mov edi, 128
        call zyros_unified_blob_sleep
        mov r15, 24000000
        call zyros_unified_blob_compute
        inc qword ptr [r12 + 16]
        mov eax, {SYS_YIELD}
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp qword ptr [r12 + 16], 2
        jne zyros_unified_blob_bad
        xor eax, eax
        mov edi, 7
        int 0x80
        ud2
zyros_unified_blob_compute:
        mov rcx, r15
zyros_unified_blob_chunk:
        mov rdx, 65536
        cmp rcx, rdx
        jae zyros_unified_blob_inner
        mov rdx, rcx
zyros_unified_blob_inner:
        sub rcx, rdx
        add qword ptr [r12 + 32], rdx
zyros_unified_blob_spin:
        dec rdx
        jne zyros_unified_blob_spin
        cmp qword ptr [r12], rbx
        jne zyros_unified_blob_bad
        mov rax, rbx
        mov rdx, 0xc0ffee123456789a
        xor rax, rdx
        cmp rax, r14
        jne zyros_unified_blob_bad
        test rcx, rcx
        jne zyros_unified_blob_chunk
        ret
zyros_unified_blob_sleep:
        mov qword ptr [r12 + 40], rdi
        mov eax, {SYS_SLEEP}
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_unified_blob_bad
        ret
zyros_unified_blob_bad:
        ud2
    .global zyros_unified_blob_end
zyros_unified_blob_end:
    .size zyros_unified_blob_start, .-zyros_unified_blob_start
    .previous
    "#,
    SYS_GETPID = const zyros_abi::SYS_GETPID,
    SYS_SLEEP = const zyros_abi::SYS_SLEEP,
    SYS_YIELD = const zyros_abi::SYS_YIELD,
);
