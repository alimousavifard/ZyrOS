// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-06/NV-07 operator command parsing and node health/status line formatting (ARCH-01 split of `process.rs`; behavior unchanged).
//!
//! Declared from `src/process.rs` with `#[path]` and
//! re-exported at the process root, so the standalone
//! `MODEL=src/process.rs` host steps and every caller
//! path (`crate::process::...`) are unchanged.
use super::*;

/// NV-06/NV-07 operator commands (ADR-091/092). Init is the
/// operator shell: it parks in `opcmd` for one console line,
/// this pure model parses the line, and init executes the
/// command with the existing spawn/wait/svc_status/write
/// machinery plus the kill/power/store syscalls. NV-07 adds
/// `write note <text>` and `read note` over the tiny
/// persistent filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorCommand {
    Help,
    Health,
    Status,
    Spawn,
    Kill,
    Reboot,
    Shutdown,
    WriteNote,
    ReadNote,
    NetStatus,
    Ping,
    KillNet,
    Udp,
    /// SVC-01 operator lifecycle control of any table
    /// service: `svc start|stop|restart
    /// <fault|ok|once|net|kill>`. AD-08 wired only
    /// netsvc (codes 14/15/16, kept exact); the other
    /// services take codes 17..=28 in
    /// fault/ok/once/kill order. The supervisor model
    /// decides legality (validation-only services are
    /// refused `policy-never` operationally); init
    /// executes the accepted intent.
    SvcControl {
        op: ServiceControlOp,
        service: u64,
    },
    /// FIX-08 (ADR-113): a net request (`net status`,
    /// `ping`, `udp`, `kill net`) while netsvc is not
    /// running. The kernel maps the parsed command to
    /// this code from live supervisor state, so init
    /// replies `net: stopped` instead of sending a
    /// request nobody will answer.
    NetStopped,
    /// FS-01 (ADR-118) named-object commands:
    /// `fs put <name> <text>`, `fs get <name>`,
    /// `fs ls`, `fs rm <name>` over the persistent
    /// object store. Codes append after NetStopped.
    FsPut,
    FsGet,
    FsList,
    FsDelete,
    /// D-01 (ADR-119): `device` reports the native
    /// device-model inventory (identity, devices,
    /// workloads) built from live kernel state.
    Device,
    /// AGT-01 (ADR-120): `agent` reports the agent
    /// cycle/diagnosis/action/audit line and resyncs
    /// init's tracked service pids after an agent
    /// restart. Code appends after Device.
    Agent,
    /// FAB-02 (ADR-122): `fabric` opens one bounded
    /// netsvc fabric listen window (UDP 7778) and
    /// reports accepted/rejected/peer health. Code
    /// appends after Agent.
    Fabric,
    /// STO-01 (ADR-124): `format` alone never erases:
    /// init replies with the confirmation instruction.
    /// Only the exact `format confirm` line executes
    /// the destructive repair, and the kernel still
    /// refuses it unless the mount is a recovery mount
    /// (corrupt/unsupported/read-only). Codes append
    /// after Fabric.
    Format,
    FormatConfirm,
    /// NET-02 (ADR-129): `tcp` opens one bounded
    /// netsvc TCP echo listen window (port 7779);
    /// `tcp <a.b.c.d>:<port>` runs one bounded TCP
    /// client exchange (connect, pattern, verified
    /// echo, close). Codes append after FormatConfirm.
    TcpServer,
    TcpClient,
    /// NET-03 (ADR-130): `dhcp` runs one bounded
    /// DHCP DORA exchange in netsvc and applies the
    /// lease (address/mask/gateway/DNS) to the
    /// service configuration; `dns <name>` resolves
    /// one A record through the configured DNS
    /// server. Codes append after TcpClient.
    Dhcp,
    Dns,
    /// SEC-01 (ADR-132): `fabric key <64 hex>`
    /// provisions the fabric pre-shared key into the
    /// persistent object store. No key is compiled
    /// in; `fabric` without a provisioned key is
    /// refused by init. Code appends after Dns.
    FabricKey,
    /// STO-07 (ADR-140): `install INSTALL ZYROS
    /// <8 lower-hex suffix>` is the only execution
    /// surface for the journaled data-partition
    /// format. Parsing only checks shape; the kernel
    /// checks the suffix against the ready plan
    /// identity and refuses every mismatch zero-write.
    /// Code appends after FabricKey.
    InstallFormat,
    /// STO-17 (ADR-150): `repair-gpt REPAIR GPT
    /// <8 lower-hex suffix>` is the only execution
    /// surface for consent-gated primary-GPT repair
    /// from a validated backup. Code appends after
    /// InstallFormat.
    RepairGpt,
    /// STO-19 (ADR-152): `fs putbig <name> <len>` /
    /// `fs getbig <name>` multi-sector object commands.
    /// Codes append after RepairGpt.
    FsPutBig,
    FsGetBig,
    /// VFS-01 (ADR-154): `fs mkdir <path>`,
    /// `fs rmdir <path>`, `fs stat <path>`,
    /// `fs mv <from> <to>`; the FS-01/STO-19 commands
    /// also accept absolute paths. Codes append
    /// after FsGetBig.
    FsMkdir,
    FsRmdir,
    FsStat,
    FsRename,
    /// USR-02 (ADR-155): `user create <name> [home]`,
    /// `user list`, `user disable <name>`,
    /// `fs chmod <mode> <target>`,
    /// `fs chown <user> <target>` and the enforcement
    /// surface `as <user> read|write <target> [text]`
    /// (identity is operator-selected, never
    /// authenticated; there are no passwords). Codes
    /// append after FsRename.
    UserCreate,
    UserList,
    UserDisable,
    FsChmod,
    FsChown,
    AsRead,
    AsWrite,
    /// SHL-01 (ADR-156): interactive shell session.
    /// `shell` enters; pwd/cd/ls/cat/echo/mkdir/
    /// rmdir/rm/mv/stat/whoami/su/history/exit are
    /// session commands (init holds cwd/user/history
    /// and refuses them outside a session). Identity
    /// remains operator-selected, never authenticated.
    Shell,
    ShellPwd,
    ShellCd,
    ShellLs,
    ShellCat,
    ShellEcho,
    ShellMkdir,
    ShellRmdir,
    ShellRm,
    ShellMv,
    ShellStat,
    ShellWhoami,
    ShellSu,
    ShellHistory,
    ShellExit,
    /// USR-03 (ADR-157): `spawn-as <user>` starts the
    /// uid-probe image under that user's uid (init/
    /// root only; identity operator-selected, never
    /// authenticated) and reports its exit status.
    /// Code appends after ShellExit.
    SpawnAs,
    /// USR-04 (ADR-158): password authentication.
    /// `login <user>`, `logout` and `passwd <user>`
    /// are shell-session commands; the password
    /// itself is the next console line, delivered
    /// as SecretLine (code 78) with echo and the
    /// checksum log suppressed by the kernel.
    /// SecretLine is never parsed from text.
    ShellLogin,
    ShellLogout,
    ShellPasswd,
    // Constructed only by the kernel console path
    // (`execution::unified_guest::console`), which the
    // standalone host-model steps that include this
    // file do not compile; without this the timer
    // lifecycle model fails `-D warnings`.
    #[allow(dead_code)]
    SecretLine,
    /// SVC-02 (ADR-159): persisted service units.
    /// One code for every `service ...` shell line
    /// (define/list/status/start/stop/restart/
    /// enable/disable); init re-parses the exact
    /// line and enforces the session-owner rule.
    /// Code appends after SecretLine.
    Service,
    /// LOG-01 (ADR-160): `log [tail <n>]
    /// [info|warn|error]` shell line; init enforces
    /// the root/operator-only session rule.
    /// Code appends after Service.
    ShellLog,
    /// USR-05 (ADR-161): groups. One code for every
    /// `group ...` line (create/list/add/remove/
    /// primary), operator surface and shell session
    /// (init enforces root/operator in a session);
    /// `fs chgrp <group> <target>` is the operator
    /// form, and `groups`/`chmod`/`chgrp` are shell
    /// session commands. Codes append after ShellLog.
    Group,
    FsChgrp,
    ShellGroups,
    ShellChmod,
    ShellChgrp,
    Unknown,
    Empty,
}

