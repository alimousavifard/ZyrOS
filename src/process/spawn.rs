// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-02 spawn/wait/reap table model (ARCH-01 split of `process.rs`; behavior unchanged).
//!
//! Declared from `src/process.rs` with `#[path]` and
//! re-exported at the process root, so the standalone
//! `MODEL=src/process.rs` host steps and every caller
//! path (`crate::process::...`) are unchanged.
use super::*;

/// USR-03 (ADR-157) root uid: init and every legacy/
/// supervised service run as root, so their store
/// access bypasses mode bits exactly as before.
pub const ROOT_UID: u16 = 0;

/// NV-02 spawn/wait/reap process-table model (ADR-087). Pure and
/// allocation-free: slots are reused after reap, pids are monotonic
/// and never reused within a boot, a terminal child stays a zombie
/// (holding its slot and frames) until its parent waits, and wait
/// reaps exactly once. Only init (pid 1) may spawn or wait in v0.2;
/// children attempting either get -EPERM at the guest boundary.
/// Orphan rule: if a parent terminates with unreaped children, the
/// children are reparented to init (pid 1); if init itself
/// terminates with unreaped children that is a terminal failure of
/// the boot script, never a silent reap. Rejected operations leave
/// the table unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnState {
    Live,
    Zombie,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnEntry {
    pub pid: u64,
    pub parent: u64,
    pub image: u64,
    pub state: SpawnState,
    /// Exit code, or WAIT_KILL_BASE + fault vector when killed.
    pub status: u64,
    pub killed: bool,
    /// NV-03 channel grant mask granted at spawn (init holds
    /// INIT_GRANTS). The only channel authority a process has.
    pub grants: u64,
    /// USR-03 (ADR-157): the process uid, fixed at
    /// spawn (inherited from the parent, or chosen by
    /// init/root `spawn_as`) and immutable for the
    /// process lifetime except a root `setuid`
    /// transition, which the guest audits. Store/VFS
    /// syscalls enforce this uid against owner/mode.
    pub uid: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    NoEnt,
    Again,
    NoChild,
    Illegal,
    InvalidGrant,
    ReceiverBusy,
    /// USR-03: `setuid` by a non-root process.
    Perm,
}

/// FIX-03 (ADR-108) transactional spawn claim accounting.
/// The guest claims a child's frames one by one; genuine
/// memory exhaustion at any stage must roll every claimed
/// frame back and refuse the spawn `-ENOMEM`, never halt
/// the node. This model pins that accounting for every
/// failure stage; the guest loop mirrors it exactly
/// (pre-check free frames, claim, roll back on failure,
/// commit the pid only after the claim completes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnClaim {
    pub needed: u64,
    pub claimed: u64,
    pub rolled_back: u64,
}

impl SpawnClaim {
    /// Net frames retained after the transaction.
    pub const fn retained(self) -> u64 {
        self.claimed - self.rolled_back
    }
}

/// Simulate one spawn claim: `free_frames` available,
/// `needed` frames, allocation failing at stage
/// `fail_at` (0-based claim index) when given. `Ok` is a
/// completed claim; `Err` is a fully rolled-back refusal.
pub fn simulate_spawn_claim(
    free_frames: u64,
    needed: u64,
    fail_at: Option<u64>,
) -> Result<SpawnClaim, SpawnClaim> {
    if free_frames < needed {
        // Pre-check refusal: nothing claimed.
        return Err(SpawnClaim {
            needed,
            claimed: 0,
            rolled_back: 0,
        });
    }
    let mut claimed = 0u64;
    while claimed < needed {
        if fail_at == Some(claimed) {
            return Err(SpawnClaim {
                needed,
                claimed,
                rolled_back: claimed,
            });
        }
        claimed += 1;
    }
    Ok(SpawnClaim {
        needed,
        claimed,
        rolled_back: 0,
    })
}

pub struct SpawnTable {
    entries: [Option<SpawnEntry>; MAX_PROCESSES],
    next_pid: u64,
    spawned: u64,
    reaped: u64,
    zombies: u64,
}

impl Default for SpawnTable {
    fn default() -> Self {
        Self::new()
    }
}

impl SpawnTable {
    /// Table holding only init (pid 1, image 0 = embedded init).
    pub const fn new() -> Self {
        let mut entries = [None; MAX_PROCESSES];
        entries[0] = Some(SpawnEntry {
            pid: 1,
            parent: 0,
            image: 0,
            state: SpawnState::Live,
            status: 0,
            killed: false,
            grants: INIT_GRANTS,
            uid: ROOT_UID,
        });
        Self {
            entries,
            next_pid: 2,
            spawned: 0,
            reaped: 0,
            zombies: 0,
        }
    }

