# ADR-129: Bounded TCP in netsvc (NET-02)

Status: accepted on main `b496d6f` (exact-commit CI green)

## Context

Networking so far is ARP/ICMP/UDP in the supervised
ring-3 netsvc over the kernel-owned virtio-net frame
pipe (NW-03/NW-04, NET-01), plus the FAB-02 UDP
listen window. There is no TCP, DHCP, DNS, IPv6 or
socket API. NET-02 adds the first TCP: one bounded
connection per operator window, in netsvc, keeping
the kernel as device/DMA owner only.

## Decision

- Operator surface (codes append after
  `format confirm` 38): `tcp` (39) opens one TCP
  echo listen window on port 7779; `tcp
  <a.b.c.d>:<port>` (40) runs one client exchange.
  Netsvc stopped maps both to `net: stopped`
  (code 29), like the other net commands. The help
  line gains `tcp` (console byte pins 997/1003 ->
  1001/1007).
- Netsvc IPC ops append: op 6 tcp-server, op 7
  tcp-client (target IPv4 in req[2..6], port
  big-endian in req[6..8]); both reply `[0xe5,
  result, bytes_lo, bytes_hi, rtx, drops, timeout,
  present]`, result 0 ok / 1 timeout / 2 reset /
  3 absent. No ABI change (still v0.20): the IPC
  wire is internal to init/netsvc.
- TCP profile, deliberately bounded: single
  connection, MSS 512 (option on SYN only), window
  1024, no SACK/timestamps/window scaling/URG/ECE/
  CWR, in-order delivery only (duplicate or
  out-of-order data gets a duplicate ACK and is
  dropped, never buffered), one tracked unacked
  segment (SYN, data or FIN) retransmitted every
  128 ticks, one overall 3072-tick deadline across
  listen/connect/data/close that junk frames and
  retransmits never reset. RST from the peer is
  the classed reset result; a non-SYN segment to
  the listen port is reset.
- Server echoes in-order data, at most 1024 bytes
  per window (excess is reset), and closes on peer
  FIN. Client ARPs the next hop (target on the
  /24, else the slirp gateway 10.0.2.2), connects,
  sends the fixed 32-byte pattern, verifies the
  exact echo, and closes. A close whose final ACK
  never arrives still reports success after a
  512-tick grace once the echo was ACKed; the
  reported byte count is the claim.
- Kernel protocol model (`src/net.rs`) gains the
  TCP segment codec: IP_PROTO_TCP, parse/build with
  pseudo-header checksum, MSS option, wrapping
  sequence comparison, and classed drops
  (`tcp-offset`, `tcp-flags`, `tcp-checksum`,
  `tcp-port`); IPv4 accepts protocol 6. The Python
  mutation mirror (`tests/test_net_model.py`) covers
  the same classes; cross-layer contract pins
  operator codes, init dispatch, netsvc ops and the
  shared constants.
- Guest proof `scripts/test_tcp_guest.py`: raw
  Ethernet host peer on a QEMU socket netdev plays
  both roles — server echo with the handshake ACK
  withheld to force a SYN-ACK retransmit (rtx>=1),
  client verified echo, and a no-peer window that
  must expire as result=1 timeout=1 — then clean
  shutdown. Wiring it into CI needs the manual
  workflow package (workflow files cannot be pushed
  by the GitHub App).

## Limits

No socket API, no concurrent connections, no
listen backlog, no congestion control beyond the
fixed window and retransmit timer, no Nagle/delayed
ACK tuning, no keepalive, no TIME_WAIT state kept
after the window (a late duplicate FIN after close
is reset by the next window's listen rule or
dropped), static addressing only, no DHCP/DNS/
IPv6. ISN derives from the tick clock, not a
cryptographic source; this is a bounded proof
profile on QEMU user-net/socket netdevs, not an
Internet-facing stack. Present-NIC demo behaviour
is unchanged; exact-commit CI is the gate.
