// SPDX-License-Identifier: MIT OR Apache-2.0
// USR-01 (ADR-116): init is no longer a blob here;
// it is the Rust `userspace/init` program (image 13),
// loaded by the kernel at boot. NET-01 (ADR-112)
// likewise moved netsvc to `userspace/netsvc`
// (image 10). The blobs below are the remaining
// kernel-adjacent child/service programs.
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