impl OperatorCommand {
    /// Code returned by `opcmd` for a known command; unknown
    /// and empty lines return -EINVAL at the guest boundary.
    pub const fn code(self) -> u64 {
        match self {
            Self::Help => 1,
            Self::Health => 9,
            Self::Status => 2,
            Self::Spawn => 3,
            Self::Kill => 4,
            Self::Reboot => 5,
            Self::Shutdown => 6,
            Self::WriteNote => 7,
            Self::ReadNote => 8,
            Self::NetStatus => 10,
            Self::Ping => 11,
            Self::KillNet => 12,
            Self::Udp => 13,
            Self::SvcControl { op, service } => {
                // Net keeps its AD-08 codes 14/15/16;
                // fault/ok/once/kill follow in blocks
                // of three (start/stop/restart).
                let base = match service {
                    4 => 14,
                    1 => 17,
                    2 => 20,
                    3 => 23,
                    5 => 26,
                    _ => 0,
                };
                if base == 0 {
                    0
                } else {
                    base + match op {
                        ServiceControlOp::Start => 0,
                        ServiceControlOp::Stop => 1,
                        ServiceControlOp::Restart => 2,
                    }
                }
            }
            Self::NetStopped => 29,
            Self::FsPut => 30,
            Self::FsGet => 31,
            Self::FsList => 32,
            Self::FsDelete => 33,
            Self::Device => 34,
            Self::Agent => 35,
            Self::Fabric => 36,
            Self::Format => 37,
            Self::FormatConfirm => 38,
            Self::TcpServer => 39,
            Self::TcpClient => 40,
            Self::Dhcp => 41,
            Self::Dns => 42,
            Self::FabricKey => 43,
            Self::InstallFormat => 44,
            Self::RepairGpt => 45,
            Self::FsPutBig => 46,
            Self::FsGetBig => 47,
            Self::FsMkdir => 48,
            Self::FsRmdir => 49,
            Self::FsStat => 50,
            Self::FsRename => 51,
            Self::UserCreate => 52,
            Self::UserList => 53,
            Self::UserDisable => 54,
            Self::FsChmod => 55,
            Self::FsChown => 56,
            Self::AsRead => 57,
            Self::AsWrite => 58,
            Self::Shell => 59,
            Self::ShellPwd => 60,
            Self::ShellCd => 61,
            Self::ShellLs => 62,
            Self::ShellCat => 63,
            Self::ShellEcho => 64,
            Self::ShellMkdir => 65,
            Self::ShellRmdir => 66,
            Self::ShellRm => 67,
            Self::ShellMv => 68,
            Self::ShellStat => 69,
            Self::ShellWhoami => 70,
            Self::ShellSu => 71,
            Self::ShellHistory => 72,
            Self::ShellExit => 73,
            Self::SpawnAs => 74,
            Self::ShellLogin => 75,
            Self::ShellLogout => 76,
            Self::ShellPasswd => 77,
            Self::SecretLine => 78,
            Self::Service => 79,
            Self::ShellLog => 80,
            Self::Group => 81,
            Self::FsChgrp => 82,
            Self::ShellGroups => 83,
            Self::ShellChmod => 84,
            Self::ShellChgrp => 85,
            Self::Unknown | Self::Empty => 0,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Help => "help",
            Self::Health => "health",
            Self::Status => "status",
            Self::Spawn => "spawn",
            Self::Kill => "kill",
            Self::Reboot => "reboot",
            Self::Shutdown => "shutdown",
            Self::WriteNote => "write-note",
            Self::ReadNote => "read-note",
            Self::NetStatus => "net-status",
            Self::Ping => "ping",
            Self::KillNet => "kill-net",
            Self::Udp => "udp",
            Self::SvcControl { op, service } => match (service, op) {
                (1, ServiceControlOp::Start) => "svc-start-fault",
                (1, ServiceControlOp::Stop) => "svc-stop-fault",
                (1, ServiceControlOp::Restart) => "svc-restart-fault",
                (2, ServiceControlOp::Start) => "svc-start-ok",
                (2, ServiceControlOp::Stop) => "svc-stop-ok",
                (2, ServiceControlOp::Restart) => "svc-restart-ok",
                (3, ServiceControlOp::Start) => "svc-start-once",
                (3, ServiceControlOp::Stop) => "svc-stop-once",
                (3, ServiceControlOp::Restart) => "svc-restart-once",
                (4, ServiceControlOp::Start) => "svc-start-net",
                (4, ServiceControlOp::Stop) => "svc-stop-net",
                (4, ServiceControlOp::Restart) => "svc-restart-net",
                (5, ServiceControlOp::Start) => "svc-start-kill",
                (5, ServiceControlOp::Stop) => "svc-stop-kill",
                (5, ServiceControlOp::Restart) => "svc-restart-kill",
                _ => "svc-control-unknown",
            },
            Self::NetStopped => "net-stopped",
            Self::FsPut => "fs-put",
            Self::FsGet => "fs-get",
            Self::FsList => "fs-list",
            Self::FsDelete => "fs-delete",
            Self::Device => "device",
            Self::Agent => "agent",
            Self::Fabric => "fabric",
            Self::Format => "format",
            Self::FormatConfirm => "format-confirm",
            Self::TcpServer => "tcp-server",
            Self::TcpClient => "tcp-client",
            Self::Dhcp => "dhcp",
            Self::Dns => "dns",
            Self::FabricKey => "fabric-key",
            Self::InstallFormat => "install-format",
            Self::RepairGpt => "repair-gpt",
            Self::FsPutBig => "fs-putbig",
            Self::FsGetBig => "fs-getbig",
            Self::FsMkdir => "fs-mkdir",
            Self::FsRmdir => "fs-rmdir",
            Self::FsStat => "fs-stat",
            Self::FsRename => "fs-mv",
            Self::UserCreate => "user-create",
            Self::UserList => "user-list",
            Self::UserDisable => "user-disable",
            Self::FsChmod => "fs-chmod",
            Self::FsChown => "fs-chown",
            Self::AsRead => "as-read",
            Self::AsWrite => "as-write",
            Self::Shell => "shell",
            Self::ShellPwd => "sh-pwd",
            Self::ShellCd => "sh-cd",
            Self::ShellLs => "sh-ls",
            Self::ShellCat => "sh-cat",
            Self::ShellEcho => "sh-echo",
            Self::ShellMkdir => "sh-mkdir",
            Self::ShellRmdir => "sh-rmdir",
            Self::ShellRm => "sh-rm",
            Self::ShellMv => "sh-mv",
            Self::ShellStat => "sh-stat",
            Self::ShellWhoami => "sh-whoami",
            Self::ShellSu => "sh-su",
            Self::ShellHistory => "sh-history",
            Self::ShellExit => "sh-exit",
            Self::SpawnAs => "spawn-as",
            Self::ShellLogin => "sh-login",
            Self::ShellLogout => "sh-logout",
            Self::ShellPasswd => "sh-passwd",
            Self::SecretLine => "secret-line",
            Self::Service => "service",
            Self::ShellLog => "sh-log",
            Self::Group => "group",
            Self::FsChgrp => "fs-chgrp",
            Self::ShellGroups => "sh-groups",
            Self::ShellChmod => "sh-chmod",
            Self::ShellChgrp => "sh-chgrp",
            Self::Unknown => "unknown",
            Self::Empty => "empty",
        }
    }

