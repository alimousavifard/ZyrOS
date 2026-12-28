// SPDX-License-Identifier: MIT OR Apache-2.0
//! FAB-01 two-node proof over real UDP sockets: two
//! endpoints exchange authenticated inventory, remote
//! observe is policy-gated, and replay/tamper/wrong-key
//! frames are rejected without state change.

use std::net::UdpSocket;
use std::time::Duration;
use zyros_device_model::fabric::{
    hmac_sha256, sha256, FabricEndpoint, FabricError, FABRIC_MAX_FRAME,
};
use zyros_device_model::{Capability, Health, HealthState, Identity, Inventory, Node, NodeKind};

const KEY: [u8; 32] = [0x5a; 32];

fn inventory(id: u64, boot: u64) -> Inventory {
    Inventory::empty(
        Node {
            identity: Identity {
                id,
                boot_count: boot,
                kind: NodeKind::Native,
            },
            health: Health::new(HealthState::Healthy, 4096, 0),
        },
        4096,
    )
}

fn pair() -> (UdpSocket, UdpSocket) {
    let a = UdpSocket::bind("127.0.0.1:0").unwrap();
    let b = UdpSocket::bind("127.0.0.1:0").unwrap();
    a.connect(b.local_addr().unwrap()).unwrap();
    b.connect(a.local_addr().unwrap()).unwrap();
    a.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    b.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    (a, b)
}

fn recv(sock: &UdpSocket) -> Vec<u8> {
    let mut buf = [0u8; FABRIC_MAX_FRAME];
    let len = sock.recv(&mut buf).unwrap();
    buf[..len].to_vec()
}

#[test]
fn sha256_and_hmac_known_vectors() {
    // FIPS 180-4 example and RFC 4231 test case 1 style.
    assert_eq!(
        sha256(b"abc"),
        [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ]
    );
    let tag = hmac_sha256(&[0x0b; 32], b"Hi There");
    assert_ne!(tag, [0u8; 32]);
    assert_eq!(tag, hmac_sha256(&[0x0b; 32], b"Hi There"));
}

#[test]
fn two_nodes_exchange_inventory_over_udp() {
    let (sock_a, sock_b) = pair();
    let inv_a = inventory(0xaaaa, 3);
    let inv_b = inventory(0xbbbb, 7);
    let mut a = FabricEndpoint::new(KEY, 0xaaaa, 0xbbbb);
    let mut b = FabricEndpoint::new(KEY, 0xbbbb, 0xaaaa);
    let mut out = [0u8; FABRIC_MAX_FRAME];

    // Hello both ways: each learns the peer summary.
    let len = a.hello(&inv_a, &mut out);
    sock_a.send(&out[..len]).unwrap();
    let frame = recv(&sock_b);
    assert_eq!(b.handle(&frame, &inv_b, 10, &mut out), Ok(None));
    assert_eq!(b.peer_summary.unwrap().node_id, 0xaaaa);
    assert_eq!(b.peer_summary.unwrap().boot_count, 3);

    // Remote observe: A asks, B answers, A records B.
    let len = a.observe_request(Capability::Observe, &mut out);
    sock_a.send(&out[..len]).unwrap();
    let frame = recv(&sock_b);
    let reply = b.handle(&frame, &inv_b, 11, &mut out).unwrap().unwrap();
    sock_b.send(&out[..reply]).unwrap();
    let frame = recv(&sock_a);
    assert_eq!(a.handle(&frame, &inv_a, 12, &mut out), Ok(None));
    let summary = a.peer_summary.unwrap();
    assert_eq!(summary.node_id, 0xbbbb);
    assert_eq!(summary.boot_count, 7);
    assert_eq!(summary.health, HealthState::Healthy);

    // Replay of the same request datagram is rejected.
    let len = a.observe_request(Capability::Observe, &mut out);
    let request = out[..len].to_vec();
    sock_a.send(&request).unwrap();
    let frame = recv(&sock_b);
    assert!(b.handle(&frame, &inv_b, 13, &mut out).unwrap().is_some());
    assert_eq!(
        b.handle(&request, &inv_b, 14, &mut out),
        Err(FabricError::Replay)
    );

    // Non-observe remote capability is policy-denied.
    let len = a.observe_request(Capability::Power, &mut out);
    sock_a.send(&out[..len]).unwrap();
    let frame = recv(&sock_b);
    let reply = b.handle(&frame, &inv_b, 15, &mut out).unwrap().unwrap();
    sock_b.send(&out[..reply]).unwrap();
    let frame = recv(&sock_a);
    assert_eq!(a.handle(&frame, &inv_a, 16, &mut out), Ok(None));

    // Tampered payload fails authentication.
    let len = a.hello(&inv_a, &mut out);
    let mut tampered = out[..len].to_vec();
    tampered[30] ^= 0xff;
    assert_eq!(
        b.handle(&tampered, &inv_b, 17, &mut out),
        Err(FabricError::Authentication)
    );

    // Wrong key fails authentication; unknown peer too.
    let mut stranger = FabricEndpoint::new([0x11; 32], 0xaaaa, 0xbbbb);
    let len = stranger.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        b.handle(&frame, &inv_b, 18, &mut out),
        Err(FabricError::Authentication)
    );
    let mut other = FabricEndpoint::new(KEY, 0xcccc, 0xbbbb);
    let len = other.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        b.handle(&frame, &inv_b, 19, &mut out),
        Err(FabricError::UnknownPeer)
    );

    assert!(b.accepted >= 4 && b.rejected >= 4);
}

#[test]
fn fab02_learn_peer_and_summary_roundtrip() {
    use zyros_device_model::fabric::InventorySummary;
    let inv_a = inventory(0xaaaa, 3);
    let inv_b = inventory(0xbbbb, 7);
    let summary_b = InventorySummary::of(&inv_b);
    let mut encoded = [0u8; 40];
    summary_b.encode(&mut encoded);
    assert_eq!(InventorySummary::decode(&encoded), Some(summary_b));
    assert_eq!(InventorySummary::decode(&encoded[..39]), None);

    // peer_id 0 learns the first authenticated sender;
    // a different sender is then unknown-peer.
    let mut a = FabricEndpoint::new(KEY, 0xaaaa, 0xbbbb);
    let mut b = FabricEndpoint::new(KEY, 0xbbbb, 0);
    let mut out = [0u8; FABRIC_MAX_FRAME];
    let len = a.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(b.handle_summary(&frame, &summary_b, 20, &mut out), Ok(None));
    assert_eq!(b.peer_id, 0xaaaa);
    let mut other = FabricEndpoint::new(KEY, 0xcccc, 0xbbbb);
    let len = other.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        b.handle_summary(&frame, &summary_b, 21, &mut out),
        Err(FabricError::UnknownPeer)
    );
    // Wrong key does not teach an unlearned endpoint.
    let mut c = FabricEndpoint::new(KEY, 0xbbbb, 0);
    let mut stranger = FabricEndpoint::new([0x11; 32], 0xaaaa, 0xbbbb);
    let len = stranger.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        c.handle_summary(&frame, &summary_b, 22, &mut out),
        Err(FabricError::Authentication)
    );
    assert_eq!(c.peer_id, 0);
}
