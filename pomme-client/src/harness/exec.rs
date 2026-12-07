//! Runs one [`Command`] against the app, as its UI path would.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::protocol::{self, Command, CreativeSetSlot};
use crate::app::core::AppCore;
use crate::app::input::{Action, InputKey};
use crate::app::phases::AppPhase;

/// How long a requested screenshot may take to be written.
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(15);

pub enum Outcome {
    Done(Result<Value, String>),
    /// Answered once the screenshot at this path is written.
    Screenshot(PathBuf),
}

pub fn run(command: &Command, core: &mut AppCore, phase: &mut AppPhase) -> Outcome {
    if runs_anywhere(command) {
        return run_anywhere(command, core, phase);
    }
    let name = phase_name(phase);
    let AppPhase::InGame {
        gfx,
        connection,
        game,
        ..
    } = phase
    else {
        return Outcome::Done(Err(format!("not in game ({name})")));
    };
    Outcome::Done(match command {
        Command::Chat { text } => {
            connection.packet_tx.send_chat(text.clone());
            Ok(Value::Null)
        }
        Command::OpenInventory | Command::CloseMenu => {
            if *command == Command::OpenInventory {
                game.open_inventory();
            } else {
                game.close_inventory();
            }
            core.apply_cursor_grab(&gfx.window, Some(game));
            Ok(Value::Null)
        }
        Command::Click(click) => {
            if game.open_menu_id().is_none() {
                Err("no menu open".into())
            } else {
                crate::app::phases::in_game::send_container_clicks(
                    game,
                    connection,
                    &core.audio,
                    vec![click.operation()],
                );
                Ok(Value::Null)
            }
        }
        Command::CreativeSetSlot(CreativeSetSlot { slot, from }) => {
            let stack = game.player.inventory.slot(usize::from(*from)).clone();
            if crate::app::phases::in_game::set_creative_slot(game, connection, *slot, stack) {
                Ok(Value::Null)
            } else {
                Err("not in creative mode".into())
            }
        }
        Command::Inventory => to_value(protocol::inventory(game)),
        Command::Entities => to_value(protocol::entities(game)),
        Command::Player => to_value(protocol::player(game)),
        Command::Hud => to_value(protocol::hud(game)),
        Command::Sounds => to_value(core.audio.recent_sounds()),
        Command::Block { at } => Ok(json!(protocol::block(game, *at))),
        Command::Bind(bind) => bind_keys(core, bind),
        Command::Option(options) => set_options(core, options).inspect(|_| {
            if options.resource_pack.is_some() {
                crate::ui::menu::apply_resource_pack_options(core, &mut gfx.renderer, Some(game));
            }
        }),
        Command::HoldPackets { hold } => {
            game.hold_packets = *hold;
            Ok(Value::Null)
        }
        Command::Deterministic => {
            game.deterministic = true;
            game.block_light_flicker = 0.0;
            Ok(Value::Null)
        }
        Command::HideChat { hide } => {
            game.hide_chat = *hide;
            Ok(Value::Null)
        }
        Command::ChunkArenas(arenas) => {
            if gfx
                .renderer
                .set_chunk_arena_limits(arenas.vertices, arenas.max)
            {
                game.rebuild_meshes();
            }
            Ok(Value::Null)
        }
        Command::Hover(target) => hover(core, gfx, game, target),
        Command::Scroll { y } => {
            if game.gui_open() || game.options_from_game {
                core.input.on_menu_scroll_xy(0.0, *y);
                Ok(Value::Null)
            } else {
                Err("scroll needs a screen open".into())
            }
        }
        Command::LookAt { at } => {
            let eye = game.player.eye_pos();
            let (y_rot, x_rot) = protocol::look_angles(eye.into(), glam::DVec3::from_array(*at));
            let look = crate::entity::components::LookDirection::new(y_rot, x_rot);
            game.player.look_dir = look;
            gfx.renderer.reset_camera(eye, look);
            Ok(Value::Null)
        }
        Command::Advancements => Ok(json!(game.toasts.advancement_ids().collect::<Vec<_>>())),
        Command::ChatLog => Ok(json!(game.chat.message_texts().collect::<Vec<_>>())),
        _ => unreachable!("runs_anywhere lists the commands run_anywhere runs"),
    })
}

/// Whether `command` works outside a world too, on the menu: status, input
/// and screenshots.
pub fn runs_anywhere(command: &Command) -> bool {
    matches!(
        command,
        Command::Status
            | Command::Press(_)
            | Command::KeyDown(_)
            | Command::KeyUp(_)
            | Command::Focus { .. }
            | Command::Modifiers(_)
            | Command::Cursor { .. }
            | Command::CursorToButton { .. }
            | Command::Text { .. }
            | Command::MouseDown { .. }
            | Command::MouseUp { .. }
            | Command::Screenshot { .. }
    )
}