    pub const fn is_known(self) -> bool {
        !matches!(self, Self::Unknown | Self::Empty)
    }
}

/// The note text of a `write note <text>` line, if the line
/// is exactly that shape with a bounded printable note
/// (the storage model's note contract, duplicated here so
/// this model stays standalone). Leading/trailing spaces
/// around the whole line are ignored by the caller shape:
/// this helper takes the already-trimmed line.
pub fn note_text(line: &[u8]) -> Option<&[u8]> {
    let text = line.strip_prefix(b"write note ".as_slice())?;
    if text.is_empty()
        || text.len() > 64
        || !text.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
        || text.first() == Some(&b' ')
        || text.last() == Some(&b' ')
    {
        return None;
    }
    Some(text)
}

/// FS-01 object name contract, duplicated from the
/// storage model so this model stays standalone (the
/// cross-layer contract test pins both sides): 1..=16
/// bytes, first `[a-z0-9]`, rest `[a-z0-9._-]`.
pub fn object_name_is_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 16
        && (name[0].is_ascii_lowercase() || name[0].is_ascii_digit())
        && name.iter().all(|&byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
}

/// VFS-01 path contract, duplicated from the storage
/// model so this model stays standalone: absolute,
/// 2..=63 bytes, at most 4 components, each a valid
/// object name. The root `/` is a list/stat target
/// only and is checked separately by callers.
pub fn vfs_path_is_valid(path: &[u8]) -> bool {
    if path.len() < 2 || path.len() > 63 || path[0] != b'/' {
        return false;
    }
    let mut depth = 0usize;
    for component in path[1..].split(|&byte| byte == b'/') {
        depth += 1;
        if depth > 4 || !object_name_is_valid(component) {
            return false;
        }
    }
    true
}

