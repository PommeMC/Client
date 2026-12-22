//! `map_item_data`, decoded by pomme for the maps the screens draw.

use crossbeam_channel::Sender;
use pomme_protocol::codec::DecodeResult;
use pomme_protocol::map::{self, MapItemData};

use super::NetworkEvent;
use super::chat::component_spans;
use super::handler::send_ordered;
use crate::world::map_data::{MapDecoration, MapUpdate};

/// Decodes a map packet; `None` for any other packet.
pub(super) fn handle_raw_map_packet(
    packet_id: u32,
    payload: &[u8],
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    Some(
        super::read_raw_packet(packet_id, payload, map::read)?.map(|packet| {
            if let Some(update) = update(packet) {
                send_ordered(event_tx, NetworkEvent::MapItemData(update));
            }
        }),
    )
}

/// The update a packet makes; `None` when a decoration's name is unreadable.
fn update(packet: MapItemData) -> Option<MapUpdate> {
    let decorations = match packet.decorations {
        Some(decorations) => Some(
            decorations
                .into_iter()
                .map(|decoration| {
                    Some(MapDecoration {
                        kind: decoration.kind,
                        x: decoration.x,
                        y: decoration.y,
                        rot: decoration.rot,
                        name: match decoration.name {
                            Some(name) => Some(component_spans(&name)?),
                            None => None,
                        },
                    })
                })
                .collect::<Option<Vec<_>>>()?,
        ),
        None => None,
    };
    Some(MapUpdate {
        map_id: packet.map_id,
        scale: packet.scale,
        locked: packet.locked,
        decorations,
        color_patch: packet.color_patch,
    })
}
