use session::{Direction, MissedPackets, Packet, SessionInfo, SessionWriter, read_session};

fn packet(id: u64, direction: Direction) -> Packet {
    Packet {
        id,
        cmd_id: 100 + id as u32,
        direction,
        ts_ms: 1000 + id,
        head: vec![1, 2],
        body: vec![3, 4, 5],
        intercept_id: None,
        is_injected: false,
    }
}

fn written_session(packets: &[Packet], missed: MissedPackets) -> Vec<u8> {
    let info = SessionInfo {
        started_ms: 1000,
        client_build: Some(42),
    };
    let mut writer = SessionWriter::new(Vec::new(), &info).unwrap();

    for packet in packets {
        writer.packet(packet).unwrap();
    }

    writer.missed(missed).unwrap();
    writer.into_inner()
}

#[test]
fn a_session_reads_back_what_was_written() {
    let packets = [packet(0, Direction::Out), packet(1, Direction::In)];
    let missed = MissedPackets {
        dropped: 3,
        unreadable: 1,
    };
    let session = read_session(&written_session(&packets, missed)).unwrap();

    assert_eq!(session.info.client_build, Some(42));
    assert_eq!(session.packets, packets);
    assert_eq!(session.missed, missed);
    assert!(!session.is_truncated);
}

#[test]
fn a_session_cut_inside_a_record_keeps_the_records_before_it() {
    let packets = [packet(0, Direction::Out), packet(1, Direction::In)];
    let bytes = written_session(&packets, MissedPackets::default());
    let session = read_session(&bytes[..bytes.len() - 2]).unwrap();

    assert_eq!(session.packets, packets[..1]);
    assert!(session.is_truncated);
}