/// USR-02 user name contract, duplicated from the
/// storage model: 1..=16 bytes, first `[a-z]`, rest
/// `[a-z0-9_-]`.
pub fn user_name_is_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 16
        && name[0].is_ascii_lowercase()
        && name.iter().all(|&byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// SVC-02 unit name contract, duplicated from the
/// storage model so this model stays standalone:
/// 1..=12 bytes, first `[a-z]`, rest `[a-z0-9_-]`.
pub fn unit_name_is_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 12
        && name[0].is_ascii_lowercase()
        && name.iter().all(|&byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// SVC-02: exact shape of a `service ...` shell
/// line: `service list`, `service
/// status|start|stop|restart|enable|disable
/// <name>`, or `service define <name>
/// <ok|fault|once|hello|waiter> <never|on-failure>
/// <restarts 0..=3> [dep]`. Single spaces only;
/// semantic checks (existence, owner, cycle) are
/// init's and the kernel's, never this parser's.
pub fn service_line_is_valid(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"service ".as_slice()) else {
        return false;
    };
    if rest == b"list" {
        return true;
    }
    let mut tokens = rest.split(|&byte| byte == b' ');
    let verb = tokens.next().unwrap_or(&[]);
    if matches!(
        verb,
        b"status" | b"start" | b"stop" | b"restart" | b"enable" | b"disable"
    ) {
        let name = tokens.next().unwrap_or(&[]);
        return unit_name_is_valid(name) && tokens.next().is_none();
    }
    if verb != b"define" {
        return false;
    }
    let name = tokens.next().unwrap_or(&[]);
    let image = tokens.next().unwrap_or(&[]);
    let policy = tokens.next().unwrap_or(&[]);
    let restarts = tokens.next().unwrap_or(&[]);
    let dep = tokens.next();
    unit_name_is_valid(name)
        && matches!(image, b"ok" | b"fault" | b"once" | b"hello" | b"waiter")
        && matches!(policy, b"never" | b"on-failure")
        && restarts.len() == 1
        && (b'0'..=b'3').contains(&restarts[0])
        && dep.is_none_or(unit_name_is_valid)
        && tokens.next().is_none()
}

/// LOG-01: exact shape of a `log ...` shell line:
/// `log`, `log tail <n 1..=6>`, `log
/// <info|warn|error>`, or `log tail <n>
/// <info|warn|error>`. Single spaces only.
pub fn log_line_is_valid(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"log ".as_slice()) else {
        return false;
    };
    let mut tokens = rest.split(|&byte| byte == b' ');
    let first = tokens.next().unwrap_or(&[]);
    if matches!(first, b"info" | b"warn" | b"error") {
        return tokens.next().is_none();
    }
    if first != b"tail" {
        return false;
    }
    let count = tokens.next().unwrap_or(&[]);
    if count.len() != 1 || !(b'1'..=b'6').contains(&count[0]) {
        return false;
    }
    match tokens.next() {
        None => true,
        Some(level) => matches!(level, b"info" | b"warn" | b"error") && tokens.next().is_none(),
    }
}

/// USR-02: a chmod/chown/as target: the root, an
/// absolute path, or a flat object name (init maps a
/// flat name to its root path).
pub fn fs_target_is_valid(target: &[u8]) -> bool {
    target == b"/" || vfs_path_is_valid(target) || object_name_is_valid(target)
}

/// The (name, home) of a `user create <name> [home]`
/// line: valid user name, optional absolute home
/// path (the kernel provisions the default
/// `/home/<name>` when absent).
pub fn user_create_parts(line: &[u8]) -> Option<(&[u8], Option<&[u8]>)> {
    let rest = line.strip_prefix(b"user create ".as_slice())?;
    match rest.iter().position(|&byte| byte == b' ') {
        None => user_name_is_valid(rest).then_some((rest, None)),
        Some(split) => {
            let (name, home) = (&rest[..split], &rest[split + 1..]);
            (user_name_is_valid(name) && vfs_path_is_valid(home)).then_some((name, Some(home)))
        }
    }
}

/// The user name of a `user disable <name>` line.
pub fn user_name_arg<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let name = line.strip_prefix(prefix)?;
    user_name_is_valid(name).then_some(name)
}

/// The (mode, target) of an `fs chmod <mode>
/// <target>` line: exactly three octal digits.
pub fn fs_chmod_parts(line: &[u8]) -> Option<(u16, &[u8])> {
    let rest = line.strip_prefix(b"fs chmod ".as_slice())?;
    if rest.len() < 5 || rest[3] != b' ' {
        return None;
    }
    let mut mode = 0u16;
    for &digit in &rest[..3] {
        if !(b'0'..=b'7').contains(&digit) {
            return None;
        }
        mode = mode * 8 + u16::from(digit - b'0');
    }
    let target = &rest[4..];
    fs_target_is_valid(target).then_some((mode, target))
}

/// The (user, target) of an `fs chown <user>
/// <target>` line.
pub fn fs_chown_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"fs chown ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (user, target) = (&rest[..split], &rest[split + 1..]);
    (user_name_is_valid(user) && fs_target_is_valid(target)).then_some((user, target))
}

/// USR-05: exact shape of a `group ...` line:
/// `group list`, `group create <name>`, or
/// `group add|remove|primary <user> <group>`.
/// Single spaces only; semantic checks are init's
/// and the kernel's, never this parser's.
pub fn group_line_is_valid(line: &[u8]) -> bool {
    let Some(rest) = line.strip_prefix(b"group ".as_slice()) else {
        return false;
    };
    if rest == b"list" {
        return true;
    }
    let mut tokens = rest.split(|&byte| byte == b' ');
    let verb = tokens.next().unwrap_or(&[]);
    if verb == b"create" {
        let name = tokens.next().unwrap_or(&[]);
        return user_name_is_valid(name) && tokens.next().is_none();
    }
    if !matches!(verb, b"add" | b"remove" | b"primary") {
        return false;
    }
    let user = tokens.next().unwrap_or(&[]);
    let group = tokens.next().unwrap_or(&[]);
    user_name_is_valid(user) && user_name_is_valid(group) && tokens.next().is_none()
}

/// USR-05: the (group, target) of an
/// `fs chgrp <group> <target>` line.
pub fn fs_chgrp_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"fs chgrp ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (group, target) = (&rest[..split], &rest[split + 1..]);
    (user_name_is_valid(group) && fs_target_is_valid(target)).then_some((group, target))
}

/// USR-05: the (mode, path) of a shell
/// `chmod <mode> <path>` line: three octal digits
/// and a shell path token.
pub fn shell_chmod_parts(line: &[u8]) -> Option<(u16, &[u8])> {
    let rest = line.strip_prefix(b"chmod ".as_slice())?;
    if rest.len() < 5 || rest[3] != b' ' {
        return None;
    }
    let mut mode = 0u16;
    for &digit in &rest[..3] {
        if !(b'0'..=b'7').contains(&digit) {
            return None;
        }
        mode = mode * 8 + u16::from(digit - b'0');
    }
    let path = &rest[4..];
    shell_path_is_valid(path).then_some((mode, path))
}