    pub fn live_or_zombie(&self) -> usize {
        self.entries.iter().filter(|e| e.is_some()).count()
    }

    pub fn spawned(&self) -> u64 {
        self.spawned
    }

    pub fn reaped(&self) -> u64 {
        self.reaped
    }

    pub fn zombies(&self) -> u64 {
        self.zombies
    }

    pub fn entry(&self, pid: u64) -> Option<SpawnEntry> {
        self.entries
            .iter()
            .filter_map(|e| *e)
            .find(|e| e.pid == pid)
    }

    pub fn grants_of(&self, pid: u64) -> u64 {
        self.entry(pid).map_or(0, |entry| entry.grants)
    }

    /// IPC-01 delegation: add one grant bit to a
    /// live process (send copy), or remove it (recv
    /// transfer). Policy is checked in the IPC table
    /// before either is applied.
    #[allow(dead_code)]
    pub fn grant_to(&mut self, pid: u64, grant: u64) -> bool {
        match self
            .entries
            .iter_mut()
            .filter_map(|e| e.as_mut())
            .find(|e| e.pid == pid && e.state == SpawnState::Live)
        {
            Some(entry) => {
                entry.grants |= grant;
                true
            }
            None => false,
        }
    }
    #[allow(dead_code)]
    pub fn revoke_from(&mut self, pid: u64, grant: u64) -> bool {
        match self
            .entries
            .iter_mut()
            .filter_map(|e| e.as_mut())
            .find(|e| e.pid == pid && e.state == SpawnState::Live)
        {
            Some(entry) => {
                entry.grants &= !grant;
                true
            }
            None => false,
        }
    }

    /// USR-03: the uid of a live/zombie process, or
    /// `None` when no such process exists. Callers
    /// that must fail closed treat `None` as denied,
    /// never as root.
    pub fn uid_of(&self, pid: u64) -> Option<u16> {
        self.entry(pid).map(|entry| entry.uid)
    }

    /// USR-03: root-only uid transition for `pid`.
    /// Returns `(old, new)` for the guest audit record.
    /// A non-root process is refused `Perm` with its
    /// uid unchanged (even to itself: the only
    /// transition is root dropping to another uid, and
    /// there is no way back). Whether the target uid
    /// names an enabled user is the store layer's
    /// check, done by the guest before this call.
    pub fn setuid(&mut self, pid: u64, uid: u16) -> Result<(u16, u16), SpawnError> {
        let slot = self.slot_of(pid).ok_or(SpawnError::NoChild)?;
        let entry = self.entries[slot].as_mut().ok_or(SpawnError::NoChild)?;
        if entry.state != SpawnState::Live {
            return Err(SpawnError::Illegal);
        }
        if entry.uid != ROOT_UID {
            return Err(SpawnError::Perm);
        }
        let old = entry.uid;
        entry.uid = uid;
        Ok((old, uid))
    }

