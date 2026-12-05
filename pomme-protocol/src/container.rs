//! Container, inventory and equipment packets, as vanilla 26.2 lays them out
//! (`net/minecraft/network/protocol/game/Clientbound*Packet`). Stacks use the
//! native item grammar; `None` is an empty stack.

use crate::codec::{DecodeResult, Reader};
use crate::item::{ComponentPatch, ItemCodec, ItemStack};

/// `ItemCost.STREAM_CODEC`: an item, a count and the exact components a
/// payment must carry, kept as the patch the cost's own stack holds.
#[derive(Clone, Debug, PartialEq)]
pub struct TradeCost {
    pub item: u32,
    pub count: i32,
    pub components: ComponentPatch,
}

/// `MerchantOffer.STREAM_CODEC`.
#[derive(Clone, Debug, PartialEq)]
pub struct TradeOffer {
    pub cost_a: TradeCost,
    pub result: ItemStack,
    pub cost_b: Option<TradeCost>,
    /// `MerchantOffer.createFromStream` sets `uses` to `max_uses` for it.
    pub out_of_stock: bool,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub special_price_diff: i32,
    pub price_multiplier: f32,
    pub demand: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContainerPacket {
    OpenScreen {
        container_id: i32,
        /// A `menu` registry id.
        menu: u32,
        /// The title, a text component as NBT.
        title: Box<[u8]>,
    },
    Content {
        container_id: i32,
        state_id: u32,
        items: Vec<Option<ItemStack>>,
        carried: Option<ItemStack>,
    },
    Slot {
        container_id: i32,
        state_id: u32,
        slot: i16,
        item: Option<ItemStack>,
    },
    Data {
        container_id: i32,
        id: i16,
        value: i16,
    },
    Close {
        container_id: i32,
    },
    MerchantOffers {
        container_id: i32,
        offers: Vec<TradeOffer>,
        level: u32,
        xp: u32,
        show_progress: bool,
        can_restock: bool,
    },
    Cursor {
        item: Option<ItemStack>,
    },
    PlayerInventory {
        slot: u32,
        item: Option<ItemStack>,
    },
    Equipment {
        entity: i32,
        /// `EquipmentSlot` ordinals and their stacks.
        slots: Vec<(u8, Option<ItemStack>)>,
    },
}

/// Decodes packet `name`, or `None` if it isn't a container packet.
pub fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<ContainerPacket>> {
    let read: fn(&mut Reader) -> DecodeResult<ContainerPacket> = match name {
        // ClientboundOpenScreenPacket.java:20
        "open_screen" => |r| {
            Ok(ContainerPacket::OpenScreen {
                container_id: r.var_i32()?,
                menu: r.varint()?,
                title: r.nbt()?.into(),
            })
        },
        // ClientboundContainerSetContentPacket.java:18
        "container_set_content" => |r| {
            Ok(ContainerPacket::Content {
                container_id: r.var_i32()?,
                state_id: r.varint()?,
                items: r.list(usize::MAX, stack)?,
                carried: stack(r)?,
            })
        },
        // ClientboundContainerSetSlotPacket.java:29-34
        "container_set_slot" => |r| {
            Ok(ContainerPacket::Slot {
                container_id: r.var_i32()?,
                state_id: r.varint()?,
                slot: r.i16()?,
                item: stack(r)?,
            })
        },
        // ClientboundContainerSetDataPacket.java:26-30
        "container_set_data" => |r| {
            Ok(ContainerPacket::Data {
                container_id: r.var_i32()?,
                id: r.i16()?,
                value: r.i16()?,
            })
        },
        // ClientboundContainerClosePacket.java:22-24
        "container_close" => |r| {
            Ok(ContainerPacket::Close {
                container_id: r.var_i32()?,
            })
        },
        // ClientboundMerchantOffersPacket.java: the container id, the offers,
        // the villager's level and xp, then two flags.
        "merchant_offers" => |r| {
            Ok(ContainerPacket::MerchantOffers {
                container_id: r.var_i32()?,
                offers: r.list(usize::MAX, offer)?,
                level: r.varint()?,
                xp: r.varint()?,
                show_progress: r.bool()?,
                can_restock: r.bool()?,
            })
        },
        // ClientboundSetCursorItemPacket.java:16
        "set_cursor_item" => |r| Ok(ContainerPacket::Cursor { item: stack(r)? }),
        // ClientboundSetPlayerInventoryPacket.java:17
        "set_player_inventory" => |r| {
            Ok(ContainerPacket::PlayerInventory {
                slot: r.varint()?,
                item: stack(r)?,
            })
        },
        // ClientboundSetEquipmentPacket.java:34-44: the high bit marks
        // another entry.
        "set_equipment" => |r| {
            let entity = r.var_i32()?;
            let mut slots = Vec::new();
            loop {
                let byte = r.u8()?;
                slots.push((byte & 0x7F, stack(r)?));
                if byte & 0x80 == 0 {
                    break;
                }
            }
            Ok(ContainerPacket::Equipment { entity, slots })
        },
        _ => return None,
    };
    Some(read(r))
}

/// `MerchantOffer.createFromStream`.
fn offer(r: &mut Reader) -> DecodeResult<TradeOffer> {
    let cost_a = cost(r)?;
    let result = stack(r)?.ok_or_else(|| r.error("an empty trade result"))?;
    let cost_b = r.optional(cost)?;
    let out_of_stock = r.bool()?;
    let uses = r.i32()?;
    let max_uses = r.i32()?;
    Ok(TradeOffer {
        cost_a,
        result,
        cost_b,
        out_of_stock,
        uses: if out_of_stock { max_uses } else { uses },
        max_uses,
        xp: r.i32()?,
        special_price_diff: r.i32()?,
        price_multiplier: r.f32()?,
        demand: r.i32()?,
    })
}

/// `ItemCost.STREAM_CODEC`: an item, a count, then the exact components as
/// typed values.
fn cost(r: &mut Reader) -> DecodeResult<TradeCost> {
    let codec = ItemCodec::native();
    let item = r.varint()?;
    let count = r.var_i32()?;
    let mut components = ComponentPatch::default();
    for _ in 0..r.len(usize::MAX)? {
        let id = r.varint()?;
        components
            .added
            .push((id, codec.read_component(r, id)?.into()));
    }
    Ok(TradeCost {
        item,
        count,
        components,
    })
}

/// `ItemStack.OPTIONAL_STREAM_CODEC`.
fn stack(r: &mut Reader) -> DecodeResult<Option<ItemStack>> {
    ItemCodec::native().read_stack(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientRegistry;
    use crate::item::tests::id_26_3 as id;
    use crate::wire::write_varint;

    fn decode(name: &str, bytes: &[u8]) -> ContainerPacket {
        let mut r = Reader::new(bytes);
        let packet = read(name, &mut r).expect("a container packet").unwrap();
        r.ensure_eof().unwrap();
        packet
    }

    /// `count` of `item` with an empty patch.
    fn stack_bytes(out: &mut Vec<u8>, item: &str, count: u32) {
        write_varint(out, count);
        write_varint(out, id(ClientRegistry::Item, item));
        out.extend([0, 0]);
    }

    fn stack_of(item: &str, count: i32) -> Option<ItemStack> {
        Some(ItemStack {
            item: id(ClientRegistry::Item, item),
            count,
            patch: Default::default(),
        })
    }

    /// The NBT string "Chest".
    const CHEST_TITLE: [u8; 8] = [8, 0, 5, b'C', b'h', b'e', b's', b't'];

    #[test]
    fn other_packets_are_not_read() {
        assert!(read("block_update", &mut Reader::new(&[])).is_none());
    }

    #[test]
    fn content_with_an_empty_slot_and_a_carried_stack() {
        let mut bytes = vec![2, 7, 2];
        stack_bytes(&mut bytes, "diamond", 3);
        bytes.push(0);
        stack_bytes(&mut bytes, "stone", 1);
        assert_eq!(
            decode("container_set_content", &bytes),
            ContainerPacket::Content {
                container_id: 2,
                state_id: 7,
                items: vec![stack_of("diamond", 3), None],
                carried: stack_of("stone", 1),
            }
        );
    }

    #[test]
    fn slot_cursor_and_player_inventory() {
        let mut slot = vec![0, 4];
        slot.extend((-1i16).to_be_bytes());
        slot.push(0);
        assert_eq!(
            decode("container_set_slot", &slot),
            ContainerPacket::Slot {
                container_id: 0,
                state_id: 4,
                slot: -1,
                item: None,
            }
        );
        let mut cursor = Vec::new();
        stack_bytes(&mut cursor, "stone", 64);
        assert_eq!(
            decode("set_cursor_item", &cursor),
            ContainerPacket::Cursor {
                item: stack_of("stone", 64)
            }
        );
        let mut inventory = vec![40];
        stack_bytes(&mut inventory, "shield", 1);
        assert_eq!(
            decode("set_player_inventory", &inventory),
            ContainerPacket::PlayerInventory {
                slot: 40,
                item: stack_of("shield", 1)
            }
        );
    }

    #[test]
    fn equipment_list_continues_on_the_high_bit() {
        // Main hand (0) with a stone sword, then head (5) empty.
        let mut bytes = vec![9, 0x80];
        stack_bytes(&mut bytes, "stone_sword", 1);
        bytes.extend([5, 0]);
        assert_eq!(
            decode("set_equipment", &bytes),
            ContainerPacket::Equipment {
                entity: 9,
                slots: vec![(0, stack_of("stone_sword", 1)), (5, None)],
            }
        );
    }

    #[test]
    fn screen_data_and_close() {
        let bytes = [&[3, 2][..], &CHEST_TITLE].concat();
        assert_eq!(
            decode("open_screen", &bytes),
            ContainerPacket::OpenScreen {
                container_id: 3,
                menu: 2,
                title: CHEST_TITLE.into(),
            }
        );
        let data = [&[3][..], &1i16.to_be_bytes(), &(-200i16).to_be_bytes()].concat();
        assert_eq!(
            decode("container_set_data", &data),
            ContainerPacket::Data {
                container_id: 3,
                id: 1,
                value: -200
            }
        );
        assert_eq!(
            decode("container_close", &[3]),
            ContainerPacket::Close { container_id: 3 }
        );
    }

    #[test]
    fn merchant_offers_with_one_and_two_costs() {
        let mut bytes = vec![5, 2];
        // First offer: 3 emeralds, no second cost, a bread result.
        write_varint(&mut bytes, id(ClientRegistry::Item, "emerald"));
        bytes.extend([3, 0]);
        stack_bytes(&mut bytes, "bread", 2);
        bytes.push(0);
        // Not out of stock, 0 of 12 uses, 2 xp, no special price.
        bytes.extend([0, 0, 0, 0, 0, 0, 0, 0, 12, 0, 0, 0, 2, 0, 0, 0, 0]);
        bytes.extend(0.05f32.to_be_bytes());
        bytes.extend([0, 0, 0, 0]);
        // Second: a stick and a stone for an apple, spent (out of stock).
        write_varint(&mut bytes, id(ClientRegistry::Item, "stick"));
        bytes.extend([1, 0]);
        stack_bytes(&mut bytes, "apple", 1);
        bytes.push(1);
        write_varint(&mut bytes, id(ClientRegistry::Item, "stone"));
        bytes.extend([4, 0]);
        bytes.extend([1, 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0, 1, 0, 0, 0, 0]);
        bytes.extend(0.0f32.to_be_bytes());
        bytes.extend([0, 0, 0, 0]);
        // Level 2, 17 xp, progress shown, no restock.
        bytes.extend([2, 17, 1, 0]);
        let ContainerPacket::MerchantOffers {
            container_id,
            offers,
            level,
            xp,
            show_progress,
            can_restock,
        } = decode("merchant_offers", &bytes)
        else {
            panic!("not merchant offers");
        };
        assert_eq!(
            (container_id, level, xp, show_progress, can_restock),
            (5, 2, 17, true, false)
        );
        assert_eq!(offers.len(), 2);
        assert_eq!(offers[0].cost_a.count, 3);
        assert!(offers[0].cost_b.is_none());
        assert_eq!(offers[0].max_uses, 12);
        assert_eq!(offers[0].xp, 2);
        assert!((offers[0].price_multiplier - 0.05).abs() < f32::EPSILON);
        assert_eq!(offers[1].cost_b.as_ref().map(|cost| cost.count), Some(4));
        // A spent offer reads as fully used.
        assert_eq!((offers[1].uses, offers[1].max_uses), (7, 7));
    }

    /// Vanilla's own encoding of the container packets
    /// (`CodecOracle.containers`).
    #[test]
    fn matches_vanilla_encoder() {
        use crate::vanilla_fixtures::{assert_decoded, registry_id};

        let cases = [
            (
                "open_screen/chest",
                ContainerPacket::OpenScreen {
                    container_id: 3,
                    menu: registry_id("menu", "minecraft:generic_9x3"),
                    title: CHEST_TITLE.into(),
                },
            ),
            (
                "container_set_content/two_slots",
                ContainerPacket::Content {
                    container_id: 2,
                    state_id: 7,
                    items: vec![stack_of("diamond", 3), None],
                    carried: stack_of("stone", 1),
                },
            ),
            (
                "container_set_slot/hotbar",
                ContainerPacket::Slot {
                    container_id: 0,
                    state_id: 4,
                    slot: 36,
                    item: stack_of("bread", 2),
                },
            ),
            (
                "container_set_data/furnace",
                ContainerPacket::Data {
                    container_id: 3,
                    id: 1,
                    value: 200,
                },
            ),
            (
                "container_close/third",
                ContainerPacket::Close { container_id: 3 },
            ),
            (
                "set_cursor_item/stone",
                ContainerPacket::Cursor {
                    item: stack_of("stone", 64),
                },
            ),
            (
                "set_player_inventory/offhand",
                ContainerPacket::PlayerInventory {
                    slot: 40,
                    item: stack_of("shield", 1),
                },
            ),
            (
                "set_equipment/sword_and_bare_head",
                ContainerPacket::Equipment {
                    entity: 9,
                    // `EquipmentSlot` MAINHAND and HEAD.
                    slots: vec![(0, stack_of("stone_sword", 1)), (5, None)],
                },
            ),
            (
                "merchant_offers/two_trades",
                ContainerPacket::MerchantOffers {
                    container_id: 5,
                    offers: vec![
                        TradeOffer {
                            cost_a: cost("emerald", 3, ComponentPatch::default()),
                            result: stack_of("bread", 2).unwrap(),
                            cost_b: Some(cost("paper", 5, ComponentPatch::default())),
                            out_of_stock: false,
                            uses: 1,
                            max_uses: 12,
                            xp: 2,
                            special_price_diff: -1,
                            price_multiplier: 0.05,
                            demand: 4,
                        },
                        TradeOffer {
                            // An exact custom name: the NBT string "Special".
                            cost_a: cost(
                                "stick",
                                2,
                                ComponentPatch {
                                    added: vec![(
                                        id(ClientRegistry::DataComponentType, "custom_name"),
                                        b" Special".as_slice().into(),
                                    )],
                                    removed: Vec::new(),
                                },
                            ),
                            result: stack_of("apple", 1).unwrap(),
                            cost_b: None,
                            out_of_stock: true,
                            uses: 6,
                            max_uses: 6,
                            xp: 10,
                            special_price_diff: 0,
                            price_multiplier: 0.0,
                            demand: 0,
                        },
                    ],
                    level: 2,
                    xp: 17,
                    show_progress: true,
                    can_restock: false,
                },
            ),
        ];
        assert_decoded(read, cases);
    }

    fn cost(item: &str, count: i32, components: ComponentPatch) -> TradeCost {
        TradeCost {
            item: id(ClientRegistry::Item, item),
            count,
            components,
        }
    }
}
