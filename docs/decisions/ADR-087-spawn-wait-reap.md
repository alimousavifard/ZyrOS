# ADR-087 — Spawn, wait and reap in normal boot (NV-02)

Status: accepted. PR #25; CI Runs #435/#436/#437 failed
only on the `lapic-expiry` host flake; Run #438 passed
(5m3s, all 34 profiles), Governance check green;
squash-merged to `main` as `b5310da`. WBS `ZYR.02.03` and `ZYR.03.03`. Version stays
0.0.80. Default ELF (local release build): 559,888 B, sha256
`8ae691005cbab270d631afdbd44da291801038653e19aed665330a8be4716a06`.

## Context

NV-01b acceptance is bundled with this package: PR #22
conflicted with the documentation standardization on `main`
and was closed; PR #23 carried the same change rebased.
Exact-commit CI Run #415 passed on PR #22's head; on PR #23,
Run #427 failed the metadata gate (historical strings pinned
in README, since moved to canonical sources) and Run #428
failed the tree-wide trailing-whitespace check (depth-1
checkout); Run #429 (`51761846321`, 11m11s, all 34 profiles)
passed; squash-merged to `main` as `5677a34`. The unified
dispatcher is the accepted production scheduling path:
4 kernel workers + init (pid 1) concurrent in one FIFO queue.

Repository Governance acceptance is also bundled: issue/PR
templates and the 31-label manifest (`.github/labels.yml`)
merged via PR #24 (Run #431 passed, squash-merged `dbe2ba5`);
the 31 labels were created and the GitHub default labels
deleted; `.github/workflows/governance.yml` (`316bcd2`) and
`.github/workflows/release.yml` (`af5572e`) were committed;
repository metadata/topics were set; and `main` branch
protection is live (pull request required, required check
`Build kernel and boot-test in QEMU`, branches up to date,
conversation resolution, linear history, no force-push or
delete, required approvals 0). Every pull request must carry
exactly one `type:` label, exactly one `area:` label, at
least one `status:` label, a Conventional-Commit title, and
an issue/WBS/ADR reference or an explicit no-issue statement.

Node v0 next needs a process lifecycle: init spawns child
processes, waits for their exit status, and reaps them, with
frame reclaim proven by exact Buddy accounting. No ELF
loader yet (NV-04), no IPC or console (NV-03), no
supervision policy (NV-05).

## Decision

Syscall ABI v0.2 appends two numbers; existing numbers and
error discipline are unchanged (`-ENOSYS` unknown, `-EFAULT`
bad user pointer):

1. **`spawn(image_id)` = 5, `wait(pid)` = 6.** Only init
   (pid 1) may call them; any other caller gets `-EPERM`
   (1). Unknown image id gets `-ENOENT` (2), checked before
   the cap. At most 8 processes (live plus zombie, including
   init) may exist; spawn beyond the cap gets `-EAGAIN`
   (11). `wait` on a pid that is not a child of the caller
   gets `-ECHILD` (10). Errors are negative errno in `rax`,
   as before.
2. **Embedded image table.** Image 1 exits with code 7 after
   verifying its own pid; image 2 deliberately reads a
   supervisor kernel page and is killed by the resulting
   page fault (vector 14, error 5). No ELF parsing; the
   loader is NV-04.
3. **Zombie until reaped.** A child exit or fault-kill turns
   the process into a zombie holding its 10 Buddy frames
   (cloned root, user leaves, guard, stack) until the parent
   reaps it with `wait`. Wait status is the exit code, or
   `256 + fault vector` for a killed child (270 for the
   fault image). `wait` blocks the parent in the unified
   dispatcher (a distinct wait-blocked state the tick wake
   never wakes) until the named child is a zombie, then
   reaps it: frames freed exactly, entity slot released for
   reuse, pid never reused (monotonic).
4. **Orphans.** Children of a terminating non-init parent
   reparent to init. Init exiting with unreaped children is
   `terminal=fail`, never a silent reap. The host model
   proves reparenting; the guest script does not exercise it
   because only init may spawn in v0.2.
5. **Dispatcher service.** Spawn and reap execute in the
   dispatcher between dispatches (interrupt-flag clear,
   where the Buddy manager lives), never inside the syscall
   handler. Each spawn claims exactly 10 Buddy frames and
   each reap frees exactly 10; the checker pairs every
   `[RT-SPAWN]` with its `[RT-REAP]` and requires the Buddy
   free count to return to baseline after each of the eight
   sequential cycles and after the final reap.
6. **Init script.** After the GATE-02b probes, init probes
   `spawn(99)` (`-ENOENT`) and `wait(999)` (`-ECHILD`), runs
   eight sequential spawn/exit-7/wait cycles, spawns the
   fault image and reaps status 270, then spawns seven
   concurrent exit-7 children (filling the cap of 8),
   probes one more spawn (`-EAGAIN`), and reaps all seven.
   Totals are exact: spawn_ok 16, wait_ok 16, reaps 16,
   child_exits 15, child_kills 1, exits 21, init syscalls
   42, total syscalls 73. `resumes + wait_blocks = 55` is
   exact; the split depends on scheduling and is not pinned.
7. **Records.** `[RT-SPAWN]`, `[RT-CHILD-EXIT]`,
   `[RT-CHILD-KILL]` and `[RT-REAP]` join the `[RT-` family;
   `[RT-RESULT]` gains the 3x3 root-class transition matrix
   (kernel/init/child), `cr3_user_user_loads`, and the
   spawn/wait/reap totals. CR3 loads recompute from the
   matrix plus same-class user loads. Profile count stays
   34; no `ci.yml` change (the process, unified and runtime
   host models already have `MODEL=` steps).

## Consequences

A child fault kills only the child; init and the workers
continue, and the kill is reported through the wait status.
Frame reclaim and reuse are proven by exact accounting
across repeated cycles, including slot and frame reuse by
later spawns. Still missing for Node v0: IPC and console
input (NV-03), ELF loader (NV-04), supervision (NV-05),
operator commands and clean shutdown (NV-06), minimal
persistent storage (NV-07), and the demo gate (NV-08).
ZyrOS remains experimental and is not a usable server OS.
