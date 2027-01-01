// SPDX-License-Identifier: MIT OR Apache-2.0
//! AD-09 (ADR-107) ABI compatibility gate: the frozen
//! v0.31 contract (IPC-01 append: ipc_policy;
//! USR-05 append: STORE_USERS group
//! subops; LOG-01 append: STORE_LOG;
//! SVC-02 append: STORE_UNITS;
//! USR-04 append: STORE_USERS
//! passwd/auth/secret-next subops; USR-03 append: getuid/setuid/
//! spawn_as process uid; USR-02 append: STORE_USERS;
//! VFS-01 append: STORE_FS_VFS;
//! STO-19 append: big-object store ops;
//! STO-17 append: STORE_GPT_REPAIR;
//! STO-07 append: STORE_INSTALL_FORMAT;
//! STO-01 append: STORE_FORMAT;
//! FAB-02 append: NODE_OP_FABRIC; AGT-01: NODE_OP_AGENT
//! selector; D-01 append: NODE_OP_DEVICE
//! selector; FS-01 append: named-object store
//! ops and ENOSPC; USR-01 append: init boot-flags slot,
//! no renumbering), pinned from outside the crate the
//! way a third-party program would depend on it. Any
//! renumbering, errno drift or entry-ABI change fails
//! here before it can break a built program. New
//! capability must append and bump the minor version,
//! updating this table deliberately in the same change.

use zyros_abi::*;

#[test]
fn frozen_v028_syscall_table() {
    assert_eq!((ABI_VERSION_MAJOR, ABI_VERSION_MINOR), (0, 31));
    assert_eq!(SYSCALL_VECTOR, 0x80);
    let table = [
        ("exit", SYS_EXIT, 0),
        ("write", SYS_WRITE, 1),
        ("yield", SYS_YIELD, 2),
        ("getpid", SYS_GETPID, 3),
        ("sleep", SYS_SLEEP, 4),
        ("spawn", SYS_SPAWN, 5),
        ("wait", SYS_WAIT, 6),
        ("send", SYS_SEND, 7),
        ("recv", SYS_RECV, 8),
        ("svc_status", SYS_SVC_STATUS, 9),
        ("opcmd", SYS_OPCMD, 10),
        ("kill", SYS_KILL, 11),
        ("power", SYS_POWER, 12),
        ("store", SYS_STORE, 13),
        ("node", SYS_NODE, 14),
        ("net_send", SYS_NET_SEND, 15),
        ("net_recv", SYS_NET_RECV, 16),
        ("net_status", SYS_NET_STATUS, 17),
        ("net_mac", SYS_NET_MAC, 18),
        ("svc_control", SYS_SVC_CONTROL, 19),
        ("net_info", SYS_NET_INFO, 20),
        ("getuid", SYS_GETUID, 21),
        ("setuid", SYS_SETUID, 22),
        ("spawn_as", SYS_SPAWN_AS, 23),
        ("ipc_policy", SYS_IPC_POLICY, 24),
    ];
    for (name, number, frozen) in table {
        assert_eq!(number, frozen, "syscall {name} renumbered");
    }
}

#[test]
fn frozen_v019_errno_and_constants() {
    assert_eq!(
        [
            EPERM, ENOENT, ECHILD, EAGAIN, ENOMEM, EFAULT, EBUSY, EINVAL, EPIPE, ENOSYS, ESRCH,
            ETIMEDOUT, EIO, ENOSPC
        ],
        [1, 2, 10, 11, 12, 14, 16, 22, 32, 38, 3, 110, 5, 28]
    );
    assert_eq!(IPC_MSG_BYTES, 128);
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
    assert_eq!(GRANT_NET, 256);
    assert_eq!((STORE_WRITE_NOTE, STORE_READ_NOTE), (0, 1));
    assert_eq!(
        (STORE_FS_PUT, STORE_FS_GET, STORE_FS_LIST, STORE_FS_DELETE),
        (2, 3, 4, 5)
    );
    assert_eq!(STORE_FORMAT, 6);
    assert_eq!(STORE_INSTALL_FORMAT, 7);
    assert_eq!(STORE_GPT_REPAIR, 8);
    assert_eq!((STORE_FS_PUT_BIG, STORE_FS_GET_BIG), (9, 10));
    assert_eq!(STORE_FS_VFS, 11);
    assert_eq!(STORE_USERS, 12);
    assert_eq!(STORE_UNITS, 13);
    assert_eq!(STORE_LOG, 14);
    assert_eq!(
        (
            UNIT_OP_DEFINE,
            UNIT_OP_LIST,
            UNIT_OP_SET_AUTOSTART,
            UNIT_OP_RECORD_EXIT
        ),
        (1, 2, 3, 4)
    );
    assert_eq!(
        (USER_OP_PASSWD, USER_OP_AUTH, USER_OP_SECRET_NEXT),
        (10, 11, 12)
    );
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
    assert_eq!((POWER_SHUTDOWN, POWER_REBOOT), (0, 1));
    assert_eq!(
        (SVC_CONTROL_START, SVC_CONTROL_STOP, SVC_CONTROL_RESTART),
        (0, 1, 2)
    );
    assert_eq!((INIT_BOOT_FLAGS_OFFSET, INIT_BOOT_FLAG_DEMO), (48, 1));
}

#[test]
fn frozen_entry_abi_v1() {
    assert_eq!(ENTRY_ABI_VERSION, 1);
    assert_eq!(DATA_VA, 0x401000);
    assert_eq!((CHAN_CONSOLE_OUT, CHAN_CONSOLE_IN), (0, 1));
}

#[cfg(feature = "sdk")]
#[test]
fn sdk_error_decode_matches_errno_contract() {
    use zyros_abi::sdk::Error;
    assert_eq!(Error::decode(8), Ok(8));
    assert_eq!(Error::decode((-EPIPE) as u64), Err(Error(EPIPE)));
}
