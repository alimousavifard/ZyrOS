// SPDX-License-Identifier: MIT OR Apache-2.0
//! STB-02 (ADR-109): error classification model.
//!
//! Every retained `[RT-FAIL]` halt names a class string
//! (for example `store-write-failed`). This module maps
//! that string to the domain that owns the failure and
//! the recovery action that domain is allowed to take,
//! so a failure record says not only what broke but how
//! far the blast radius is meant to extend:
//!
//! | domain            | recovery action    |
//! |-------------------|--------------------|
//! | `Process`         | terminate process  |
//! | `Service`         | restart service    |
//! | `Resource`        | reject request     |
//! | `Device`          | degrade device     |
//! | `Storage`         | read-only recovery |
//! | `KernelInvariant` | controlled halt    |
//!
//! Classification is by class-string prefix, with
//! `KernelInvariant` as the default: an unrecognised
//! class is treated as a broken kernel invariant and
//! halts, never as something recoverable. Naming a
//! domain does not by itself make an existing halt site
//! recoverable -- most `fail()` sites still halt because
//! the state they observed cannot be trusted (see the
//! audit table in ADR-109). The domain records whose
//! recovery policy would apply once a site is proven
//! safe to contain; contained sites emit
//! `[RT-CONTAINED]` with the same domain/action pair
//! instead of `[RT-FAIL]`.
//!
//! Declared from `unified.rs` with `#[path]` and
//! re-exported there (the PERF-10 trackers pattern), so
//! the standalone `MODEL=src/unified.rs` host tests and
//! the timer-lifecycle inclusion cover this module with
//! no `ci.yml` change.

/// The domain that owns a failure: the smallest unit
/// whose recovery policy bounds the blast radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorDomain {
    /// One user process; terminate it, reap, continue.
    Process,
    /// One supervised service; restart it under its
    /// supervisor policy, the node stays up.
    Service,
    /// A bounded resource (queue, quota, frames) is
    /// exhausted; reject/drop the one request.
    Resource,
    /// One device misbehaves or is absent; degrade that
    /// device, keep the rest of the node running.
    Device,
    /// Persistent storage is corrupt, unsupported or
    /// unwritable; serve read-only/recovery, never
    /// overwrite what could not be verified.
    Storage,
    /// A kernel invariant is broken (state machine,
    /// accounting, page-table audit, lock discipline).
    /// Nothing downstream can be trusted: halt retained.
    KernelInvariant,
}

/// The recovery action a domain is allowed to take.
/// Exactly one action per domain, so a record's
/// `domain=` field determines the intended containment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    TerminateProcess,
    RestartService,
    RejectRequest,
    DegradeDevice,
    ReadonlyRecovery,
    ControlledHalt,
}

impl ErrorDomain {
    /// Stable record spelling (`domain=<name>`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::Service => "service",
            Self::Resource => "resource",
            Self::Device => "device",
            Self::Storage => "storage",
            Self::KernelInvariant => "kernel-invariant",
        }
    }

    /// The one recovery action this domain may take.
    pub const fn recovery_action(self) -> RecoveryAction {
        match self {
            Self::Process => RecoveryAction::TerminateProcess,
            Self::Service => RecoveryAction::RestartService,
            Self::Resource => RecoveryAction::RejectRequest,
            Self::Device => RecoveryAction::DegradeDevice,
            Self::Storage => RecoveryAction::ReadonlyRecovery,
            Self::KernelInvariant => RecoveryAction::ControlledHalt,
        }
    }

    /// Whether containment may continue the node at all.
    /// Only `KernelInvariant` must halt; every other
    /// domain still needs a per-site proof before its
    /// halt is converted (ADR-109 audit).
    pub const fn may_continue(self) -> bool {
        !matches!(self, Self::KernelInvariant)
    }
}

impl RecoveryAction {
    /// Stable record spelling (`action=<name>`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TerminateProcess => "terminate-process",
            Self::RestartService => "restart-service",
            Self::RejectRequest => "reject-request",
            Self::DegradeDevice => "degrade-device",
            Self::ReadonlyRecovery => "readonly-recovery",
            Self::ControlledHalt => "controlled-halt",
        }
    }
}

