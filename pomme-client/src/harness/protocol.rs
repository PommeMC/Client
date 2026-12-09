//! The harness commands and the state snapshots they reply with, shared by
//! scripts and the socket (one JSON object per line).

use std::path::PathBuf;

use pomme_item::ItemStack;
use serde::{Deserialize, Serialize};

use crate::app::phases::in_game::GameState;
use crate::renderer::pipelines::entity_renderer::{
    CAT_VARIANT_ORDER, CHICKEN_VARIANT_ORDER, COW_VARIANT_ORDER, WOLF_VARIANT_ORDER,
};
use crate::ui::pause::PauseScreen;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// The app phase: `menu`, `connecting` or `in_game`.
    Status,
    /// Chat input; a leading `/` sends a command.
    Chat {
        text: String,
    },
    /// The player inventory, as the inventory key opens it.
    OpenInventory,
    /// Closes the open menu, as the inventory key does.
    CloseMenu,
    Click(Click),
    CreativeSetSlot(CreativeSetSlot),
    Inventory,
    Entities,
    Advancements,
    Player,
    /// The title, boss bars and tab list text on screen.
    Hud,
    /// The sound events most recently played, oldest first.
    Sounds,
    /// The block state the client holds at `at`.
    Block {
        at: [i32; 3],
    },
    /// Turns the player to face `at`, as a mouse look would.
    LookAt {
        at: [f64; 3],
    },
    MouseDown {
        button: Mouse,
    },
    /// Holds modifier keys for the clicks and key presses that follow, until
    /// the next `modifiers`.
    Modifiers(Modifiers),
    /// Presses a key once: a key binding's default key, or a physical key.
    Press(Press),
    /// Holds a key down until `key_up`, as `press` names it.
    KeyDown(Key),
    KeyUp(Key),
    /// The window gaining or losing focus, as the OS moving it would.
    Focus {
        focused: bool,
    },
    /// Assigns inputs to a key binding for this session, unsaved.
    Bind(Bind),
    /// Changes client options through the options screen's own setters.
    Option(OptionSet),
    /// Moves the cursor over a creative-inventory cell.
    Hover(Hover),
    /// Moves the cursor to `at`, in GUI pixels from the window's top left.
    Cursor {
        at: [f32; 2],
    },
    /// Moves the cursor to the middle of the button labelled `label`.
    CursorToButton {
        label: String,
    },
    /// Turns the mouse wheel `y` lines (positive scrolls up) over the open
    /// screen.
    Scroll {
        y: f32,
    },
    /// Types `text` into the focused text field.
    Text {
        text: String,
    },
    MouseUp {
        button: Mouse,
    },
    ChatLog,
    /// A PNG of the next presented frame, written to `path`. Chat is cleared
    /// first, as F3+D clears it, unless `keep_chat` is set.
    Screenshot {
        path: PathBuf,
        #[serde(default)]
        keep_chat: bool,
    },
    /// Holds what varies frame to frame still for the rest of the session:
    /// block light flicker, particles, animated textures, clouds, view
    /// bobbing and the autosave indicator, so two runs of a script draw the
    /// same frames.
    Deterministic,
    /// Leaves the closed-chat overlay undrawn (messages are still received,
    /// so `chat` checks and `chat_log` keep working), or draws it again.
    HideChat {
        hide: bool,
    },
    /// Holds incoming packets unhandled until released, as a slow connection
    /// would.
    HoldPackets {
        hold: bool,
    },
    /// Shrinks or caps the chunk arenas, so a small render distance fills
    /// them.
    ChunkArenas(ChunkArenas),
}

