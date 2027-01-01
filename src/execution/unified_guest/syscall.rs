// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
/// FS-01 classed fs refusal record. `mount` is set
/// only for the recovery/read-only class, naming the
/// exact mount state that refused the append.
fn log_fs_refused(op: &str, class: &str, errno: i64, mount: Option<&str>) {
    serial::write_str("[RT-STORE-FS] op=");
    serial::write_str(op);
    serial::write_str(" result=refused class=");
    serial::write_str(class);
    if let Some(mount) = mount {
        serial::write_str(" mount=");
        serial::write_str(mount);
    }
    serial::write_str(" errno=");
    serial::write_dec_u64(errno as u64);
    serial::write_str("\r\n");
}
/// VFS-01: FsError class/errno mapping shared by the
/// flat and path surfaces.
fn fs_error_class(error: crate::storage::FsError) -> (&'static str, i64) {
    use crate::storage::FsError;
    match error {
        FsError::ReadOnly => ("read-only", EPERM),
        FsError::InvalidName | FsError::InvalidData => ("invalid", EINVAL),
        FsError::Full | FsError::SequenceExhausted => ("full", ENOSPC),
        FsError::NotFound => ("missing", ENOENT),
        FsError::Exists => ("exists", EEXIST),
        FsError::NotDir => ("not-dir", ENOTDIR),
        FsError::IsDir => ("is-dir", EISDIR),
        FsError::NotEmpty => ("not-empty", ENOTEMPTY),
        FsError::PermissionDenied => ("denied", EACCES),
    }
}

fn vfs_op_name(subop: u8) -> &'static str {
    match subop {
        1 => "mkdir",
        2 => "rmdir",
        3 => "list",
        4 => "stat",
        5 => "rename",
        6 => "put",
        7 => "get",
        8 => "delete",
        9 => "putbig",
        10 => "getbig",
        _ => "vfs",
    }
}

fn log_vfs_refused(subop: u8, class: &str, errno: i64) {
    serial::write_str("[RT-VFS] op=");
    serial::write_str(vfs_op_name(subop));
    serial::write_str(" result=refused class=");
    serial::write_str(class);
    serial::write_str(" errno=");
    serial::write_dec_u64(errno as u64);
    serial::write_str("\r\n");
}

/// USR-03: whether caller `uid` is a known enabled
/// user (root/operator built-ins included). A
/// disabled or unknown descriptor uid is denied
/// every store op, fail-closed.
fn caller_enabled(context: &UnifiedContext, uid: u16) -> bool {
    context
        .store
        .record
        .user_by_uid(uid)
        .is_some_and(|user| !user.disabled)
}

/// IPC-01: kernel-known identity of `pid` for
/// `channel`: descriptor uid, primary gid, and
/// membership in the endpoint gid from the
/// persistent group table. `None` when the uid is
/// unknown or disabled (fail closed).
fn ipc_caller(context: &UnifiedContext, pid: u64, channel: u64) -> Option<IpcCaller> {
    let uid = context.spawn.uid_of(pid)?;
    if !caller_enabled(context, uid) {
        return None;
    }
    let gid = context.store.record.user_primary_gid(uid).unwrap_or(uid);
    let member = context
        .ipc
        .policy(channel)
        .is_some_and(|policy| context.store.record.user_is_member(uid, policy.gid));
    Some(IpcCaller::new(uid, gid, member))
}

