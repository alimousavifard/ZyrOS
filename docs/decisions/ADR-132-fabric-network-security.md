# ADR-132: Fabric and network security hardening (SEC-01)

Status: accepted on main `5b51be8` (SEC-01 merged after exact-commit CI)

## Context

An external security review of 0.4.1 reproduced
three Fabric defects that survive even with a
secret key, plus predictable network identifiers:

1. Reflection: a node with no peer accepted its
   own frame and registered itself as its peer;
   the real peer was then rejected.
2. Replay after receiver restart: `last_rx_nonce`
   was memory-only, so a captured frame was
   accepted again after restart, contradicting
   ADR-121's replay claim.
3. Rebooted-sender lockout: the tx nonce seeded
   from the boot tick, so after reboot it was
   smaller and the peer classed it `Replay`.
4. The fabric key was a build-time test key in
   source (ADR-122 accepted limit), usable by
   anyone on the network during a window.
5. TCP ISN, DNS query id and DNS source port were
   tick-derived/fixed, easing spoofing/injection.

INT-01 (ADR-131, accepted `0d513e3`) completed
the Intelligence Core foundation; SEC-01 is the
quality step the review ordered before any real
Fabric use.

## Decision

- Fabric wire v2 (`ZYF2`, version 2; v1 frames
  rejected, no downgrade). The signed header now
  names sender AND recipient (0 = broadcast,
  Hello only), a random per-incarnation session
  id and a per-session monotonic sequence.
  `sender == own_id` is rejected (`self-frame`)
  before any state change; a frame addressed to
  another recipient is rejected
  (`wrong-recipient`); the recipient is inside
  the HMAC, so it cannot be rewritten.
- Challenge-response session establishment: a
  Hello from an unknown session learns nothing.
  The receiver replies `Challenge` with a fresh
  random value (DRBG entropy supplied by netsvc,
  HMAC-bound to peer+session+tick, 1024-tick
  expiry); only a `Proof` echoing it in the
  announced session with a higher sequence
  establishes the peer and records its summary.
  Observe/summary/denied frames before proof are
  `not-established`. A captured Hello/Proof pair
  cannot replay after receiver restart (fresh
  challenge), and a rebooted sender re-proves
  under its new random session instead of
  competing with old sequence numbers. Summary
  `node_id` must equal the frame sender.
- Key provisioning, no compiled-in key: operator
  `fabric key <64 lowercase hex>` (code 43)
  stores the 32-byte pre-shared key in the
  persistent object store (reserved object
  `fabric.key`, crash-safe append+flush; fs
  commands refuse that name so the key is never
  printed or overwritten through the fs surface).
  `fabric` without a provisioned key replies
  `fabric: no key provisioned` and opens no
  window. Init passes the key to netsvc in the
  op-5 request; a changed key re-provisions the
  endpoint (new random session, peer forgotten).
  The key is never echoed on the console.
- Random identifiers: netsvc gains an
  HMAC-SHA-256 DRBG seeded from RDRAND when the
  CPU advertises it, else TSC/tick/MAC mixing;
  rekeyed per output, reseeded every 1024
  outputs. TCP ISNs (server and client), TCP
  client source port, DNS query id and source
  port, DHCP xid and fabric session/challenge
  entropy all come from it, replacing every
  tick-derived/fixed value.
- No ABI change (v0.20): provisioning rides the
  existing store syscall and netsvc IPC; operator
  code 43 appends. Remote capability is still
  Observe only, policy-gated with provenance.

## Honest limits

- Still authentication only: payloads plaintext,
  no encryption/AEAD, no key exchange. The
  pre-shared key must reach both nodes out of
  band; typing it on the console exposes it to
  anyone who can read the serial log, and it is
  stored plaintext in the object store (no
  at-rest encryption). Enrollment/rotation UX is
  a later package; re-provisioning replaces the
  key and forgets the peer.
- Trust on first use remains for peer identity
  (first proven peer wins), now proof-gated: an
  attacker still needs the key to establish.
  One pending challenge at a time; a key holder
  can churn it during a window (bounded,
  operator-opened windows only).
- Without RDRAND (QEMU qemu64 default) entropy
  falls back to TSC/tick/MAC mixing: unpredictable
  to an off-path peer, not a substitute for
  hardware entropy on real deployment.
- Challenge expiry uses the tick clock; a proof
  arriving after 1024 ticks must re-Hello.

## Verification

- Device-model host tests: 27 unit + 5 fabric-udp
  (handshake over real UDP, pre-proof observe
  refused, reflection rejected then real peer
  establishes, wrong-recipient rejected, captured
  Hello/Proof replay after receiver restart
  rejected `bad-proof`, rebooted sender re-proves
  and old session is dead, wrong key/unknown peer
  unchanged).
- Guest proofs: `test_fabric_guest.py` (no-key
  refusal, provisioning, v2 handshake,
  observe/denied, replay/tamper/reflection/
  wrong-recipient/pre-proof rejected,
  accepted=4 rejected=5 peer=1) and
  `test_fabric_two_node.py` (both nodes provision
  and prove). TCP/DHCP/DNS guest proofs unchanged
  (they already read ports/ids dynamically).
- Cross-layer contract pins provisioning across
  operator/init/netsvc and the absence of any
  compiled-in key.