/// USR-05: the (group, path) of a shell
/// `chgrp <group> <path>` line.
pub fn shell_chgrp_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"chgrp ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (group, path) = (&rest[..split], &rest[split + 1..]);
    (user_name_is_valid(group) && shell_path_is_valid(path)).then_some((group, path))
}

/// The (user, target, text) parts of an `as` line.
pub type AsParts<'a> = (&'a [u8], &'a [u8], Option<&'a [u8]>);

/// The (user, target, text) of an `as <user>
/// read|write <target> [text]` line. Read takes no
/// text; write text is optional (absent is the
/// allow/deny check form) and follows the `fs put`
/// text contract.
pub fn as_parts(line: &[u8], write: bool) -> Option<AsParts<'_>> {
    let rest = line.strip_prefix(b"as ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (user, rest) = (&rest[..split], &rest[split + 1..]);
    if !user_name_is_valid(user) {
        return None;
    }
    let rest = rest.strip_prefix(if write {
        b"write ".as_slice()
    } else {
        b"read ".as_slice()
    })?;
    match rest.iter().position(|&byte| byte == b' ') {
        None => fs_target_is_valid(rest).then_some((user, rest, None)),
        Some(split) if write => {
            let (target, text) = (&rest[..split], &rest[split + 1..]);
            (fs_target_is_valid(target)
                && !text.is_empty()
                && text.len() <= 192
                && text.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
                && text.first() != Some(&b' ')
                && text.last() != Some(&b' '))
            .then_some((user, target, Some(text)))
        }
        Some(_) => None,
    }
}

/// SHL-01: a shell path token: absolute, or relative
/// components resolved by init against the session
/// cwd. `.`/`..` are lexical components here (the
/// VFS itself still only ever sees absolute paths);
/// at most 63 bytes and 8 components, no empty
/// component or trailing slash except root itself.
pub fn shell_path_is_valid(path: &[u8]) -> bool {
    if path == b"/" || path == b"." || path == b".." {
        return true;
    }
    if path.is_empty() || path.len() > 63 || path.last() == Some(&b'/') {
        return false;
    }
    let body = if path[0] == b'/' { &path[1..] } else { path };
    if body.is_empty() {
        return false;
    }
    let mut depth = 0usize;
    for component in body.split(|&byte| byte == b'/') {
        depth += 1;
        if depth > 8
            || !(component == b"." || component == b".." || object_name_is_valid(component))
        {
            return false;
        }
    }
    true
}

/// The path of a one-argument shell command.
pub fn shell_path_arg<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let path = line.strip_prefix(prefix)?;
    shell_path_is_valid(path).then_some(path)
}

/// The (from, to) of `mv <from> <to>` in the shell.
pub fn shell_mv_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"mv ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (from, to) = (&rest[..split], &rest[split + 1..]);
    (shell_path_is_valid(from) && shell_path_is_valid(to)).then_some((from, to))
}

/// The (text, path) of `echo <text> > <path>` or
/// `echo <text> ><path>`: bounded printable text,
/// shell path target.
pub fn shell_echo_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"echo ".as_slice())?;
    let at = rest.iter().position(|&byte| byte == b'>')?;
    if at == 0 || rest[at - 1] != b' ' {
        return None;
    }
    let text = &rest[..at - 1];
    let path = if rest.get(at + 1) == Some(&b' ') {
        &rest[at + 2..]
    } else {
        &rest[at + 1..]
    };
    (!text.is_empty()
        && text.len() <= 96
        && text.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
        && text.first() != Some(&b' ')
        && text.last() != Some(&b' ')
        && shell_path_is_valid(path))
    .then_some((text, path))
}

/// A name or absolute path argument (FS-01 flat name
/// or VFS-01 path) for the given command prefix.
pub fn fs_target_arg<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    fs_name_arg(line, prefix).or_else(|| fs_path_arg(line, prefix))
}

/// The path of an `fs mkdir|rmdir|stat <path>` line.
pub fn fs_path_arg<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let path = line.strip_prefix(prefix)?;
    vfs_path_is_valid(path).then_some(path)
}

/// The (from, to) paths of an `fs mv <from> <to>`
/// line: both absolute paths in the same directory
/// (the kernel re-checks; shape only here).
pub fn fs_rename_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"fs mv ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (from, to) = (&rest[..split], &rest[split + 1..]);
    if !vfs_path_is_valid(from) || !vfs_path_is_valid(to) {
        return None;
    }
    fn parent(path: &[u8]) -> &[u8] {
        match path.iter().rposition(|&byte| byte == b'/') {
            Some(0) | None => &b"/"[..],
            Some(at) => &path[..at],
        }
    }
    (parent(from) == parent(to)).then_some((from, to))
}

/// The (name, text) of an `fs put <name> <text>` line:
/// exact shape, valid name, text 1..=192 printable
/// ASCII with no leading/trailing space (inner spaces
/// are data). Takes the already-trimmed line.
pub fn fs_put_parts(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = line.strip_prefix(b"fs put ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (name, text) = (&rest[..split], &rest[split + 1..]);
    if !(object_name_is_valid(name) || vfs_path_is_valid(name))
        || text.is_empty()
        || text.len() > 192
        || !text.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
        || text.first() == Some(&b' ')
        || text.last() == Some(&b' ')
    {
        return None;
    }
    Some((name, text))
}

/// The name of an `fs get <name>` / `fs rm <name>` line
/// for the given prefix, exact shape and valid name.
pub fn fs_name_arg<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let name = line.strip_prefix(prefix)?;
    object_name_is_valid(name).then_some(name)
}

