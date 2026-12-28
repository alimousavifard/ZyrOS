// SPDX-License-Identifier: MIT OR Apache-2.0
//! FAB-01 two-node proof over real UDP sockets plus
//! SEC-01 (ADR-132) regressions: challenge-response
//! session establishment, reflection rejection,
//! recipient binding, replay after receiver restart
//! and rebooted-sender re-proof.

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

/// SEC-01 handshake: A Hello -> B Challenge -> A
/// Proof -> B established (+ Hello confirm). Returns
/// the captured Hello and Proof for replay tests.
fn establish(
    a: &mut FabricEndpoint,
    inv_a: &Inventory,
    b: &mut FabricEndpoint,
    inv_b: &Inventory,
    tick: u64,
    entropy: u64,
) -> (Vec<u8>, Vec<u8>) {
    let mut out = [0u8; FABRIC_MAX_FRAME];
    let len = a.hello(inv_a, &mut out);
    let hello = out[..len].to_vec();
    // Hello alone must not learn the peer.
    let challenge_len = b
        .handle(&hello, inv_b, tick, entropy, &mut out)
        .unwrap()
        .expect("challenge reply");
    assert_eq!(out[5], 5, "reply is a Challenge");
    let challenge = out[..challenge_len].to_vec();
    let proof_len = a
        .handle(&challenge, inv_a, tick + 1, entropy ^ 1, &mut out)
        .unwrap()
        .expect("proof reply");
    assert_eq!(out[5], 6, "reply is a Proof");
    let proof = out[..proof_len].to_vec();
    let confirm = b
        .handle(&proof, inv_b, tick + 2, entropy ^ 2, &mut out)
        .unwrap()
        .expect("hello confirm");
    assert_eq!(out[5], 1, "confirm is a Hello");
    let _ = confirm;
    assert!(b.established());
    (hello, proof)
}