/// Prefix rules, longest/most-specific first. A class
/// matches a rule when it equals the prefix or starts
/// with it; rules ending in `-` therefore only match
/// the compound forms. Anything unmatched is a kernel
/// invariant: classification fails closed.
const PREFIX_RULES: &[(&str, ErrorDomain)] = &[
    // Storage owns its whole namespace, including the
    // I/O deadline classes (`store-write-timeout`, ...).
    ("store-", ErrorDomain::Storage),
    ("storage-", ErrorDomain::Storage),
    // STO-07 journal format invariant sites.
    ("install-format-", ErrorDomain::Storage),
    // STO-17 GPT repair invariant sites.
    ("gpt-repair-", ErrorDomain::Storage),
    // Devices: the NIC, the interrupt controller and
    // generic device/virtio bring-up. `net-dma-claim`
    // stays Device (the device cannot be degraded
    // without its DMA window), not Resource.
    ("net-", ErrorDomain::Device),
    ("apic-", ErrorDomain::Device),
    ("device-", ErrorDomain::Device),
    ("virtio-", ErrorDomain::Device),
    // STO-15/16 AHCI/NVMe store mount/boot-append sites.
    ("ahci-", ErrorDomain::Device),
    ("nvme-", ErrorDomain::Device),
    // Supervised services and their lifecycle control.
    ("svc-", ErrorDomain::Service),
    ("service-", ErrorDomain::Service),
    // One process: spawn/child bookkeeping and the
    // operator kill path. (`spawn-service` is Process:
    // the spawn request failed, no service ever ran.)
    ("child-", ErrorDomain::Process),
    ("spawn-", ErrorDomain::Process),
    ("process-", ErrorDomain::Process),
    ("kill", ErrorDomain::Process),
    // Bounded resources: capacity/quota exhaustion and
    // the console/operator request queues, whose full
    // or receiver-less state rejects one request.
    ("capacity", ErrorDomain::Resource),
    ("retained-capacity", ErrorDomain::Resource),
    ("exhaustion", ErrorDomain::Resource),
    ("quota-", ErrorDomain::Resource),
    ("console-", ErrorDomain::Resource),
    ("opcmd", ErrorDomain::Resource),
    ("arena-claim", ErrorDomain::Resource),
    ("frame-claim", ErrorDomain::Resource),
    ("stack-claim", ErrorDomain::Resource),
    ("table-claim", ErrorDomain::Resource),
    ("tcb-alloc", ErrorDomain::Resource),
    ("heap-alloc", ErrorDomain::Resource),
    ("alloc", ErrorDomain::Resource),
];

