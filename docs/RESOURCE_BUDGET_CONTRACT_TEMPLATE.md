# ZyrOS Resource Budget Contract Template

- **Status:** Template only; not a runtime configuration or enforcement claim.
- **Policy authority:** [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) and
  proposed [ADR-038](decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md).
- **Contract version:** `<major.minor>`
- **Subsystem/workload:** `<name>`
- **Accountable owner:** `<component/team>`
- **Review date:** `<YYYY-MM-DD>`
- **Implementation status:** `proposed | measured | enforced | retired`

## 1. Scope and platform

| Field | Value |
|---|---|
| Node / deployment | `<native / managed / virtual / hosted / other>` |
| Resource class | `<constrained / general-purpose / performance / specialized>` |
| Architecture / ABI | `<validated target>` |
| Required platform capabilities | `<MMU, IOMMU, DMA, accelerator, firmware, etc.>` |
| Workload profile | `<interactive / batch / real-time / background / safety-critical>` |
| Parent budget | `<parent contract or none>` |
| Child workloads | `<bounded child scopes>` |

Do not treat a resource class as proof of platform support. List only capabilities
that have been validated for the target configuration.

## 2. Resource budget

Complete only the dimensions that materially apply. Use explicit units and state
whether each limit is hard-enforced or a soft target. Do not invent values:
unmeasured fields remain `TBD` and cannot be used as a support guarantee.

| Dimension | Minimum safe working set | Target | Maximum / quota | Emergency reserve | Unit and measurement source | Hard or soft |
|---|---:|---:|---:|---:|---|---|
| RAM / working set | TBD | TBD | TBD | TBD | MiB; `<source/method>` | TBD |
| CPU time / compute | TBD | TBD | TBD | TBD | ms, %, cycles or quota; `<source>` | TBD |
| Storage capacity | TBD | TBD | TBD | TBD | bytes; `<source>` | TBD |
| Storage I/O | TBD | TBD | TBD | TBD | IOPS / MiB/s; `<source>` | TBD |
| Network | TBD | TBD | TBD | TBD | KiB/s, packets/s; `<source>` | TBD |
| Accelerator memory/compute | TBD | TBD | TBD | TBD | MiB / utilization; `<source>` | TBD |
| Energy / thermal | TBD | TBD | TBD | TBD | J, W, °C; `<source>` | TBD |
| Concurrency / queue depth | TBD | TBD | TBD | TBD | tasks / entries; `<source>` | TBD |

## 3. Admission and enforcement

- **Admission prerequisites:** `<minimum safe working set, dependencies, trust and capability checks>`
- **Enforcement mechanism:** `<deterministic local mechanism>`
- **Aggregate parent limit:** `<how child usage is accounted>`
- **Overcommit policy:** `<none / explicitly bounded policy and proof>`
- **Failure result when admission is denied:** `<typed, bounded error>`
- **Authority allowed to change the budget:** `<trusted local policy/administrator>`
- **Untrusted or AI-originated requests:** `<proposal only; local validation required>`

A configured target is not a reservation. Admission must account for Kernel and
device reservations, pinned memory, fragmentation margin and emergency reserves.
Child processes and Agents must not bypass the parent aggregate limit.

## 4. Pressure and recovery policy

Define separate thresholds for each resource dimension. Add hysteresis, minimum
dwell/cooldown and rate limits where adaptation is automatic. Thresholds remain
`TBD` until supported by measurements.

| State | Entry condition | Permitted response | Forbidden response | Exit/recovery condition |
|---|---|---|---|---|
| Normal | TBD | Normal admission and workload | Exceed hard limits | TBD |
| Elevated | TBD | Reclaim eligible caches; back-pressure | Reclaim live/pinned resources | TBD |
| Critical | TBD | Reduce optional concurrency; suspend optional work; deny new best-effort admission | Weaken isolation or consume protected reserves for ordinary work | TBD |
| Exhausted | No safe admission possible | Return bounded failure; preserve critical reserve; recover through explicit lifecycle | Corrupt state, unsafe reuse, silent overcommit | TBD |

List the exact reclaim order and identify resources that are pinned, non-reclaimable
or require quiescence/invalidation before reuse.

## 5. Fairness and priority

- **Parent/child quota accounting:** `<rule>`
- **Per-user / per-service / per-Agent limits:** `<rule>`
- **CPU and I/O fairness:** `<scheduler/weight/quantum>`
- **Priority source and authorization:** `<trusted policy; never self-assigned>`
- **Starvation prevention / aging:** `<rule>`
- **Deadline or safety-critical behavior:** `<rule>`
- **Priority inversion handling:** `<rule>`

Memory admission and quotas must be enforced separately from CPU scheduling
weights. Fairness must not delay interrupt, recovery or safety-critical paths.

## 6. Telemetry and privacy

- **Metrics:** `<names, units, scope>`
- **Collection source and freshness:** `<local/remote, timestamp, validity>`
- **Sampling / reporting frequency:** `<bounded rate>`
- **Instrumentation overhead:** `<measured cost>`
- **Access control:** `<principals permitted>`
- **Retention:** `<duration and deletion policy>`
- **Sensitive data excluded:** `<prompts, secrets, file contents, unrelated user data>`

Stale, missing or contradictory telemetry must use a deterministic safe fallback.

## 7. Security and correctness invariants

List the invariants that this subsystem relies on. At minimum, review:

- ownership, lifetime, reservation and checked-arithmetic rules;
- zero-before-exposure and no reuse while referenced;
- W^X, NX, isolation, TLB and DMA/IOMMU requirements where applicable;
- authentication, authorization, capability and audit boundaries;
- rollback, recovery and emergency-reserve requirements.

No budget or optimization may override these invariants.

## 8. Validation and acceptance

- **Baseline commit / build / toolchain:** `<exact identifiers>`
- **Device and workload configuration:** `<exact configuration>`
- **Normal-path tests:** `<tests>`
- **Pressure and exhaustion tests:** `<tests>`
- **Failure injection / rollback tests:** `<tests>`
- **Fairness / starvation tests:** `<tests>`
- **Security tests:** `<tests>`
- **Before/after resource results:** `<artifact and measurements>`
- **Known limitations:** `<explicit non-claims>`

A contract is not `enforced` until the exact implementation, negative paths,
recovery behavior and security properties pass the relevant exact-commit tests.
