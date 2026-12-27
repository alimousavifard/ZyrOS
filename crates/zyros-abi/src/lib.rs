// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_std]
//! Stable numeric contract for freestanding callers and the kernel.
mod numbers;
pub use numbers::*;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_are_append_only() {
        assert_eq!(
            [
                SYS_EXIT,
                SYS_WRITE,
                SYS_YIELD,
                SYS_GETPID,
                SYS_SLEEP,
                SYS_SPAWN,
                SYS_WAIT,
                SYS_SEND,
                SYS_RECV,
                SYS_SVC_STATUS,
                SYS_OPCMD,
                SYS_KILL,
                SYS_POWER,
                SYS_STORE,
                SYS_NODE,
                SYS_NET_SEND,
                SYS_NET_RECV,
                SYS_NET_STATUS,
                SYS_NET_MAC,
                SYS_SVC_CONTROL
            ],
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]
        );
        assert_eq!(
            [EPERM, ENOENT, ESRCH, ECHILD, EAGAIN, ENOMEM, EFAULT, EBUSY, EINVAL, EPIPE, ENOSYS],
            [1, 2, 3, 10, 11, 12, 14, 16, 22, 32, 38]
        );
        assert_eq!((SYSCALL_VECTOR, GRANT_NET, IPC_MSG_BYTES), (128, 256, 128));
        assert_eq!(
            (SVC_CONTROL_START, SVC_CONTROL_STOP, SVC_CONTROL_RESTART),
            (0, 1, 2)
        );
    }
}