/// Chunk arenas of `vertices` each, at most `max` of them.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkArenas {
    pub vertices: u32,
    pub max: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mouse {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl From<Mouse> for winit::event::MouseButton {
    fn from(button: Mouse) -> Self {
        match button {
            Mouse::Left => Self::Left,
            Mouse::Right => Self::Right,
            Mouse::Middle => Self::Middle,
            Mouse::Back => Self::Back,
            Mouse::Forward => Self::Forward,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct Click {
    pub slot: u16,
    pub op: ClickKind,
}

/// The smallest Render Distance, in chunks, the slider and the harness allow.
pub const MIN_RENDER_DISTANCE: u32 = 2;

/// Client options to change; fields left out keep their value.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OptionSet {
    pub main_hand: Option<Hand>,
    /// Menu Background Blur, 0 (off) to 10.
    pub menu_background_blur: Option<u8>,
    /// Brightness, 0 (Moody) to 1 (Bright).
    pub brightness: Option<f32>,
    /// A shader pack's name in `shaderpacks/`, or `""` for none.
    pub shader_pack: Option<String>,
    /// Render Distance in chunks, clamped to the slider's range.
    pub render_distance: Option<u32>,
    /// Distant Terrain in chunks, 0 for off, else clamped to 32..256.
    pub distant_terrain: Option<u32>,
    /// A pack's folder name in `resourcepacks/` to select, as its row's
    /// arrow does; prefix `-` to deselect it.
    pub resource_pack: Option<String>,
    pub show_subtitles: Option<bool>,
    /// Chunk Fade in seconds, 0 (none) to 2, in twentieths.
    pub chunk_fade: Option<f32>,
    /// Reduce fps when: `minimized` or `afk`.
    pub inactivity_fps_limit: Option<crate::ui::menu::InactivityFpsLimit>,
    /// Skin Customization toggles to set, shown or not, by part.
    pub skin_parts: Option<std::collections::BTreeMap<crate::player::PlayerModelPart, bool>>,
    /// GUI Scale: a scale, or 0 for Auto.
    pub gui_scale: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    Left,
    Right,
}

/// One of a key binding's default key (`action`, e.g. `key.drop`) or a
/// physical key (`key`, an input id such as `key.keyboard.j`), pressed once,
/// optionally with Ctrl held.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Press {
    pub action: Option<String>,
    pub key: Option<String>,
    #[serde(default)]
    pub ctrl: bool,
}

/// One of a key binding's default key (`action`) or a physical key (`key`).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub action: Option<String>,
    pub key: Option<String>,
    /// A `key_down` that is the system's repeat of a key already held.
    #[serde(default)]
    pub repeat: bool,
}

/// Key binding `action` set to `keys` (input ids), or back to its defaults
/// when `keys` is absent.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bind {
    pub action: String,
    pub keys: Option<Vec<String>>,
}

/// A creative-screen target: one of `slot` (hotbar, 36-44) or `catalog`
/// in an item tab, a `tab` button by its registry id, or the inventory tab's
/// `trash`; optionally `offset` GUI pixels from its centre.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Hover {
    pub slot: Option<u16>,
    pub catalog: Option<usize>,
    pub tab: Option<String>,
    #[serde(default)]
    pub trash: bool,
    #[serde(default)]
    pub offset: [f32; 2],
}

/// Modifier keys a harness holds down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Modifiers {
    #[serde(default)]
    pub shift: bool,
}

/// Sets inventory slot `slot` to a copy of slot `from`'s stack, as the
/// creative screen places a cloned stack. Creative mode only.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct CreativeSetSlot {
    pub slot: u16,
    pub from: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickKind {
    PickupLeft,
    PickupRight,
    QuickMove,
    /// The number key for hotbar slot `hotbar` (0-8; 40 is the offhand).
    Swap {
        hotbar: u8,
    },
}