fn run_anywhere(command: &Command, core: &mut AppCore, phase: &mut AppPhase) -> Outcome {
    Outcome::Done(match command {
        Command::Status => Ok(json!(phase_name(phase))),
        Command::Press(press) => keyboard_key(&press.action, &press.key).map(|code| {
            // On the menu every key goes to the open screen.
            let to_screen = match phase {
                AppPhase::InGame { game, .. } => game.wants_text_input(),
                _ => true,
            };
            core.input.press_key(code, press.ctrl, to_screen);
            Value::Null
        }),
        Command::KeyDown(key) | Command::KeyUp(key) => {
            keyboard_key(&key.action, &key.key).map(|code| {
                let down = matches!(command, Command::KeyDown(_));
                core.input.hold_key(code, down, key.repeat);
                Value::Null
            })
        }
        Command::Focus { focused } => {
            crate::app::focus_changed(core, phase, *focused);
            Ok(Value::Null)
        }
        Command::Modifiers(modifiers) => {
            core.input.hold_harness_shift(modifiers.shift);
            Ok(Value::Null)
        }
        Command::Cursor { at } => phase
            .gfx_mut()
            .ok_or_else(|| "no window yet".to_owned())
            .map(|gfx| {
                let gs = gui_scale(core, gfx);
                core.input.on_cursor_moved(at[0] * gs, at[1] * gs);
                Value::Null
            }),
        Command::CursorToButton { label } => super::buttons::find(label)
            .ok_or_else(|| format!("no button {label:?} on screen"))
            .map(|[x, y, w, h]| {
                core.input.on_cursor_moved(x + w / 2.0, y + h / 2.0);
                Value::Null
            }),
        Command::Text { text } => {
            core.input.type_text(text.clone());
            Ok(Value::Null)
        }
        Command::MouseDown { button } | Command::MouseUp { button } => {
            let state = if matches!(command, Command::MouseDown { .. }) {
                winit::event::ElementState::Pressed
            } else {
                winit::event::ElementState::Released
            };
            core.input.harness_mouse_button((*button).into(), state);
            Ok(Value::Null)
        }
        Command::Screenshot { path, keep_chat } => {
            if !keep_chat && let AppPhase::InGame { game, .. } = phase {
                game.chat.clear_messages();
            }
            let Some(gfx) = phase.gfx_mut() else {
                return Outcome::Done(Err("no window yet".into()));
            };
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // A shot from an earlier run would read as this one written.
            let _ = std::fs::remove_file(path);
            gfx.renderer.request_screenshot_to(path.clone());
            return Outcome::Screenshot(path.clone());
        }
        _ => unreachable!("runs_anywhere lists the commands run here"),
    })
}

fn to_value(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// A requested screenshot's progress: `Some(Ok)` once `path` is written,
/// `Some(Err)` when it took too long since `asked`, `None` while pending.
pub fn screenshot_progress(
    phase: &mut AppPhase,
    path: &Path,
    asked: Instant,
) -> Option<Result<(), String>> {
    let saving = phase
        .gfx_mut()
        .is_none_or(|gfx| gfx.renderer.screenshot_saving());
    if !saving && path.exists() {
        Some(Ok(()))
    } else if asked.elapsed() > SCREENSHOT_TIMEOUT {
        Some(Err("screenshot never written".into()))
    } else {
        None
    }
}

pub fn phase_name(phase: &AppPhase) -> &'static str {
    match phase {
        AppPhase::Setup { .. } => "setup",
        AppPhase::InMenu { .. } => "menu",
        AppPhase::Connecting { .. } => "connecting",
        AppPhase::InGame { .. } => "in_game",
        AppPhase::SavingWorld { .. } => "saving",
    }
}

fn action(id: &str) -> Result<Action, String> {
    Action::from_id(id).ok_or_else(|| format!("no key binding {id}"))
}

fn input_key(id: &str) -> Result<InputKey, String> {
    InputKey::from_input_id(id).map_err(|e| e.to_string())
}

/// The keyboard key a binding `action` defaults to, or the physical `key`.
fn keyboard_key(
    action_id: &Option<String>,
    key: &Option<String>,
) -> Result<winit::keyboard::KeyCode, String> {
    match (action_id, key) {
        (Some(id), None) => action(id)?
            .default_key()
            .ok_or_else(|| format!("{id} has no default key")),
        (None, Some(id)) => match input_key(id)? {
            InputKey::Keyboard(code) => Ok(code),
            _ => Err(format!("{id} isn't a keyboard key")),
        },
        _ => Err("a key takes one of action or key".into()),
    }
}