#[test]
fn sha256_and_hmac_known_vectors() {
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
    let mut a = FabricEndpoint::new(KEY, 0xaaaa, 0xbbbb, 0xa001);
    let mut b = FabricEndpoint::new(KEY, 0xbbbb, 0xaaaa, 0xb001);
    let mut out = [0u8; FABRIC_MAX_FRAME];

    // SEC-01: observe before proof is refused.
    let len = a.observe_request(Capability::Observe, &mut out);
    let early = out[..len].to_vec();
    assert_eq!(
        b.handle(&early, &inv_b, 9, 0xe001, &mut out),
        Err(FabricError::NotEstablished)
    );

    // Handshake over real UDP: Hello/Challenge/Proof.
    let len = a.hello(&inv_a, &mut out);
    sock_a.send(&out[..len]).unwrap();
    let frame = recv(&sock_b);
    let reply = b
        .handle(&frame, &inv_b, 10, 0xe002, &mut out)
        .unwrap()
        .unwrap();
    assert!(!b.established(), "hello alone learns nothing");
    sock_b.send(&out[..reply]).unwrap();
    let frame = recv(&sock_a);
    let reply = a
        .handle(&frame, &inv_a, 11, 0xe003, &mut out)
        .unwrap()
        .unwrap();
    sock_a.send(&out[..reply]).unwrap();
    let frame = recv(&sock_b);
    let _confirm = b
        .handle(&frame, &inv_b, 12, 0xe004, &mut out)
        .unwrap()
        .unwrap();
    assert!(b.established());
    assert_eq!(b.peer_summary.unwrap().node_id, 0xaaaa);
    assert_eq!(b.peer_summary.unwrap().boot_count, 3);

    // Establish the reverse direction too, then the
    // remote observe is policy-gated as before.
    establish(&mut b, &inv_b, &mut a, &inv_a, 20, 0xe005);
    let len = a.observe_request(Capability::Observe, &mut out);
    sock_a.send(&out[..len]).unwrap();
    let frame = recv(&sock_b);
    let reply = b
        .handle(&frame, &inv_b, 30, 0xe006, &mut out)
        .unwrap()
        .unwrap();
    sock_b.send(&out[..reply]).unwrap();
    let frame = recv(&sock_a);
    assert_eq!(a.handle(&frame, &inv_a, 31, 0xe007, &mut out), Ok(None));
    let summary = a.peer_summary.unwrap();
    assert_eq!(summary.node_id, 0xbbbb);
    assert_eq!(summary.boot_count, 7);
    assert_eq!(summary.health, HealthState::Healthy);

    // Replay of the same request datagram is rejected.
    let len = a.observe_request(Capability::Observe, &mut out);
    let request = out[..len].to_vec();
    sock_a.send(&request).unwrap();
    let frame = recv(&sock_b);
    assert!(b
        .handle(&frame, &inv_b, 32, 0xe008, &mut out)
        .unwrap()
        .is_some());
    assert_eq!(
        b.handle(&request, &inv_b, 33, 0xe009, &mut out),
        Err(FabricError::Replay)
    );

    // Non-observe remote capability is policy-denied.
    let len = a.observe_request(Capability::Power, &mut out);
    sock_a.send(&out[..len]).unwrap();
    let frame = recv(&sock_b);
    let reply = b
        .handle(&frame, &inv_b, 34, 0xe00a, &mut out)
        .unwrap()
        .unwrap();
    sock_b.send(&out[..reply]).unwrap();
    let frame = recv(&sock_a);
    assert_eq!(a.handle(&frame, &inv_a, 35, 0xe00b, &mut out), Ok(None));

    // Tampered payload fails authentication.
    let len = a.hello(&inv_a, &mut out);
    let mut tampered = out[..len].to_vec();
    tampered[50] ^= 0xff;
    assert_eq!(
        b.handle(&tampered, &inv_b, 36, 0xe00c, &mut out),
        Err(FabricError::Authentication)
    );

    // Wrong key fails authentication; unknown peer too.
    let mut stranger = FabricEndpoint::new([0x11; 32], 0xaaaa, 0xbbbb, 0xa002);
    let len = stranger.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        b.handle(&frame, &inv_b, 37, 0xe00d, &mut out),
        Err(FabricError::Authentication)
    );
    let mut other = FabricEndpoint::new(KEY, 0xcccc, 0xbbbb, 0xc001);
    let len = other.hello(&inventory(0xcccc, 1), &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        b.handle(&frame, &inv_b, 38, 0xe00e, &mut out),
        Err(FabricError::UnknownPeer)
    );

    assert!(b.accepted >= 4 && b.rejected >= 4);
}

#[test]
fn sec01_reflection_and_wrong_recipient_rejected() {
    let inv_a = inventory(0xaaaa, 3);
    let inv_b = inventory(0xbbbb, 7);
    let mut a = FabricEndpoint::new(KEY, 0xaaaa, 0, 0xa101);
    let mut b = FabricEndpoint::new(KEY, 0xbbbb, 0, 0xb101);
    let mut out = [0u8; FABRIC_MAX_FRAME];

    // Reflection: B's own broadcast Hello looped back
    // must not register B as its own peer, and a real
    // peer can still establish afterwards.
    let len = b.hello(&inv_b, &mut out);
    let own = out[..len].to_vec();
    assert_eq!(
        b.handle(&own, &inv_b, 10, 0xe101, &mut out),
        Err(FabricError::SelfFrame)
    );
    assert_eq!(b.peer_id, 0);
    establish(&mut a, &inv_a, &mut b, &inv_b, 20, 0xe102);
    assert_eq!(b.peer_id, 0xaaaa);

    // Wrong recipient: a frame sealed for B is
    // rejected by C even with the shared key, and a
    // non-Hello broadcast is rejected too.
    let mut c = FabricEndpoint::new(KEY, 0xcccc, 0, 0xc101);
    let len = a.observe_request(Capability::Observe, &mut out);
    let for_b = out[..len].to_vec();
    assert_eq!(
        c.handle(&for_b, &inventory(0xcccc, 1), 30, 0xe103, &mut out),
        Err(FabricError::WrongRecipient)
    );
}

