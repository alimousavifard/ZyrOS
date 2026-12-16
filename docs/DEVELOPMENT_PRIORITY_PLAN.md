# ZyrOS development priority plan

**Planning baseline:** exact-commit CI Run `49747867833`, source commit
`5c9383b379d9080f34af3821edfc0181079d75a8`, 2026-12-16.
**Purpose:** maximize development throughput without weakening correctness,
security, resource efficiency or architectural separation.

This is an execution plan, not a claim that planned work is implemented. A
stage is complete only after its exact pushed commit passes its stated gates.

## 1. Progress assessment

| Area | Evidence-backed state | Maturity | Main gap |
|---|---|---:|---|
| Boot / x86-64 kernel foundation | Bootable ISO; nine QEMU profiles; release build | Strong foundation | No general execution environment |
| PMM / Buddy / page tables | Typed ownership, accounting, rollback and HHDM audits | Strong foundation | Constrained-RAM matrix and broader workload evidence |
| ACPI / APIC discovery | Bounded ACPI snapshots, candidate registry, PAT and alias audits | Advanced discovery | Hardware access and IRQ delivery remain gated |
| WP05 APIC mapping | 02a read-only plan and 02b offline subtree accepted | In progress | 02b releases tokens; 02c needs retained ownership |
| Interrupts / timer | Architecture and discovery groundwork | Early | No accepted operational timer/IRQ path |
| Threads / scheduler / user mode | Roadmap/contracts | Not implemented | Core execution model |
| Storage / networking | Roadmap/contracts | Not implemented | Drivers, filesystem, stack and recovery |
| Hosted Intelligence / Device Model | Contracts and design | Early | Runtime, policy enforcement and integration |
| Experience layer | Product direction | Not implemented | Shell/desktop/application runtime |

Do not publish a single overall completion percentage: the kernel foundation,
usable-OS capability and AI-native product are different denominators. A
weighted percentage would currently conceal that the scheduler, user mode,
storage, networking and Intelligence runtime are not implemented.

## 2. Priority order

### P0 — WP05 02c-0: retained APIC frame ownership

**Why first:** current `buddy_page_table.rs` clears and releases all offline
APIC table-frame tokens after `build_offline_apic_subtree`. This is correct
for 02b but cannot support a later active mapping. In the accepted run `49791045271`,
the dedicated 16-frame `page_table_validation` zone peaked at five frames.
The 15-frame peak belongs to `boot_manager`, a different allocator scope.
The 02c-0d prefix probes reuse the same slots sequentially. Their expected
cost on this fixture is three extra allocation/release pairs with no change
to the five-frame peak. Verify both figures in the next CI run.

**Implementation:**
1. Preserve the accepted 02b build/clear/release/quiescence test unchanged.
2. Add a separate QEMU-only 02c transaction path with fixed-capacity token
   storage and explicit transaction state.
3. Keep each token alive and its table contents intact after offline build.
4. Define pre-publication abort: clear every private table, release every
   token, and prove the Buddy zone returns to its exact baseline.
5. Define post-publication failure as fail-stop with every possibly reachable
   table frame retained; never return a reachable table to Buddy.
6. Add capacity-exhaustion, duplicate-token, partial-allocation, cleanup
   failure and retained-state accounting tests.
7. Measure peak occupied Buddy slots and preserve a documented safety margin.

**Acceptance:** 02b regression remains green; 02c retained path passes all
preflight abort and retention accounting tests; no active PTE write, INVLPG,
MMIO dereference, CR3/MSR write or interrupt enablement; Stack headroom >=
32 KiB; Production ELF and BSS remain unchanged.

**Proposed commit subjects / comments:**
- `refactor(apic): separate offline reclaim and retained ownership paths`
  — separate the 02b cleanup lifecycle from the 02c retained-token lifecycle.
- `feat(apic): retain offline table frames for publication transaction`
  — add fixed-capacity retained ownership with explicit state transitions.
- `test(apic): verify retained-frame abort and buddy accounting`
  — cover abort, capacity failure, partial allocation and exact reclamation.

### P1 — WP05 02c-1: non-mutating publication preflight

**Implementation:** reacquire CPU/paging/PAT/APIC-base evidence; re-inventory
active tables and physical aliases; rewalk target and both guard paths; verify
retained tokens and exact offline table contents; build fresh local invalidation
plans; emit a preflight-only marker. Do not write PTEs or execute INVLPG.

**Acceptance:** deterministic stale-evidence rejection, path-change rejection,
invalid-token rejection, alias rejection, exact-zero slot checks, no mutation
and no resource leak.

**Proposed commit subjects / comments:**
- `feat(apic): add fixed-capacity publication preflight plan`
  — derive a fresh plan from retained ownership and current machine evidence.
- `test(apic): reject stale path and alias evidence before publication`
  — fault-inject changed CPU state, PTE paths, aliases and guard slots.

### P2 — WP05 02c-2/02c-3: atomic publication and verification

Do not start until P0 and P1 are accepted. Reuse ADR-052's atomic PTE
contract only after verifying its exact API and semantics in the current
source. Require aligned atomic access, exact-zero compare-exchange, bounded
retry, hardware A/D-bit handling, fresh local invalidation plans, and
post-publication translation/permission/guard/alias audits. Keep the path
QEMU-only and single-BSP with IF=0. A post-publication audit failure must
fail-stop and retain possibly reachable table frames.

**Proposed commit subjects / comments:**
- `feat(apic): publish active parent with bounded atomic compare-exchange`
  — expose only the audited zero-to-child publication primitive.