impl Click {
    pub fn operation(self) -> crate::player::click::ClickOperation {
        use crate::player::click::{ClickOperation, PickupClick, QuickMoveClick, SwapClick};
        let slot = self.slot;
        match self.op {
            ClickKind::PickupLeft => ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) }),
            ClickKind::PickupRight => {
                ClickOperation::Pickup(PickupClick::Right { slot: Some(slot) })
            }
            ClickKind::QuickMove => ClickOperation::QuickMove(QuickMoveClick::Left { slot }),
            ClickKind::Swap { hotbar } => ClickOperation::Swap(SwapClick {
                source_slot: slot,
                target_slot: hotbar,
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StackInfo {
    pub item: String,
    pub count: i32,
    /// The component types the stack's patch adds.
    pub components: Vec<String>,
}

impl StackInfo {
    pub fn of(stack: &ItemStack) -> Option<Self> {
        let data = stack.as_present()?;
        Some(Self {
            item: crate::player::inventory::item_resource_name(data.kind),
            count: data.count,
            components: data
                .component_patch
                .iter()
                .filter(|(_, value)| value.is_some())
                .map(|(kind, _)| bare(&kind.to_string()))
                .collect(),
        })
    }
}

#[derive(Debug, Serialize)]
pub struct SlotInfo {
    pub slot: usize,
    #[serde(flatten)]
    pub stack: StackInfo,
}

#[derive(Debug, Serialize)]
pub struct InventoryInfo {
    /// `inventory`, `creative`, a container id, `pause`, or `none`.
    pub menu: String,
    /// The open container's vanilla menu type, e.g. `generic_9x3`.
    pub menu_type: Option<&'static str>,
    pub title: Option<String>,
    pub slots: Vec<SlotInfo>,
    pub cursor: Option<StackInfo>,
    pub creative: Option<CreativeInfo>,
}

/// The creative screen's selected tab, first shown catalog row and search
/// text.
#[derive(Debug, Serialize)]
pub struct CreativeInfo {
    pub tab: &'static str,
    pub row: usize,
    pub search: String,
}

pub fn inventory(game: &GameState) -> InventoryInfo {
    let menu = if game.creative_inventory_open {
        "creative".into()
    } else {
        match game.open_menu_id() {
            Some(0) => "inventory".into(),
            Some(id) => id.to_string(),
            None if game.paused && !matches!(game.pause_screen, PauseScreen::Hidden) => {
                "pause".into()
            }
            None if game.sign_editor.is_some() => "sign".into(),
            None if game.win_screen.is_some() => "win".into(),
            None => "none".into(),
        }
    };
    let container = game.open_container.as_ref();
    InventoryInfo {
        menu,
        menu_type: container.map(|c| c.menu.to_str().trim_start_matches("minecraft:")),
        title: container.map(|c| c.title.clone()),
        slots: game
            .menu_slots()
            .iter()
            .enumerate()
            .filter_map(|(slot, stack)| {
                Some(SlotInfo {
                    slot,
                    stack: StackInfo::of(stack)?,
                })
            })
            .collect(),
        cursor: StackInfo::of(if game.creative_inventory_open {
            &game.creative_state.cursor_item
        } else {
            &game.cursor_item
        }),
        creative: game.creative_inventory_open.then(|| {
            let state = &game.creative_state;
            CreativeInfo {
                tab: state.tab.id(),
                row: crate::ui::creative_inventory::scroll_row(state),
                search: state.search.value().to_owned(),
            }
        }),
    }
}

#[derive(Debug, Serialize)]
pub struct LivingInfo {
    pub id: i32,
    pub kind: String,
    pub position: [f64; 3],
    /// Body yaw in degrees.
    pub y_rot: f32,
    pub variant: u32,
    /// The variant's asset name, for the kinds with a texture pool, or a
    /// painting's (`kebab`).
    pub variant_name: Option<String>,
    pub baby: bool,
    pub glowing: bool,
    pub crouching: bool,
    pub sleeping: bool,
    pub custom_name: Option<String>,
    /// Villagers' and zombie villagers' type, profession and level.
    pub villager: Option<VillagerInfo>,
    pub equipment: Vec<(String, StackInfo)>,
    /// What a non-living entity shows: an item frame's item, a thrown one's.
    pub item: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VillagerInfo {
    pub kind: String,
    pub profession: String,
    pub level: u32,
}

#[derive(Debug, Serialize)]
pub struct ItemEntityInfo {
    pub id: i32,
    pub item: String,
    pub count: i32,
}

#[derive(Debug, Serialize)]
pub struct EntitiesInfo {
    pub living: Vec<LivingInfo>,
    pub items: Vec<ItemEntityInfo>,
}

pub fn entities(game: &GameState) -> EntitiesInfo {
    use pomme_registry::builtin::EntityKind;

    let living = game
        .entity_store
        .living
        .iter()
        .map(|(id, entity)| {
            let order = match entity.entity_type {
                EntityKind::Cow => COW_VARIANT_ORDER,
                EntityKind::Chicken => CHICKEN_VARIANT_ORDER,
                EntityKind::Cat => CAT_VARIANT_ORDER,
                EntityKind::Wolf => WOLF_VARIANT_ORDER,
                _ => &[],
            };
            let villager = matches!(
                entity.entity_type,
                EntityKind::Villager | EntityKind::ZombieVillager
            )
            .then(|| VillagerInfo {
                kind: format!("{:?}", entity.villager_kind).to_lowercase(),
                profession: format!("{:?}", entity.villager_profession).to_lowercase(),
                level: entity.villager_level,
            });
            LivingInfo {
                id: *id,
                kind: bare(&entity.entity_type.to_string()),
                position: glam::DVec3::from(entity.position).to_array(),
                y_rot: entity.look_dir.y_rot_deg(),
                variant: entity.variant,
                variant_name: order.get(entity.variant as usize).map(|v| v.to_string()),
                baby: entity.is_baby,
                glowing: entity.is_glowing,
                crouching: entity.is_crouching,
                sleeping: entity.sleeping_pos.is_some(),
                custom_name: entity.custom_name.clone(),
                villager,
                equipment: entity
                    .equipment
                    .iter()
                    .filter_map(|(slot, stack)| {
                        Some((format!("{slot:?}").to_lowercase(), StackInfo::of(stack)?))
                    })
                    .collect(),
                item: None,
            }
        })
        .chain(game.non_living_store.entities().map(|(id, entity)| {
            LivingInfo {
                id,
                kind: bare(&entity.kind.to_string()),
                position: glam::DVec3::from(entity.position).to_array(),
                y_rot: entity.y_rot,
                variant: 0,
                variant_name: entity.painting.as_ref().map(|shape| bare(&shape.asset_id)),
                baby: false,
                glowing: entity.is_glowing(),
                crouching: false,
                sleeping: false,
                custom_name: None,
                villager: None,
                equipment: Vec::new(),
                item: entity
                    .item
                    .as_ref()
                    .map(|stack| crate::player::inventory::item_resource_name(stack.kind)),
            }
        }))
        .collect();
    let items = game
        .item_entity_store
        .items()
        .map(|(id, item)| ItemEntityInfo {
            id,
            item: item.item_name.clone(),
            count: item.count,
        })
        .collect();
    EntitiesInfo { living, items }
}

#[derive(Debug, Serialize)]
pub struct PlayerInfo {
    pub health: f32,
    pub food: u32,
    pub air: i32,
    pub level: i32,
    pub game_mode: u8,
    pub effects: Vec<&'static str>,
    pub max_health: Option<f64>,
    pub raining: bool,
    /// Whether the first-person hand is drawn.
    pub hand: bool,
    /// The dimension, e.g. `overworld`.
    pub dimension: String,
    pub day_time: u64,
    pub position: [f64; 3],
    /// Yaw and pitch, in degrees.
    pub rotation: [f32; 2],
    /// The kind of entity the camera follows, empty for the player's own view.
    pub spectating: String,
    /// The spectator view effect drawn, by its vanilla id, empty for none.
    pub post_effect: &'static str,
    pub using_item: bool,
    /// Gliding on an elytra.
    pub fall_flying: bool,
    /// The arm's swing is under way.
    pub swinging: bool,
}

pub fn player(game: &GameState) -> PlayerInfo {
    let player = &game.player;
    PlayerInfo {
        health: player.health,
        food: player.food,
        air: player.air_supply,
        level: player.experience_level,
        game_mode: player.game_mode,
        effects: player.effects.names().collect(),
        max_health: player
            .attributes
            .value(crate::attribute::AttributeKind::MaxHealth),
        raining: game.sky_state.rain_level > 0.0,
        hand: crate::app::phases::in_game::renders_first_person_hand(game),
        dimension: bare(&game.dimension),
        day_time: game.sky_state.day_time,
        position: [player.position.x, player.position.y, player.position.z],
        rotation: [player.look_dir.y_rot_deg(), player.look_dir.x_rot_deg()],
        spectating: game
            .spectated()
            .map_or_else(String::new, |e| bare(&e.entity_type.to_string())),
        post_effect: game
            .drawn_spectator_effect()
            .map_or("", |effect| effect.id()),
        using_item: game.interaction.is_using_item(),
        fall_flying: player.fall_flying,
        swinging: game.interaction.arm_swinging(),
    }
}

#[derive(Debug, Serialize)]
pub struct HudInfo {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub boss_bars: Vec<BossBarInfo>,
    pub tab_header: Option<String>,
    pub tab_footer: Option<String>,
    pub sidebar_title: Option<String>,
    /// Each row's name, then its number text after a space when it has one.
    pub sidebar: Vec<String>,
    /// The listed players, in the tab overlay's order.
    pub tab_list: Vec<TabEntryInfo>,
    pub chat_open: bool,
    /// The action bar while it shows.
    pub action_bar: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TabEntryInfo {
    pub name: String,
    pub game_mode: u8,
    pub latency: i32,
}

#[derive(Debug, Serialize)]
pub struct BossBarInfo {
    pub name: String,
    pub progress: f32,
}

pub fn hud(game: &GameState) -> HudInfo {
    use crate::ui::text::span_text;

    let shown = game.title.shown();
    let sidebar = game.scoreboard.sidebar();
    HudInfo {
        title: shown.map(|(title, _)| span_text(title)),
        subtitle: shown.and_then(|(_, subtitle)| subtitle).map(span_text),
        boss_bars: game
            .boss_bars
            .iter()
            .map(|bar| BossBarInfo {
                name: span_text(&bar.name),
                progress: bar.progress(),
            })
            .collect(),
        tab_header: game.tab_list.header.as_deref().map(span_text),
        tab_footer: game.tab_list.footer.as_deref().map(span_text),
        sidebar_title: sidebar.as_ref().map(|(title, _)| span_text(title)),
        sidebar: sidebar
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .map(|(name, number)| {
                let (name, number) = (span_text(&name), span_text(&number));
                if number.is_empty() {
                    name
                } else {
                    format!("{name} {number}")
                }
            })
            .collect(),
        tab_list: game
            .tab_list
            .sorted_listed(&game.scoreboard)
            .into_iter()
            .map(|player| TabEntryInfo {
                name: player.name.clone(),
                game_mode: player.game_mode,
                latency: player.latency,
            })
            .collect(),
        chat_open: game.chat.is_open(),
        action_bar: game.shown_action_bar().map(|(spans, _)| span_text(spans)),
    }
}

/// The block state name at `at`, e.g. `stone`; air when its chunk isn't
/// loaded.
pub fn block(game: &GameState, [x, y, z]: [i32; 3]) -> String {
    bare(
        game.block_registry
            .block_state_data(game.chunk_store.get_block_state(x, y, z))
            .id(),
    )
}

/// The biome the client stores at `at`, e.g. `swamp`.
pub fn biome(game: &GameState, [x, y, z]: [i32; 3]) -> String {
    let id = game.chunk_store.biome_id(x, y, z) as usize;
    crate::net::connection::biome_registry(&game.registries)
        .and_then(|registry| registry.map.get_index(id))
        .map_or_else(|| format!("#{id}"), |(name, _)| bare(&name.to_string()))
}

/// The type of the block entity the client stores at `at`, e.g. `sign`.
pub fn block_entity(game: &GameState, [x, y, z]: [i32; 3]) -> Option<String> {
    let stored = game
        .chunk_store
        .block_entities
        .get(&crate::position::BlockPos { x, y, z })?;
    Some(bare(&stored.kind.to_string()))
}

/// Vanilla `Entity.lookAt`'s yaw and pitch from `eye` to `at`, in degrees.
pub fn look_angles(eye: glam::DVec3, at: glam::DVec3) -> (f32, f32) {
    let d = at - eye;
    let horizontal = d.x.hypot(d.z);
    let y_rot = d.z.atan2(d.x).to_degrees() as f32 - 90.0;
    let x_rot = -d.y.atan2(horizontal).to_degrees() as f32;
    (y_rot, x_rot)
}

/// A registry name without the `minecraft:` namespace.
fn bare(name: &str) -> String {
    name.strip_prefix("minecraft:").unwrap_or(name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse_from_socket_lines() {
        let parse = |line| serde_json::from_str::<Command>(line).unwrap();
        assert_eq!(parse(r#"{"cmd":"status"}"#), Command::Status);
        assert_eq!(
            parse(r#"{"cmd":"chat","text":"/give @s stone"}"#),
            Command::Chat {
                text: "/give @s stone".into()
            }
        );
        assert_eq!(
            parse(r#"{"cmd":"click","slot":9,"op":{"swap":{"hotbar":40}}}"#),
            Command::Click(Click {
                slot: 9,
                op: ClickKind::Swap { hotbar: 40 }
            })
        );
        assert!(serde_json::from_str::<Command>(r#"{"cmd":"click","slot":9}"#).is_err());
    }
}
