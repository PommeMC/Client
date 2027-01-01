//! `ClientboundTestInstanceBlockStatusPacket`, read from a native-layout
//! frame.

use crossbeam_channel::Sender;
use pomme_protocol::{Direction, PacketTable, Phase};

use super::NetworkEvent;
use super::chat::{ensure_end, read_bool, read_component, read_varint_req};
use super::handler::send_ordered;

pub fn handle_raw_test_instance_packet(
    packet_id: u32,
    payload: &[u8],
    event_tx: &Sender<NetworkEvent>,
) -> Option<Result<(), String>> {
    const NAME: &str = "test_instance_block_status";
    if PacketTable::native().name_of(Phase::Game, Direction::Clientbound, packet_id) != Some(NAME) {
        return None;
    }
    Some(parse_status(payload).map(|event| {
        send_ordered(event_tx, event);
    }))
}

fn parse_status(raw: &[u8]) -> Result<NetworkEvent, String> {
    let mut pos = 0;
    let status = Box::new(read_component(raw, &mut pos)?);
    let size = if read_bool(raw, &mut pos)? {
        let mut axis = || read_varint_req(raw, &mut pos, "test size").map(|v| v as i32);
        Some([axis()?, axis()?, axis()?])
    } else {
        None
    };
    ensure_end(raw, pos, "test_instance_block_status")?;
    Ok(NetworkEvent::TestInstanceStatus { status, size })
}

#[cfg(test)]
mod tests {
    use pomme_protocol::wire::write_varint;

    use super::*;
    use crate::chat_component::ComponentText;

    #[test]
    fn a_status_carries_its_text_and_optional_size() {
        let mut raw = vec![8];
        raw.extend_from_slice(&[0, 2, b'h', b'i']);
        raw.push(1);
        for axis in [5, 1, 48] {
            write_varint(&mut raw, axis);
        }
        let Ok(NetworkEvent::TestInstanceStatus { status, size }) = parse_status(&raw) else {
            panic!("no status");
        };
        assert_eq!(status.plain_text(), "hi");
        assert_eq!(size, Some([5, 1, 48]));
        assert!(parse_status(&raw[..raw.len() - 1]).is_err());
    }
}
