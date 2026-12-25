// SPDX-License-Identifier: GPL-3.0-only

use opengp150_core::ext_host::{HostSession, Notice, owns_frame};

fn reply(request: &[u8], data: &[u8]) -> Vec<u8> {
    let mut reply = request[..9].to_vec();
    reply[6] |= 0x40;
    reply.extend_from_slice(data);
    reply.push(0xf7);
    reply
}

fn status(revision: u8, gain: u8) -> [u8; 67] {
    let mut body = [b' '; 67];
    body[..7].copy_from_slice(&[2, 0, 29, revision, 0, 0, 0]);
    body[7..11].copy_from_slice(b"Test");
    body[27..31].copy_from_slice(b"Gain");
    for (i, row) in body[27..].chunks_exact_mut(8).enumerate() {
        row[7] = if i == 0 { gain } else { 127 };
    }
    body
}

fn entry(index: u8, id: u8) -> [u8; 26] {
    let mut body = [b' '; 26];
    body[..6].copy_from_slice(&[index, 0, id, 0, 0, 0]);
    body[6..10].copy_from_slice(b"Amp ");
    body[10] = b'0' + id;
    body
}

#[test]
fn panel_skips_unavailable_controls_and_resets_missing_focus() {
    let mut session = HostSession::new();
    let request = session.poll(0, true).unwrap();
    let mut body = status(1, 50);
    body[58] = 75; // Fourth control, with two unavailable controls after Gain.
    session.receive(&reply(request.as_bytes(), &body), 1);
    let view = session.view();
    assert_eq!(view.panel_row(0, 1), 1);
    assert_eq!(view.panel_row(1, 1), 4);
    assert_eq!(view.panel_row(4, 1), 0);
    assert_eq!(view.panel_row(0, -1), 4);
    assert_eq!(view.panel_row(4, -1), 1);
    assert_eq!(view.panel_row(4, 0), 4);
    let request = session.poll(501, true).unwrap();
    session.receive(&reply(request.as_bytes(), &status(1, 127)), 502);
    assert_eq!(session.view().panel_row(4, 0), 0);
    assert_eq!(session.view().panel_row(0, -1), 0);
}

#[test]
fn pedal_discovers_browses_loads_and_reads_back_controls() {
    let mut session = HostSession::new();
    assert!(session.poll(0, false).is_none());
    let request = session.poll(10, true).unwrap();
    assert_eq!(request.as_bytes(), b"\xf0\x7dOGH\x01\x01\x01\x00\xf7");
    let response = reply(request.as_bytes(), &status(1, 50));
    session.receive(&response, 15);
    assert!(session.view().online);
    assert_eq!(session.view().model_count, 2);
    assert_eq!(session.view().load_pct, 29);
    assert_eq!(&session.view().controls[0].label, b"Gain   ");

    let request = session.poll(20, true).unwrap();
    session.browse(1);
    session.receive(&reply(request.as_bytes(), &entry(0, 4)), 23);
    assert_eq!(&session.view().selected, b"                    ");
    let request = session.poll(30, true).unwrap();
    assert_eq!(&request.as_bytes()[9..11], &[1, 0]);
    session.receive(&reply(request.as_bytes(), &entry(1, 5)), 35);
    assert!(session.view().selected.starts_with(b"Amp 5"));
    session.load_selected();
    let request = session.poll(40, true).unwrap();
    assert_eq!(&request.as_bytes()[6..], &[3, 4, 0, 5, 0, 0, 0, 0xf7]);
    assert_eq!(session.view().notice, Notice::Loading);
    session.receive(&reply(request.as_bytes(), &[0]), 600);

    let request = session.poll(610, true).unwrap();
    session.receive(&reply(request.as_bytes(), &status(2, 60)), 615);
    assert_eq!(&session.view().selected, b"                    ");
    session.tweak(0, 5);
    session.tweak(0, 5);
    let request = session.poll(620, true).unwrap();
    assert_eq!(&request.as_bytes()[6..], &[4, 6, 0, 0, 70, 0xf7]);
    session.receive(&reply(request.as_bytes(), &[0]), 625);
    let request = session.poll(630, true).unwrap();
    session.receive(&reply(request.as_bytes(), &status(2, 68)), 633);
    assert_eq!(session.view().controls[0].value, 68);
}

#[test]
fn stale_wrong_version_and_non_midi_safe_replies_do_not_establish_a_session() {
    let mut session = HostSession::new();
    let request = session.poll(u32::MAX - 15, true).unwrap();
    let response = reply(request.as_bytes(), &status(1, 50));
    assert!(owns_frame(&response));
    assert!(!owns_frame(b"\xf0\x7dOther\xf7"));
    for (index, replacement) in [(5, 2), (7, 42), (10, 0xf8)] {
        let mut malformed = response.clone();
        malformed[index] = replacement;
        session.receive(&malformed, 10);
        assert!(!session.view().online);
    }
    session.receive(&response, 1_000);
    assert!(!session.view().online);
    let new_request = session.poll(1_000, true).unwrap();
    session.receive(&response, 1_003);
    assert!(!session.view().online);
    session.receive(&reply(new_request.as_bytes(), &status(1, 50)), 1_005);
    assert!(session.view().online);
    assert!(session.poll(1_006, false).is_none());
    assert_eq!(session.view().model_count, 0);
    assert!(!session.view().online);
}