fn bind_keys(core: &mut AppCore, bind: &protocol::Bind) -> Result<Value, String> {
    let action = action(&bind.action)?;
    match &bind.keys {
        Some(keys) => {
            let inputs = keys
                .iter()
                .map(|id| input_key(id))
                .collect::<Result<_, _>>()?;
            core.input.key_bindings.set(action, inputs);
        }
        None => core.input.key_bindings.reset(action),
    }
    Ok(Value::Null)
}

/// Sets options as their screen would, then saves them as it does closing.
fn set_options(core: &mut AppCore, options: &protocol::OptionSet) -> Result<Value, String> {
    if let Some(hand) = options.main_hand {
        core.menu
            .set_main_hand_right(hand == protocol::Hand::Right, &core.input.key_bindings);
    }
    if let Some(radius) = options.menu_background_blur {
        core.menu.set_menu_background_blurriness(radius);
    }
    if let Some(brightness) = options.brightness {
        core.menu.brightness = brightness.clamp(0.0, 1.0);
    }
    if let Some(pack) = &options.shader_pack {
        core.menu.shader_pack = (!pack.is_empty()).then(|| pack.clone());
    }
    if let Some(chunks) = options.render_distance {
        core.menu.render_distance = chunks.clamp(
            protocol::MIN_RENDER_DISTANCE,
            core.menu.render_distance_max(),
        );
    }
    if let Some(chunks) = options.distant_terrain {
        core.menu.set_distant_terrain(chunks);
    }
    if let Some(pack) = &options.resource_pack {
        let (name, enable) = match pack.strip_prefix('-') {
            Some(name) => (name, false),
            None => (pack.as_str(), true),
        };
        let location = format!("file/{name}");
        let id = core
            .resource_catalog()
            .available_packs()
            .find(|pack| pack.location().id == location)
            .map(|pack| pack.id().clone())
            .ok_or_else(|| format!("no resource pack {name} in resourcepacks/"))?;
        core.menu.toggle_resource_pack(id, enable);
    }
    if let Some(secs) = options.chunk_fade {
        core.menu.set_chunk_fade_secs(secs);
    }
    if let Some(show) = options.show_subtitles {
        core.menu.show_subtitles = show;
    }
    if let Some(limit) = options.inactivity_fps_limit {
        core.menu.inactivity_fps_limit = limit;
    }
    for (&part, &shown) in options.skin_parts.iter().flatten() {
        core.menu.set_model_part(part, shown);
    }
    if let Some(scale) = options.gui_scale {
        core.menu.gui_scale_setting = scale;
    }
    core.menu.save_options(&core.input.key_bindings);
    Ok(Value::Null)
}

/// The cursor over a creative item-tab cell, where the screen hit-tests it.
fn hover(
    core: &mut AppCore,
    gfx: &crate::app::phases::Gfx,
    game: &crate::app::phases::in_game::GameState,
    target: &protocol::Hover,
) -> Result<Value, String> {
    use crate::ui::creative_inventory::{CreativeTab, HoverTarget, slot_center};

    if !game.creative_inventory_open {
        return Err("hover needs the creative inventory open".into());
    }
    let cell = match (target.slot, target.catalog, &target.tab, target.trash) {
        (Some(slot), None, None, false) => HoverTarget::Hotbar(slot),
        (None, Some(cell), None, false) => HoverTarget::Catalog(cell),
        (None, None, Some(id), false) => HoverTarget::Tab(
            CreativeTab::from_id(id).ok_or_else(|| format!("no creative tab {id}"))?,
        ),
        (None, None, None, true) => HoverTarget::Trash,
        _ => return Err("hover takes one of slot, catalog, tab or trash".into()),
    };
    let w = gfx.renderer.screen_width() as f32;
    let h = gfx.renderer.screen_height() as f32;
    let (x, y) = slot_center(
        &game.creative_state,
        cell,
        target.offset,
        w,
        h,
        gui_scale(core, gfx),
    )?;
    core.input.on_cursor_moved(x, y);
    Ok(Value::Null)
}

fn gui_scale(core: &AppCore, gfx: &crate::app::phases::Gfx) -> f32 {
    let w = gfx.renderer.screen_width() as f32;
    let h = gfx.renderer.screen_height() as f32;
    core.menu.gui_scale(w, h)
}
