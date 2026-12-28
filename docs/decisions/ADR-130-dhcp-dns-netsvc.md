# ADR-130: DHCP client and DNS resolver in netsvc (NET-03)

Status: accepted on main `dec5443` (PR #75, exact-commit CI green)

## Context

Addressing has been static since NW-03
(10.0.2.15/24, gateway 10.0.2.2, the slirp
defaults), and there is no name resolution.
NET-02 (ADR-129, accepted `b496d6f`) completed
the transport set (ARP/ICMP/UDP/TCP) in the
ring-3 netsvc. NET-03 adds the two configuration
protocols a node needs to join a network it was
not hand-configured for: DHCP for address
configuration and DNS for A-record resolution,
both in netsvc, kernel still device/DMA only.

## Decision

- Operator surface (codes append after
  `tcp <ipv4>:<port>` 40): `dhcp` (41) runs one
  bounded DORA exchange and applies the lease;
  `dns <name>` (42) resolves one A record.
  Netsvc stopped maps both to `net: stopped`
  (code 29). The help line gains `dhcp dns`
  (console byte pins 1001/1007 -> 1010/1016).
  Names are the bounded operator shape:
  1..=63 bytes of lowercase dot-separated labels.
- Netsvc IPC ops append: op 8 dhcp, reply
  `[0xe6, result, ip, gw, dns, lease_secs_be,
  drops, timeout, present]` (21 bytes); op 9 dns
  with the name in req[2..] (the first
  variable-length request; every other op keeps
  the exact 8-byte shape), reply `[0xe7, result,
  ip, drops, timeout, present]` (9 bytes).
  Result 0 ok / 1 timeout / 2 refused (DHCP Nak,
  DNS NXDOMAIN or no A answer) / 3 absent.
  No ABI change (still v0.20): the IPC wire is
  internal to init/netsvc.
- Configuration state lives in netsvc: address,
  mask, gateway and DNS server start at the
  static slirp defaults (10.0.2.15/24, gateway
  10.0.2.2, DNS 10.0.2.3) and a DHCP Ack
  replaces them (options the server omitted keep
  their current values), clears the ARP cache
  and announces the new address with a
  gratuitous ARP. Every stack path (ARP, ICMP,
  UDP, Fabric, TCP) reads the configured address;
  next-hop selection is mask-based (on-subnet
  direct, else the configured gateway), replacing
  NET-02's fixed /24 + slirp gateway. Init tracks
  the leased ip/gw from the reply so
  `net status` reports the lease truthfully.
- DHCP profile, deliberately bounded: broadcast
  Discover from 0.0.0.0 (68 -> 67, broadcast
  flag, 300-byte BOOTP minimum, parameter request
  mask/router/DNS/lease), first Offer wins,
  Request naming the offered address and server,
  Ack applies, Nak is the refused result.
  Retransmit every 256 ticks inside one
  2048-tick overall deadline. Reply validation:
  op/htype/hlen, xid, chaddr, magic cookie,
  message type, bounded option walk, sane
  yiaddr. No renewal/rebinding timers, no
  DECLINE/RELEASE, no lease persistence: the
  operator re-runs `dhcp`, and a netsvc restart
  returns to the static defaults.
- DNS profile: one A query (RD set, one
  question) to the configured server from a fixed
  client port, retransmit every 256 ticks inside
  one 1024-tick deadline, ARP-resolving the next
  hop first. Response validation: id, QR/opcode,
  bounded counts, question/answer name walk with
  compression pointers skipped (never followed),
  first A/IN answer wins; NXDOMAIN and empty
  answers are the classed refused result, not a
  drop. No caching, no CNAME chasing (a CNAME-only
  answer is refused), no TCP fallback, no EDNS.
- Kernel protocol model (`src/net.rs`) gains the
  DHCP/DNS codecs (`parse_dhcp_reply`,
  `build_dhcp_message`, `build_dns_query`,
  `parse_dns_a_response`, `dns_name_is_valid`)
  and classed drops (`dhcp-fields`,
  `dns-fields`); host tests cover offer/ack
  parsing, xid/cookie mutation drops, query
  shape, A answer via compression pointer,
  NXDOMAIN negative and malformed answers. The
  Python mutation mirror pins the new class
  names and port constants; cross-layer contract
  pins operator codes, init dispatch, netsvc ops
  and shared constants.
- Image growth: DHCP/DNS grew netsvc to 11
  segment pages (claim 20 frames, service frame
  quota 17 -> 20) and total memsz past the
  32 KiB ELF memory quota, so
  `ELF_QUOTA_MEM_BYTES` rises 32768 -> 40960
  (page quota 15 and child-frame quota 24
  unchanged; the over-quota twin image now
  claims 48,000 bytes). Init segment pages are
  unchanged (6, claim 15).
- Guest proof `scripts/test_dhcp_dns_guest.py`:
  raw-Ethernet host peer is the DHCP server and
  the DNS server the lease names (10.0.2.53):
  DORA with offered 10.0.2.20/24, `net status`
  shows the lease, `dns example.test` queries
  from the leased address to the leased server
  and reports the A answer, `dns missing.test`
  is NXDOMAIN result=2, clean shutdown. Wiring
  it into CI needs the manual workflow package
  (workflow files cannot be pushed by the
  GitHub App), like the TCP proof.

## Limits

No DHCP renewal/rebinding, DECLINE or RELEASE,
no lease persistence across netsvc restart or
reboot, no duplicate-address detection beyond
the gratuitous ARP announcement, no DNS caching,
CNAME chasing, EDNS, DNS-over-TCP or IPv6
(AAAA). One outstanding exchange per operator
command; nothing runs in the background.
Transaction ids derive from the tick clock, not
a cryptographic source; this is a bounded proof
profile on QEMU user-net/socket netdevs, not an
Internet-facing stack. Exact-commit CI is the
gate.