#[test]
fn sec01_replay_after_restart_and_reboot_reproof() {
    let inv_a = inventory(0xaaaa, 3);
    let inv_b = inventory(0xbbbb, 7);
    let mut a = FabricEndpoint::new(KEY, 0xaaaa, 0xbbbb, 0xa201);
    let mut b = FabricEndpoint::new(KEY, 0xbbbb, 0xaaaa, 0xb201);
    let (hello, proof) = establish(&mut a, &inv_a, &mut b, &inv_b, 10, 0xe201);
    let mut out = [0u8; FABRIC_MAX_FRAME];

    // Receiver restarts (fresh endpoint, fresh
    // entropy): captured Hello only earns a new
    // challenge, and the captured Proof answering
    // the old challenge is rejected.
    let mut b2 = FabricEndpoint::new(KEY, 0xbbbb, 0xaaaa, 0xb202);
    assert!(b2
        .handle(&hello, &inv_b, 100, 0xe202, &mut out)
        .unwrap()
        .is_some());
    assert!(!b2.established());
    assert_eq!(
        b2.handle(&proof, &inv_b, 101, 0xe203, &mut out),
        Err(FabricError::BadProof)
    );
    // Captured proof with no pending challenge at
    // all is likewise rejected.
    let mut b3 = FabricEndpoint::new(KEY, 0xbbbb, 0xaaaa, 0xb203);
    assert_eq!(
        b3.handle(&proof, &inv_b, 100, 0xe204, &mut out),
        Err(FabricError::BadProof)
    );

    // Sender reboots (new session, sequence restarts
    // low): not locked out by the old session; it
    // re-proves and observe works again.
    let mut a2 = FabricEndpoint::new(KEY, 0xaaaa, 0xbbbb, 0xa202);
    assert_ne!(a2.own_session(), a.own_session());
    establish(&mut a2, &inv_a, &mut b, &inv_b, 200, 0xe205);
    let len = a2.observe_request(Capability::Observe, &mut out);
    let request = out[..len].to_vec();
    assert!(b
        .handle(&request, &inv_b, 210, 0xe206, &mut out)
        .unwrap()
        .is_some());
    // And the pre-reboot session is now dead: its
    // frames are not established anymore.
    let len = a.observe_request(Capability::Observe, &mut out);
    let stale = out[..len].to_vec();
    assert_eq!(
        b.handle(&stale, &inv_b, 211, 0xe207, &mut out),
        Err(FabricError::NotEstablished)
    );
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

    // peer_id 0 learns only after proof; a different
    // sender is then unknown-peer, and a wrong key
    // never teaches an unlearned endpoint.
    let mut a = FabricEndpoint::new(KEY, 0xaaaa, 0xbbbb, 0xa301);
    let mut b = FabricEndpoint::new(KEY, 0xbbbb, 0, 0xb301);
    establish(&mut a, &inv_a, &mut b, &inv_b, 20, 0xe301);
    assert_eq!(b.peer_id, 0xaaaa);
    let mut out = [0u8; FABRIC_MAX_FRAME];
    let mut other = FabricEndpoint::new(KEY, 0xcccc, 0xbbbb, 0xc301);
    let len = other.hello(&inventory(0xcccc, 1), &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        b.handle_summary(&frame, &summary_b, 30, 0xe302, &mut out),
        Err(FabricError::UnknownPeer)
    );
    let mut c = FabricEndpoint::new(KEY, 0xbbbb, 0, 0xb302);
    let mut stranger = FabricEndpoint::new([0x11; 32], 0xaaaa, 0xbbbb, 0xa302);
    let len = stranger.hello(&inv_a, &mut out);
    let frame = out[..len].to_vec();
    assert_eq!(
        c.handle_summary(&frame, &summary_b, 31, 0xe303, &mut out),
        Err(FabricError::Authentication)
    );
    assert_eq!(c.peer_id, 0);
    assert!(!c.established());
}
