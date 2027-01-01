# Service units (SVC-02, ADR-159)

Persisted service-manager units, defined and
supervised from the shell session in init. Units
survive reboot in record v8 (unit table after the
v7 password table; older records decode with zero
units, older kernels class v8 unsupported).

## Commands (shell, operator code 79)

```
service define <name> <image> <never|on-failure> <restarts> [dep]
service list
service status|start|stop|restart|enable|disable <name>
```

- Names: 1..=12 bytes, `[a-z]` then `[a-z0-9_-]`.
  At most 4 units; a fifth define is
  `service: full`. There is no delete/redefine.
- Images are a fixed spawnable set with fixed
  grants in init, never user-controlled:
  `once` (exit 7), `fault` (killed, status 270),
  `hello` (console write, exit 43) are
  short-lived; `ok` (heartbeat) and `waiter`
  (ack, then blocks) are long-running.
- `define` makes the session user the owner. The
  kernel re-validates: owner exists and is
  enabled, image in the set, dependency exists,
  no self-dependency or cycle, unique name.
- Permission: a root session may act on any unit;
  any other session only on its own units
  (including the dependency chain it starts).
  `list` is visible to all. Denial is
  `service: denied` and spawns/writes nothing.

## Lifecycle

- `start` starts the dependency first (order is
  printed); a failed dependency aborts with
  `dep-failed`. Starting a running unit replies
  `already-running`, never a double spawn.
- Short-lived units are supervised inline by
  init: wait, persist the exit, and on a failure
  exit (nonzero or killed) with `on-failure`,
  restart with backoff `min(2<<n, 16)` ticks at
  most `<restarts>` (0..=3) times. The shell
  blocks for that bounded span. Final reply:
  `service: <name> failed|exited status=<n>
  restarts=<used>`.
- Long-running units record their pid in init's
  runtime table and reply `running pid=<pid>`.
  `stop` is kill + wait + persisted exit
  (`stopped status=265`); a unit that died on its
  own classes by its real status. `restart` is
  stop then start. `stop` on a non-running unit
  is `not-running`.
- `enable`/`disable` set the persisted autostart
  flag. At operator-loop entry on production
  boots, autostart units start in dependency
  order, printing `service: autostart <name>`.
  The demo boot never queries units, so its exact
  accounting is untouched.
- `status`/`list` show owner, image, policy,
  restarts, autostart, dependency, state
  (`never|running|stopped|failed|exited`, from
  init's runtime table over the persisted last
  exit) and `last_exit` (`-` when never ran).
  Units run under their owner uid (`spawn_as`).

## Kernel surface

ABI v0.28 `STORE_UNITS` (13), init-only, subops
define/list/set-autostart/record-exit; see
`docs/ABI_SDK.md` and ADR-159. Every mutation is
one whole-record v8 append flushed before
returning; a torn mutation keeps the last-good
table.

## Limits

Init-inline supervision (the shell blocks during
bounded retries), no cgroups, no delete/redefine,
no dependent reference counting on stop, and a
long-running unit that dies on its own shows
running until stopped/reaped. A nonzero exit is
a failure exit, so `once`/`hello` class failed
and restart under `on-failure`.

Guest proof: `scripts/test_service_units_guest.py`
(not CI-wired yet; STATUS candidate).