- `feat(apic): verify published UC mappings and guard translations`
  — prove target mappings, UC, RW/Supervisor/NX, non-global and unmapped guards.
- `test(apic): inject publication races and post-map audit failures`
  — validate A/D changes, CAS contention and fail-stop retention.

### P3 — A.2.2.3 rollback, unmap and reclamation

Design partial-publication recovery before permitting normal cleanup. Prove
reverse-order unmap, required local/remote TLB synchronization for the declared
CPU scope, no remaining aliases/references, and only then reclaim frames.
Do not claim SMP safety from a single-BSP test.

**Proposed commit subjects / comments:**
- `feat(apic): add fail-closed active mapping rollback plan`
  — define reverse-order unmap and transaction state transitions.
- `test(apic): prove post-unmap alias absence before frame reclamation`
  — reclaim only after translation, alias and TLB proofs.

### P4 — Gate B: first APIC register access and IRQ/timer bring-up

Only after mapping and rollback gates are accepted: review the first volatile
register access separately; validate xAPIC/x2APIC mode and firmware topology;
keep exception and hardware IRQ paths separate; then implement masked routing,
timer calibration, EOI and controlled interrupt enablement. IPI and AP startup
are later gates.

**Proposed commit subjects / comments:**
- `feat(apic): add reviewed first volatile register access`
  — introduce the first device-register access under an explicit safety gate.
- `feat(irq): route one masked hardware interrupt on the BSP`
  — validate one controlled IRQ and EOI lifecycle before expanding routing.
- `feat(timer): add calibrated BSP timer source`
  — establish deterministic timer measurement and interrupt accounting.

### P5 — parallel hosted product track

Do not block hosted contracts on APIC work, but do not couple hosted crates
into the freestanding Kernel. Prioritize the Device Model contract, policy
model and Intelligence Core vertical slice: model gateway interface, policy
check, planner/task graph, bounded tool registry, audit trail and deterministic
verification. Keep actual model/provider credentials and external services
out of Kernel tests.

**Proposed commit subjects / comments:**
- `feat(device-model): add versioned node and device contracts`
  — define identity, capability, trust, lifecycle and compatibility rules.
- `feat(intelligence): add policy-gated model gateway contract`
  — define provider-neutral request, response, budget and privacy metadata.
- `feat(agent-runtime): add bounded task execution and audit contracts`
  — specify tool capability checks, quotas, cancellation and result verification.

### P6 — native execution path after interrupt/timer foundations

Proceed in dependency order: kernel threads and context switch; scheduler;
user-mode address spaces and privilege transitions; syscall ABI and IPC;
storage/filesystem; network stack and service lifecycle; then minimal usable
execution environment. Each step needs lifecycle, cancellation, isolation,
resource budget and recovery tests.

**Proposed commit subjects / comments:**
- `feat(kernel): add owned kernel-thread lifecycle`
- `feat(scheduler): add deterministic bounded run queues`
- `feat(process): add isolated user address spaces`
- `feat(syscall): add versioned capability-checked syscall ABI`
- `feat(storage): add bounded block and filesystem foundation`
- `feat(network): add bounded network service foundation`

## 3. Cross-cutting quality and efficiency actions

1. **Production/validation parity:** every QEMU-only experiment must be
   feature-gated; compare Production ELF, BSS and symbol map against the exact
   baseline on every commit that touches boot or memory code.
2. **Constrained-RAM matrix:** add QEMU RAM profiles below 256 MiB only after
   identifying required firmware/boot reservations; record pass/fail thresholds
   rather than claiming a minimum from the current 256 MiB run.
3. **Resource evidence:** report ELF file bytes, PT_LOAD memory, NOBITS,
   reserved/usable/allocated/free frames, metadata occupancy, peak and final
   allocator state, Stack high-water and per-profile variance separately.
4. **Warning debt:** track new warnings by crate and feature profile; prevent
   new warnings from entering while reducing existing debt incrementally. Do not
   apply blanket automated fixes to unsafe or ownership-sensitive code.
5. **CI speed:** retain Cargo caching and deterministic QEMU shutdown. Measure
   stage durations; optimize only a proven bottleneck. Do not reduce QEMU
   coverage to make CI faster.
6. **Commit size:** one architectural behavior per commit; docs/ADR, code,
   tests and CI acceptance must be traceable to the same WBS item.
7. **Acceptance records:** update `STATUS.md` only from exact-commit artifacts;
   distinguish design, local candidate, CI-accepted and production-enabled.

## 4. Next three commits — immediate execution

| Order | Commit subject | Required comment / scope | Must not do |
|---|---|---|---|
| 1 | `refactor(apic): separate offline reclaim and retained ownership paths` | Preserve 02b cleanup while creating a separate retained-token lifecycle | No active PTE mutation |
| 2 | `feat(apic): retain offline table frames for publication transaction` | Fixed-capacity token retention and explicit transaction states | No INVLPG/MMIO/CR3 change |
| 3 | `test(apic): verify retained-frame abort and buddy accounting` | Exhaustion, partial allocation, abort cleanup and retained accounting | Do not weaken 02b quiescence assertions |

After these three commits pass exact-commit CI, begin P1. Do not combine P0
and P1 with active PTE publication.

## 5. Definition of done

A milestone is complete only when: code and tests are merged; exact-commit CI
passes; QEMU markers match the declared scope; Production ELF/BSS impact is
reported; resource and Stack gates pass; ownership is accounted on success
and every failure path; ADR and STATUS reflect the exact evidence; and no
capability is claimed beyond what was exercised.