    pub fn slot_of(&self, pid: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| matches!(e, Some(entry) if entry.pid == pid))
    }

    /// Validate a spawn without mutating: image known, cap not
    /// reached. The guest constructs frames only after this passes,
    /// then calls `commit_spawn` with the same arguments.
    pub fn check_spawn(&self, image: u64, grants: u64) -> Result<(), SpawnError> {
        if !matches!(
            image,
            IMAGE_EXIT7
                | IMAGE_FAULT
                | IMAGE_CONSOLE
                | IMAGE_PING
                | IMAGE_PONG
                | IMAGE_ELF
                | IMAGE_ELF_MALFORMED
                | IMAGE_SVC_OK
                | IMAGE_WAITER
                | IMAGE_NET
                | IMAGE_HELLO
                | IMAGE_ELF_QUOTA
                | IMAGE_UIDPROBE
        ) {
            return Err(SpawnError::NoEnt);
        }
        if grants & !0x1ff != 0 {
            return Err(SpawnError::InvalidGrant);
        }
        // A recv grant may not name a channel whose receiver is
        // a live process (init included): one receiver per
        // directed channel. The net grant is likewise single-
        // holder: one live frame-pipe owner. A terminated
        // holder's slot may be reclaimed by a later spawn.
        for entry in self.entries.iter().filter_map(|e| *e) {
            if entry.state == SpawnState::Live && grants & entry.grants & (0xf0 | GRANT_NET) != 0 {
                return Err(SpawnError::ReceiverBusy);
            }
        }
        if self.live_or_zombie() >= MAX_PROCESSES {
            return Err(SpawnError::Again);
        }
        Ok(())
    }

    /// Insert a constructed child; returns (pid, slot). Slot is the
    /// lowest free slot, so a reaped child's slot is reused by the
    /// next spawn while pids keep increasing. USR-03:
    /// the child inherits the parent's uid (root when
    /// the parent is init or a legacy service, so the
    /// existing spawn surface is unchanged).
    pub fn commit_spawn(
        &mut self,
        parent: u64,
        image: u64,
        grants: u64,
    ) -> Result<(u64, usize), SpawnError> {
        let uid = self.uid_of(parent).unwrap_or(ROOT_UID);
        self.commit_spawn_as(parent, image, grants, uid)
    }

    /// USR-03: insert a constructed child under an
    /// explicit uid (init/root `spawn_as` only; the
    /// guest enforces the caller and that the uid
    /// names an enabled user before any frame claim).
    pub fn commit_spawn_as(
        &mut self,
        parent: u64,
        image: u64,
        grants: u64,
        uid: u16,
    ) -> Result<(u64, usize), SpawnError> {
        self.check_spawn(image, grants)?;
        let slot = self
            .entries
            .iter()
            .position(|e| e.is_none())
            .ok_or(SpawnError::Again)?;
        let pid = self.next_pid;
        self.next_pid += 1;
        self.entries[slot] = Some(SpawnEntry {
            pid,
            parent,
            image,
            state: SpawnState::Live,
            status: 0,
            killed: false,
            grants,
            uid,
        });
        self.spawned += 1;
        Ok((pid, slot))
    }

    /// Terminal transition: Live -> Zombie with exact status.
    /// Returns the parent pid (for waiter wakeup).
    pub fn terminate(&mut self, pid: u64, status: u64, killed: bool) -> Result<u64, SpawnError> {
        let slot = self.slot_of(pid).ok_or(SpawnError::NoChild)?;
        let entry = self.entries[slot].as_mut().ok_or(SpawnError::NoChild)?;
        if entry.state != SpawnState::Live {
            return Err(SpawnError::Illegal);
        }
        entry.state = SpawnState::Zombie;
        entry.status = status;
        entry.killed = killed;
        self.zombies += 1;
        Ok(entry.parent)
    }

    /// Wait classification for `parent` waiting on `pid`:
    /// Ok(Some(status)) zombie ready to reap, Ok(None) live child
    /// (caller blocks), Err(NoChild) not an unreaped child.
    pub fn wait_status(&self, parent: u64, pid: u64) -> Result<Option<u64>, SpawnError> {
        match self.entry(pid) {
            Some(entry) if entry.parent == parent && pid != parent => match entry.state {
                SpawnState::Zombie => Ok(Some(entry.status)),
                SpawnState::Live => Ok(None),
            },
            _ => Err(SpawnError::NoChild),
        }
    }

    /// Reap a zombie exactly once, freeing its slot. Returns
    /// (status, slot, killed).
    pub fn reap(&mut self, parent: u64, pid: u64) -> Result<(u64, usize, bool), SpawnError> {
        let slot = self.slot_of(pid).ok_or(SpawnError::NoChild)?;
        let entry = self.entries[slot].ok_or(SpawnError::NoChild)?;
        if entry.parent != parent || entry.state != SpawnState::Zombie {
            return Err(SpawnError::NoChild);
        }
        self.entries[slot] = None;
        self.reaped += 1;
        self.zombies -= 1;
        Ok((entry.status, slot, entry.killed))
    }

    /// Unreaped children of `parent` (live or zombie).
    pub fn unreaped_children(&self, parent: u64) -> u64 {
        self.entries
            .iter()
            .filter_map(|e| *e)
            .filter(|e| e.parent == parent)
            .count() as u64
    }

    /// Orphan rule: reparent every child of `parent` to init.
    /// Returns how many were reparented. Init's own children keep
    /// parent 1; the guest treats init terminating with unreaped
    /// children as terminal failure instead of calling this.
    pub fn reparent_to_init(&mut self, parent: u64) -> u64 {
        let mut count = 0;
        for slot in self.entries.iter_mut().flatten() {
            if slot.parent == parent && parent != 1 {
                slot.parent = 1;
                count += 1;
            }
        }
        count
    }
}