/// Classify one `fail()` class string into its domain.
/// Unknown classes are `KernelInvariant` (controlled
/// halt): a new failure class must be added to
/// `PREFIX_RULES` deliberately before it can ever be
/// treated as recoverable.
pub fn classify_fail_class(class: &str) -> ErrorDomain {
    for (prefix, domain) in PREFIX_RULES {
        if class.starts_with(prefix) {
            return *domain;
        }
    }
    ErrorDomain::KernelInvariant
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_domain_has_exactly_one_recovery_action() {
        let table = [
            (ErrorDomain::Process, "process", "terminate-process"),
            (ErrorDomain::Service, "service", "restart-service"),
            (ErrorDomain::Resource, "resource", "reject-request"),
            (ErrorDomain::Device, "device", "degrade-device"),
            (ErrorDomain::Storage, "storage", "readonly-recovery"),
            (
                ErrorDomain::KernelInvariant,
                "kernel-invariant",
                "controlled-halt",
            ),
        ];
        for (domain, name, action) in table {
            assert_eq!(domain.as_str(), name);
            assert_eq!(domain.recovery_action().as_str(), action);
            assert_eq!(
                domain.may_continue(),
                domain != ErrorDomain::KernelInvariant
            );
        }
    }

    #[test]
    fn representative_existing_classes_classify_by_domain() {
        // One or more real class strings per domain,
        // copied from existing fail() sites (ADR-109
        // audit). The Python audit test mirrors this
        // table over every literal site in src/.
        let cases = [
            ("child-state", ErrorDomain::Process),
            ("spawn-service", ErrorDomain::Process),
            ("kill", ErrorDomain::Process),
            ("svc-heartbeat", ErrorDomain::Service),
            ("svc-stalled", ErrorDomain::Service),
            ("capacity", ErrorDomain::Resource),
            ("exhaustion", ErrorDomain::Resource),
            ("console-echo", ErrorDomain::Resource),
            ("console-line", ErrorDomain::Resource),
            ("opcmd", ErrorDomain::Resource),
            ("arena-claim", ErrorDomain::Resource),
            ("net-deliver", ErrorDomain::Device),
            ("net-dma-claim", ErrorDomain::Device),
            ("apic-alias", ErrorDomain::Device),
            ("apic-firmware-timer", ErrorDomain::Device),
            ("store-write-failed", ErrorDomain::Storage),
            ("store-flush-uncertain", ErrorDomain::Storage),
            ("store-write-timeout", ErrorDomain::Storage),
            ("state", ErrorDomain::KernelInvariant),
            ("accounting", ErrorDomain::KernelInvariant),
            ("audit", ErrorDomain::KernelInvariant),
            ("canary", ErrorDomain::KernelInvariant),
            ("lock", ErrorDomain::KernelInvariant),
            ("queue", ErrorDomain::KernelInvariant),
            ("tick-cap", ErrorDomain::KernelInvariant),
            ("ipc-deliver", ErrorDomain::KernelInvariant),
            ("io-wake", ErrorDomain::KernelInvariant),
            ("progress-watchdog", ErrorDomain::KernelInvariant),
            ("runtime-invariant", ErrorDomain::KernelInvariant),
        ];
        for (class, domain) in cases {
            assert_eq!(classify_fail_class(class), domain, "{class}");
        }
    }

    #[test]
    fn unknown_classes_fail_closed_as_kernel_invariant() {
        for class in ["", "bogus", "store", "svc", "net", "x-store-write"] {
            assert_eq!(
                classify_fail_class(class),
                ErrorDomain::KernelInvariant,
                "{class:?}"
            );
            assert_eq!(
                classify_fail_class(class).recovery_action(),
                RecoveryAction::ControlledHalt
            );
        }
    }

    #[test]
    fn contained_classes_are_reject_request() {
        // The STB-02/REC-01 contained reject sites
        // (console echo/line drop, operator-command
        // refuse, second net waiter, second deferred
        // kill) must stay in the one domain whose
        // action is reject-request -- except kill,
        // whose process domain action is terminate;
        // the contained action taken is still the
        // narrower reject-request.
        for class in ["console-echo", "console-line", "opcmd"] {
            let domain = classify_fail_class(class);
            assert_eq!(domain, ErrorDomain::Resource);
            assert_eq!(domain.recovery_action(), RecoveryAction::RejectRequest);
            assert!(domain.may_continue());
        }
        // REC-01 contained recovery classes keep their
        // domain actions: stall/auto-restart is service
        // restart, storage I/O failure is read-only
        // recovery, and both may continue the node.
        for (class, domain, action) in [
            (
                "svc-stalled",
                ErrorDomain::Service,
                RecoveryAction::RestartService,
            ),
            (
                "svc-auto-restart",
                ErrorDomain::Service,
                RecoveryAction::RestartService,
            ),
            (
                "store-write-failed",
                ErrorDomain::Storage,
                RecoveryAction::ReadonlyRecovery,
            ),
            (
                "store-flush-timeout",
                ErrorDomain::Storage,
                RecoveryAction::ReadonlyRecovery,
            ),
            (
                "store-submit",
                ErrorDomain::Storage,
                RecoveryAction::ReadonlyRecovery,
            ),
        ] {
            assert_eq!(classify_fail_class(class), domain, "{class}");
            assert_eq!(domain.recovery_action(), action, "{class}");
            assert!(domain.may_continue(), "{class}");
        }
        assert_eq!(classify_fail_class("kill"), ErrorDomain::Process);
        // net-recv-park is device-domain (net- prefix);
        // the contained action taken is reject-request.
        assert_eq!(classify_fail_class("net-recv-park"), ErrorDomain::Device);
    }
}