/// STO-19: `fs putbig <name> <len>` shape: valid name,
/// decimal length 1..=3840, no leading zeros.
pub fn fs_putbig_parts(line: &[u8]) -> Option<(&[u8], usize)> {
    let rest = line.strip_prefix(b"fs putbig ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b' ')?;
    let (name, digits) = (&rest[..split], &rest[split + 1..]);
    if !(object_name_is_valid(name) || vfs_path_is_valid(name))
        || digits.is_empty()
        || digits.len() > 4
        || !digits.iter().all(|byte| byte.is_ascii_digit())
        || (digits.len() > 1 && digits[0] == b'0')
    {
        return None;
    }
    let mut len = 0usize;
    for &digit in digits {
        len = len * 10 + usize::from(digit - b'0');
    }
    (1..=3840).contains(&len).then_some((name, len))
}

/// The IPv4 target of a `ping <a.b.c.d>` line, if the line
/// is exactly that shape: four decimal octets, 1-3 digits
/// each, no leading zeros unless the octet is exactly `0`,
/// each at most 255. Takes the already-trimmed line.
pub fn ping_target(line: &[u8]) -> Option<[u8; 4]> {
    ipv4_target(line.strip_prefix(b"ping ".as_slice())?)
}

/// Dotted-quad parse shared by `ping` and `tcp`
/// targets: exact shape, no leading zeros.
fn ipv4_target(rest: &[u8]) -> Option<[u8; 4]> {
    let mut target = [0u8; 4];
    let mut parts = rest.split(|&byte| byte == b'.');
    for octet in target.iter_mut() {
        let part = parts.next()?;
        if part.is_empty()
            || part.len() > 3
            || !part.iter().all(|byte| byte.is_ascii_digit())
            || (part.len() > 1 && part[0] == b'0')
        {
            return None;
        }
        let mut value = 0u32;
        for &byte in part {
            value = value * 10 + u32::from(byte - b'0');
        }
        if value > 255 {
            return None;
        }
        *octet = value as u8;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(target)
}

/// The (IPv4, port) target of a `tcp <a.b.c.d>:<port>`
/// line (NET-02, ADR-129): exact shape, port 1..=65535
/// with no leading zeros. Takes the trimmed line.
pub fn tcp_target(line: &[u8]) -> Option<([u8; 4], u16)> {
    let rest = line.strip_prefix(b"tcp ".as_slice())?;
    let split = rest.iter().position(|&byte| byte == b':')?;
    let (addr, port) = (&rest[..split], &rest[split + 1..]);
    if port.is_empty()
        || port.len() > 5
        || !port.iter().all(|byte| byte.is_ascii_digit())
        || (port.len() > 1 && port[0] == b'0')
    {
        return None;
    }
    let mut value = 0u32;
    for &byte in port {
        value = value * 10 + u32::from(byte - b'0');
    }
    if value == 0 || value > 65535 {
        return None;
    }
    Some((ipv4_target(addr)?, value as u16))
}

/// The hostname of a `dns <name>` line (NET-03,
/// ADR-130): 1..=63 bytes of dot-separated labels,
/// each 1..=63 bytes of `[a-z0-9-]`, never starting
/// or ending with a hyphen or dot. Lowercase only,
/// matching the operator command shape; the netsvc
/// resolver re-validates before building the query.
pub fn dns_name(line: &[u8]) -> Option<&[u8]> {
    let name = line.strip_prefix(b"dns ".as_slice())?;
    if name.is_empty() || name.len() > 63 {
        return None;
    }
    for label in name.split(|&byte| byte == b'.') {
        if label.is_empty()
            || label.len() > 63
            || label.first() == Some(&b'-')
            || label.last() == Some(&b'-')
            || !label
                .iter()
                .all(|&byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return None;
        }
    }
    Some(name)
}

/// SEC-01: the 64 lowercase hex digits of a
/// `fabric key <hex>` provisioning line, exact shape.
pub fn fabric_key_hex(line: &[u8]) -> Option<&[u8]> {
    let hex = line.strip_prefix(b"fabric key ".as_slice())?;
    if hex.len() != 64
        || !hex
            .iter()
            .all(|&byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    Some(hex)
}

/// Parse one completed console line. Leading/trailing ASCII
/// spaces are ignored; the command must match exactly
/// (`spawn` runs the ELF workload, `kill` runs the waiter
/// kill demo, `write note <text>` / `read note` are the
/// NV-07 storage commands, `net status` / `ping <ipv4>` /
/// `kill net` are the NW-03 net commands, `udp` is
/// the NW-04 UDP echo command). Anything else
/// is `Unknown`.
pub fn operator_line(line: &[u8]) -> &[u8] {
    let mut start = 0;
    let mut end = line.len();
    while start < end && line[start] == b' ' {
        start += 1;
    }
    while end > start && line[end - 1] == b' ' {
        end -= 1;
    }
    &line[start..end]
}

const fn svc_command(op: ServiceControlOp, service: u64) -> OperatorCommand {
    OperatorCommand::SvcControl { op, service }
}

/// STO-07: the 8 lowercase hex suffix of an exact
/// `install INSTALL ZYROS <suffix>` consent line.
pub fn install_suffix(line: &[u8]) -> Option<&[u8]> {
    consent_suffix(line, b"install INSTALL ZYROS ")
}

/// STO-17: the 8 lowercase hex suffix of an exact
/// `repair-gpt REPAIR GPT <suffix>` consent line.
pub fn repair_suffix(line: &[u8]) -> Option<&[u8]> {
    consent_suffix(line, b"repair-gpt REPAIR GPT ")
}

fn consent_suffix<'a>(line: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let suffix = line.strip_prefix(prefix)?;
    if suffix.len() != 8
        || !suffix
            .iter()
            .all(|&byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    Some(suffix)
}

pub fn parse_operator_command(line: &[u8]) -> OperatorCommand {
    let trimmed = operator_line(line);
    match trimmed {
        b"" => OperatorCommand::Empty,
        b"help" => OperatorCommand::Help,
        b"health" => OperatorCommand::Health,
        b"status" => OperatorCommand::Status,
        b"spawn" => OperatorCommand::Spawn,
        b"kill" => OperatorCommand::Kill,
        b"reboot" => OperatorCommand::Reboot,
        b"shutdown" => OperatorCommand::Shutdown,
        b"read note" => OperatorCommand::ReadNote,
        b"net status" => OperatorCommand::NetStatus,
        b"kill net" => OperatorCommand::KillNet,
        b"udp" => OperatorCommand::Udp,
        b"fs ls" => OperatorCommand::FsList,
        b"shell" => OperatorCommand::Shell,
        b"pwd" => OperatorCommand::ShellPwd,
        b"cd" => OperatorCommand::ShellCd,
        b"ls" => OperatorCommand::ShellLs,
        b"whoami" => OperatorCommand::ShellWhoami,
        b"history" => OperatorCommand::ShellHistory,
        b"exit" => OperatorCommand::ShellExit,
        b"logout" => OperatorCommand::ShellLogout,
        b"log" => OperatorCommand::ShellLog,
        b"groups" => OperatorCommand::ShellGroups,
        b"user list" => OperatorCommand::UserList,
        b"device" => OperatorCommand::Device,
        b"agent" => OperatorCommand::Agent,
        b"fabric" => OperatorCommand::Fabric,
        b"format" => OperatorCommand::Format,
        b"format confirm" => OperatorCommand::FormatConfirm,
        b"tcp" => OperatorCommand::TcpServer,
        b"dhcp" => OperatorCommand::Dhcp,
        b"svc start fault" => svc_command(ServiceControlOp::Start, 1),
        b"svc stop fault" => svc_command(ServiceControlOp::Stop, 1),
        b"svc restart fault" => svc_command(ServiceControlOp::Restart, 1),
        b"svc start ok" => svc_command(ServiceControlOp::Start, 2),
        b"svc stop ok" => svc_command(ServiceControlOp::Stop, 2),
        b"svc restart ok" => svc_command(ServiceControlOp::Restart, 2),
        b"svc start once" => svc_command(ServiceControlOp::Start, 3),
        b"svc stop once" => svc_command(ServiceControlOp::Stop, 3),
        b"svc restart once" => svc_command(ServiceControlOp::Restart, 3),
        b"svc start net" => svc_command(ServiceControlOp::Start, 4),
        b"svc stop net" => svc_command(ServiceControlOp::Stop, 4),
        b"svc restart net" => svc_command(ServiceControlOp::Restart, 4),
        b"svc start kill" => svc_command(ServiceControlOp::Start, 5),
        b"svc stop kill" => svc_command(ServiceControlOp::Stop, 5),
        b"svc restart kill" => svc_command(ServiceControlOp::Restart, 5),
        _ if ping_target(trimmed).is_some() => OperatorCommand::Ping,
        _ if tcp_target(trimmed).is_some() => OperatorCommand::TcpClient,
        _ if dns_name(trimmed).is_some() => OperatorCommand::Dns,
        _ if fabric_key_hex(trimmed).is_some() => OperatorCommand::FabricKey,
        _ if install_suffix(trimmed).is_some() => OperatorCommand::InstallFormat,
        _ if repair_suffix(trimmed).is_some() => OperatorCommand::RepairGpt,
        _ if note_text(trimmed).is_some() => OperatorCommand::WriteNote,
        _ if fs_putbig_parts(trimmed).is_some() => OperatorCommand::FsPutBig,
        _ if fs_target_arg(trimmed, b"fs getbig ").is_some() => OperatorCommand::FsGetBig,
        _ if fs_path_arg(trimmed, b"fs mkdir ").is_some() => OperatorCommand::FsMkdir,
        _ if fs_path_arg(trimmed, b"fs rmdir ").is_some() => OperatorCommand::FsRmdir,
        _ if fs_path_arg(trimmed, b"fs stat ").is_some() || trimmed == b"fs stat /" => {
            OperatorCommand::FsStat
        }
        _ if fs_rename_parts(trimmed).is_some() => OperatorCommand::FsRename,
        _ if fs_path_arg(trimmed, b"fs ls ").is_some() || trimmed == b"fs ls /" => {
            OperatorCommand::FsList
        }
        _ if user_create_parts(trimmed).is_some() => OperatorCommand::UserCreate,
        _ if user_name_arg(trimmed, b"user disable ").is_some() => OperatorCommand::UserDisable,
        _ if fs_chmod_parts(trimmed).is_some() => OperatorCommand::FsChmod,
        _ if fs_chown_parts(trimmed).is_some() => OperatorCommand::FsChown,
        _ if as_parts(trimmed, false).is_some() => OperatorCommand::AsRead,
        _ if as_parts(trimmed, true).is_some() => OperatorCommand::AsWrite,
        _ if shell_path_arg(trimmed, b"cd ").is_some() => OperatorCommand::ShellCd,
        _ if shell_path_arg(trimmed, b"ls ").is_some() => OperatorCommand::ShellLs,
        _ if shell_path_arg(trimmed, b"cat ").is_some() => OperatorCommand::ShellCat,
        _ if shell_echo_parts(trimmed).is_some() => OperatorCommand::ShellEcho,
        _ if shell_path_arg(trimmed, b"mkdir ").is_some() => OperatorCommand::ShellMkdir,
        _ if shell_path_arg(trimmed, b"rmdir ").is_some() => OperatorCommand::ShellRmdir,
        _ if shell_path_arg(trimmed, b"rm ").is_some() => OperatorCommand::ShellRm,
        _ if shell_mv_parts(trimmed).is_some() => OperatorCommand::ShellMv,
        _ if shell_path_arg(trimmed, b"stat ").is_some() => OperatorCommand::ShellStat,
        _ if user_name_arg(trimmed, b"su ").is_some() => OperatorCommand::ShellSu,
        _ if user_name_arg(trimmed, b"spawn-as ").is_some() => OperatorCommand::SpawnAs,
        _ if user_name_arg(trimmed, b"login ").is_some() => OperatorCommand::ShellLogin,
        _ if user_name_arg(trimmed, b"passwd ").is_some() => OperatorCommand::ShellPasswd,
        _ if service_line_is_valid(trimmed) => OperatorCommand::Service,
        _ if log_line_is_valid(trimmed) => OperatorCommand::ShellLog,
        _ if group_line_is_valid(trimmed) => OperatorCommand::Group,
        _ if fs_chgrp_parts(trimmed).is_some() => OperatorCommand::FsChgrp,
        _ if shell_chmod_parts(trimmed).is_some() => OperatorCommand::ShellChmod,
        _ if shell_chgrp_parts(trimmed).is_some() => OperatorCommand::ShellChgrp,
        _ if fs_put_parts(trimmed).is_some() => OperatorCommand::FsPut,
        _ if fs_target_arg(trimmed, b"fs get ").is_some() => OperatorCommand::FsGet,
        _ if fs_target_arg(trimmed, b"fs rm ").is_some() => OperatorCommand::FsDelete,
        _ => OperatorCommand::Unknown,
    }
}

/// FIX-05 (ADR-113): bounded node-line builder. The
/// 256-byte frame is provably sufficient and truncation
/// is impossible for supervisor-reachable values: full
/// 64-bit boot/uptime/RAM digits plus restart counts
/// bounded by the service table (max 3) and the longest
/// state/cause names stay under 180 bytes for both the
/// health and status lines (host tests pin the extremes).
struct NodeLine {
    out: [u8; NODE_LINE_BYTES],
    len: usize,
}

impl NodeLine {
    fn new() -> Self {
        Self {
            out: [0u8; NODE_LINE_BYTES],
            len: 0,
        }
    }
    fn push(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if self.len < NODE_LINE_BYTES {
                self.out[self.len] = byte;
                self.len += 1;
            }
        }
    }
    fn push_hex16(&mut self, value: u64) {
        for shift in (0..16).rev() {
            let digit = ((value >> (shift * 4)) & 0xf) as u8;
            self.push(&[if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            }]);
        }
    }
    // FIX-04 (ADR-108): `width` is a minimum, never a
    // modulus; the full 64-bit decimal value is emitted.
    fn push_padded(&mut self, value: u64, width: usize) {
        let mut digits = [0u8; 20];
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
        for _ in count..width {
            self.push(b"0");
        }
        for index in (0..count).rev() {
            self.push(&[digits[index]]);
        }
    }
    fn finish(self) -> ([u8; NODE_LINE_BYTES], usize) {
        (self.out, self.len)
    }
}

/// Format the NV-08 node health line; returns the line
/// and its variable length. Fixed minimum-width numeric
/// fields keep the demo shape exact (127 bytes) while
/// long uptime/boot/RAM values print in full (FIX-04)
/// and init accepts and writes the whole line (FIX-05).
/// Service states/restarts are in table order,
/// abbreviated (idle/run/back/stop/fail/stpg). Inventory
/// is the discovered single BSP, Buddy RAM frames and
/// the devices the node actually uses (virtio-blk store,
/// COM1 console, LAPIC timer, `net1`/`net0` NIC class).
pub fn format_health_line(
    node_id: u64,
    boot_count: u64,
    uptime_ticks: u64,
    services: [(ServiceState, u64); SERVICE_TABLE.len()],
    ram_frames: u64,
    net_present: bool,
) -> ([u8; NODE_LINE_BYTES], usize) {
    let mut line = NodeLine::new();
    line.push(b"health: id=");
    line.push_hex16(node_id);
    line.push(b" boot=");
    line.push_padded(boot_count, 4);
    line.push(b" up=");
    line.push_padded(uptime_ticks, 6);
    line.push(b" svc=");
    for (index, (state, restarts)) in services.iter().enumerate() {
        if index > 0 {
            line.push(b",");
        }
        line.push(match state {
            ServiceState::Idle => b"idle".as_slice(),
            ServiceState::Running => b"run".as_slice(),
            ServiceState::Backoff => b"back".as_slice(),
            ServiceState::Stopped => b"stop".as_slice(),
            ServiceState::Failed => b"fail".as_slice(),
            ServiceState::Stopping => b"stpg".as_slice(),
        });
        line.push(b"/");
        line.push_padded(*restarts, 1);
    }
    line.push(b" cpu=1 ram=");
    line.push_padded(ram_frames, 6);
    line.push(if net_present {
        b" dev=blk,com1,lapic,net1\n".as_slice()
    } else {
        b" dev=blk,com1,lapic,net0\n".as_slice()
    });
    line.finish()
}

/// FIX-08 (ADR-113): dynamic supervisor status line,
/// generated from live state at the call: per service
/// `name=state/restarts/last-cause` in table order with
/// short operator names (fault/ok/once/net/kill). This
/// replaces the static template that claimed netsvc was
/// running even after `svc stop net`.
pub fn format_status_line(
    services: [(ServiceState, u64, FailureClass); SERVICE_TABLE.len()],
) -> ([u8; NODE_LINE_BYTES], usize) {
    let mut line = NodeLine::new();
    line.push(b"status:");
    for (index, (state, restarts, last)) in services.iter().enumerate() {
        line.push(b" ");
        line.push(SERVICE_TABLE[index].short_name.as_bytes());
        line.push(b"=");
        line.push(state.as_str().as_bytes());
        line.push(b"/");
        line.push_padded(*restarts, 1);
        line.push(b"/");
        line.push(last.as_str().as_bytes());
    }
    line.push(b"\n");
    line.finish()
}

/// Operator-phase accounting: exact command counts and the
/// single recorded power request. A power request is final:
/// no further command is accepted after `shutdown`/`reboot`
/// is recorded, and a second power request is refused.
pub struct OperatorState {
    commands: u64,
    unknown: u64,
    kills: u64,
    power: Option<u64>,
}

impl Default for OperatorState {
    fn default() -> Self {
        Self::new()
    }
}

impl OperatorState {
    pub const fn new() -> Self {
        Self {
            commands: 0,
            unknown: 0,
            kills: 0,
            power: None,
        }
    }

    pub fn commands(&self) -> u64 {
        self.commands
    }

    pub fn unknown(&self) -> u64 {
        self.unknown
    }

    pub fn kills(&self) -> u64 {
        self.kills
    }

    pub fn power(&self) -> Option<u64> {
        self.power
    }

    /// Record one delivered command line. Returns false when
    /// a power request is already recorded (the line is not
    /// counted; the guest fails closed instead of executing
    /// past shutdown).
    pub fn note_command(&mut self, command: OperatorCommand) -> bool {
        if self.power.is_some() {
            return false;
        }
        self.commands += 1;
        if !command.is_known() {
            self.unknown += 1;
        }
        true
    }

    /// Record one delivered operator kill.
    pub fn note_kill(&mut self) {
        self.kills += 1;
    }

    /// Record the power request (`POWER_SHUTDOWN` or
    /// `POWER_REBOOT`). False when one is already recorded.
    pub fn note_power(&mut self, request: u64) -> bool {
        if self.power.is_some() || !matches!(request, POWER_REBOOT | POWER_SHUTDOWN) {
            return false;
        }
        self.power = Some(request);
        true
    }
}
