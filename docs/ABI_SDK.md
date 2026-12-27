# ZyrOS ABI & SDK (AD-09)

The user/kernel contract is **frozen at ABI v0.14**
(ADR-107, appended by ADR-112, ADR-113 and ADR-115). The single source of truth is the
`zyros-abi` crate (`crates/zyros-abi`): the kernel and
every ring-3 program compile against the same
constants, so the two sides cannot drift.

## Compatibility rules

- **Append-only.** Syscall numbers, errno values and
  argument conventions never change meaning. New
  capability appends a number (bumping the minor
  version) or versions its arguments, as `net_status`
  did in NW-04.
- A breaking change requires a new major version and
  a new ADR; it is never a silent edit.
- `crates/zyros-abi/tests/abi_compat.rs` pins the
  whole frozen table from outside the crate. Changing
  any pinned value fails that test first, by design.

## Entry ABI v1

A program starts at `_start(pid, magic)` with
`rdi = pid`, `rsi = process magic`, `rsp = STACK_TOP`,
no argv/envp/auxv. The loader publishes the magic at
`DATA_VA` (`0x401000`) and the pid at `DATA_VA + 8`;
`sdk::verify_entry` checks both slots against the
registers before anything else runs.

## Syscall convention

`int 0x80` (`SYSCALL_VECTOR`): rax = number,
rdi/rsi/rdx = arguments, rax = result. Failures
return `-errno` with the frozen errno values
(`EPERM` 1, `ENOENT` 2, `ESRCH` 3, `ECHILD` 10,
`EAGAIN` 11, `ENOMEM` 12, `EFAULT` 14, `EBUSY` 16,
`EINVAL` 22, `EPIPE` 32, `ENOSYS` 38,
`ETIMEDOUT` 110, `EIO` 5). Pointer
arguments are copy-in/out through writable NX leaves
only: a message in rodata is rejected, so copy
constants into a RW buffer first. IPC messages are at
most `IPC_MSG_BYTES` (128) bytes; channels are gated
by per-process grants (`CHAN_CONSOLE_OUT` 0,
`CHAN_CONSOLE_IN` 1 are the well-known pair).

| # | Name | Arguments |
|---|---|---|
| 0 | `exit` | rdi = code |
| 1 | `write` | rdi = ptr, rsi = len up to 256, kernel-chunked (console) |
| 2 | `yield` | — |
| 3 | `getpid` | — |
| 4 | `sleep` | rdi = ticks |
| 5 | `spawn` | rdi = image id (init) |
| 6 | `wait` | rdi = pid (init) |
| 7 | `send` | rdi = channel, rsi = ptr, rdx = len |
| 8 | `recv` | rdi = channel, rsi = ptr, rdx = cap |
| 9 | `svc_status` | rdi = service id (init) |
| 10 | `opcmd` | operator command path (init) |
| 11 | `kill` | rdi = pid (init) |
| 12 | `power` | rdi = shutdown/reboot (init) |
| 13 | `store` | rdi = op, note write/read (init) |
| 14 | `node` | rdi = ptr, rsi = cap 256, rdx = selector 0 health / 1 status (init) |
| 15 | `net_send` | frame pipe, grant-gated |
| 16 | `net_recv` | rdx = deadline ticks |
| 17 | `net_status` | rdi = version, rsi = selector |
| 18 | `net_mac` | grant-gated |
| 19 | `svc_control` | rdi = op, rsi = service id (init) |
| 20 | `net_info` | rdi = selector (link/tick/queues/drops), grant-gated |

Init-only syscalls refuse other callers with
`-EPERM`; grants refuse ungranted channels and the
network pipe the same way. The kernel never trusts a
pointer: every copy validates the caller's leaves.

## SDK

Enable the `sdk` feature of `zyros-abi` for typed
wrappers. Each wrapper is exactly one syscall — no
allocation, no hidden state, no extra gates — so
syscall accounting matches hand-written code.

```rust
#![no_std]
#![no_main]
use core::panic::PanicInfo;
use zyros_abi::sdk;

static mut BUFFER: [u8; 8] = *b"rust-ok\n";

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop { core::hint::spin_loop(); }
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    if !sdk::verify_entry(pid, magic) || sdk::getpid() != pid {
        sdk::exit(90);
    }
    // SAFETY: single-threaded entry; BUFFER is this
    // program's own RW page.
    let message = unsafe { &*core::ptr::addr_of!(BUFFER) };
    if sdk::write_console(message) != Ok(message.len()) {
        sdk::exit(94);
    }
    sdk::exit(0);
}
```

Wrappers today: `exit`, `getpid`, `write_console`,
`yield_now`, `sleep`, `send`, `recv`, `net_send`,
`net_recv`, `net_mac`, `net_info` (NET-01),
`verify_entry`, plus `raw_syscall` for numbers
without a wrapper yet and `Error::decode` for the
`-errno` convention. `userspace/hello`,
`userspace/oksvc` and `userspace/netsvc` are the
living examples; all run entirely on the SDK.