fn log_ipc_deny(op: &str, pid: u64, uid: u16, gid: u16, channel: u64) {
    serial::write_str("[RT-IPC-DENY] op=");
    serial::write_str(op);
    serial::write_str(" pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" uid=");
    serial::write_dec_u64(u64::from(uid));
    serial::write_str(" gid=");
    serial::write_dec_u64(u64::from(gid));
    serial::write_str(" chan=");
    serial::write_dec_u64(channel);
    serial::write_str(" result=refused class=access errno=");
    serial::write_dec_u64(EACCES as u64);
    serial::write_str("\r\n");
}

/// USR-03: caller-uid read decision for a flat
/// object name, resolved to its real VFS path (a
/// same-basename file in a directory keeps that
/// directory's ancestors and owner/mode; a legacy
/// root object is `/<name>`). Missing objects are
/// `false` here and keep their ENOENT class at the
/// call site, which checks existence first.
fn flat_read_allowed(context: &UnifiedContext, uid: u16, name: &[u8]) -> bool {
    let record = &context.store.record;
    let mut path = [0u8; crate::storage::VFS_PATH_MAX_BYTES];
    let path: &[u8] = match record.vfs_file_path_for(name) {
        Some(found) => {
            path[..found.len()].copy_from_slice(found);
            &path[..found.len()]
        }
        None => {
            path[0] = b'/';
            path[1..1 + name.len()].copy_from_slice(name);
            &path[..1 + name.len()]
        }
    };
    record.access_allowed(uid, path, false) == Some(true)
}

/// VFS-01 (ADR-154): STORE_FS_VFS dispatch. USR-03:
/// any process may call it; the kernel enforces the
/// caller descriptor `uid` against owner/mode (root
/// bypasses, fabric.key is root-only).
/// Shape, buffer, path, model class, quota, then
/// device, mirroring the flat fs refusal order.
/// Quota refusals log class=quota-storage with
/// -EAGAIN. Mutations append one v5 record and flush before
/// returning (putbig: chunks, flush, header, flush,
/// readback); list/stat/get serve last-good.
#[inline(never)]
fn handle_store_vfs(
    context: &mut UnifiedContext,
    id: u64,
    slot: usize,
    root: u64,
    mut frame: UserFrame,
    uid: u16,
) {
    let input_len = frame.rdx;
    if !(3..=NODE_LINE_BYTES as u64).contains(&input_len)
        || !node_buffer_valid(context, root, frame.rsi)
    {
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let Some(input) = copyin256(context, root, frame.rsi, input_len) else {
        frame.rax = (-EFAULT) as u64;
        resume(context, id, slot, frame);
        return;
    };
    let subop = input[0];
    let path_len = usize::from(input[1]);
    let total = input_len as usize;
    if !(1..=10).contains(&subop)
        || path_len == 0
        || path_len > crate::storage::VFS_PATH_MAX_BYTES
        || 2 + path_len > total
    {
        log_vfs_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let mut path = [0u8; crate::storage::VFS_PATH_MAX_BYTES];
    path[..path_len].copy_from_slice(&input[2..2 + path_len]);
    let path = &path[..path_len];
    let payload = &input[2 + path_len..total];
    let root_path = path == b"/";
    if !root_path && !crate::storage::vfs_path_is_valid(path) {
        log_vfs_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    // Payload shape per subop.
    let shape_ok = match subop {
        1 | 2 | 4 | 7 | 8 | 10 => payload.is_empty(),
        3 => payload.len() <= 1,
        5 => crate::storage::vfs_path_is_valid(payload),
        6 => payload.len() <= crate::storage::OBJECT_DATA_MAX_BYTES,
        9 => payload.len() == 2,
        _ => false,
    };
    if !shape_ok || (root_path && !matches!(subop, 3 | 4)) {
        log_vfs_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let tick = exceptions::userpreempt::tick_cell();
    match subop {
        // Read-only subops serve the mounted last-good.
        3 | 4 | 7 | 10 => {
            // USR-03: caller-uid read gate (stat/list
            // included, stricter than Unix stat). A
            // missing path keeps its ENOENT class from
            // the result closure below.
            if context.store.record.vfs_stat(path).is_some()
                && context.store.record.access_allowed(uid, path, false) != Some(true)
            {
                log_vfs_refused(subop, "denied", EACCES);
                frame.rax = (-EACCES) as u64;
                resume(context, id, slot, frame);
                return;
            }
            if !context.quotas.admit_storage_read(tick) {
                // Logged as class=quota-storage.
                log_vfs_refused(subop, "quota-storage", EAGAIN);
                frame.rax = (-EAGAIN) as u64;
                resume(context, id, slot, frame);
                return;
            }
            context.store.reads += 1;
            let record = &context.store.record;
            let mut out = [0u8; NODE_LINE_BYTES];
            let mut out_len = 0usize;
            let result: Result<usize, i64> = (|| {
                match subop {
                    4 => {
                        let stat = record.vfs_stat(path).ok_or(ENOENT)?;
                        let kind = stat.kind.as_str().as_bytes();
                        out[..kind.len()].copy_from_slice(kind);
                        out_len = kind.len();
                        out[out_len] = b':';
                        out_len += 1;
                        out_len += write_dec(&mut out[out_len..], stat.size);
                        Ok(out_len)
                    }
                    3 => {
                        if record.vfs_stat(path).map(|stat| stat.kind)
                            != Some(crate::storage::VfsKind::Dir)
                        {
                            return Err(if record.vfs_stat(path).is_some() {
                                ENOTDIR
                            } else {
                                ENOENT
                            });
                        }
                        // Paginated: payload[0] is the
                        // child offset; output is
                        // [returned_count][entries], whole
                        // entries only, never truncated.
                        let offset = payload.first().copied().unwrap_or(0) as usize;
                        out_len = 1;
                        let mut returned = 0usize;
                        // USR-03: list only children the
                        // caller may read (fabric.key is
                        // never listed for non-root); the
                        // page offset counts visible
                        // children. Root sees every child,
                        // exactly as before.
                        let mut visible = 0usize;
                        for index in 0..record.vfs_child_count(path) {
                            let (kind, name, size) =
                                record.vfs_child_at(path, index).expect("counted");
                            let mut child = [0u8; crate::storage::VFS_PATH_MAX_BYTES];
                            if path.len() + 1 + name.len() > child.len() {
                                continue;
                            }
                            let child_len = if path == b"/" {
                                child[0] = b'/';
                                child[1..1 + name.len()].copy_from_slice(name);
                                1 + name.len()
                            } else {
                                child[..path.len()].copy_from_slice(path);
                                child[path.len()] = b'/';
                                child[path.len() + 1..path.len() + 1 + name.len()]
                                    .copy_from_slice(name);
                                path.len() + 1 + name.len()
                            };
                            if record.access_allowed(uid, &child[..child_len], false) != Some(true)
                            {
                                continue;
                            }
                            if visible < offset {
                                visible += 1;
                                continue;
                            }
                            visible += 1;
                            let entry_len = name.len() + 1 + kind.as_str().len() + 1 + 4;
                            if out_len + entry_len + usize::from(returned > 0) > NODE_LINE_BYTES {
                                break;
                            }
                            if returned > 0 {
                                out[out_len] = b' ';
                                out_len += 1;
                            }
                            out[out_len..out_len + name.len()].copy_from_slice(name);
                            out_len += name.len();
                            out[out_len] = b':';
                            out_len += 1;
                            let kind = kind.as_str().as_bytes();
                            out[out_len..out_len + kind.len()].copy_from_slice(kind);
                            out_len += kind.len();
                            out[out_len] = b':';
                            out_len += 1;
                            out_len += write_dec(&mut out[out_len..], size);
                            returned += 1;
                        }
                        out[0] = returned as u8;
                        Ok(out_len)
                    }
                    7 => {
                        match record.vfs_stat(path) {
                            None => return Err(ENOENT),
                            Some(stat) if stat.kind == crate::storage::VfsKind::Dir => {
                                return Err(EISDIR)
                            }
                            _ => {}
                        }
                        let data = record
                            .object_get(crate::storage::vfs_basename(path))
                            .ok_or(EIO)?;
                        out[..data.len()].copy_from_slice(data);
                        Ok(data.len())
                    }
                    _ => {
                        // getbig
                        match record.vfs_stat(path) {
                            None => return Err(ENOENT),
                            Some(stat) if stat.kind == crate::storage::VfsKind::Dir => {
                                return Err(EISDIR)
                            }
                            _ => {}
                        }
                        let big = record
                            .big_object()
                            .filter(|big| big.name_bytes() == crate::storage::vfs_basename(path))
                            .ok_or(ENOENT)?;
                        if !install_workspace().big_cache.validates(&big) {
                            return Err(EIO);
                        }
                        out[..2].copy_from_slice(&(big.total_len as u16).to_le_bytes());
                        out[2..6].copy_from_slice(&big.total_crc.to_le_bytes());
                        out[6] = big.chunk_count as u8;
                        Ok(big.total_len)
                    }
                }
            })();
            match result {
                Ok(len) => {
                    let copy_len = if subop == 10 { 7 } else { len };
                    copyout(context, root, frame.rsi, &out[..copy_len]);
                    serial::write_str("[RT-VFS] op=");
                    serial::write_str(vfs_op_name(subop));
                    serial::write_str(" result=ok seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" path=");
                    serial::write_str(core::str::from_utf8(path).unwrap_or("?"));
                    serial::write_str(" len=");
                    serial::write_dec_u64(len as u64);
                    serial::write_str("\r\n");
                    frame.rax = len as u64;
                }
                Err(errno) => {
                    log_vfs_refused(
                        subop,
                        match errno {
                            ENOENT => "missing",
                            ENOTDIR => "not-dir",
                            EISDIR => "is-dir",
                            _ => "corrupt",
                        },
                        errno,
                    );
                    frame.rax = (-errno) as u64;
                }
            }
            resume(context, id, slot, frame);
        }
        // putbig: span allocation, then the STO-19
        // chunk/header ordering via io::start_big.
        9 => {
            let total_len = usize::from(u16::from_le_bytes([payload[0], payload[1]]));
            let chunks = total_len.div_ceil(crate::storage::CHUNK_DATA_BYTES);
            let start = if total_len == 0 || total_len > crate::storage::BIG_OBJECT_MAX_BYTES {
                None
            } else {
                context.store.alloc_span(1 + chunks)
            };
            let outcome = match start {
                Some(start) => context
                    .store
                    .vfs_put_big_record_as(uid, path, total_len, start),
                None if total_len == 0 || total_len > crate::storage::BIG_OBJECT_MAX_BYTES => {
                    Err(crate::storage::FsError::InvalidData)
                }
                None => Err(crate::storage::FsError::Full),
            };
            let record = match outcome {
                Ok(record) => record,
                Err(error) => {
                    let (class, errno) = fs_error_class(error);
                    log_vfs_refused(subop, class, errno);
                    frame.rax = (-errno) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
            };
            if !context.quotas.admit_storage_write(tick, total_len as u64) {
                // Logged as class=quota-storage.
                log_vfs_refused(subop, "quota-storage", EAGAIN);
                frame.rax = (-EAGAIN) as u64;
                resume(context, id, slot, frame);
                return;
            }
            let start = start.expect("allocated");
            if context.store.prepare_append(1 + chunks) != Some(start) {
                fail("store-big-alloc", start as u64);
            }
            let base = crate::storage::vfs_basename(path);
            let mut name = [0u8; crate::storage::OBJECT_NAME_MAX_BYTES];
            name[..base.len()].copy_from_slice(base);
            let append = io::PendingAppend {
                record,
                owner: slot as u8,
                kind: io::AppendKind::FsPutBig {
                    name,
                    name_len: base.len(),
                    data_len: total_len,
                },
            };
            if let Some(errno) = io::start_big(context, id, frame, append, start) {
                frame.rax = (-errno) as u64;
                resume(context, id, slot, frame);
            }
        }
        // Single-append mutations.
        _ => {
            let outcome = match subop {
                1 => context.store.vfs_mkdir_record_as(uid, path),
                2 => context.store.vfs_rmdir_record_as(uid, path),
                5 => context.store.vfs_rename_record_as(uid, path, payload),
                6 => context.store.vfs_put_record_as(uid, path, payload),
                _ => context.store.vfs_delete_record_as(uid, path),
            };
            let record = match outcome {
                Ok(record) => record,
                Err(error) => {
                    let (class, errno) = fs_error_class(error);
                    log_vfs_refused(subop, class, errno);
                    frame.rax = (-errno) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
            };
            let charge = if subop == 6 {
                payload.len() as u64
            } else {
                path_len as u64
            };
            if !context.quotas.admit_storage_write(tick, charge) {
                log_vfs_refused(subop, "quota-storage", EAGAIN);
                frame.rax = (-EAGAIN) as u64;
                resume(context, id, slot, frame);
                return;
            }
            let mut stored_path = [0u8; crate::storage::VFS_PATH_MAX_BYTES];
            stored_path[..path_len].copy_from_slice(path);
            let append = io::PendingAppend {
                record,
                owner: slot as u8,
                kind: io::AppendKind::Vfs {
                    subop,
                    path: stored_path,
                    path_len,
                    result_len: if subop == 6 { payload.len() } else { 0 },
                },
            };
            if let Some(errno) = io::start(context, id, frame, Some(append)) {
                frame.rax = (-errno) as u64;
                resume(context, id, slot, frame);
            }
        }
    }
}

fn user_op_name(subop: u8) -> &'static str {
    match subop {
        1 => "create",
        2 => "list",
        3 => "disable",
        4 => "chmod",
        5 => "chown",
        6 => "check",
        7 => "read-as",
        8 => "write-as",
        9 => "meta",
        10 => "passwd",
        11 => "auth",
        12 => "secret-next",
        13 => "group-create",
        14 => "group-list",
        15 => "group-add",
        16 => "group-remove",
        17 => "group-primary",
        18 => "chgrp",
        19 => "meta-group",
        20 => "groups-of",
        _ => "users",
    }
}

fn log_users_refused(subop: u8, class: &str, errno: i64) {
    serial::write_str("[RT-USERS] op=");
    serial::write_str(user_op_name(subop));
    serial::write_str(" result=refused class=");
    serial::write_str(class);
    serial::write_str(" errno=");
    serial::write_dec_u64(errno as u64);
    serial::write_str("\r\n");
}

/// USR-02 (ADR-155): STORE_USERS dispatch. USR-03:
/// administrative subops (create/disable/chmod/chown
/// and USR-05 group-create/add/remove/primary/chgrp)
/// stay init/root-only; check/read-as/write-as may
/// name only the caller unless the caller is root;
/// meta needs caller read access; list needs a known
/// enabled caller. Shape, buffer, model class, quota,
/// then device, mirroring the VFS refusal order.
/// Identity is operator-selected, never
/// authenticated. Mutations append one v6 record
/// and flush before returning; list/check/meta/
/// read-as serve last-good, with mode-bit
/// enforcement on check/read-as/write-as.
#[inline(never)]
fn handle_store_users(
    context: &mut UnifiedContext,
    id: u64,
    slot: usize,
    root: u64,
    mut frame: UserFrame,
    pid: u64,
    uid: u16,
) {
    let input_len = frame.rdx;
    if !(2..=NODE_LINE_BYTES as u64).contains(&input_len)
        || !node_buffer_valid(context, root, frame.rsi)
    {
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let Some(input) = copyin256(context, root, frame.rsi, input_len) else {
        frame.rax = (-EFAULT) as u64;
        resume(context, id, slot, frame);
        return;
    };
    let subop = input[0];
    let arg_len = usize::from(input[1]);
    let total = input_len as usize;
    if !(1..=20).contains(&subop)
        || arg_len > crate::storage::VFS_PATH_MAX_BYTES
        || 2 + arg_len > total
    {
        log_users_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let mut arg = [0u8; crate::storage::VFS_PATH_MAX_BYTES];
    arg[..arg_len].copy_from_slice(&input[2..2 + arg_len]);
    let arg = &arg[..arg_len];
    let payload = &input[2 + arg_len..total];
    let path_ok = arg == b"/" || crate::storage::vfs_path_is_valid(arg);
    let shape_ok = match subop {
        1 => {
            crate::storage::user_name_is_valid(arg)
                && (payload.is_empty() || crate::storage::vfs_path_is_valid(payload))
        }
        2 => arg.is_empty() && payload.len() <= 1,
        3 => crate::storage::user_name_is_valid(arg) && payload.is_empty(),
        4 => path_ok && payload.len() == 2,
        5 => path_ok && crate::storage::user_name_is_valid(payload),
        6 => {
            path_ok
                && payload.len() >= 2
                && payload[0] <= 1
                && crate::storage::user_name_is_valid(&payload[1..])
        }
        7 => path_ok && crate::storage::user_name_is_valid(payload),
        8 => {
            crate::storage::vfs_path_is_valid(arg)
                && !payload.is_empty()
                && payload[0] > 0
                && usize::from(payload[0]) < payload.len()
                && crate::storage::user_name_is_valid(&payload[1..1 + usize::from(payload[0])])
                && payload.len() - 1 - usize::from(payload[0])
                    <= crate::storage::OBJECT_DATA_MAX_BYTES
        }
        9 => path_ok && payload.is_empty(),
        // USR-04: arg user name, payload plaintext
        // password (shape only; never logged).
        10 | 11 => {
            crate::storage::user_name_is_valid(arg)
                && (crate::storage::PASSWD_MIN_BYTES..=crate::storage::PASSWD_MAX_BYTES)
                    .contains(&payload.len())
                && payload.iter().all(|&byte| (0x21..=0x7e).contains(&byte))
        }
        12 => arg.is_empty() && payload.is_empty(),
        // USR-05 group subops (see numbers.rs).
        13 => crate::storage::group_name_is_valid(arg) && payload.is_empty(),
        14 => arg.is_empty() && payload.len() <= 1,
        15..=17 => {
            crate::storage::user_name_is_valid(arg) && crate::storage::group_name_is_valid(payload)
        }
        18 => path_ok && crate::storage::group_name_is_valid(payload),
        19 => path_ok && payload.is_empty(),
        20 => crate::storage::user_name_is_valid(arg) && payload.is_empty(),
        _ => false,
    };
    if !shape_ok {
        log_users_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    // USR-03 caller-uid gates, before quota/device.
    let named_user: Option<&[u8]> = match subop {
        6 => Some(&payload[1..]),
        7 => Some(payload),
        8 => Some(&payload[1..1 + usize::from(payload[0])]),
        _ => None,
    };
    let gate: Option<(&str, i64)> =
        if (matches!(subop, 1 | 3 | 4 | 5 | 10 | 13 | 15 | 16 | 17 | 18) && (pid != 1 || uid != 0))
            || (matches!(subop, 11 | 12) && pid != 1)
        {
            Some(("perm", EPERM))
        } else if let Some(name) = named_user {
            match context.store.record.user_by_name(name) {
                // Unknown user keeps its ENOENT class below.
                Some(user) if uid != 0 && user.uid != uid => Some(("denied", EACCES)),
                _ => None,
            }
        } else if matches!(subop, 9 | 19)
            && context.store.record.vfs_stat(arg).is_some()
            && context.store.record.access_allowed(uid, arg, false) != Some(true)
        {
            Some(("denied", EACCES))
        } else {
            None
        };
    if let Some((class, errno)) = gate {
        log_users_refused(subop, class, errno);
        frame.rax = (-errno) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let tick = exceptions::userpreempt::tick_cell();
    match subop {
        // Read-only subops serve the mounted last-good.
        2 | 6 | 7 | 9 | 11 | 12 | 14 | 19 | 20 => {
            if !context.quotas.admit_storage_read(tick) {
                log_users_refused(subop, "quota-storage", EAGAIN);
                frame.rax = (-EAGAIN) as u64;
                resume(context, id, slot, frame);
                return;
            }
            context.store.reads += 1;
            let record = &context.store.record;
            let mut out = [0u8; NODE_LINE_BYTES];
            let result: Result<usize, i64> = (|| {
                match subop {
                    2 => {
                        let offset = payload.first().copied().unwrap_or(0) as usize;
                        let mut out_len = 1usize;
                        let mut returned = 0usize;
                        for index in offset..record.user_count() {
                            let user = record.user_at(index).expect("counted");
                            let state: &[u8] = if user.disabled {
                                b"disabled"
                            } else {
                                b"enabled"
                            };
                            // uid (<=5 digits) + 3 colons +
                            // name + home + state.
                            let entry_len = 5 + 3 + user.name_len + user.home_len + state.len();
                            if out_len + entry_len + usize::from(returned > 0) > NODE_LINE_BYTES {
                                break;
                            }
                            if returned > 0 {
                                out[out_len] = b' ';
                                out_len += 1;
                            }
                            out_len += write_dec(&mut out[out_len..], usize::from(user.uid));
                            out[out_len] = b':';
                            out_len += 1;
                            out[out_len..out_len + user.name_len]
                                .copy_from_slice(user.name_bytes());
                            out_len += user.name_len;
                            out[out_len] = b':';
                            out_len += 1;
                            out[out_len..out_len + user.home_len]
                                .copy_from_slice(user.home_bytes());
                            out_len += user.home_len;
                            out[out_len] = b':';
                            out_len += 1;
                            out[out_len..out_len + state.len()].copy_from_slice(state);
                            out_len += state.len();
                            returned += 1;
                        }
                        out[0] = returned as u8;
                        Ok(out_len)
                    }
                    6 => match record.access_check(&payload[1..], arg, payload[0] == 1) {
                        Ok(allowed) => Ok(usize::from(allowed)),
                        Err(error) => Err(fs_error_class(error).1),
                    },
                    9 => {
                        let (owner, mode) = record.path_owner_mode(arg).ok_or(ENOENT)?;
                        let mut out_len = write_dec(&mut out, usize::from(owner));
                        out[out_len] = b':';
                        out_len += 1;
                        for shift in [6, 3, 0] {
                            out[out_len] = b'0' + ((mode >> shift) & 7) as u8;
                            out_len += 1;
                        }
                        Ok(out_len)
                    }
                    14 => {
                        // USR-05 group list, paginated
                        // whole entries like user list:
                        // gid:name:members:primary with
                        // comma-joined uids or `-`.
                        let offset = payload.first().copied().unwrap_or(0) as usize;
                        let mut out_len = 1usize;
                        let mut returned = 0usize;
                        for index in offset..record.group_count() {
                            let group = record.group_at(index).expect("counted");
                            // Worst entry: gid + name +
                            // 6 uids x2 lists + separators.
                            let entry_len = 5 + 3 + group.name_len + 24;
                            if out_len + entry_len + usize::from(returned > 0) > NODE_LINE_BYTES {
                                break;
                            }
                            if returned > 0 {
                                out[out_len] = b' ';
                                out_len += 1;
                            }
                            out_len += write_dec(&mut out[out_len..], usize::from(group.gid));
                            out[out_len] = b':';
                            out_len += 1;
                            out[out_len..out_len + group.name_len]
                                .copy_from_slice(group.name_bytes());
                            out_len += group.name_len;
                            for mask in [group.member_mask, group.primary_mask] {
                                out[out_len] = b':';
                                out_len += 1;
                                let mut any = false;
                                for user_index in 0..record.user_count() {
                                    if mask & (1u8 << user_index) == 0 {
                                        continue;
                                    }
                                    if any {
                                        out[out_len] = b',';
                                        out_len += 1;
                                    }
                                    let member = record.user_at(user_index).expect("counted");
                                    out_len +=
                                        write_dec(&mut out[out_len..], usize::from(member.uid));
                                    any = true;
                                }
                                if !any {
                                    out[out_len] = b'-';
                                    out_len += 1;
                                }
                            }
                            returned += 1;
                        }
                        out[0] = returned as u8;
                        Ok(out_len)
                    }
                    19 => {
                        let (owner, gid, mode) = record.path_owner_group_mode(arg).ok_or(ENOENT)?;
                        let mut out_len = write_dec(&mut out, usize::from(owner));
                        out[out_len] = b':';
                        out_len += 1;
                        out_len += write_dec(&mut out[out_len..], usize::from(gid));
                        out[out_len] = b':';
                        out_len += 1;
                        for shift in [6, 3, 0] {
                            out[out_len] = b'0' + ((mode >> shift) & 7) as u8;
                            out_len += 1;
                        }
                        Ok(out_len)
                    }
                    20 => {
                        let user = record.user_by_name(arg).ok_or(ENOENT)?;
                        let primary = record.user_primary_gid(user.uid).ok_or(EIO)?;
                        let mut out_len = write_dec(&mut out, usize::from(primary));
                        out[out_len] = b':';
                        out_len += 1;
                        let mut any = false;
                        for index in 0..record.group_count() {
                            let group = record.group_at(index).expect("counted");
                            if group.gid == primary || !record.user_is_member(user.uid, group.gid) {
                                continue;
                            }
                            if any {
                                out[out_len] = b',';
                                out_len += 1;
                            }
                            out_len += write_dec(&mut out[out_len..], usize::from(group.gid));
                            any = true;
                        }
                        if !any {
                            out[out_len] = b'-';
                            out_len += 1;
                        }
                        Ok(out_len)
                    }
                    11 => match record.authenticate(arg, payload) {
                        crate::storage::AuthOutcome::Ok(auth_uid) => Ok(usize::from(auth_uid)),
                        crate::storage::AuthOutcome::Denied
                        | crate::storage::AuthOutcome::Disabled => Err(EACCES),
                        crate::storage::AuthOutcome::MustSet => Err(EAGAIN),
                        crate::storage::AuthOutcome::Missing => Err(ENOENT),
                    },
                    12 => Ok(0),
                    _ => {
                        // read-as: enforcement first, then
                        // the bytes (small) or the big
                        // header, prefixed by a kind byte.
                        match record.access_check(payload, arg, false) {
                            Ok(true) => {}
                            Ok(false) => return Err(EACCES),
                            Err(error) => return Err(fs_error_class(error).1),
                        }
                        match record.vfs_stat(arg) {
                            None => return Err(ENOENT),
                            Some(stat) if stat.kind == crate::storage::VfsKind::Dir => {
                                return Err(EISDIR)
                            }
                            _ => {}
                        }
                        let base = crate::storage::vfs_basename(arg);
                        if let Some(data) = record.object_get(base) {
                            out[0] = 0;
                            out[1..1 + data.len()].copy_from_slice(data);
                            return Ok(data.len());
                        }
                        let big = record
                            .big_object()
                            .filter(|big| big.name_bytes() == base)
                            .ok_or(EIO)?;
                        if !install_workspace().big_cache.validates(&big) {
                            return Err(EIO);
                        }
                        out[0] = 1;
                        out[1..3].copy_from_slice(&(big.total_len as u16).to_le_bytes());
                        out[3..7].copy_from_slice(&big.total_crc.to_le_bytes());
                        out[7] = big.chunk_count as u8;
                        Ok(big.total_len)
                    }
                }
            })();
            match result {
                Ok(len) => {
                    // Copy out only the bytes the caller
                    // reads: list/meta text, read-as
                    // kind byte + data/header; check
                    // copies nothing.
                    let copy_len = match subop {
                        6 | 11 | 12 => 0,
                        7 if out[0] == 1 => 8,
                        7 => 1 + len,
                        _ => len,
                    };
                    if copy_len > 0 {
                        copyout(context, root, frame.rsi, &out[..copy_len]);
                    }
                    if subop == 12 {
                        context.secret_next_line = true;
                    }
                    serial::write_str("[RT-USERS] op=");
                    serial::write_str(user_op_name(subop));
                    serial::write_str(" result=ok seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" arg=");
                    serial::write_str(if arg.is_empty() {
                        "-"
                    } else {
                        core::str::from_utf8(arg).unwrap_or("?")
                    });
                    serial::write_str(" len=");
                    serial::write_dec_u64(len as u64);
                    serial::write_str("\r\n");
                    frame.rax = len as u64;
                }
                Err(errno) => {
                    log_users_refused(
                        subop,
                        match errno {
                            ENOENT => "missing",
                            EACCES => "denied",
                            EAGAIN => "must-set",
                            EISDIR => "is-dir",
                            _ => "corrupt",
                        },
                        errno,
                    );
                    frame.rax = (-errno) as u64;
                }
            }
            resume(context, id, slot, frame);
        }
        // Single-append mutations.
        _ => {
            let outcome = match subop {
                1 => context
                    .store
                    .user_create_record(arg, (!payload.is_empty()).then_some(payload))
                    .map(|(record, uid)| (record, usize::from(uid))),
                3 => context
                    .store
                    .user_disable_record(arg)
                    .map(|record| (record, 0)),
                4 => context
                    .store
                    .chmod_record(arg, u16::from_le_bytes([payload[0], payload[1]]))
                    .map(|record| (record, 0)),
                5 => context
                    .store
                    .chown_record(arg, payload)
                    .map(|record| (record, 0)),
                10 => {
                    // Salt from the boot entropy facts:
                    // tick, node identity, record seq
                    // and uid, SplitMix64-expanded.
                    // Not a CSPRNG claim; uniqueness
                    // per set is the contract.
                    let mut seed = tick
                        ^ context.store.record.node_id
                        ^ context.store.record.seq.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ u64::from(context.store.record.user_by_name(arg).map_or(0, |u| u.uid));
                    let mut salt = [0u8; crate::storage::PASSWD_SALT_BYTES];
                    for chunk in salt.chunks_mut(8) {
                        seed = crate::storage::generate_node_id(seed);
                        chunk.copy_from_slice(&seed.to_le_bytes()[..chunk.len()]);
                    }
                    context
                        .store
                        .set_password_record(arg, payload, salt)
                        .map(|record| (record, 0))
                }
                13 => context
                    .store
                    .group_create_record(arg)
                    .map(|(record, gid)| (record, usize::from(gid))),
                15 => context
                    .store
                    .group_add_record(arg, payload)
                    .map(|record| (record, 0)),
                16 => context
                    .store
                    .group_remove_record(arg, payload)
                    .map(|record| (record, 0)),
                17 => context
                    .store
                    .group_primary_record(arg, payload)
                    .map(|record| (record, 0)),
                18 => context
                    .store
                    .chgrp_record(arg, payload)
                    .map(|record| (record, 0)),
                _ => {
                    let name_len = usize::from(payload[0]);
                    context
                        .store
                        .write_as_record(&payload[1..1 + name_len], arg, &payload[1 + name_len..])
                        .map(|record| (record, payload.len() - 1 - name_len))
                }
            };
            let (record, result_len) = match outcome {
                Ok(pair) => pair,
                Err(error) => {
                    let (class, errno) = fs_error_class(error);
                    log_users_refused(subop, class, errno);
                    frame.rax = (-errno) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
            };
            if !context
                .quotas
                .admit_storage_write(tick, (arg_len + payload.len()) as u64)
            {
                log_users_refused(subop, "quota-storage", EAGAIN);
                frame.rax = (-EAGAIN) as u64;
                resume(context, id, slot, frame);
                return;
            }
            let mut stored_arg = [0u8; crate::storage::VFS_PATH_MAX_BYTES];
            stored_arg[..arg_len].copy_from_slice(arg);
            let append = io::PendingAppend {
                record,
                owner: slot as u8,
                kind: io::AppendKind::Users {
                    subop,
                    arg: stored_arg,
                    arg_len,
                    result_len,
                },
            };
            if let Some(errno) = io::start(context, id, frame, Some(append)) {
                frame.rax = (-errno) as u64;
                resume(context, id, slot, frame);
            }
        }
    }
}

fn unit_op_name(subop: u8) -> &'static str {
    match subop {
        1 => "define",
        2 => "list",
        3 => "set-autostart",
        4 => "record-exit",
        _ => "units",
    }
}

fn log_units_refused(subop: u8, class: &str, errno: i64) {
    serial::write_str("[RT-UNITS] op=");
    serial::write_str(unit_op_name(subop));
    serial::write_str(" result=refused class=");
    serial::write_str(class);
    serial::write_str(" errno=");
    serial::write_dec_u64(errno as u64);
    serial::write_str("\r\n");
}

/// SVC-02 (ADR-159): STORE_UNITS dispatch, init-only
/// (pid 1, root; the administrative gate above).
/// Shape, buffer, model class, quota, then device,
/// mirroring `handle_store_users`. The kernel
/// validates every define (owner exists and is
/// enabled, image in the fixed spawnable set,
/// dependency exists, no self-dependency or cycle,
/// unique name) in the storage model; init enforces
/// the shell-session owner rule before calling.
/// Mutations append one v8 record and flush before
/// returning; list serves last-good.
#[inline(never)]
fn handle_store_units(
    context: &mut UnifiedContext,
    id: u64,
    slot: usize,
    root: u64,
    mut frame: UserFrame,
) {
    let input_len = frame.rdx;
    if !(2..=NODE_LINE_BYTES as u64).contains(&input_len)
        || !node_buffer_valid(context, root, frame.rsi)
    {
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let Some(input) = copyin256(context, root, frame.rsi, input_len) else {
        frame.rax = (-EFAULT) as u64;
        resume(context, id, slot, frame);
        return;
    };
    let subop = input[0];
    let arg_len = usize::from(input[1]);
    let total = input_len as usize;
    if !(1..=4).contains(&subop)
        || arg_len > crate::storage::UNIT_NAME_MAX_BYTES
        || 2 + arg_len > total
    {
        log_units_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let mut arg = [0u8; crate::storage::UNIT_NAME_MAX_BYTES];
    arg[..arg_len].copy_from_slice(&input[2..2 + arg_len]);
    let arg = &arg[..arg_len];
    let payload = &input[2 + arg_len..total];
    let name_ok = crate::storage::unit_name_is_valid(arg);
    let shape_ok = match subop {
        1 => {
            name_ok
                && payload.len() >= 5
                && crate::storage::UNIT_IMAGES.contains(&payload[2])
                && payload[3] <= crate::storage::UNIT_POLICY_ON_FAILURE
                && payload[4] <= crate::storage::UNIT_MAX_RESTARTS
                && (payload.len() == 5 || crate::storage::unit_name_is_valid(&payload[5..]))
        }
        2 => arg.is_empty() && payload.is_empty(),
        3 => name_ok && payload.len() == 1 && payload[0] <= 1,
        4 => name_ok && payload.len() == 2 && u16::from_le_bytes([payload[0], payload[1]]) <= 511,
        _ => false,
    };
    if !shape_ok {
        log_units_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let tick = exceptions::userpreempt::tick_cell();
    if subop == 2 {
        if !context.quotas.admit_storage_read(tick) {
            log_units_refused(subop, "quota-storage", EAGAIN);
            frame.rax = (-EAGAIN) as u64;
            resume(context, id, slot, frame);
            return;
        }
        context.store.reads += 1;
        let record = &context.store.record;
        let mut out = [0u8; NODE_LINE_BYTES];
        out[0] = record.unit_count() as u8;
        let mut out_len = 1usize;
        for index in 0..record.unit_count() {
            let unit = record.unit_at(index).expect("counted");
            if index > 0 {
                out[out_len] = b' ';
                out_len += 1;
            }
            // name:owner:image:policy:restarts:
            // autostart:dep_index_or_-:last_exit_or_-
            out[out_len..out_len + unit.name_len].copy_from_slice(unit.name_bytes());
            out_len += unit.name_len;
            for value in [
                usize::from(unit.owner_uid),
                usize::from(unit.image),
                usize::from(unit.policy),
                usize::from(unit.max_restarts),
                usize::from(unit.autostart),
            ] {
                out[out_len] = b':';
                out_len += 1;
                out_len += write_dec(&mut out[out_len..], value);
            }
            out[out_len] = b':';
            out_len += 1;
            if unit.depends_mask == 0 {
                out[out_len] = b'-';
                out_len += 1;
            } else {
                let dep = unit.depends_mask.trailing_zeros() as usize;
                out_len += write_dec(&mut out[out_len..], dep);
            }
            out[out_len] = b':';
            out_len += 1;
            if unit.last_exit == crate::storage::UNIT_NEVER_RAN {
                out[out_len] = b'-';
                out_len += 1;
            } else {
                out_len += write_dec(&mut out[out_len..], unit.last_exit as usize);
            }
        }
        copyout(context, root, frame.rsi, &out[..out_len]);
        serial::write_str("[RT-UNITS] op=list result=ok seq=");
        serial::write_dec_u64(context.store.record.seq);
        serial::write_str(" units=");
        serial::write_dec_u64(context.store.record.unit_count() as u64);
        serial::write_str(" len=");
        serial::write_dec_u64(out_len as u64);
        serial::write_str("\r\n");
        frame.rax = out_len as u64;
        resume(context, id, slot, frame);
        return;
    }
    // Single-append mutations.
    let outcome = match subop {
        1 => context.store.unit_define_record(
            arg,
            u16::from_le_bytes([payload[0], payload[1]]),
            payload[2],
            payload[3],
            payload[4],
            (payload.len() > 5).then_some(&payload[5..]),
        ),
        3 => context
            .store
            .unit_set_autostart_record(arg, payload[0] == 1),
        _ => context
            .store
            .unit_record_exit_record(arg, u16::from_le_bytes([payload[0], payload[1]])),
    };
    let record = match outcome {
        Ok(record) => record,
        Err(error) => {
            let (class, errno) = fs_error_class(error);
            log_units_refused(subop, class, errno);
            frame.rax = (-errno) as u64;
            resume(context, id, slot, frame);
            return;
        }
    };
    if !context
        .quotas
        .admit_storage_write(tick, (arg_len + payload.len()) as u64)
    {
        log_units_refused(subop, "quota-storage", EAGAIN);
        frame.rax = (-EAGAIN) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let mut stored_arg = [0u8; crate::storage::UNIT_NAME_MAX_BYTES];
    stored_arg[..arg_len].copy_from_slice(arg);
    let append = io::PendingAppend {
        record,
        owner: slot as u8,
        kind: io::AppendKind::Units {
            subop,
            arg: stored_arg,
            arg_len,
        },
    };
    if let Some(errno) = io::start(context, id, frame, Some(append)) {
        frame.rax = (-errno) as u64;
        resume(context, id, slot, frame);
    }
}

fn log_log_refused(subop: u8, class: &str, errno: i64) {
    serial::write_str("[RT-LOG] op=");
    serial::write_str(match subop {
        1 => "append",
        2 => "list",
        _ => "log",
    });
    serial::write_str(" result=refused class=");
    serial::write_str(class);
    serial::write_str(" errno=");
    serial::write_dec_u64(errno as u64);
    serial::write_str("\r\n");
}

/// LOG-01 (ADR-160): STORE_LOG dispatch, init-only
/// (pid 1, root; the administrative gate above).
/// Shape, buffer, model class, quota, then device,
/// mirroring `handle_store_units`. Append
/// sanitizes the message in the storage model, so
/// no secret can persist; list serves last-good
/// oldest first with an optional level filter.
#[inline(never)]
fn handle_store_log(
    context: &mut UnifiedContext,
    id: u64,
    slot: usize,
    root: u64,
    mut frame: UserFrame,
) {
    let input_len = frame.rdx;
    if !(2..=NODE_LINE_BYTES as u64).contains(&input_len)
        || !node_buffer_valid(context, root, frame.rsi)
    {
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let Some(input) = copyin256(context, root, frame.rsi, input_len) else {
        frame.rax = (-EFAULT) as u64;
        resume(context, id, slot, frame);
        return;
    };
    let subop = input[0];
    let arg_len = usize::from(input[1]);
    let total = input_len as usize;
    let payload = &input[2..total];
    let shape_ok = arg_len == 0
        && match subop {
            1 => {
                payload.len() >= 3
                    && payload[0] <= crate::storage::LOG_LEVEL_ERROR
                    && payload[1] <= crate::storage::LOG_SRC_INSTALL
            }
            2 => {
                payload.len() == 1
                    && (payload[0] <= crate::storage::LOG_LEVEL_ERROR || payload[0] == 255)
            }
            _ => false,
        };
    if !shape_ok {
        log_log_refused(subop, "invalid", EINVAL);
        frame.rax = (-EINVAL) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let tick = exceptions::userpreempt::tick_cell();
    if subop == 2 {
        if !context.quotas.admit_storage_read(tick) {
            log_log_refused(subop, "quota-storage", EAGAIN);
            frame.rax = (-EAGAIN) as u64;
            resume(context, id, slot, frame);
            return;
        }
        context.store.reads += 1;
        let record = &context.store.record;
        let filter = payload[0];
        let mut out = [0u8; NODE_LINE_BYTES];
        let mut out_len = 1usize;
        let mut returned = 0usize;
        for index in 0..record.log_count() {
            let entry = record.log_at(index).expect("counted");
            if filter != 255 && entry.level != filter {
                continue;
            }
            if returned > 0 {
                out[out_len] = b' ';
                out_len += 1;
            }
            // seq:boot:level:source:msg
            out_len += write_dec(&mut out[out_len..], entry.seq as usize);
            out[out_len] = b':';
            out_len += 1;
            out_len += write_dec(&mut out[out_len..], usize::from(entry.boot));
            out[out_len] = b':';
            out_len += 1;
            out_len += write_dec(&mut out[out_len..], usize::from(entry.level));
            out[out_len] = b':';
            out_len += 1;
            out_len += write_dec(&mut out[out_len..], usize::from(entry.source));
            out[out_len] = b':';
            out_len += 1;
            out[out_len..out_len + entry.msg_len].copy_from_slice(entry.msg_bytes());
            out_len += entry.msg_len;
            returned += 1;
        }
        out[0] = returned as u8;
        copyout(context, root, frame.rsi, &out[..out_len]);
        serial::write_str("[RT-LOG] op=list result=ok seq=");
        serial::write_dec_u64(context.store.record.seq);
        serial::write_str(" entries=");
        serial::write_dec_u64(returned as u64);
        serial::write_str(" len=");
        serial::write_dec_u64(out_len as u64);
        serial::write_str("\r\n");
        frame.rax = out_len as u64;
        resume(context, id, slot, frame);
        return;
    }
    let record = match context
        .store
        .log_append_record(payload[0], payload[1], &payload[2..])
    {
        Ok(record) => record,
        Err(error) => {
            let (class, errno) = fs_error_class(error);
            log_log_refused(subop, class, errno);
            frame.rax = (-errno) as u64;
            resume(context, id, slot, frame);
            return;
        }
    };
    if !context
        .quotas
        .admit_storage_write(tick, payload.len() as u64)
    {
        log_log_refused(subop, "quota-storage", EAGAIN);
        frame.rax = (-EAGAIN) as u64;
        resume(context, id, slot, frame);
        return;
    }
    let append = io::PendingAppend {
        record,
        owner: slot as u8,
        kind: io::AppendKind::Log,
    };
    if let Some(errno) = io::start(context, id, frame, Some(append)) {
        frame.rax = (-errno) as u64;
        resume(context, id, slot, frame);
    }
}

/// Decimal digits of `value` into `out`; returns the
/// digit count. Values are bounded (sizes <= 3840).
fn write_dec(out: &mut [u8], value: usize) -> usize {
    let mut digits = [0u8; 10];
    let mut count = 0usize;
    let mut rest = value;
    loop {
        digits[count] = b'0' + (rest % 10) as u8;
        count += 1;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    for index in 0..count {
        out[index] = digits[count - 1 - index];
    }
    count
}

fn resume(context: &mut UnifiedContext, id: u64, slot: usize, frame: UserFrame) {
    context.user_frames[slot] = frame;
    if context.table.syscall_resume(id).is_err() {
        fail("state", id);
    }
}
pub(in crate::execution) fn on_user_event(event: UserEvent) {
    with_context(|context| dispatch(context, event));
    finish_dispatch()
}
fn dispatch(context: &mut UnifiedContext, event: UserEvent) {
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
    // AD-07: rip must sit in an executable user leaf of the
    // caller's own root (blob code page or ELF text segment),
    // never in a data/rodata/stack page.
    match walk_leaf(context.hhdm_offset, root, event.frame.rip) {
        Some(entry) if entry & 0x5 == 0x5 && entry & NX == 0 => {}
        _ => fail("auth", event.frame.rip),
    }
    if event.vector != crate::process::SYSCALL_VECTOR {
        // NV-02: a child fault kills only the child; it
        // becomes a zombie, init is woken if waiting, and
        // the dispatcher reaps its frames before redispatch.
        if context.production && pid != 1 {
            terminate_child(context, pid, Termination::Fault(&event));
            return;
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
            return;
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
            // FIX-05 (ADR-113): a write may carry one
            // whole node line (<=256 bytes); the kernel
            // chunks it into <=128-byte console messages
            // below, so a long health/status line is
            // never truncated or refused for length.
            if len == 0 || len > NODE_LINE_BYTES as u64 {
                context.write_einval += 1;
                frame.rax = (-EINVAL) as u64;
            } else if let Some(buffer) = copyin256(context, root, frame.rdi, len) {
                let bytes = &buffer[..len as usize];
                if is_console
                    && !context
                        .quotas
                        .admit_console_log(exceptions::userpreempt::tick_cell())
                {
                    // RES-01 (ADR-110): per-service log quota
                    // exhausted: drop the console output
                    // message, counted, and report the full
                    // length so the console service (which
                    // faults on a short write) stays alive.
                    // Operator replies are orders of magnitude
                    // below this rate; only a flooding writer
                    // reaches it.
                    frame.rax = len;
                } else if is_console {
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
                    // Chunk into <=128-byte console messages
                    // (one chunk for every pre-FIX-05 write,
                    // so demo accounting is unchanged; a
                    // long node line takes two). Each chunk
                    // is quota-charged and recorded; the
                    // init-write record stays whole-line.
                    let mut result = Ok(());
                    let caller = ipc_caller(context, pid, CHAN_CONSOLE_OUT);
                    for chunk in bytes.chunks(IPC_MSG_BYTES) {
                        let write_result = match caller {
                            Some(caller) => context.ipc.console_write(
                                pid,
                                caller,
                                quota_key(context, pid, slot),
                                grants,
                                chunk,
                            ),
                            None => {
                                let uid = context.spawn.uid_of(pid).unwrap_or(u16::MAX);
                                context.ipc.note_external_deny(
                                    uid,
                                    CHAN_CONSOLE_OUT,
                                    IPC_AUDIT_WRITE,
                                );
                                Err(IpcError::Access)
                            }
                        };
                        match write_result {
                            Ok(wake) => {
                                let caller = caller.unwrap_or(IpcCaller::ROOT);
                                record_ipc_send(
                                    pid,
                                    CHAN_CONSOLE_OUT,
                                    chunk,
                                    "write",
                                    caller.uid,
                                    caller.gid,
                                );
                                frame.rax = len;
                                context.user_frames[slot] = frame;
                                deliver_woken(context, CHAN_CONSOLE_OUT, wake);
                                frame = context.user_frames[slot];
                            }
                            Err(error) => {
                                result = Err(error);
                                break;
                            }
                        }
                    }
                    match result {
                        Ok(()) => {
                            if pid == 1 {
                                serial::write_str("[RT-INIT-WRITE] pid=1 len=");
                                serial::write_dec_u64(len);
                                serial::write_str(" checksum=");
                                serial::write_hex_u64(checksum_fnv1a64(bytes));
                                serial::write_str("\r\n");
                                context.write_ok += 1;
                            }
                            frame.rax = len;
                        }
                        Err(IpcError::Pipe) => {
                            context.write_epipe += 1;
                            frame.rax = (-EPIPE) as u64;
                        }
                        Err(IpcError::Perm) => frame.rax = (-EPERM) as u64,
                        Err(IpcError::Access) => {
                            let caller = caller.unwrap_or(IpcCaller::new(
                                context.spawn.uid_of(pid).unwrap_or(u16::MAX),
                                0,
                                false,
                            ));
                            log_ipc_deny("write", pid, caller.uid, caller.gid, CHAN_CONSOLE_OUT);
                            frame.rax = (-EACCES) as u64;
                        }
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
        SYS_GETUID if context.production => {
            // USR-03: descriptor uid of the caller.
            let Some(uid) = context.spawn.uid_of(pid) else {
                fail("auth", pid);
            };
            frame.rax = u64::from(uid);
            resume(context, id, slot, frame);
        }
        SYS_SETUID if context.production => {
            // USR-03: root-only audited transition.
            // Non-root is refused first (no target
            // probing), uid unchanged; the target must
            // name an enabled user.
            let Some(old) = context.spawn.uid_of(pid) else {
                fail("auth", pid);
            };
            let target = frame.rdi;
            let (class, errno) = if old != 0 {
                ("perm", EPERM)
            } else if target > u64::from(u16::MAX) {
                ("invalid", EINVAL)
            } else {
                match context.store.record.user_by_uid(target as u16) {
                    None => ("missing", ENOENT),
                    Some(user) if user.disabled => ("disabled", EACCES),
                    Some(_) => ("", 0),
                }
            };
            if errno != 0 {
                serial::write_str("[RT-UID] op=setuid pid=");
                serial::write_dec_u64(pid);
                serial::write_str(" old=");
                serial::write_dec_u64(u64::from(old));
                serial::write_str(" new=");
                serial::write_dec_u64(target);
                serial::write_str(" result=refused class=");
                serial::write_str(class);
                serial::write_str(" errno=");
                serial::write_dec_u64(errno as u64);
                serial::write_str("\r\n");
                frame.rax = (-errno) as u64;
            } else {
                match context.spawn.setuid(pid, target as u16) {
                    Ok((old, new)) => {
                        serial::write_str("[RT-UID] op=setuid pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" old=");
                        serial::write_dec_u64(u64::from(old));
                        serial::write_str(" new=");
                        serial::write_dec_u64(u64::from(new));
                        serial::write_str(" result=ok\r\n");
                        frame.rax = 0;
                    }
                    Err(_) => fail("state", pid),
                }
            }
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
                let now = exceptions::userpreempt::tick_cell();
                if context.table.sleep_current(id, now, ticks).is_err() {
                    fail("state", id);
                }
                maybe_deliver_pending_kill(context, pid);
            }
        }
        SYS_SPAWN | SYS_SPAWN_AS if context.production => {
            // USR-03: spawn inherits the caller uid;
            // spawn_as (init/root only, unsupervised)
            // fixes the child uid to an enabled user.
            let spawn_as = frame.rax == SYS_SPAWN_AS;
            let caller_uid = context.spawn.uid_of(pid).unwrap_or(u16::MAX);
            let service = if spawn_as { 0 } else { frame.rdx };
            let target: Result<u16, (&str, i64)> = if !spawn_as {
                Ok(caller_uid)
            } else if frame.rdx > u64::from(u16::MAX) {
                Err(("invalid", EINVAL))
            } else {
                match context.store.record.user_by_uid(frame.rdx as u16) {
                    None => Err(("missing", ENOENT)),
                    Some(user) if user.disabled => Err(("disabled", EACCES)),
                    Some(user) => Ok(user.uid),
                }
            };
            if pid != 1 || (spawn_as && caller_uid != 0) {
                if spawn_as {
                    serial::write_str("[RT-UID] op=spawn-as pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" uid=");
                    serial::write_dec_u64(frame.rdx);
                    serial::write_str(" image=");
                    serial::write_dec_u64(frame.rdi);
                    serial::write_str(" result=refused class=perm errno=");
                    serial::write_dec_u64(EPERM as u64);
                    serial::write_str("\r\n");
                }
                frame.rax = (-EPERM) as u64;
            } else if let Err((class, errno)) = target {
                serial::write_str("[RT-UID] op=spawn-as pid=");
                serial::write_dec_u64(pid);
                serial::write_str(" uid=");
                serial::write_dec_u64(frame.rdx);
                serial::write_str(" image=");
                serial::write_dec_u64(frame.rdi);
                serial::write_str(" result=refused class=");
                serial::write_str(class);
                serial::write_str(" errno=");
                serial::write_dec_u64(errno as u64);
                serial::write_str("\r\n");
                frame.rax = (-errno) as u64;
            } else if !QuotaTable::child_admissible(context.spawn.unreaped_children(1)) {
                // RES-01 (ADR-110): child quota exhausted.
                // Checked before the pending spawn is
                // recorded and before any frame claim, so
                // the refusal is transactional (FIX-03):
                // no pid, no frames, classed -EAGAIN.
                context.quotas.note_child_reject();
                context.spawn_eagain += 1;
                serial::write_str("[RT-SPAWN-REJECT] image=");
                serial::write_dec_u64(frame.rdi);
                serial::write_str(" class=quota-child errno=");
                serial::write_dec_u64(EAGAIN as u64);
                serial::write_str(" children=");
                serial::write_dec_u64(context.spawn.unreaped_children(1));
                serial::write_str(" quota=");
                serial::write_dec_u64(crate::process::quotas::CHILD_QUOTA_PER_PARENT);
                serial::write_str(" frames=0\r\n");
                frame.rax = (-EAGAIN) as u64;
            } else if service != 0
                && context
                    .supervisor
                    .check_start(
                        service,
                        frame.rdi,
                        frame.rsi,
                        exceptions::userpreempt::tick_cell(),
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
                        service,
                        frame.rdi,
                        frame.rsi,
                        exceptions::userpreempt::tick_cell(),
                    )
                    .unwrap_err();
                context.supervisor.note_reject();
                let errno = match error {
                    ServiceError::NoEnt => EINVAL,
                    ServiceError::Quota => ENOMEM,
                    ServiceError::Policy => EPERM,
                    ServiceError::Budget
                    | ServiceError::Backoff
                    | ServiceError::Busy
                    | ServiceError::Dependency
                    | ServiceError::NotRunning
                    | ServiceError::Order => EAGAIN,
                };
                if errno == EAGAIN {
                    context.spawn_eagain += 1;
                }
                serial::write_str("[RT-SVC-REJECT] svc=");
                serial::write_dec_u64(service);
                serial::write_str(" name=");
                serial::write_str(Supervisor::def(service).map_or("unknown", |def| def.name));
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
                        if spawn_as {
                            serial::write_str("[RT-UID] op=spawn-as pid=");
                            serial::write_dec_u64(pid);
                            serial::write_str(" uid=");
                            serial::write_dec_u64(u64::from(target.unwrap_or(0)));
                            serial::write_str(" image=");
                            serial::write_dec_u64(frame.rdi);
                            serial::write_str(" result=ok\r\n");
                        }
                        context.pending = Some(Pending::Spawn {
                            image: frame.rdi,
                            grants: frame.rsi,
                            service,
                            uid: target.unwrap_or(0),
                            auto: false,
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
                let _ = context.ipc.send(
                    pid,
                    IpcCaller::ROOT,
                    quota_key(context, pid, slot),
                    grants,
                    channel,
                    b"",
                );
                frame.rax = (-EINVAL) as u64;
            } else if let Some(buffer) = copyin128(context, root, frame.rsi, len) {
                if channel == CHAN_CONSOLE_IN && agent_ack_consume(pid, buffer[0]) {
                    // AGT-01: start ack of an agent-restarted
                    // service; kernel-consumed like a
                    // heartbeat, never queued to init.
                    frame.rax = len;
                    resume(context, id, slot, frame);
                    return;
                }
                if channel == CHAN_CONSOLE_IN
                    && buffer[0] == 0xb0
                    && (is_heartbeat_service(context, pid)
                        || context
                            .spawn
                            .entry(pid)
                            .is_some_and(|entry| entry.image == IMAGE_SVC_OK))
                {
                    // SVC-01: kernel-consumed heartbeat.
                    // Record it and report the full length
                    // without queueing to init's inbox, so
                    // the periodic beat can neither fill
                    // the queue nor be read as operator
                    // input. Not queued means no IPC quota
                    // charge either. SVC-02: an
                    // unsupervised ok-image unit beats the
                    // same wire format; consuming it here
                    // (unrecorded: no supervisor entry)
                    // keeps a long-running unit from
                    // filling init's inbox and dying on
                    // its fifth beat. A heartbeat byte
                    // from any other image falls through
                    // to the ordinary send below and keeps
                    // the STB-02 contained+delivered path.
                    if is_heartbeat_service(context, pid) {
                        record_svc_heartbeat(context, pid);
                    }
                    frame.rax = len;
                    resume(context, id, slot, frame);
                    return;
                }
                // PERF-11 (ADR-105): a supervised service
                // sends under its per-service IPC quota;
                // unsupervised processes keep the channel
                // depth as their bound. RES-01 (ADR-110):
                // accounting keys on the stable
                // (service, generation) identity, summed
                // over generations, never the pid.
                let ipc_quota = context
                    .supervisor
                    .service_of_pid(pid)
                    .and_then(Supervisor::def)
                    .map_or(u64::MAX, |def| def.ipc_quota);
                let caller = ipc_caller(context, pid, channel);
                let send_result = match caller {
                    Some(caller) => context.ipc.send_with_quota(
                        pid,
                        caller,
                        quota_key(context, pid, slot),
                        grants,
                        channel,
                        &buffer[..len as usize],
                        ipc_quota,
                    ),
                    None => {
                        let uid = context.spawn.uid_of(pid).unwrap_or(u16::MAX);
                        context.ipc.note_external_deny(uid, channel, IPC_AUDIT_SEND);
                        Err(IpcError::Access)
                    }
                };
                match send_result {
                    Ok(wake) => {
                        let caller = caller.unwrap_or(IpcCaller::ROOT);
                        record_ipc_send(
                            pid,
                            channel,
                            &buffer[..len as usize],
                            "send",
                            caller.uid,
                            caller.gid,
                        );
                        if channel == CHAN_CONSOLE_IN && buffer[0] == 0xb0 {
                            record_svc_heartbeat(context, pid);
                        }
                        frame.rax = len;
                        context.user_frames[slot] = frame;
                        deliver_woken(context, channel, wake);
                        frame = context.user_frames[slot];
                    }
                    Err(IpcError::Perm) => frame.rax = (-EPERM) as u64,
                    Err(IpcError::Access) => {
                        let caller = caller.unwrap_or(IpcCaller::new(
                            context.spawn.uid_of(pid).unwrap_or(u16::MAX),
                            0,
                            false,
                        ));
                        log_ipc_deny("send", pid, caller.uid, caller.gid, channel);
                        frame.rax = (-EACCES) as u64;
                    }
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
                let caller = ipc_caller(context, pid, channel);
                let recv_result = match caller {
                    Some(caller) => context.ipc.recv(pid, caller, grants, channel),
                    None => {
                        let uid = context.spawn.uid_of(pid).unwrap_or(u16::MAX);
                        context.ipc.note_external_deny(uid, channel, IPC_AUDIT_RECV);
                        Err(IpcError::Access)
                    }
                };
                match recv_result {
                    Ok(message) => {
                        copyout(context, root, frame.rsi, &message.bytes[..message.len]);
                        record_ipc_recv(
                            pid,
                            channel,
                            message.sender,
                            &message.bytes[..message.len],
                            message.sender_uid,
                            message.sender_gid,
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
                    Err(IpcError::Access) => {
                        let caller = caller.unwrap_or(IpcCaller::new(
                            context.spawn.uid_of(pid).unwrap_or(u16::MAX),
                            0,
                            false,
                        ));
                        log_ipc_deny("recv", pid, caller.uid, caller.gid, channel);
                        frame.rax = (-EACCES) as u64;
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
        SYS_IPC_POLICY if context.production => {
            // IPC-01 (ADR-162): endpoint policy,
            // delegation and audit drain. Identity is
            // always the descriptor uid + persistent
            // group membership, never an argument.
            let op = frame.rdi;
            let channel = frame.rsi;
            let arg = frame.rdx;
            let caller = if channel < 4 {
                ipc_caller(context, pid, channel)
            } else {
                None
            };
            let (result, class): (Result<u64, i64>, &str) = if op == IPC_POLICY_AUDIT_DRAIN {
                if pid != 1 || context.spawn.uid_of(pid) != Some(0) {
                    (Err(EPERM), "perm")
                } else {
                    let packed = context
                        .ipc
                        .audit_drain()
                        .map_or(0, |(uid, chan, audit_op)| {
                            u64::from(uid) | (u64::from(chan) << 16) | (u64::from(audit_op) << 24)
                        });
                    (Ok(packed), "")
                }
            } else if channel >= 4 || op > IPC_POLICY_DELEGATE {
                (Err(EINVAL), "invalid")
            } else if let Some(caller) = caller {
                match op {
                    IPC_POLICY_SET => {
                        let owner = (arg & 0xffff) as u16;
                        let gid = ((arg >> 16) & 0xffff) as u16;
                        let mode = ((arg >> 32) & 0xffff) as u16;
                        if arg >> 48 != 0 || mode > 0o777 {
                            (Err(EINVAL), "invalid")
                        } else if !caller_enabled(context, owner)
                            || context.store.record.group_by_gid(gid).is_none()
                        {
                            (Err(ENOENT), "missing")
                        } else {
                            match context.ipc.set_policy(
                                caller,
                                channel,
                                IpcPolicy::new(owner, gid, mode),
                            ) {
                                Ok(()) => (Ok(0), ""),
                                Err(IpcError::Access) => (Err(EACCES), "access"),
                                Err(_) => (Err(EINVAL), "invalid"),
                            }
                        }
                    }
                    IPC_POLICY_GET => {
                        let policy = context.ipc.policy(channel).unwrap();
                        let grants = context.spawn.grants_of(pid);
                        let held = grants
                            & (crate::process::grant_send(channel)
                                | crate::process::grant_recv(channel))
                            != 0;
                        if caller.uid == 0 || caller.uid == policy.owner || held {
                            (Ok(policy.pack()), "")
                        } else {
                            context
                                .ipc
                                .note_external_deny(caller.uid, channel, IPC_AUDIT_GET);
                            (Err(EACCES), "access")
                        }
                    }
                    _ => {
                        // Delegate: arg target pid | kind<<32.
                        let target_pid = arg & 0xffff_ffff;
                        let kind = arg >> 32;
                        if kind > 1 || target_pid == 0 {
                            (Err(EINVAL), "invalid")
                        } else if context.spawn.entry(target_pid).is_none() {
                            (Err(ESRCH), "missing")
                        } else {
                            match ipc_caller(context, target_pid, channel) {
                                None => (Err(EACCES), "access"),
                                Some(target) => {
                                    let grants = context.spawn.grants_of(pid);
                                    match context.ipc.delegate(
                                        caller,
                                        grants,
                                        target,
                                        target_pid,
                                        channel,
                                        kind == 1,
                                    ) {
                                        Ok(grant) => {
                                            if !context.spawn.grant_to(target_pid, grant) {
                                                fail("state", target_pid);
                                            }
                                            if kind == 1 && target_pid != pid {
                                                context.spawn.revoke_from(pid, grant);
                                            }
                                            (Ok(0), "")
                                        }
                                        Err(IpcError::Perm) => (Err(EPERM), "perm"),
                                        Err(IpcError::Access) => (Err(EACCES), "access"),
                                        Err(IpcError::Pipe) => (Err(EPIPE), "pipe"),
                                        Err(_) => (Err(EINVAL), "invalid"),
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                let uid = context.spawn.uid_of(pid).unwrap_or(u16::MAX);
                context.ipc.note_external_deny(uid, channel, IPC_AUDIT_SET);
                (Err(EACCES), "access")
            };
            serial::write_str("[RT-IPC-POLICY] op=");
            serial::write_str(match op {
                IPC_POLICY_SET => "set",
                IPC_POLICY_GET => "get",
                IPC_POLICY_DELEGATE => "delegate",
                IPC_POLICY_AUDIT_DRAIN => "audit-drain",
                _ => "policy",
            });
            serial::write_str(" pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" chan=");
            serial::write_dec_u64(channel);
            match result {
                Ok(value) => {
                    serial::write_str(" result=ok value=");
                    serial::write_dec_u64(value);
                    serial::write_str("\r\n");
                    frame.rax = value;
                }
                Err(errno) => {
                    serial::write_str(" result=refused class=");
                    serial::write_str(class);
                    serial::write_str(" errno=");
                    serial::write_dec_u64(errno as u64);
                    serial::write_str("\r\n");
                    if errno == EACCES {
                        let caller = caller.unwrap_or(IpcCaller::new(
                            context.spawn.uid_of(pid).unwrap_or(u16::MAX),
                            0,
                            false,
                        ));
                        log_ipc_deny(
                            match op {
                                IPC_POLICY_SET => "set",
                                IPC_POLICY_GET => "get",
                                _ => "delegate",
                            },
                            pid,
                            caller.uid,
                            caller.gid,
                            channel,
                        );
                    }
                    frame.rax = (-errno) as u64;
                }
            }
            resume(context, id, slot, frame);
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
                            5 => "stopping",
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
        SYS_SVC_CONTROL if context.production => {
            // AD-08 operator lifecycle control: init
            // only. The supervisor model validates and
            // records the intent; init executes it with
            // spawn/wait/clean-stop. Classed record for
            // both outcomes; a refused control changes
            // nothing.
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else if let Some(op) = ServiceControlOp::from_code(frame.rdi) {
                let svc = frame.rsi;
                match context
                    .supervisor
                    .control(svc, op, exceptions::userpreempt::tick_cell())
                {
                    Ok(state) => {
                        serial::write_str("[RT-SVC-CONTROL] svc=");
                        serial::write_dec_u64(svc);
                        serial::write_str(" name=");
                        serial::write_str(Supervisor::def(svc).map_or("unknown", |def| def.name));
                        serial::write_str(" op=");
                        serial::write_str(op.as_str());
                        serial::write_str(" state=");
                        serial::write_str(state.as_str());
                        serial::write_str(" desired=");
                        serial::write_str(
                            if context.supervisor.desired_running(svc) == Some(true) {
                                "running"
                            } else {
                                "stopped"
                            },
                        );
                        serial::write_str(" result=ok\r\n");
                        frame.rax = 0;
                    }
                    Err(error) => {
                        let errno = match error {
                            ServiceError::NoEnt => ENOENT,
                            ServiceError::Policy => EPERM,
                            ServiceError::Busy | ServiceError::Dependency => EBUSY,
                            _ => EAGAIN,
                        };
                        serial::write_str("[RT-SVC-CONTROL] svc=");
                        serial::write_dec_u64(svc);
                        serial::write_str(" name=");
                        serial::write_str(Supervisor::def(svc).map_or("unknown", |def| def.name));
                        serial::write_str(" op=");
                        serial::write_str(op.as_str());
                        serial::write_str(" class=");
                        serial::write_str(error.as_str());
                        serial::write_str(" errno=");
                        serial::write_dec_u64(errno as u64);
                        serial::write_str(" result=refused\r\n");
                        frame.rax = (-errno) as u64;
                    }
                }
            } else {
                frame.rax = (-EINVAL) as u64;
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
                // PERF-01: first operator prompt is the
                // time-to-console baseline point.
                if context.perf_console_dispatches == 0 {
                    context.perf_console_tick = exceptions::userpreempt::tick_cell();
                    context.perf_console_dispatches = context.table.dispatches();
                    context.perf_console_trace_bytes = serial::bytes_written();
                    // PERF-05: console-ready milestone.
                    context.phase.mark(
                        crate::unified::Phase::ConsoleReady,
                        context.perf_console_tick,
                    );
                }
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
                if io::io_busy_owner(context) == Some(target_slot) {
                    // USR-03: the target is io-blocked on
                    // a store append; killing it would
                    // orphan the completion. Classed
                    // -EAGAIN, retry after it wakes.
                    frame.rax = (-EAGAIN) as u64;
                    resume(context, id, slot, frame);
                } else if context.table.state(target_entity) == Some(um::EntityState::Blocked) {
                    deliver_operator_kill(context, target, "immediate");
                    frame.rax = 0;
                    resume(context, id, slot, frame);
                } else {
                    if context.kill_pending != 0 {
                        // REC-01: one deferred kill is
                        // already in flight; refuse the
                        // second -EAGAIN instead of halting.
                        record_contained(
                            context,
                            "kill",
                            crate::unified::RecoveryAction::RejectRequest,
                            target,
                        );
                        frame.rax = (-EAGAIN) as u64;
                        resume(context, id, slot, frame);
                        return;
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
            } else if !context.supervisor.quiescent() {
                frame.rax = (-EBUSY) as u64;
            } else if !context.operator.note_power(frame.rdi) {
                frame.rax = (-EAGAIN) as u64;
            } else {
                // PERF-05: operator shutdown/reboot request.
                context.phase.mark(
                    crate::unified::Phase::ShutdownRequest,
                    exceptions::userpreempt::tick_cell(),
                );
                serial::write_str("[RT-POWER] request=");
                serial::write_str(if frame.rdi == POWER_SHUTDOWN {
                    "shutdown mechanism=debug-exit port=0x501"
                } else {
                    "reboot mechanism=keyboard-reset port=0x64"
                });
                serial::write_str(" deferred=finalize\r\n");
                // SVC-01: record the generic shutdown
                // order (dependents before dependencies,
                // reverse table order on ties) instead of
                // a hardcoded list. Supervised services
                // are already terminal (checked above;
                // init stopped the running ones in this
                // order); the console service is stopped
                // next by init over IPC.
                for (index, svc) in Supervisor::shutdown_order().into_iter().enumerate() {
                    let step = index as u64 + 1;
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
                // REC-01: a refused stop-flush submit is
                // contained inside io::start (power stop
                // proceeds degraded); init is io-blocked
                // either way and wakes with 0.
                let _ = io::start(context, id, frame, None);
                return;
            }
            resume(context, id, slot, frame);
        }
        SYS_STORE if context.production => {
            // NV-07 note storage plus FS/VFS/users/units.
            // USR-03: administrative ops (note, format,
            // install-format, GPT repair) stay
            // init/root-only; fs/VFS/users ops are open
            // to any process and enforce the caller
            // descriptor uid in the kernel. Write copies
            // the note in, appends a CRC record to the
            // next slot and flushes before returning;
            // read copies the mounted note out (loaded
            // from disk at boot, updated on write) or
            // -ENOENT when no note is stored.
            let op = frame.rdi;
            let uid = context.spawn.uid_of(pid).unwrap_or(u16::MAX);
            let admin_op = matches!(
                op,
                STORE_WRITE_NOTE
                    | STORE_READ_NOTE
                    | STORE_FORMAT
                    | STORE_INSTALL_FORMAT
                    | STORE_GPT_REPAIR
                    | STORE_UNITS
                    | STORE_LOG
            );
            if (admin_op && (pid != 1 || uid != 0))
                || (!admin_op
                    && matches!(
                        op,
                        STORE_FS_PUT
                            | STORE_FS_GET
                            | STORE_FS_LIST
                            | STORE_FS_DELETE
                            | STORE_FS_PUT_BIG
                            | STORE_FS_GET_BIG
                            | STORE_FS_VFS
                            | STORE_USERS
                    )
                    && !caller_enabled(context, uid))
            {
                // Classed refusal: admin gate is EPERM,
                // a disabled/unknown caller uid EACCES.
                frame.rax = if admin_op {
                    (-EPERM) as u64
                } else {
                    (-EACCES) as u64
                };
            } else if op == STORE_WRITE_NOTE {
                let len = frame.rdx;
                if len == 0 || len > crate::storage::NOTE_MAX_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                match copyin128(context, root, frame.rsi, len) {
                    Some(buffer) if crate::storage::note_is_valid(&buffer[..len as usize]) => {
                        let note = &buffer[..len as usize];
                        // FIX-02: a read-only/recovery mount
                        // refuses the append classed; the
                        // node keeps running.
                        let Some(record) = context.store.note_record(note) else {
                            serial::write_str("[RT-STORE-WRITE] result=refused mount=");
                            serial::write_str(context.store.mount_state.as_str());
                            serial::write_str(" errno=");
                            serial::write_dec_u64(EPERM as u64);
                            serial::write_str("\r\n");
                            frame.rax = (-EPERM) as u64;
                            resume(context, id, slot, frame);
                            return;
                        };
                        // RES-01 (ADR-110): storage request/byte
                        // quota for note writes, charged only
                        // on a writable mount (a recovery
                        // refusal above stays classed by its
                        // mount state) and before any device
                        // I/O, so a refusal writes nothing.
                        if !context
                            .quotas
                            .admit_storage_write(exceptions::userpreempt::tick_cell(), len)
                        {
                            serial::write_str(
                                "[RT-STORE-WRITE] result=refused class=quota-storage errno=",
                            );
                            serial::write_dec_u64(EAGAIN as u64);
                            serial::write_str(" rejects=");
                            serial::write_dec_u64(context.quotas.storage_rejects());
                            serial::write_str("\r\n");
                            frame.rax = (-EAGAIN) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                        // REC-01: submit refusal answers
                        // -EIO immediately (mount degraded,
                        // init keeps serving); otherwise
                        // init io-blocks until completion.
                        let append = io::PendingAppend {
                            record,
                            owner: slot as u8,
                            kind: io::AppendKind::Note,
                        };
                        if let Some(errno) = io::start(context, id, frame, Some(append)) {
                            frame.rax = (-errno) as u64;
                            resume(context, id, slot, frame);
                        }
                        return;
                    }
                    Some(_) => frame.rax = (-EINVAL) as u64,
                    None => frame.rax = (-EFAULT) as u64,
                }
            } else if op == STORE_READ_NOTE {
                if frame.rdx != crate::storage::NOTE_MAX_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                } else if !recv_buffer_valid(context, root, frame.rsi) {
                    frame.rax = (-EFAULT) as u64;
                } else if !context
                    .quotas
                    .admit_storage_read(exceptions::userpreempt::tick_cell())
                {
                    // RES-01 (ADR-110): storage read request
                    // quota, classed refusal, nothing read.
                    serial::write_str("[RT-STORE-READ] result=refused class=quota-storage errno=");
                    serial::write_dec_u64(EAGAIN as u64);
                    serial::write_str(" rejects=");
                    serial::write_dec_u64(context.quotas.storage_rejects());
                    serial::write_str("\r\n");
                    frame.rax = (-EAGAIN) as u64;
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
            } else if op == STORE_FORMAT {
                // STO-01 (ADR-124): confirmed format/repair.
                // Init-only (checked above), no buffer
                // arguments, and only a recovery mount is
                // eligible; the model decides, so a healthy
                // disk's identity can never be reset here.
                // No storage quota: quota exhaustion must
                // not block repair. The erase/write/flush
                // sequence runs in the io engine with
                // per-request deadlines and REC-01
                // containment; init io-blocks until done.
                if frame.rsi != 0 || frame.rdx != 0 {
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let seed = exceptions::userpreempt::tick_cell()
                    ^ context.store.record.seq.rotate_left(13)
                    ^ (context.store_dev.pci_device << 32)
                    ^ context.store_dev.capacity_sectors.rotate_left(29)
                    ^ u64::from(context.store.corrupt_slots as u32) << 48;
                match context.store.format_record(seed) {
                    Some(record) => {
                        serial::write_str("[RT-STORE-FORMAT] result=start mount=");
                        serial::write_str(context.store.mount_state.as_str());
                        serial::write_str(" slots=");
                        serial::write_dec_u64(u64::from(context.store.slot_capacity));
                        serial::write_str("\r\n");
                        if let Some(errno) = io::start_format(context, id, frame, record) {
                            frame.rax = (-errno) as u64;
                            resume(context, id, slot, frame);
                        }
                        return;
                    }
                    None => {
                        serial::write_str("[RT-STORE-FORMAT] result=refused mount=");
                        serial::write_str(context.store.mount_state.as_str());
                        serial::write_str(" errno=");
                        serial::write_dec_u64(EPERM as u64);
                        serial::write_str("\r\n");
                        frame.rax = (-EPERM) as u64;
                    }
                }
            } else if op == STORE_INSTALL_FORMAT {
                // STO-07 (ADR-140): consent-gated journaled
                // data-partition format. Init-only (checked
                // above). Every refusal is zero-write:
                // blocked/absent plan or wrong suffix is
                // -EPERM, already-formatted or corrupt
                // journal is -EBUSY. Only a ready plan, the
                // exact consent suffix and a none/intent
                // journal start the io journal sequence,
                // whose writes stay inside the data
                // partition header sectors.
                if frame.rdx != 8 {
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let Some(buffer) = copyin128(context, root, frame.rsi, 8) else {
                    frame.rax = (-EFAULT) as u64;
                    resume(context, id, slot, frame);
                    return;
                };
                let suffix = &buffer[..8];
                let plan = context.install_plan;
                let consent_ok = plan.is_some_and(|plan| {
                    crate::install::check_consent(&plan, crate::install::CONSENT_PHRASE, suffix)
                        == crate::install::Consent::Accepted
                });
                if !consent_ok {
                    serial::write_str(
                        "[INFO] install-format result=refused class=consent writes=0\r\n",
                    );
                    frame.rax = (-EPERM) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let plan = plan.expect("consent implies plan");
                // STO-15/16 (ADR-148/149): AHCI and NVMe
                // plans execute through the window-checked
                // session write sink in io below.
                // STO-10 (ADR-143): a layout recovered
                // from the backup GPT may mount an
                // existing formatted store, but format
                // execution is refused zero-write until
                // the primary GPT is repaired.
                if plan.recovered {
                    serial::write_str(
                        "[INFO] install-format result=refused class=gpt-recovered writes=0\r\n",
                    );
                    frame.rax = (-EBUSY) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let Some(generation) = crate::install::format_generation(context.install_state)
                else {
                    serial::write_str("[INFO] install-format result=refused class=");
                    serial::write_str(match context.install_state {
                        crate::install::FormatState::Formatted { .. } => "already-formatted",
                        crate::install::FormatState::Corrupt { reason } => reason,
                        _ => "blocked",
                    });
                    serial::write_str(" writes=0\r\n");
                    frame.rax = (-EBUSY) as u64;
                    resume(context, id, slot, frame);
                    return;
                };
                context.install_attempts += 1;
                serial::write_str("[INFO] install-format result=start generation=");
                serial::write_dec_u64(generation);
                serial::write_str(" attempt=");
                serial::write_dec_u64(context.install_attempts);
                serial::write_str(" identity=");
                serial::write_hex_u64(plan.identity);
                serial::write_str("\r\n");
                if let Some(errno) = io::start_install_format(context, id, frame, plan, generation)
                {
                    frame.rax = (-errno) as u64;
                    resume(context, id, slot, frame);
                }
                return;
            } else if op == STORE_GPT_REPAIR {
                // STO-17 (ADR-150): consent-gated primary
                // GPT repair from the validated backup.
                // Init-only (checked above). Every refusal
                // is zero-write: blocked plan or wrong
                // suffix is -EPERM; primary already valid,
                // no repair facts or an unreconstructable
                // usable range is -EBUSY. Only a ready
                // backup-recovered plan with the exact
                // repair consent starts the io sequence
                // (entries, flush, header last, flush,
                // readback).
                if frame.rdx != 8 {
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let Some(buffer) = copyin128(context, root, frame.rsi, 8) else {
                    frame.rax = (-EFAULT) as u64;
                    resume(context, id, slot, frame);
                    return;
                };
                let suffix = &buffer[..8];
                let plan = context.install_plan;
                let consent_ok = plan.is_some_and(|plan| {
                    crate::install::check_repair_consent(
                        &plan,
                        crate::install::REPAIR_CONSENT_PHRASE,
                        suffix,
                    ) == crate::install::Consent::Accepted
                });
                if !consent_ok {
                    serial::write_str(
                        "[INFO] gpt-repair result=refused class=consent writes=0\r\n",
                    );
                    frame.rax = (-EPERM) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let plan = plan.expect("consent implies plan");
                if !plan.recovered {
                    serial::write_str(
                        "[INFO] gpt-repair result=refused class=not-recovered writes=0\r\n",
                    );
                    frame.rax = (-EBUSY) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let slot_index = if plan.ahci_source {
                    1
                } else if plan.nvme_source {
                    2
                } else {
                    0
                };
                let info = install_workspace().repair[slot_index]
                    .filter(|info| info.identity == plan.identity);
                let reconstructable = info.is_some_and(|info| {
                    crate::gpt::primary_header_sector(&info.backup, info.backup.my_lba + 1)
                        .is_some()
                });
                let session_ready = !(plan.ahci_source || plan.nvme_source)
                    || install_workspace().session.is_some();
                if !reconstructable || !session_ready {
                    serial::write_str(
                        "[INFO] gpt-repair result=refused class=no-repair-facts writes=0\r\n",
                    );
                    frame.rax = (-EBUSY) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                serial::write_str("[INFO] gpt-repair result=start identity=");
                serial::write_hex_u64(plan.identity);
                serial::write_str("\r\n");
                if let Some(errno) = io::start_gpt_repair(context, id, frame) {
                    frame.rax = (-errno) as u64;
                    resume(context, id, slot, frame);
                }
                return;
            } else if op == STORE_FS_VFS {
                handle_store_vfs(context, id, slot, root, frame, uid);
                return;
            } else if op == STORE_USERS {
                handle_store_users(context, id, slot, root, frame, pid, uid);
                return;
            } else if op == STORE_UNITS {
                handle_store_units(context, id, slot, root, frame);
                return;
            } else if op == STORE_LOG {
                handle_store_log(context, id, slot, root, frame);
                return;
            } else if matches!(
                op,
                STORE_FS_PUT
                    | STORE_FS_GET
                    | STORE_FS_LIST
                    | STORE_FS_DELETE
                    | STORE_FS_PUT_BIG
                    | STORE_FS_GET_BIG
            ) {
                // FS-01 (ADR-118) named objects, init-only
                // like the note: put/delete append one
                // whole-state v3 record and flush before
                // returning (io-blocked exactly like a note
                // write); get/list serve the mounted
                // last-good objects, including on recovery
                // mounts. Refusal order mirrors the note:
                // shape, buffer, mount/model class, then
                // the RES-01 storage quota, then device.
                let op_name = match op {
                    STORE_FS_PUT => "put",
                    STORE_FS_GET => "get",
                    STORE_FS_LIST => "list",
                    STORE_FS_PUT_BIG => "putbig",
                    STORE_FS_GET_BIG => "getbig",
                    _ => "delete",
                };
                let input_len = frame.rdx;
                let shape_ok = match op {
                    STORE_FS_PUT => (2..=(1
                        + crate::storage::OBJECT_NAME_MAX_BYTES
                        + crate::storage::OBJECT_DATA_MAX_BYTES)
                        as u64)
                        .contains(&input_len),
                    STORE_FS_LIST => input_len == 0,
                    STORE_FS_PUT_BIG => (4..=(3 + crate::storage::OBJECT_NAME_MAX_BYTES) as u64)
                        .contains(&input_len),
                    _ => (1..=crate::storage::OBJECT_NAME_MAX_BYTES as u64).contains(&input_len),
                };
                if !shape_ok {
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                if !node_buffer_valid(context, root, frame.rsi) {
                    frame.rax = (-EFAULT) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                let input = if input_len == 0 {
                    [0u8; NODE_LINE_BYTES]
                } else {
                    match copyin256(context, root, frame.rsi, input_len) {
                        Some(buffer) => buffer,
                        None => {
                            frame.rax = (-EFAULT) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                    }
                };
                // Parse the name (and put data) out of the
                // copied input; an invalid shape is EINVAL
                // and the unvalidated name never reaches
                // the serial log.
                let (name_len, data_range) = if op == STORE_FS_PUT || op == STORE_FS_PUT_BIG {
                    let name_len = usize::from(input[0]);
                    if name_len == 0
                        || name_len > crate::storage::OBJECT_NAME_MAX_BYTES
                        || 1 + name_len > input_len as usize
                        || (op == STORE_FS_PUT_BIG && input_len as usize != 3 + name_len)
                    {
                        frame.rax = (-EINVAL) as u64;
                        resume(context, id, slot, frame);
                        return;
                    }
                    (name_len, 1 + name_len..input_len as usize)
                } else {
                    (input_len as usize, 0..0)
                };
                let name_offset = if op == STORE_FS_PUT || op == STORE_FS_PUT_BIG {
                    1
                } else {
                    0
                };
                let mut name = [0u8; crate::storage::OBJECT_NAME_MAX_BYTES];
                name[..name_len].copy_from_slice(&input[name_offset..name_offset + name_len]);
                let name_valid = crate::storage::object_name_is_valid(&name[..name_len]);
                if op != STORE_FS_LIST && !name_valid {
                    log_fs_refused(op_name, "invalid", EINVAL, None);
                    frame.rax = (-EINVAL) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                match op {
                    STORE_FS_PUT | STORE_FS_DELETE => {
                        let data_len = data_range.end - data_range.start;
                        let outcome = if op == STORE_FS_PUT {
                            context.store.fs_put_record_as(
                                uid,
                                &name[..name_len],
                                &input[data_range],
                            )
                        } else {
                            context.store.fs_delete_record_as(uid, &name[..name_len])
                        };
                        let record = match outcome {
                            Ok(record) => record,
                            Err(error) => {
                                // FIX-02/FS-01 classed refusal:
                                // nothing appended, node up.
                                let (class, errno) = fs_error_class(error);
                                let mount = (error == crate::storage::FsError::ReadOnly)
                                    .then_some(context.store.mount_state.as_str());
                                log_fs_refused(op_name, class, errno, mount);
                                frame.rax = (-errno) as u64;
                                resume(context, id, slot, frame);
                                return;
                            }
                        };
                        // RES-01 storage quota, charged
                        // before any device I/O (put bytes
                        // are the data length, delete bytes
                        // the name length).
                        let charge = if op == STORE_FS_PUT {
                            data_len as u64
                        } else {
                            name_len as u64
                        };
                        if !context
                            .quotas
                            .admit_storage_write(exceptions::userpreempt::tick_cell(), charge)
                        {
                            serial::write_str("[RT-STORE-FS] op=");
                            serial::write_str(op_name);
                            serial::write_str(" result=refused class=quota-storage errno=");
                            serial::write_dec_u64(EAGAIN as u64);
                            serial::write_str(" rejects=");
                            serial::write_dec_u64(context.quotas.storage_rejects());
                            serial::write_str("\r\n");
                            frame.rax = (-EAGAIN) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                        let kind = if op == STORE_FS_PUT {
                            io::AppendKind::FsPut {
                                name,
                                name_len,
                                data_len,
                            }
                        } else {
                            io::AppendKind::FsDelete { name, name_len }
                        };
                        if let Some(errno) = io::start(
                            context,
                            id,
                            frame,
                            Some(io::PendingAppend {
                                record,
                                kind,
                                owner: slot as u8,
                            }),
                        ) {
                            frame.rax = (-errno) as u64;
                            resume(context, id, slot, frame);
                        }
                        return;
                    }
                    STORE_FS_PUT_BIG => {
                        let total_len = usize::from(u16::from_le_bytes([
                            input[1 + name_len],
                            input[2 + name_len],
                        ]));
                        let chunks = total_len.div_ceil(crate::storage::CHUNK_DATA_BYTES);
                        let start =
                            if total_len == 0 || total_len > crate::storage::BIG_OBJECT_MAX_BYTES {
                                None
                            } else {
                                context.store.alloc_span(1 + chunks)
                            };
                        let outcome = match start {
                            Some(start) => context.store.fs_put_big_record_as(
                                uid,
                                &name[..name_len],
                                total_len,
                                start,
                            ),
                            None if total_len == 0
                                || total_len > crate::storage::BIG_OBJECT_MAX_BYTES =>
                            {
                                Err(crate::storage::FsError::InvalidData)
                            }
                            None => Err(crate::storage::FsError::Full),
                        };
                        let record = match outcome {
                            Ok(record) => record,
                            Err(error) => {
                                let (class, errno) = fs_error_class(error);
                                let mount = (error == crate::storage::FsError::ReadOnly)
                                    .then_some(context.store.mount_state.as_str());
                                log_fs_refused(op_name, class, errno, mount);
                                frame.rax = (-errno) as u64;
                                resume(context, id, slot, frame);
                                return;
                            }
                        };
                        if !context.quotas.admit_storage_write(
                            exceptions::userpreempt::tick_cell(),
                            total_len as u64,
                        ) {
                            log_fs_refused(op_name, "quota-storage", EAGAIN, None);
                            frame.rax = (-EAGAIN) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                        let start = start.expect("allocated");
                        if context.store.prepare_append(1 + chunks) != Some(start) {
                            fail("store-big-alloc", start as u64);
                        }
                        let append = io::PendingAppend {
                            record,
                            owner: slot as u8,
                            kind: io::AppendKind::FsPutBig {
                                name,
                                name_len,
                                data_len: total_len,
                            },
                        };
                        if let Some(errno) = io::start_big(context, id, frame, append, start) {
                            frame.rax = (-errno) as u64;
                            resume(context, id, slot, frame);
                        }
                        return;
                    }
                    STORE_FS_GET_BIG => {
                        if !context
                            .quotas
                            .admit_storage_read(exceptions::userpreempt::tick_cell())
                        {
                            log_fs_refused(op_name, "quota-storage", EAGAIN, None);
                            frame.rax = (-EAGAIN) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                        context.store.reads += 1;
                        let descriptor = context
                            .store
                            .record
                            .big_object()
                            .filter(|big| big.name_bytes() == &name[..name_len]);
                        match descriptor {
                            Some(_) if !flat_read_allowed(context, uid, &name[..name_len]) => {
                                log_fs_refused(op_name, "denied", EACCES, None);
                                frame.rax = (-EACCES) as u64;
                            }
                            Some(big) if install_workspace().big_cache.validates(&big) => {
                                let mut out = [0u8; 7];
                                out[..2].copy_from_slice(&(big.total_len as u16).to_le_bytes());
                                out[2..6].copy_from_slice(&big.total_crc.to_le_bytes());
                                out[6] = big.chunk_count as u8;
                                copyout(context, root, frame.rsi, &out);
                                serial::write_str("[RT-STORE-FS] op=getbig result=ok seq=");
                                serial::write_dec_u64(context.store.record.seq);
                                serial::write_str(" name=");
                                serial::write_str(
                                    core::str::from_utf8(&name[..name_len]).unwrap_or("?"),
                                );
                                serial::write_str(" len=");
                                serial::write_dec_u64(big.total_len as u64);
                                serial::write_str(" chunks=");
                                serial::write_dec_u64(big.chunk_count as u64);
                                serial::write_str(" crc=");
                                serial::write_hex_u64(u64::from(big.total_crc));
                                serial::write_str("\r\n");
                                frame.rax = big.total_len as u64;
                            }
                            Some(_) => {
                                log_fs_refused(op_name, "corrupt", EIO, None);
                                frame.rax = (-EIO) as u64;
                            }
                            None => {
                                log_fs_refused(op_name, "missing", ENOENT, None);
                                frame.rax = (-ENOENT) as u64;
                            }
                        }
                    }
                    STORE_FS_GET => {
                        if !context
                            .quotas
                            .admit_storage_read(exceptions::userpreempt::tick_cell())
                        {
                            serial::write_str(
                                "[RT-STORE-FS] op=get result=refused class=quota-storage errno=",
                            );
                            serial::write_dec_u64(EAGAIN as u64);
                            serial::write_str(" rejects=");
                            serial::write_dec_u64(context.quotas.storage_rejects());
                            serial::write_str("\r\n");
                            frame.rax = (-EAGAIN) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                        context.store.reads += 1;
                        let mut data = [0u8; crate::storage::OBJECT_DATA_MAX_BYTES];
                        let found =
                            context
                                .store
                                .record
                                .object_get(&name[..name_len])
                                .map(|bytes| {
                                    data[..bytes.len()].copy_from_slice(bytes);
                                    bytes.len()
                                });
                        match found {
                            Some(_) if !flat_read_allowed(context, uid, &name[..name_len]) => {
                                log_fs_refused("get", "denied", EACCES, None);
                                frame.rax = (-EACCES) as u64;
                            }
                            Some(len) => {
                                copyout(context, root, frame.rsi, &data[..len]);
                                serial::write_str("[RT-STORE-FS] op=get result=ok seq=");
                                serial::write_dec_u64(context.store.record.seq);
                                serial::write_str(" name=");
                                serial::write_str(
                                    core::str::from_utf8(&name[..name_len]).unwrap_or("?"),
                                );
                                serial::write_str(" len=");
                                serial::write_dec_u64(len as u64);
                                serial::write_str("\r\n");
                                frame.rax = len as u64;
                            }
                            None => {
                                log_fs_refused("get", "missing", ENOENT, None);
                                frame.rax = (-ENOENT) as u64;
                            }
                        }
                    }
                    _ => {
                        // STORE_FS_LIST: `name:len` entries
                        // joined by single spaces; the
                        // bound (8 x 20 + 7) fits the
                        // 256-byte buffer by construction.
                        if !context
                            .quotas
                            .admit_storage_read(exceptions::userpreempt::tick_cell())
                        {
                            serial::write_str(
                                "[RT-STORE-FS] op=list result=refused class=quota-storage errno=",
                            );
                            serial::write_dec_u64(EAGAIN as u64);
                            serial::write_str(" rejects=");
                            serial::write_dec_u64(context.quotas.storage_rejects());
                            serial::write_str("\r\n");
                            frame.rax = (-EAGAIN) as u64;
                            resume(context, id, slot, frame);
                            return;
                        }
                        context.store.reads += 1;
                        let mut listing = [0u8; NODE_LINE_BYTES];
                        let mut len = 0usize;
                        for index in 0..context.store.record.object_count() {
                            let (entry_name, entry_data) = context
                                .store
                                .record
                                .object_at(index)
                                .expect("validated region");
                            // USR-03: hide entries the
                            // caller may not read
                            // (fabric.key included).
                            let mut entry = [0u8; crate::storage::OBJECT_NAME_MAX_BYTES];
                            entry[..entry_name.len()].copy_from_slice(entry_name);
                            if !flat_read_allowed(context, uid, &entry[..entry_name.len()]) {
                                continue;
                            }
                            if len > 0 {
                                listing[len] = b' ';
                                len += 1;
                            }
                            listing[len..len + entry_name.len()].copy_from_slice(entry_name);
                            len += entry_name.len();
                            listing[len] = b':';
                            len += 1;
                            let mut digits = [0u8; 4];
                            let mut value = entry_data.len();
                            let mut count = 0usize;
                            loop {
                                digits[count] = b'0' + (value % 10) as u8;
                                count += 1;
                                value /= 10;
                                if value == 0 {
                                    break;
                                }
                            }
                            for digit in (0..count).rev() {
                                listing[len] = digits[digit];
                                len += 1;
                            }
                        }
                        if let Some(big) = context
                            .store
                            .record
                            .big_object()
                            .filter(|big| flat_read_allowed(context, uid, big.name_bytes()))
                        {
                            if len > 0 {
                                listing[len] = b' ';
                                len += 1;
                            }
                            listing[len..len + big.name_len].copy_from_slice(big.name_bytes());
                            len += big.name_len;
                            listing[len] = b':';
                            len += 1;
                            let mut digits = [0u8; 4];
                            let mut value = big.total_len;
                            let mut count = 0usize;
                            loop {
                                digits[count] = b'0' + (value % 10) as u8;
                                count += 1;
                                value /= 10;
                                if value == 0 {
                                    break;
                                }
                            }
                            for digit in (0..count).rev() {
                                listing[len] = digits[digit];
                                len += 1;
                            }
                        }
                        copyout(context, root, frame.rsi, &listing[..len]);
                        serial::write_str("[RT-STORE-FS] op=list result=ok seq=");
                        serial::write_dec_u64(context.store.record.seq);
                        serial::write_str(" objects=");
                        serial::write_dec_u64(context.store.record.object_count() as u64);
                        serial::write_str(" len=");
                        serial::write_dec_u64(len as u64);
                        serial::write_str("\r\n");
                        frame.rax = len as u64;
                    }
                }
            } else {
                frame.rax = (-EINVAL) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_NODE if context.production => {
            // NV-08 health / FIX-08 status / D-01 device
            // inventory: init-only.
            // Selector 0 samples the tick once; the
            // [RT-HEALTH] record and the console line
            // carry the same stamp. Selector 1 formats
            // the dynamic supervisor status line from
            // live state (no record: the console line
            // itself is the operator evidence, and the
            // demo record counts stay exact).
            if pid != 1
                && !(frame.rdx == NODE_OP_FABRIC
                    && context.supervisor.pid(4) == pid
                    && context
                        .supervisor
                        .service_health(4)
                        .map(|(state, _, _)| state)
                        == Some(crate::process::ServiceState::Running))
            {
                // FAB-02: selector 4 (binary fabric
                // summary) is also open to the supervised
                // netsvc process, which owns the wire;
                // every other selector stays init-only.
                frame.rax = (-EPERM) as u64;
            } else if frame.rsi != NODE_LINE_BYTES as u64
                || (frame.rdx != NODE_OP_HEALTH
                    && frame.rdx != NODE_OP_STATUS
                    && frame.rdx != NODE_OP_DEVICE
                    && frame.rdx != NODE_OP_AGENT
                    && frame.rdx != NODE_OP_FABRIC)
            {
                frame.rax = (-EINVAL) as u64;
            } else if !node_buffer_valid(context, root, frame.rdi) {
                frame.rax = (-EFAULT) as u64;
            } else if frame.rdx == NODE_OP_FABRIC {
                // FAB-02 (ADR-122): binary 40-byte
                // inventory summary from live native
                // state; netsvc seals it into fabric
                // frames, never fabricating inventory.
                let inventory = native_inventory_of(context);
                let summary = zyros_device_model::fabric::InventorySummary::of(&inventory);
                let mut body = [0u8; NODE_LINE_BYTES];
                summary.encode(&mut body[..40]);
                copyout(context, root, frame.rdi, &body[..40]);
                frame.rax = 40;
            } else if frame.rdx == NODE_OP_AGENT {
                // AGT-01 (ADR-120): agent cycle/diagnosis/
                // action/audit line plus tracked service
                // pids for init resync. No record: the
                // console line is the operator evidence,
                // like status/device; [RT-AGENT] records
                // carry the cycle decisions themselves.
                let mut line = [0u8; NODE_LINE_BYTES];
                let len = format_agent_line(context, &mut line);
                copyout(context, root, frame.rdi, &line[..len]);
                frame.rax = len as u64;
            } else if frame.rdx == NODE_OP_DEVICE {
                // D-01 (ADR-119): native device-model
                // inventory from actual devices/services.
                // No record: the console line is the
                // operator evidence, like status.
                let inventory = native_inventory_of(context);
                let mut line = [0u8; NODE_LINE_BYTES];
                let len = zyros_device_model::format_device_line(&inventory, &mut line);
                copyout(context, root, frame.rdi, &line[..len]);
                frame.rax = len as u64;
            } else if frame.rdx == NODE_OP_STATUS {
                let mut services = [(
                    crate::process::ServiceState::Idle,
                    0u64,
                    crate::process::FailureClass::None,
                ); 5];
                for (index, svc) in services.iter_mut().enumerate() {
                    *svc = context
                        .supervisor
                        .service_snapshot(index as u64 + 1)
                        .unwrap_or_else(|| fail("node-status", index as u64));
                }
                let (line, len) = format_status_line(services);
                copyout(context, root, frame.rdi, &line[..len]);
                frame.rax = len as u64;
            } else {
                let now = exceptions::userpreempt::tick_cell();
                let mut services = [(crate::process::ServiceState::Idle, 0u64); 5];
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
                    context.net_dev.present(),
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
                serial::write_str(if context.net_dev.present() {
                    " dev=blk,com1,lapic,net1\r\n"
                } else {
                    " dev=blk,com1,lapic,net0\r\n"
                });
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
                // RES-01 (ADR-110): packet-rate quota for
                // the frame pipe (netsvc, and through it
                // operator ping/UDP). Charged after copyin
                // so an -EFAULT is never charged; refusal
                // is classed -EAGAIN and transmits nothing.
                if !context
                    .quotas
                    .admit_net_tx(exceptions::userpreempt::tick_cell())
                {
                    serial::write_str("[RT-NET-QUOTA] dir=tx class=quota-net errno=");
                    serial::write_dec_u64(EAGAIN as u64);
                    serial::write_str(" rejects=");
                    serial::write_dec_u64(context.quotas.net_tx_rejects());
                    serial::write_str("\r\n");
                    frame.rax = (-EAGAIN) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                frame.rax = match net_tx(&mut context.net_dev, &buffer[..len as usize]) {
                    Ok(()) => {
                        record_net_frame(pid, "tx", len);
                        len
                    }
                    Err(()) => (-EAGAIN) as u64,
                };
            } else {
                frame.rax = (-EFAULT) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_RECV if context.production => {
            // NW-02 frame pipe RX, NW-03 blocking form:
            // grant-gated like TX; when no frame is
            // ready the service parks and the dispatcher
            // poll delivers one frame or wakes it with
            // -EAGAIN at a bounded tick deadline (rdx:
            // 0 = 64-tick default, 1..=512 explicit,
            // ABI v0.10), so waits are exact transitions.
            let grants = context.spawn.grants_of(pid);
            if grants & GRANT_NET == 0 {
                context.net_dev.recv_eperm += 1;
                frame.rax = (-EPERM) as u64;
                if context.net_dev.send_eperm == 1 && context.net_dev.recv_eperm == 1 {
                    // Scripted probe pair complete
                    // (init net_send + net_recv without
                    // the grant): one exact record.
                    serial::write_str("[RT-NET-PROBE] status_word=");
                    serial::write_hex_u64(net_status_header(context.net_dev.present()));
                    serial::write_str(" version=2 tx=");
                    serial::write_dec_u64(context.net_dev.tx_frames);
                    serial::write_str(" rx=");
                    serial::write_dec_u64(context.net_dev.rx_frames);
                    serial::write_str(" drops=");
                    serial::write_dec_u64(context.net_dev.drops);
                    serial::write_str(" net_send_eperm=");
                    serial::write_dec_u64(context.net_dev.send_eperm);
                    serial::write_str(" net_recv_eperm=");
                    serial::write_dec_u64(context.net_dev.recv_eperm);
                    serial::write_str(" grant=none\r\n");
                }
            } else if net_recv_deadline_ticks(frame.rdx).is_none() {
                // ABI v0.10: explicit deadline above the
                // 512-tick bound is refused, never
                // clamped. Argument validation precedes
                // the absent class so the bound is
                // probed identically with no NIC.
                frame.rax = (-EINVAL) as u64;
            } else if !context.net_dev.present() {
                frame.rax = (-ENOENT) as u64;
            } else if frame.rsi != crate::net::MAX_FRAME_BYTES as u64 {
                frame.rax = (-EINVAL) as u64;
            } else if !frame_buffer_valid(context, root, frame.rdi) {
                frame.rax = (-EFAULT) as u64;
            } else {
                // Deterministic park: the service always
                // parks and the dispatcher poll delivers
                // the next frame (already queued or not)
                // or -EAGAIN at the deadline, so every
                // frame wait is exactly one net block
                // transition regardless of wire timing.
                if context.net_recv_pid != 0 {
                    // REC-01: a second frame waiter is a
                    // user-process error, not a kernel
                    // invariant: refuse -EBUSY, the parked
                    // waiter keeps its frame wait.
                    record_contained(
                        context,
                        "net-recv-park",
                        crate::unified::RecoveryAction::RejectRequest,
                        pid,
                    );
                    frame.rax = (-EBUSY) as u64;
                    resume(context, id, slot, frame);
                    return;
                }
                context.net_recv_ptr = frame.rdi;
                context.net_recv_pid = pid;
                context.net_recv_park_tick = exceptions::userpreempt::tick_cell();
                context.net_recv_deadline =
                    context.net_recv_park_tick + net_recv_deadline_ticks(frame.rdx).unwrap_or(64);
                context.user_frames[slot] = frame;
                if context.table.net_current(id).is_err() {
                    fail("state", id);
                }
                maybe_deliver_pending_kill(context, pid);
                return;
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_MAC if context.production => {
            // NW-03: the net service learns its own MAC
            // (packed little-endian) or the absent class
            // (-ENOENT). Grant-gated like the frame pipe.
            let grants = context.spawn.grants_of(pid);
            if grants & GRANT_NET == 0 {
                context.net_dev.mac_eperm += 1;
                frame.rax = (-EPERM) as u64;
            } else {
                context.net_dev.mac_queries += 1;
                if context.net_dev.present() {
                    let mut packed = 0u64;
                    for (index, byte) in context.net_dev.mac.iter().enumerate() {
                        packed |= u64::from(*byte) << (index * 8);
                    }
                    frame.rax = packed;
                } else {
                    frame.rax = (-ENOENT) as u64;
                }
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_STATUS if context.production => {
            // NW-02 status, NW-04 versioned form
            // (ABI v0.10): init-only; rdi = version,
            // rsi = selector. Version 2 returns the
            // header or one full 64-bit counter;
            // version 0 selector 0 is the legacy packed
            // word. Unknown version/selector is
            // -EINVAL and is not counted as a query.
            // Absent NIC reports present=0 with zero
            // counters, never an error, so the demo
            // passes without a NIC.
            if pid != 1 {
                frame.rax = (-EPERM) as u64;
            } else if let Some(value) = net_status_query(
                frame.rdi,
                frame.rsi,
                context.net_dev.present(),
                context.net_dev.tx_frames,
                context.net_dev.rx_frames,
                context.net_dev.drops,
            ) {
                context.net_dev.status_queries += 1;
                frame.rax = value;
            } else {
                frame.rax = (-EINVAL) as u64;
            }
            resume(context, id, slot, frame);
        }
        SYS_NET_INFO if context.production => {
            // NET-01 (ABI v0.12): link state, tick clock
            // and classed backpressure counters for the
            // GRANT_NET holder (init may also call it).
            // The tick selector is how netsvc bounds an
            // operator command overall; absent NIC
            // reports link=0/zero counters, never an
            // error, and the tick always answers.
            let grants = context.spawn.grants_of(pid);
            if pid != 1 && grants & GRANT_NET == 0 {
                frame.rax = (-EPERM) as u64;
            } else {
                frame.rax = match frame.rdi {
                    NET_INFO_LINK => u64::from(context.net_dev.link.up()),
                    NET_INFO_TICK => exceptions::userpreempt::tick_cell(),
                    NET_INFO_RX_QUEUED => net_rx_queued_len(&context.net_dev) as u64,
                    NET_INFO_RX_RING_DROPS => context.net_dev.rx_ring_drops(),
                    NET_INFO_TX_FULL_DROPS => {
                        context.net_dev.tx_full_drops + context.net_dev.tx_link_drops
                    }
                    NET_INFO_LINK_TRANSITIONS => context.net_dev.link.transitions(),
                    _ => (-EINVAL) as u64,
                };
            }
            resume(context, id, slot, frame);
        }
        _ => {
            context.enosys += 1;
            frame.rax = (-ENOSYS) as u64;
            resume(context, id, slot, frame);
        }
    }
}
fn finish_dispatch() {
    check_queue();
    exceptions::userpreempt::clear_need_resched();
    // SAFETY: dispatcher continuation saved by the entry
    // trampoline for this dispatch; frame saved above or
    // terminal. EOI discipline is the tick path's, untouched.
    unsafe { zyros_uproc_return_to_dispatcher() }
}
