// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_std]
//! Stable numeric contract for freestanding callers and the kernel.
//! AD-09 (ADR-107) freezes ABI v0.11; NET-01 appends v0.12,
//! FIX-05..08 append v0.13, REC-01 appends v0.14 (EIO), USR-01 appends v0.15
//! (init boot-flags slot), FS-01 appends v0.16 (named-object
//! store ops, ENOSPC), D-01 appends v0.17
//! (`NODE_OP_DEVICE` selector), AGT-01 appends v0.18
//! (`NODE_OP_AGENT` selector), FAB-02 appends v0.19
//! (`NODE_OP_FABRIC` selector), STO-01 appends v0.20
//! (`STORE_FORMAT` store op), STO-07 appends v0.21
//! (`STORE_INSTALL_FORMAT` store op), STO-17 appends v0.22
//! (`STORE_GPT_REPAIR` store op), STO-19 appends v0.23
//! (multi-sector object store ops), VFS-01 appends v0.24
//! (`STORE_FS_VFS` directory/path store op), USR-02
//! appends v0.25 (`STORE_USERS` user/owner/mode store
//! op), USR-03 appends v0.26 (process uid:
//! `getuid`/`setuid`/`spawn_as` plus caller-uid store
//! enforcement), USR-04 appends v0.27 (`STORE_USERS`
//! password/auth/secret-line subops), SVC-02 appends
//! v0.28 (`STORE_UNITS` service-unit store op), LOG-01
//! appends v0.29 (`STORE_LOG` system-log store op),
//! USR-05 appends v0.30 (`STORE_USERS` group subops),
//! IPC-01 appends v0.31 (`ipc_policy`), and
//! AD-09 adds the typed
//! userspace SDK behind the `sdk` feature; the kernel
//! builds without it and sees only the numbers.
mod numbers;
pub use numbers::*;
#[cfg(feature = "sdk")]
pub mod sdk;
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
                SYS_SVC_CONTROL,
                SYS_NET_INFO,
                SYS_GETUID,
                SYS_SETUID,
                SYS_SPAWN_AS,
                SYS_IPC_POLICY
            ],
            [
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
                23, 24
            ]
        );
        assert_eq!(
            [
                EPERM, ENOENT, ESRCH, ECHILD, EAGAIN, ENOMEM, EFAULT, EBUSY, EINVAL, EPIPE, ENOSYS,
                ETIMEDOUT, EIO, ENOSPC
            ],
            [1, 2, 3, 10, 11, 12, 14, 16, 22, 32, 38, 110, 5, 28]
        );
        assert_eq!((SYSCALL_VECTOR, GRANT_NET, IPC_MSG_BYTES), (128, 256, 128));
        assert_eq!(
            (SVC_CONTROL_START, SVC_CONTROL_STOP, SVC_CONTROL_RESTART),
            (0, 1, 2)
        );
        // AD-09 freeze pins: version, entry ABI, window.
        assert_eq!((ABI_VERSION_MAJOR, ABI_VERSION_MINOR), (0, 31));
        assert_eq!(
            (
                NODE_LINE_BYTES,
                NODE_OP_HEALTH,
                NODE_OP_STATUS,
                NODE_OP_DEVICE,
                NODE_OP_AGENT,
                NODE_OP_FABRIC
            ),
            (256, 0, 1, 2, 3, 4)
        );
        assert_eq!(ENTRY_ABI_VERSION, 1);
        assert_eq!(DATA_VA, 0x401000);
        assert_eq!((CHAN_CONSOLE_OUT, CHAN_CONSOLE_IN), (0, 1));
        assert_eq!((INIT_BOOT_FLAGS_OFFSET, INIT_BOOT_FLAG_DEMO), (48, 1));
        // FS-01 append pins: store fs ops and bounds.
        assert_eq!(
            (STORE_FS_PUT, STORE_FS_GET, STORE_FS_LIST, STORE_FS_DELETE),
            (2, 3, 4, 5)
        );
        // STO-01 append pin: confirmed format store op.
        assert_eq!(STORE_FORMAT, 6);
        // STO-07 append pin: install format store op.
        assert_eq!(STORE_INSTALL_FORMAT, 7);
        // STO-17 append pin: GPT repair store op.
        assert_eq!(STORE_GPT_REPAIR, 8);
        // STO-19 append pins: big-object store ops.
        assert_eq!((STORE_FS_PUT_BIG, STORE_FS_GET_BIG), (9, 10));
        // VFS-01 append pins: path store op + errnos.
        assert_eq!(STORE_FS_VFS, 11);
        // USR-02 append pins: users store op + EACCES.
        assert_eq!(STORE_USERS, 12);
        // SVC-02 append pins: units store op + subops.
        assert_eq!(STORE_UNITS, 13);
        assert_eq!(STORE_LOG, 14);
        // USR-05 append pins: group subops.
        assert_eq!(
            (
                USER_OP_GROUP_CREATE,
                USER_OP_GROUP_LIST,
                USER_OP_GROUP_ADD,
                USER_OP_GROUP_REMOVE,
                USER_OP_GROUP_PRIMARY,
                USER_OP_CHGRP,
                USER_OP_META_GROUP,
                USER_OP_GROUPS_OF
            ),
            (13, 14, 15, 16, 17, 18, 19, 20)
        );
        assert_eq!(
            (
                UNIT_OP_DEFINE,
                UNIT_OP_LIST,
                UNIT_OP_SET_AUTOSTART,
                UNIT_OP_RECORD_EXIT
            ),
            (1, 2, 3, 4)
        );
        assert_eq!(EACCES, 13);
        assert_eq!((EEXIST, ENOTDIR, EISDIR, ENOTEMPTY), (17, 20, 21, 39));
        assert_eq!(BIG_OBJECT_MAX_BYTES, 3840);
        assert_eq!(
            (
                FS_BUFFER_BYTES,
                OBJECT_NAME_MAX_BYTES,
                OBJECT_DATA_MAX_BYTES,
                MAX_OBJECTS
            ),
            (256, 16, 192, 8)
        );
    }
}
