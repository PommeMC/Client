mod account;
mod bedrock_screen;
mod credits;
mod debug_options;
mod friends_screen;
pub(crate) mod helpers;
mod main_screen;
mod options;
pub(crate) use options::{apply_resource_pack_options, sync_resource_packs};
mod servers;
mod splash;
pub(crate) use splash::java_lines;
mod title_screen;
mod worlds;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use pomme_install::client::Channel;
use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;

use crate::app::core::DisplayMode;
#[cfg(test)]
use crate::app::input::ControlOptions;
use crate::app::input::{Action, KeyBindings};
use crate::audio::SoundCategory;
#[cfg(test)]
use crate::options::DISTANT_TERRAIN_STEPS;
pub use crate::options::{
    CHUNK_DETAIL_OFF, DEFAULT_MENU_BACKGROUND_BLURRINESS, MAX_FRAMERATE_UNLIMITED,
};
use crate::options::{
    DEFAULT_CHUNK_FADE, GameOptions, MAX_CHUNK_FADE, MAX_MENU_BACKGROUND_BLURRINESS,
    distant_terrain_chunks, distant_terrain_step,
};
use crate::renderer::pipelines::menu_overlay::{
    ICON_CHECK, ICON_CODE, ICON_COMMENT, ICON_DOWNLOAD, ICON_GEAR, ICON_GLOBE, ICON_LANGUAGE,
    ICON_LINK, ICON_PAINTBRUSH, ICON_RETRY, ICON_UNIVERSAL_ACCESS, ICON_USER, ICON_USERS,
    MenuElement, SpriteId, TooltipLine,
};
use crate::resources::ResourceManager;
use crate::resources::packs::{PackCompat, PackId};
#[cfg(test)]
use crate::ui::chat::ChatOptions;
use crate::ui::font::FontOptions;
use crate::ui::text_edit::{SystemClipboard, TextFieldState, TextInputEvent};

#[derive(Clone)]
struct ResourcePackRow {
    pub id: PackId,
    pub name: String,
    pub description: String,
    pub compat: PackCompat,
    pub is_server: bool,
    pub enabled: bool,
}

/// Vanilla `InactivityFpsLimit`: when the frame rate drops for an unattended
/// window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InactivityFpsLimit {
    Minimized,
    #[default]
    Afk,
}

impl InactivityFpsLimit {
    fn cycle(self) -> Self {
        match self {
            Self::Minimized => Self::Afk,
            Self::Afk => Self::Minimized,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Minimized => "Minimized",
            Self::Afk => "AFK",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Minimized => "Limits framerate only when the game window is minimized.",
            Self::Afk => {
                "Limits framerate to 30 when the game is not getting any player input for more \
                 than a minute. Further limits it to 10 after 9 more minutes."
            }
        }
    }
}

pub const DEFAULT_CHUNK_FADE_MS: u32 = chunk_fade_ms(DEFAULT_CHUNK_FADE);

const fn chunk_fade_ms(twentieths: u8) -> u32 {
    twentieths as u32 * 50
}

/// Vanilla's `OptionInstance.UnitDouble` range, for sliders an out-of-range
/// options.json would otherwise feed straight into a render or input curve.
fn unit_range(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

/// The chunk detail the options hold, which a headless run meshes with as the
/// window would.
pub(crate) fn saved_chunk_detail(game_dir: &Path) -> u32 {
    load_settings(game_dir).chunk_detail
}

fn load_settings(game_dir: &Path) -> GameOptions {
    let path = game_dir.join("options.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_settings(game_dir: &Path, settings: &GameOptions) -> std::io::Result<()> {
    let path = game_dir.join("options.json");
    let result = serde_json::to_string_pretty(settings)
        .map_err(std::io::Error::other)
        .and_then(|json| crate::util::write_atomic(&path, json.as_bytes()));
    if let Err(error) = &result {
        tracing::warn!("Failed to save options to {}: {error}", path.display());
    }
    result
}

use helpers::*;
use servers::TextTarget;

use super::common;
use super::common::WHITE;
use super::friends::{self, ActionError, FaceCache, FriendsData};
use super::server_list::{
    Compat, JoinedServer, PingGeneration, PingResults, PingState, ServerEntry, ServerList,
    ServerPackStatus, default_server_name, is_valid_address, ping_all_servers,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanoramaTheme {
    Pomme,
    Java,
    Bedrock,
}

impl PanoramaTheme {
    pub fn to_u8(self) -> u8 {
        match self {
            Self::Pomme => 0,
            Self::Java => 1,
            Self::Bedrock => 2,
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Pomme,
            2 => Self::Bedrock,
            _ => Self::Java,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FriendTab {
    Friends,
    Requests,
}

struct ThemeTransition {
    start: Instant,
    target: PanoramaTheme,
    reloaded: bool,
    open_start: Option<Instant>,
}

const CLOSE_DURATION: f32 = 0.5;
const OPEN_DURATION: f32 = 0.5;
const STRIP_COUNT: usize = 14;

pub enum MenuAction {
    None,
    Connect {
        server: JoinedServer,
        username: String,
        /// From the entry's ping, when joining out of the server list.
        protocol: Option<i32>,
    },
    ChangeTheme(PanoramaTheme),
    /// Signed in (`Some`) or out (`None`) from the account screen;
    /// `by_player` unless it's the stored account restored at launch.
    Account {
        account: Option<pomme_auth::AuthAccount>,
        by_player: bool,
    },
    /// Open the singleplayer world in this save folder.
    PlayWorld {
        folder: String,
    },
    Quit,
}

pub struct MainMenuResult {
    pub elements: Vec<MenuElement>,
    pub action: MenuAction,
    // TODO: vanilla `AbstractWidget.handleCursor` wants NOT_ALLOWED over a
    // hovered inactive widget; one bool only says pointer or arrow.
    pub cursor_pointer: bool,
    pub clicked_button: bool,
}

#[derive(Default)]
pub struct MenuInput {
    /// Dedicated Key Binds capture; ordinary menu input is neutral in this
    /// mode.
    pub binding_capture: bool,
    pub binding_presses: Vec<crate::app::input::InputKey>,
    pub cursor: (f32, f32),
    pub clicked: bool,
    pub mouse_held: bool,
    /// Ordered key/char events for the focused text field, mirroring vanilla's
    /// `keyPressed` + `charTyped` pair (drained once per frame in
    /// `build_menu_input`).
    pub events: Vec<TextInputEvent>,
    /// Shift held this frame, for Shift+Tab reverse focus and shift-click
    /// select.
    pub shift: bool,
    pub enter: bool,
    pub escape: bool,
    pub tab: bool,
    pub f5: bool,
    /// Net DPad Right minus Left this frame: one step on the press edge, then
    /// auto-repeat. Folded into `arrow_steps`.
    pub gamepad_steps: i32,
    pub scroll_delta: f32,
    /// Seconds since the last frame, clamped against stalls by the app loop.
    /// Only the credits roll accumulates a delta; the other menu animations
    /// time off an anchor `Instant`.
    pub dt: f32,
    /// `CREDITS_KEY_*` masks of the roll's keys. `pressed` carries OS key
    /// repeats, as vanilla's `KeyboardHandler` routes those to `keyPressed`.
    pub credits_keys_down: u8,
    pub credits_keys_pressed: u8,
}

/// `WinScreen.direction`.
pub const CREDITS_KEY_UP: u8 = 1 << 0;
/// `WinScreen.speedupActive`.
pub const CREDITS_KEY_SPACE: u8 = 1 << 1;
/// `WinScreen.speedupModifiers` holds keys 341 / 345, the two Control keys,
/// and counts them.
pub const CREDITS_KEY_CTRL_L: u8 = 1 << 2;
pub const CREDITS_KEY_CTRL_R: u8 = 1 << 3;

impl MenuInput {
    /// Neutral input: builds a screen for its visuals only, with no hover,
    /// click or key state.
    pub fn backdrop() -> Self {
        Self {
            binding_capture: false,
            binding_presses: Vec::new(),
            cursor: (-1.0, -1.0),
            clicked: false,
            mouse_held: false,
            events: Vec::new(),
            shift: false,
            enter: false,
            escape: false,
            tab: false,
            f5: false,
            gamepad_steps: 0,
            scroll_delta: 0.0,
            dt: 0.0,
            credits_keys_down: 0,
            credits_keys_pressed: 0,
        }
    }

    /// `InputWithModifiers.isSelection`: Enter / NumpadEnter (folded into
    /// `enter`) or Space with no modifiers activates the focused widget.
    pub fn activate(&self) -> bool {
        self.enter
            || self.events.iter().any(|e| {
                matches!(
                    e,
                    TextInputEvent::Key { code: KeyCode::Space, mods }
                        if !mods.ctrl && !mods.alt && !mods.super_key && !mods.shift
                )
            })
    }

    /// Net Right minus Left this frame: arrow-key presses with their OS
    /// repeats, plus the DPad's edge-and-repeat steps
    /// (`AbstractSliderButton.keyPressed`).
    pub fn arrow_steps(&self) -> i32 {
        let keys: i32 = self
            .events
            .iter()
            .map(|e| match e {
                TextInputEvent::Key {
                    code: KeyCode::ArrowRight,
                    ..
                } => 1,
                TextInputEvent::Key {
                    code: KeyCode::ArrowLeft,
                    ..
                } => -1,
                _ => 0,
            })
            .sum();
        keys + self.gamepad_steps
    }
}

/// Vanilla `HeaderAndFooterLayout.DEFAULT_HEADER_AND_FOOTER_HEIGHT`.
const HEADER_FOOTER_H: f32 = 33.0;
const ENTRY_H: f32 = 36.0;
/// `ServerSelectionList` and `WorldSelectionList`'s fill behind a hovered
/// entry's icon.
const ICON_HOVER_FILL: u32 = 0xA090_9090;
/// Inset (GUI units) keeping server-list entry content off the raw row edges.
const SERVER_ENTRY_PAD: f32 = 2.0;
const ROW_W: f32 = 305.0;
const FORM_W: f32 = 200.0;
const BTN_GAP: f32 = 4.0;
const TOP_BTN_W: f32 = 100.0;
const BOT_BTN_W: f32 = 74.0;
const SEP_H: f32 = 2.0;
const FIELD_H: f32 = 20.0;
/// Text a field can show: its width less the 4-unit padding on each side.
const FIELD_TEXT_PAD: f32 = 8.0;

const COL_DIM: [f32; 4] = [0.55, 0.57, 0.69, 1.0];
const COL_DARK_DIM: [f32; 4] = [0.4, 0.42, 0.52, 1.0];
const COL_RED: [f32; 4] = [0.88, 0.25, 0.32, 1.0];
const COL_SEP: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
/// Tint of the "Pomme" wordmark, on the title screen and in the credits roll.
const COL_WORDMARK: [f32; 4] = [0.94, 0.96, 0.99, 0.95];

const DOUBLE_CLICK_MS: u128 = 400;

/// What vanilla `DisconnectedScreen` is built with: its title, the reason,
/// and its button's text and target, which don't always agree (a lost
/// singleplayer connection says "Back to Server List" and opens the title
/// screen).
// TODO: with multiplayer disabled (`allowsMultiplayer`) the button is
// `gui.toTitle` and opens the title screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disconnection {
    title: &'static str,
    reason: String,
    button: &'static str,
    back: DisconnectBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisconnectBack {
    Title,
    ServerList,
    WorldList,
}

impl DisconnectBack {
    fn screen(self) -> Screen {
        match self {
            Self::Title => Screen::Main,
            Self::ServerList => Screen::ServerList,
            Self::WorldList => Screen::WorldList,
        }
    }
}

/// `gui.toMenu`, `DisconnectedScreen`'s default button.
const TO_SERVER_LIST: &str = "Back to Server List";

impl Disconnection {
    /// `ConnectScreen` and the login listener: `connect.failed`, back to the
    /// screen the connection started from.
    // TODO: a quick play connection's `quickplay.error.title`, back to the
    // title screen.
    pub fn connect_failed(reason: String, singleplayer: bool) -> Self {
        Self::server("Failed to connect to the server", reason, singleplayer)
    }

    /// `ClientCommonPacketListenerImpl.createDisconnectScreen`:
    /// `disconnect.lost`, back to the server list when there was a server
    /// entry, else the title screen.
    pub fn lost(reason: String, singleplayer: bool) -> Self {
        Self::server("Connection Lost", reason, singleplayer)
    }

    fn server(title: &'static str, reason: String, singleplayer: bool) -> Self {
        Self {
            title,
            reason,
            button: TO_SERVER_LIST,
            back: if singleplayer {
                DisconnectBack::Title
            } else {
                DisconnectBack::ServerList
            },
        }
    }

    /// A world that couldn't be opened, `gui.toWorld` back to the world
    /// list: `QuickPlay.joinSingleplayerWorld`'s screen for a quick play
    /// launch, else titled `selectWorld.access_failure`.
    // TODO: vanilla shows a world picked from the list failing as a toast
    // of that title over the world list, not a screen.
    pub fn world(reason: String, quick_play: bool) -> Self {
        Self {
            title: if quick_play {
                "Failed to Quick Play"
            } else {
                "Failed to access world"
            },
            reason,
            button: "Back to World List",
            back: DisconnectBack::WorldList,
        }
    }
}

enum Screen {
    Main,
    Account,
    ServerList,
    WorldList,
    CreateWorld,
    EditWorld(String),
    ConfirmDeleteWorld(String),
    Friends,
    ConfirmDelete(usize),
    DirectConnect,
    AddServer,
    EditServer(usize),
    Disconnected(Disconnection),
    Options,
    OptionsOnline,
    OptionsVideo,
    /// Pomme's own settings and their category screens (Pomme-only).
    OptionsPomme,
    OptionsPommePerformance,
    OptionsPommeShaders,
    OptionsPommeUpdates,
    OptionsSkinCustomization,
    OptionsMusicSounds,
    OptionsControls,
    OptionsMouse,
    OptionsKeybinds,
    OptionsLanguage,
    OptionsFontSettings,
    OptionsChatSettings,
    OptionsResourcePacks,
    OptionsAccessibility,
    OptionsTelemetry,
    OptionsCredits,
    CreditsRoll,
    DebugOptions,
}

impl Screen {
    fn clone_screen(&self) -> Self {
        match self {
            Self::Main => Self::Main,
            Self::Friends => Self::Friends,
            Self::Account => Self::Account,
            Self::Options => Self::Options,
            Self::OptionsOnline => Self::OptionsOnline,
            Self::OptionsVideo => Self::OptionsVideo,
            Self::OptionsPomme => Self::OptionsPomme,
            Self::OptionsPommePerformance => Self::OptionsPommePerformance,
            Self::OptionsPommeShaders => Self::OptionsPommeShaders,
            Self::OptionsPommeUpdates => Self::OptionsPommeUpdates,
            Self::OptionsSkinCustomization => Self::OptionsSkinCustomization,
            Self::OptionsMusicSounds => Self::OptionsMusicSounds,
            Self::OptionsControls => Self::OptionsControls,
            Self::OptionsMouse => Self::OptionsMouse,
            Self::OptionsKeybinds => Self::OptionsKeybinds,
            Self::OptionsLanguage => Self::OptionsLanguage,
            Self::OptionsFontSettings => Self::OptionsFontSettings,
            Self::OptionsChatSettings => Self::OptionsChatSettings,
            Self::OptionsResourcePacks => Self::OptionsResourcePacks,
            Self::OptionsAccessibility => Self::OptionsAccessibility,
            Self::OptionsTelemetry => Self::OptionsTelemetry,
            Self::OptionsCredits => Self::OptionsCredits,
            Self::CreditsRoll => Self::CreditsRoll,
            Self::DebugOptions => Self::DebugOptions,
            Self::ServerList => Self::ServerList,
            Self::WorldList => Self::WorldList,
            Self::CreateWorld => Self::CreateWorld,
            Self::EditWorld(f) => Self::EditWorld(f.clone()),
            Self::ConfirmDeleteWorld(f) => Self::ConfirmDeleteWorld(f.clone()),
            Self::DirectConnect => Self::DirectConnect,
            Self::AddServer => Self::AddServer,
            Self::ConfirmDelete(i) => Self::ConfirmDelete(*i),
            Self::EditServer(i) => Self::EditServer(*i),
            Self::Disconnected(d) => Self::Disconnected(d.clone()),
        }
    }
}

/// Returns true once `count` has held steady for 500ms since it last changed —
/// debounces favicon / friend-face atlas rebuilds.
fn atlas_dirty(count: usize, last: &mut usize, since: &mut Option<Instant>) -> bool {
    if count != *last {
        *last = count;
        *since = Some(Instant::now());
        false
    } else if let Some(t) = *since {
        if t.elapsed().as_millis() >= 500 {
            *since = None;
            true
        } else {
            false
        }
    } else {
        false
    }
}

/// The skin customization options the server is told about: which model
/// parts show, and the main hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkinOptions {
    pub cape: bool,
    pub jacket: bool,
    pub left_sleeve: bool,
    pub right_sleeve: bool,
    pub left_pants: bool,
    pub right_pants: bool,
    pub hat: bool,
    pub main_hand_right: bool,
}

impl SkinOptions {
    /// The `PlayerModelPart` mask of the parts shown.
    pub fn model_parts(self) -> u8 {
        use crate::player::PlayerModelPart::*;
        [
            (Cape, self.cape),
            (Jacket, self.jacket),
            (LeftSleeve, self.left_sleeve),
            (RightSleeve, self.right_sleeve),
            (LeftPantsLeg, self.left_pants),
            (RightPantsLeg, self.right_pants),
            (Hat, self.hat),
        ]
        .into_iter()
        .filter(|&(_, shown)| shown)
        .fold(0, |mask, (part, _)| mask | part.mask())
    }
}

#[cfg(test)]
mod skin_options_tests {
    use super::SkinOptions;

    #[test]
    fn model_parts_set_vanillas_bits() {
        assert_eq!(SkinOptions::default().model_parts(), 0x7f);
        let none = SkinOptions {
            cape: false,
            jacket: false,
            left_sleeve: false,
            right_sleeve: false,
            left_pants: false,
            right_pants: false,
            hat: false,
            ..SkinOptions::default()
        };
        assert_eq!(none.model_parts(), 0);
        let hat_and_left_sleeve = SkinOptions {
            left_sleeve: true,
            hat: true,
            ..none
        };
        assert_eq!(hat_and_left_sleeve.model_parts(), 0b100_0100);
    }
}

impl Default for SkinOptions {
    fn default() -> Self {
        Self {
            cape: true,
            jacket: true,
            left_sleeve: true,
            right_sleeve: true,
            left_pants: true,
            right_pants: true,
            hat: true,
            main_hand_right: true,
        }
    }
}

pub struct MainMenu {
    action_binding: Option<Action>,
    username: String,
    version: String,
    screen: Screen,
    server_list: ServerList,
    selected_server: Option<usize>,
    world_list: crate::ui::world_list::WorldList,
    /// Keyed by folder name, not row index: filtering rebuilds the rows every
    /// frame, so an index would follow the filter rather than the world.
    selected_world: Option<String>,
    world_search: TextFieldState,
    world_name: TextFieldState,
    world_seed: TextFieldState,
    create: worlds::CreateWorldState,
    saves_dir: PathBuf,
    edit_name: TextFieldState,
    edit_address: TextFieldState,
    /// The add or edit server screen's `CycleButton`.
    edit_pack_status: ServerPackStatus,
    ping_results: PingResults,
    ping_generation: PingGeneration,
    access_token: Option<String>,
    friends_data: FriendsData,
    face_cache: FaceCache,
    last_face_count: usize,
    face_dirty_since: Option<Instant>,
    friend_tab: FriendTab,
    add_friend_name: TextFieldState,
    action_error: ActionError,
    pending_remove: Option<(String, String)>,
    account_store: Arc<dyn pomme_auth::SecretStore>,
    sign_in: Arc<parking_lot::RwLock<account::SignIn>>,
    sign_in_task: Option<tokio::task::JoinHandle<()>>,
    /// The newest sign-in attempt; see `SignInProgress`.
    sign_in_attempt: Arc<std::sync::atomic::AtomicU64>,
    /// No launcher passed an account, so the menu is behind sign-in.
    account_required: bool,
    rt: Arc<tokio::runtime::Runtime>,
    links_open: bool,
    theme_open: bool,
    /// The open title-screen dropdown's list as last drawn, which the
    /// buttons under it don't see the cursor through.
    dropdown_rect: Option<[f32; 4]>,
    /// Return target for Language/Accessibility, which open from both the
    /// title-screen icon row and the Options grid, and for Chat Settings,
    /// which also open from chat.
    settings_back: Screen,
    transition: Option<ThemeTransition>,
    /// Where `pomme_install::bedrock` installs the Bedrock theme's files.
    bedrock_dir: PathBuf,
    bedrock: Arc<parking_lot::Mutex<BedrockDownload>>,
    /// Bedrock was the last theme picked, so its download switches to it.
    bedrock_pending: bool,
    /// Where the Bedrock title screen last placed its skin model.
    bedrock_skin: Option<crate::renderer::MenuSkin>,
    /// The signed-in player's undashed UUID, whose face the Bedrock Profile
    /// button shows.
    player_face: Option<String>,
    scroll_offset: f32,
    /// The cursor's last y while a list's scrollbar is held.
    scrollbar_drag: Option<f32>,
    /// The furthest the open draggable list scrolls.
    #[cfg(feature = "test-harness")]
    scroll_max: f32,
    /// Which text field of the current form has keyboard focus (index within
    /// the form). Separate from `focus` (button/widget focus ring).
    focused_field: Option<u8>,
    last_field_click_time: Instant,
    last_field_click: Option<u8>,
    /// Ctrl+Z history per field index (pomme extra; vanilla EditBox has none).
    field_undo_stack: Vec<(u8, String)>,
    /// Keyboard focus index into the current screen's focusable widgets
    /// (buttons and sliders). `focusable_count` records how many the last
    /// frame built, so Tab can wrap before the count for this frame is known.
    focus: Option<usize>,
    focusable_count: usize,
    /// Bumped by `set_screen`, so a frame that swapped screens mid-build
    /// doesn't write its focus into the new screen.
    screen_gen: u32,
    last_click_time: Instant,
    /// Steady clock for label scroll animation.
    created: Instant,
    credits_roll: crate::ui::credits_roll::CreditsRoll,
    last_click_index: Option<usize>,
    /// Persisted settings. Server limits and the debug overlay have separate
    /// lifetimes.
    pub options: GameOptions,
    /// Server-announced view distance cap; 0 when unknown (slider runs 2..32).
    pub server_render_distance: u32,
    pub debug_entries: crate::ui::debug_entries::DebugEntries,
    pub shader_packs_dir: PathBuf,
    /// `AbstractSliderButton.canChangeValue` for the focused slider: armed
    /// when focus lands on it, toggled by Enter/Space, gates Left/Right.
    slider_can_change_value: bool,
    active_slider: Option<crate::options::OptionId>,
    settings_dir: PathBuf,
    /// Set by slider drags, written by `flush_settings`.
    settings_dirty: bool,
    /// The options were saved, so the game should broadcast them.
    options_saved: bool,
    bench_render_distance: crate::benchmark::BenchRenderDistance,
    /// `SplashManager`'s list, replaced on every resource reload.
    splashes: Vec<String>,
    /// The title screen's splash line. `None` renders nothing.
    pub splash: Option<String>,
    menu_open_time: Option<Instant>,
    last_favicon_count: usize,
    favicon_dirty_since: Option<Instant>,
    active_packs: Vec<ResourcePackRow>,
    available_packs: Vec<ResourcePackRow>,
    resource_completion_revision: u64,
    asset_reload_revision: u64,
    pub packs_dir: PathBuf,
    pack_toggle: Option<(PackId, bool)>,
    rescan_packs: bool,
    reload_assets: bool,
    /// Set by a Font Settings toggle, applied by `AppCore::apply_font_options`.
    pub reload_fonts: bool,
    pack_search: TextFieldState,
    debug_search: TextFieldState,
}

/// Vanilla EditBox max lengths (UTF-16 units): server name uses the EditBox
/// default (`EditBox.maxLength = 32`), the address is `128` per
/// `ManageServerScreen`/`DirectJoinServerScreen`. Friend name has no vanilla
/// analog, so cap at a Minecraft username length.
const MAX_NAME: usize = 32;
const MAX_ADDRESS: usize = 128;
const MAX_FRIEND: usize = 16;
const MAX_SEARCH: usize = 128;

impl MainMenu {
    pub fn new(
        game_dir: &Path,
        bedrock_dir: PathBuf,
        rt: Arc<tokio::runtime::Runtime>,
        username: String,
        version: String,
        access_token: Option<String>,
        key_bindings: &mut KeyBindings,
    ) -> Self {
        let server_list = ServerList::load(game_dir);
        let saves_dir = crate::ui::world_list::saves_dir(game_dir);
        // Servers ping lazily as their rows draw (build_server_list), not at
        // boot.
        let ping_results: PingResults = Default::default();
        let mut settings = load_settings(game_dir);
        *key_bindings = settings.key_bindings.clone();
        for value in [
            &mut settings.damage_tilt_strength,
            &mut settings.brightness,
            &mut settings.sensitivity,
        ] {
            *value = unit_range(*value);
        }
        settings.menu_background_blurriness = settings
            .menu_background_blurriness
            .min(MAX_MENU_BACKGROUND_BLURRINESS);
        settings.chat_options = settings.chat_options.sanitized();
        settings.distant_terrain =
            distant_terrain_chunks(distant_terrain_step(settings.distant_terrain));
        settings.controls = settings.controls.sanitized();
        settings.chunk_fade = settings.chunk_fade.min(MAX_CHUNK_FADE);
        let mut menu = Self {
            action_binding: None,
            username,
            version,
            screen: Screen::Main,
            server_list,
            selected_server: None,
            world_list: crate::ui::world_list::WorldList::scan(&saves_dir),
            selected_world: None,
            world_search: TextFieldState::new(MAX_SEARCH),
            world_name: TextFieldState::new(MAX_NAME),
            world_seed: TextFieldState::new(MAX_NAME),
            create: worlds::CreateWorldState::default(),
            saves_dir,
            edit_name: TextFieldState::new(MAX_NAME),
            edit_address: TextFieldState::new(MAX_ADDRESS),
            edit_pack_status: ServerPackStatus::default(),
            ping_results,
            ping_generation: Default::default(),
            access_token,
            friends_data: Default::default(),
            face_cache: Default::default(),
            last_face_count: 0,
            face_dirty_since: None,
            friend_tab: FriendTab::Friends,
            add_friend_name: TextFieldState::new(MAX_FRIEND),
            action_error: Default::default(),
            pending_remove: None,
            account_store: Arc::from(crate::account::store(game_dir)),
            sign_in: Default::default(),
            sign_in_task: None,
            sign_in_attempt: Default::default(),
            account_required: false,
            rt,
            links_open: false,
            theme_open: false,
            dropdown_rect: None,
            settings_back: Screen::Options,
            transition: None,
            bedrock_dir,
            bedrock: Arc::new(parking_lot::Mutex::new(BedrockDownload::Idle)),
            bedrock_pending: false,
            bedrock_skin: None,
            player_face: None,
            scroll_offset: 0.0,
            scrollbar_drag: None,
            #[cfg(feature = "test-harness")]
            scroll_max: 0.0,
            focused_field: None,
            last_field_click_time: Instant::now(),
            last_field_click: None,
            field_undo_stack: Vec::new(),
            focus: None,
            focusable_count: 0,
            screen_gen: 0,
            last_click_time: Instant::now(),
            created: Instant::now(),
            credits_roll: crate::ui::credits_roll::CreditsRoll::new(false, 0.0),
            last_click_index: None,
            options: settings,
            server_render_distance: 0,
            debug_entries: crate::ui::debug_entries::DebugEntries::load(game_dir),
            shader_packs_dir: game_dir.join("shaderpacks"),
            slider_can_change_value: true,
            active_slider: None,
            settings_dir: game_dir.to_path_buf(),
            settings_dirty: false,
            options_saved: false,
            bench_render_distance: Default::default(),
            splashes: Vec::new(),
            splash: None,
            menu_open_time: None,
            last_favicon_count: 0,
            favicon_dirty_since: None,
            active_packs: Vec::new(),
            available_packs: Vec::new(),
            resource_completion_revision: 0,
            asset_reload_revision: 0,
            packs_dir: game_dir.join("resourcepacks"),
            pack_toggle: None,
            rescan_packs: false,
            reload_assets: false,
            reload_fonts: false,
            pack_search: TextFieldState::new(MAX_SEARCH),
            debug_search: TextFieldState::new(MAX_SEARCH),
        };
        // Saved on Bedrock but its files are gone: start on Default and pick
        // Bedrock again, which downloads them and then switches.
        if menu.options.theme == PanoramaTheme::Bedrock && !menu.bedrock_installed() {
            menu.options.theme = PanoramaTheme::Java;
            menu.pick_theme(PanoramaTheme::Bedrock);
        }
        menu
    }

    /// Chat Settings opened from chat; leaving them leaves the menu, back to
    /// the chat screen that opened them.
    pub fn open_chat_settings(&mut self, key_bindings: &KeyBindings) {
        self.settings_back = Screen::Main;
        self.set_screen(Screen::OptionsChatSettings, key_bindings);
    }

    pub fn binding_capture_active(&self) -> bool {
        matches!(self.screen, Screen::OptionsKeybinds) && self.action_binding.is_some()
    }

    pub fn end_binding_capture(&mut self) {
        self.action_binding = None;
    }

    fn set_screen(&mut self, screen: Screen, key_bindings: &KeyBindings) {
        self.screen_removed(self.is_options_screen(), key_bindings);
        // Vanilla opens Key Binds with a fresh list and returns to Controls's
        // own; neither should inherit the other's offset.
        if matches!(screen, Screen::OptionsKeybinds)
            || matches!(self.screen, Screen::OptionsKeybinds)
        {
            self.scroll_offset = 0.0;
        }
        self.scrollbar_drag = None;
        self.screen = screen;
        self.end_binding_capture();
        self.focused_field = None;
        self.focus = None;
        self.screen_gen += 1;
        self.slider_can_change_value = true;
        self.active_slider = None;
        self.focusable_count = 0;
        self.last_field_click = None;
        self.field_undo_stack.clear();
        // Favicons and friend faces share one GPU atlas; force a rebuild on
        // screen change so the correct set loads for the screen we're entering.
        self.last_favicon_count = usize::MAX;
        self.favicon_dirty_since = None;
        self.last_face_count = usize::MAX;
        self.face_dirty_since = None;
    }

    /// FOV-effect scale used by the camera: the stored slider fraction squared
    /// (vanilla `fovEffectScale` xmaps the slider position through
    /// `Mth::square`).
    pub fn fov_effect(&self) -> f32 {
        self.options.fov_effect_scale * self.options.fov_effect_scale
    }

    /// The player whose skin the title screen shows, `None` without a
    /// profile. Starts fetching their face for the Bedrock Profile button.
    pub(crate) fn set_player_face(&mut self, uuid: Option<&uuid::Uuid>) {
        self.player_face = uuid.map(|uuid| uuid.simple().to_string());
        if let Some(uuid) = &self.player_face {
            friends::fetch_face(&self.rt, uuid.clone(), &self.face_cache);
        }
    }

    /// The account the menu shows and joins with.
    pub(crate) fn set_account(
        &mut self,
        username: String,
        access_token: Option<String>,
        key_bindings: &KeyBindings,
    ) {
        self.username = username;
        self.access_token = access_token;
        if self.account_gated() {
            self.set_screen(Screen::Account, key_bindings);
        }
    }

    /// Sign-in is required and nobody is signed in yet.
    pub(crate) fn account_gated(&self) -> bool {
        self.account_required && self.access_token.is_none()
    }

    /// Puts the menu behind sign-in: with no account, it opens on the
    /// account screen and only Sign In or Quit leave it.
    pub(crate) fn require_account(&mut self, key_bindings: &KeyBindings) {
        self.account_required = true;
        if self.account_gated() {
            self.set_screen(Screen::Account, key_bindings);
        }
    }

    /// A form's text field has keyboard focus.
    #[cfg(mobile)]
    pub(crate) fn text_field_focused(&self) -> bool {
        self.focused_field.is_some()
    }

    pub(crate) fn gui_scale(&self, screen_w: f32, screen_h: f32) -> f32 {
        crate::ui::hud::gui_scale(
            screen_w,
            screen_h,
            self.options.gui_scale_setting,
            self.options.force_unicode_font,
        )
    }

    pub(crate) fn font_options(&self) -> FontOptions {
        FontOptions {
            uniform: self.options.force_unicode_font,
            japanese_variants: self.options.japanese_glyph_variants,
        }
    }

    /// Per-category volumes for the audio engine, indexed by `SoundCategory`;
    /// the exhaustive match keeps a new category from compiling without a
    /// slider.
    pub fn category_volumes(&self) -> [f32; SoundCategory::COUNT] {
        std::array::from_fn(|index| match SoundCategory::from_index(index as u8) {
            SoundCategory::Master => self.options.master_volume,
            SoundCategory::Music => self.options.music_volume,
            SoundCategory::Records => self.options.jukebox_volume,
            SoundCategory::Weather => self.options.weather_volume,
            SoundCategory::Blocks => self.options.blocks_volume,
            SoundCategory::Hostile => self.options.hostile_volume,
            SoundCategory::Neutral => self.options.friendly_volume,
            SoundCategory::Players => self.options.players_volume,
            SoundCategory::Ambient => self.options.ambient_volume,
            SoundCategory::Voice => self.options.voice_volume,
            SoundCategory::Ui => self.options.ui_volume,
        })
    }

    pub fn set_bench_render_distance(&mut self, rd: u32) {
        self.bench_render_distance
            .set(&mut self.options.render_distance, rd);
    }

    pub fn restore_bench_render_distance(&mut self) -> Option<u32> {
        self.bench_render_distance
            .restore(&mut self.options.render_distance)
    }

    /// Writes pending slider changes, vanilla `OptionsSubScreen.removed()`.
    /// Vanilla `Options.save`: writes the settings, then the game broadcasts
    /// the client information.
    pub(crate) fn save_options(&mut self, key_bindings: &KeyBindings) {
        self.flush_settings(key_bindings);
        self.options_saved = true;
    }

    /// The closing screen's `removed()`: an options screen saves
    /// ([`Self::save_options`]), any other writes what's pending.
    pub fn screen_removed(&mut self, options_screen: bool, key_bindings: &KeyBindings) {
        if options_screen {
            self.save_options(key_bindings);
        } else {
            self.flush_settings(key_bindings);
        }
    }

    pub fn take_options_saved(&mut self) -> bool {
        std::mem::take(&mut self.options_saved)
    }

    pub fn flush_settings(&mut self, key_bindings: &KeyBindings) {
        if self.settings_dirty {
            self.save_settings(key_bindings);
        }
    }

    fn save_settings(&mut self, key_bindings: &KeyBindings) {
        self.options.key_bindings.clone_from(key_bindings);
        // During benchmarks, persist the player's distance without changing
        // the distance in use by the running benchmark.
        let saved = self
            .bench_render_distance
            .saved()
            .map(|render_distance| GameOptions {
                render_distance,
                ..self.options.clone()
            });
        // A failed write stays dirty so the next screen change retries it.
        self.settings_dirty =
            save_settings(&self.settings_dir, saved.as_ref().unwrap_or(&self.options)).is_err();
    }

    pub fn set_display_mode(&mut self, display_mode: DisplayMode, key_bindings: &KeyBindings) {
        self.options.display_mode = display_mode;
        self.save_settings(key_bindings);
    }

    /// Where the open draggable list is scrolled: `top`, `end` or `middle`.
    #[cfg(feature = "test-harness")]
    pub fn list_scroll(&self) -> &'static str {
        if self.scroll_offset <= 0.0 {
            "top"
        } else if self.scroll_offset >= self.scroll_max {
            "end"
        } else {
            "middle"
        }
    }

    pub fn main_hand_right(&self) -> bool {
        self.options.skin_main_hand_right
    }

    pub fn skin_options(&self) -> SkinOptions {
        SkinOptions {
            cape: self.options.skin_cape,
            jacket: self.options.skin_jacket,
            left_sleeve: self.options.skin_left_sleeve,
            right_sleeve: self.options.skin_right_sleeve,
            left_pants: self.options.skin_left_pants,
            right_pants: self.options.skin_right_pants,
            hat: self.options.skin_hat,
            main_hand_right: self.options.skin_main_hand_right,
        }
    }

    /// Sets Distant Terrain to `chunks`, 0 for off, else snapped to the
    /// slider's steps, as a script asks.
    #[cfg(feature = "test-harness")]
    pub(crate) fn set_distant_terrain(&mut self, chunks: u32) {
        self.options.distant_terrain = distant_terrain_chunks(distant_terrain_step(chunks));
    }

    pub fn set_menu_background_blurriness(&mut self, radius: u8) {
        self.options.menu_background_blurriness = radius.min(MAX_MENU_BACKGROUND_BLURRINESS);
        self.settings_dirty = true;
    }

    fn set_chunk_fade(&mut self, twentieths: u8) {
        self.options.chunk_fade = twentieths.min(MAX_CHUNK_FADE);
        self.settings_dirty = true;
    }

    #[cfg(feature = "test-harness")]
    pub(crate) fn set_chunk_fade_secs(&mut self, secs: f32) {
        self.set_chunk_fade((secs * 1000.0 / chunk_fade_ms(1) as f32).round() as u8);
    }

    pub fn chunk_fade_ms(&self) -> u32 {
        chunk_fade_ms(self.options.chunk_fade)
    }

    /// F3+H: vanilla flips `advancedItemTooltips` and saves the options.
    pub fn toggle_advanced_item_tooltips(&mut self, key_bindings: &KeyBindings) -> bool {
        self.options.advanced_item_tooltips = !self.options.advanced_item_tooltips;
        self.settings_dirty = true;
        self.save_options(key_bindings);
        self.options.advanced_item_tooltips
    }

    pub fn set_main_hand_right(&mut self, right: bool, key_bindings: &KeyBindings) {
        self.options.skin_main_hand_right = right;
        self.save_settings(key_bindings);
    }

    /// Shows or hides `part`, as its Skin Customization toggle does.
    #[cfg(feature = "test-harness")]
    pub fn set_model_part(&mut self, part: crate::player::PlayerModelPart, shown: bool) {
        use crate::player::PlayerModelPart::*;
        *match part {
            Cape => &mut self.options.skin_cape,
            Jacket => &mut self.options.skin_jacket,
            LeftSleeve => &mut self.options.skin_left_sleeve,
            RightSleeve => &mut self.options.skin_right_sleeve,
            LeftPantsLeg => &mut self.options.skin_left_pants,
            RightPantsLeg => &mut self.options.skin_right_pants,
            Hat => &mut self.options.skin_hat,
        } = shown;
    }

    /// The builds this client updates to at its next start.
    pub fn update_channel(&self) -> Channel {
        if self.options.nightly_builds {
            Channel::Nightly
        } else {
            Channel::Stable
        }
    }

    pub fn open_options(&mut self, key_bindings: &KeyBindings) {
        // Stale after a disconnect; the in-game path re-sets it every frame.
        self.server_render_distance = 0;
        self.set_screen(Screen::Options, key_bindings);
    }

    /// Open the friends screen and kick off a fetch (no-op without a token).
    fn open_friends(&mut self, key_bindings: &KeyBindings) {
        self.set_screen(Screen::Friends, key_bindings);
        self.scroll_offset = 0.0;
        self.friend_tab = FriendTab::Friends;
        self.add_friend_name.clear();
        self.pending_remove = None;
        *self.action_error.write() = None;
        self.refresh_friends_now();
    }

    pub fn is_options_screen(&self) -> bool {
        matches!(
            self.screen,
            Screen::Options
                | Screen::OptionsOnline
                | Screen::OptionsVideo
                | Screen::OptionsPomme
                | Screen::OptionsPommePerformance
                | Screen::OptionsPommeShaders
                | Screen::OptionsPommeUpdates
                | Screen::OptionsSkinCustomization
                | Screen::OptionsMusicSounds
                | Screen::OptionsControls
                | Screen::OptionsMouse
                | Screen::OptionsKeybinds
                | Screen::OptionsLanguage
                | Screen::OptionsFontSettings
                | Screen::OptionsChatSettings
                | Screen::OptionsResourcePacks
                | Screen::OptionsAccessibility
                | Screen::OptionsTelemetry
                | Screen::OptionsCredits
                | Screen::CreditsRoll
                | Screen::DebugOptions
        )
    }

    pub fn start_transition_open(&mut self) {
        if let Some(ref mut tr) = self.transition {
            tr.open_start = Some(Instant::now());
        }
    }

    pub fn is_main_screen(&self) -> bool {
        matches!(self.screen, Screen::Main)
    }

    pub fn theme(&self) -> PanoramaTheme {
        self.options.theme
    }

    pub(crate) fn commit_theme(&mut self, theme: PanoramaTheme, key_bindings: &KeyBindings) {
        self.options.theme = theme;
        self.save_settings(key_bindings);
    }

    /// The title screen's rotating 3D skin. Pomme's and Bedrock's screens
    /// have one; the vanilla title screen has no such thing.
    pub fn skin_preview(&self) -> Option<crate::renderer::MenuSkin> {
        if !self.is_main_screen() {
            return None;
        }
        match self.options.theme {
            PanoramaTheme::Pomme => Some(crate::renderer::MenuSkin {
                at: (0.7, 0.5),
                scale: 1.0,
            }),
            PanoramaTheme::Bedrock => self.bedrock_skin,
            PanoramaTheme::Java => None,
        }
    }

    /// `SplashManager.apply`: a reload swaps the list, not the line showing.
    pub fn load_splashes(&mut self, resources: &dyn ResourceManager) {
        self.splashes = splash::load(resources);
    }

    /// `TitleScreen.init`: a splash is picked only while there is none, so a
    /// fresh title screen clears it first.
    pub fn pick_splash(&mut self) {
        if self.splash.is_none() {
            let now = time::OffsetDateTime::now_local()
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
            self.splash = splash::pick(
                &self.splashes,
                &self.username,
                now.month() as u32,
                u32::from(now.day()),
            );
        }
    }

    fn is_server_list_screen(&self) -> bool {
        matches!(self.screen, Screen::ServerList)
    }

    fn is_friends_screen(&self) -> bool {
        matches!(self.screen, Screen::Friends)
    }

    /// The favicons and faces the current screen draws, once either changed
    /// (`set_screen` marks both changed).
    pub fn menu_atlas_images(&mut self) -> Option<Vec<(String, Vec<u8>, u32)>> {
        let bedrock_main = self.is_main_screen() && self.options.theme == PanoramaTheme::Bedrock;
        let favicons = bedrock_main || self.is_server_list_screen();
        let faces = bedrock_main || self.is_friends_screen();
        let favicons_changed = favicons && self.favicons_changed();
        let faces_changed = faces && self.faces_changed();
        if !favicons_changed && !faces_changed {
            return None;
        }
        let mut images = Vec::new();
        if favicons {
            images.extend(self.collect_favicons());
        }
        if faces {
            images.extend(self.collect_faces());
        }
        (!images.is_empty()).then_some(images)
    }

    fn favicons_changed(&mut self) -> bool {
        let count = self
            .ping_results
            .read()
            .values()
            .filter(|s| {
                matches!(
                    s,
                    PingState::Success {
                        favicon_rgba: Some(_),
                        ..
                    }
                )
            })
            .count();
        atlas_dirty(
            count,
            &mut self.last_favicon_count,
            &mut self.favicon_dirty_since,
        )
    }

    fn collect_favicons(&self) -> Vec<(String, Vec<u8>, u32)> {
        let results = self.ping_results.read();
        results
            .iter()
            .filter_map(|(addr, state)| {
                if let PingState::Success {
                    favicon_rgba: Some(rgba),
                    ..
                } = state
                {
                    let size = (rgba.len() as f32 / 4.0).sqrt() as u32;
                    Some((addr.clone(), rgba.clone(), size))
                } else {
                    None
                }
            })
            .collect()
    }

    fn faces_changed(&mut self) -> bool {
        let count = self.face_cache.read().len();
        atlas_dirty(count, &mut self.last_face_count, &mut self.face_dirty_since)
    }

    fn collect_faces(&self) -> Vec<(String, Vec<u8>, u32)> {
        self.face_cache
            .read()
            .iter()
            .map(|(uuid, rgba)| (uuid.clone(), rgba.clone(), 8))
            .collect()
    }

    /// The screen a player's own disconnect leaves them on: the title screen
    /// `to_title`, else the server list.
    pub fn show_after_disconnect(&mut self, to_title: bool, key_bindings: &KeyBindings) {
        let screen = if to_title {
            Screen::Main
        } else {
            Screen::ServerList
        };
        self.set_screen(screen, key_bindings);
    }

    pub fn show_disconnect(&mut self, disconnection: Disconnection, key_bindings: &KeyBindings) {
        self.set_screen(Screen::Disconnected(disconnection), key_bindings);
    }

    /// Resolves a world for launch, since the world list and the saves
    /// directory are private to the menu.
    pub fn world_to_launch(
        &self,
        folder: &str,
    ) -> Option<(crate::ui::world_list::WorldSummary, PathBuf)> {
        let world = self.world_list.get(folder)?.clone();
        Some((world, self.saves_dir.join(folder)))
    }

    /// Marks a world as played once its server has opened, so a failed launch
    /// leaves the list order alone.
    pub fn world_played(&mut self, folder: &str) {
        if let Err(error) = self.world_list.touch_last_played(folder) {
            tracing::warn!("Failed to record the last played time for {folder}: {error}");
        }
    }

    /// Advance the button focus ring on Tab / Shift+Tab. Wrapping uses last
    /// frame's widget count, since this frame's isn't known until the immediate
    /// mode build finishes; the count is stable frame-to-frame.
    fn focus_advance(&mut self, input: &MenuInput) {
        if !input.tab {
            return;
        }
        let n = self.focusable_count;
        self.focus = (n != 0).then(|| helpers::step_ring(self.focus, n, input.shift));
        // `setFocused` from a Tab arms keyboard editing on a slider.
        self.slider_can_change_value = true;
    }

    fn make_focus_ctx(&self, input: &MenuInput) -> FocusCtx {
        FocusCtx {
            next_index: 0,
            focus: self.focus,
            clicked: input.clicked,
            screen_gen: self.screen_gen,
            activate: input.activate(),
            fired: false,
        }
    }

    /// Takes back the frame's focus and widget count, dropping a stale index;
    /// a frame that switched screens leaves the new screen's reset alone.
    fn finish_focus(&mut self, ctx: &FocusCtx) {
        if ctx.screen_gen != self.screen_gen {
            return;
        }
        self.focus = ctx.focus;
        self.focusable_count = ctx.next_index;
        if self.focus.is_some_and(|f| f >= ctx.next_index) {
            self.focus = None;
        }
    }

    pub fn build(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        key_bindings: &mut KeyBindings,
        text_width_fn: impl Fn(&str, f32) -> f32,
    ) -> MainMenuResult {
        match self.screen {
            Screen::Main => {
                let mut result =
                    self.build_main(screen_w, screen_h, input, text_width_fn, key_bindings);
                if let Some(action) =
                    self.drive_theme_transition(&mut result.elements, screen_w, screen_h)
                {
                    result.action = action;
                }
                result
            }

            Screen::ServerList => {
                self.build_server_list(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::WorldList => {
                self.build_world_list(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::CreateWorld => {
                self.build_create_world(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::EditWorld(_) => {
                self.build_edit_world(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::ConfirmDeleteWorld(_) => self.build_confirm_delete_world(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::Friends => {
                self.build_friends(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Account => self.build_account(screen_w, screen_h, input, key_bindings),
            Screen::ConfirmDelete(_) => {
                self.build_confirm_delete(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::DirectConnect => {
                self.build_direct_connect(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::AddServer | Screen::EditServer(_) => {
                self.build_edit_server(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Disconnected(_) => {
                self.build_disconnected(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::Options => {
                self.build_options(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsOnline => {
                self.build_options_online(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsVideo => {
                self.build_options_video(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsPomme => {
                self.build_options_pomme(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsPommePerformance => self.build_options_pomme_performance(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsPommeShaders => self.build_options_pomme_shaders(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsPommeUpdates => self.build_options_pomme_updates(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsSkinCustomization => {
                self.build_options_skin(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsMusicSounds => {
                self.build_options_music(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsControls => {
                self.build_options_controls(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsMouse => {
                self.build_options_mouse(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsKeybinds => {
                self.build_options_keybinds(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsLanguage => {
                let back = self.settings_back.clone_screen();
                self.build_options_stub(
                    screen_w,
                    screen_h,
                    input,
                    "Language",
                    back,
                    Some(("Font Settings...", Screen::OptionsFontSettings)),
                    key_bindings,
                )
            }
            Screen::OptionsFontSettings => {
                self.build_options_font(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsChatSettings => {
                self.build_options_chat(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::OptionsResourcePacks => self.build_options_resource_packs(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsAccessibility => self.build_options_accessibility(
                screen_w,
                screen_h,
                input,
                &text_width_fn,
                key_bindings,
            ),
            Screen::OptionsTelemetry => self.build_options_stub(
                screen_w,
                screen_h,
                input,
                "Telemetry Data",
                Screen::Options,
                None,
                key_bindings,
            ),
            Screen::OptionsCredits => {
                self.build_options_credits(screen_w, screen_h, input, key_bindings)
            }
            Screen::CreditsRoll => {
                self.build_credits_roll(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
            Screen::DebugOptions => {
                self.build_debug_options(screen_w, screen_h, input, &text_width_fn, key_bindings)
            }
        }
    }

    fn refresh_servers(&self) {
        // Bump first so pings still in flight discard their stale results, then
        // clear so visible rows re-ping on the next draw (matches vanilla
        // refresh).
        self.ping_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.ping_results.write().clear();
    }
}

#[cfg(feature = "test-harness")]
impl MainMenu {
    /// The open screen's name, as the `screen` expect checks it.
    pub(crate) fn harness_screen(&self) -> &'static str {
        match self.screen {
            Screen::Main => "title",
            Screen::ServerList => "server_list",
            Screen::DirectConnect => "direct_connect",
            Screen::WorldList => "world_list",
            Screen::CreateWorld => "create_world",
            _ => "other",
        }
    }

    pub(crate) fn harness_address(&self) -> &str {
        self.edit_address.value()
    }
}

/// With a `dir` that doesn't exist, settings and the server list fall back
/// to defaults and a settings save silently fails instead of writing.
#[cfg(test)]
fn test_menu(dir: &str, key_bindings: &mut KeyBindings) -> MainMenu {
    let rt = std::sync::Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("current-thread runtime"),
    );
    let mut menu = MainMenu::new(
        std::path::Path::new(dir),
        std::path::Path::new(dir).join("bedrock"),
        rt,
        "tester".into(),
        "26.2".into(),
        None,
        key_bindings,
    );
    menu.options.gui_scale_setting = 1;
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_list_takes_the_clicks_over_the_buttons_beneath_it() {
        let mut key_bindings = KeyBindings::default();
        let width = |text: &str, scale: f32| text.len() as f32 * scale * 0.75;
        for theme in [
            PanoramaTheme::Java,
            PanoramaTheme::Pomme,
            PanoramaTheme::Bedrock,
        ] {
            let open_menu = |key_bindings: &mut KeyBindings| {
                let mut menu = test_menu("pomme-theme-list-click-test", key_bindings);
                menu.options.theme = theme;
                menu.toggle_theme();
                menu.build(854.0, 480.0, &MenuInput::default(), key_bindings, width);
                menu
            };
            let [x, y, w, h] = open_menu(&mut key_bindings)
                .dropdown_rect
                .expect("the open list is drawn");
            for (i, j) in (1..10).flat_map(|i| (1..10).map(move |j| (i, j))) {
                let mut menu = open_menu(&mut key_bindings);
                let click = MenuInput {
                    cursor: (x + w * i as f32 / 10.0, y + h * j as f32 / 10.0),
                    clicked: true,
                    ..Default::default()
                };
                let result = menu.build(854.0, 480.0, &click, &mut key_bindings, width);
                assert!(
                    !matches!(result.action, MenuAction::Quit)
                        && matches!(menu.screen, Screen::Main),
                    "{theme:?}: a click at ({i}, {j}) in the list reached a button beneath",
                );
            }
        }
    }

    #[test]
    fn advanced_tooltips_survive_a_restart() {
        let dir =
            std::env::temp_dir().join(format!("pomme-advanced-tooltips-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        assert!(!menu.options.advanced_item_tooltips);
        assert!(menu.toggle_advanced_item_tooltips(&key_bindings));
        let menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        assert!(menu.options.advanced_item_tooltips);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn options_save_as_their_screen_closes() {
        let dir = std::env::temp_dir().join(format!("pomme-options-save-{}", std::process::id()));
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        menu.open_options(&key_bindings);
        menu.set_screen(Screen::OptionsSkinCustomization, &key_bindings);
        assert!(menu.take_options_saved(), "leaving Options saves");
        menu.set_main_hand_right(false, &key_bindings);
        assert!(!menu.take_options_saved(), "a change alone doesn't");
        menu.set_screen(Screen::Options, &key_bindings);
        assert!(menu.take_options_saved());
        assert!(!menu.take_options_saved());
        menu.screen_removed(true, &key_bindings);
        assert!(menu.take_options_saved(), "a replaced options screen saves");
        menu.screen_removed(false, &key_bindings);
        assert!(!menu.take_options_saved());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_bedrock_title_screen_uploads_faces_and_favicons_together() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-menu-atlas-test", &mut key_bindings);
        menu.options.theme = PanoramaTheme::Bedrock;
        menu.face_cache
            .write()
            .insert("face".into(), vec![0; 8 * 8 * 4]);
        menu.ping_results.write().insert(
            "server".into(),
            PingState::Success {
                motd: Vec::new(),
                players: Some((0, 0)),
                latency_ms: 0,
                version: String::new(),
                protocol: 0,
                compat: Compat::Native,
                favicon_rgba: Some(vec![0; 64 * 64 * 4]),
                player_names: Vec::new(),
            },
        );
        // A change uploads once it has held for the debounce.
        let settled = |menu: &mut MainMenu| {
            assert!(menu.menu_atlas_images().is_none());
            let pending = [&mut menu.favicon_dirty_since, &mut menu.face_dirty_since];
            for at in pending.into_iter().flatten() {
                *at -= std::time::Duration::from_secs(1);
            }
            menu.menu_atlas_images().map(|images| {
                let mut keys: Vec<_> = images.into_iter().map(|(key, ..)| key).collect();
                keys.sort();
                keys
            })
        };
        let both = Some(vec!["face".to_owned(), "server".to_owned()]);
        assert_eq!(settled(&mut menu), both);
        assert!(menu.menu_atlas_images().is_none());
        menu.set_screen(Screen::Friends, &key_bindings);
        assert_eq!(settled(&mut menu), Some(vec!["face".to_owned()]));
        menu.set_screen(Screen::Main, &key_bindings);
        assert_eq!(settled(&mut menu), both);
    }

    #[test]
    fn distant_terrain_snaps_to_its_slider_steps() {
        assert_eq!(distant_terrain_step(0), 0);
        assert_eq!(distant_terrain_chunks(distant_terrain_step(8)), 32);
        assert_eq!(distant_terrain_chunks(distant_terrain_step(100)), 96);
        assert_eq!(distant_terrain_chunks(distant_terrain_step(1000)), 256);
        for step in 0..=DISTANT_TERRAIN_STEPS {
            assert_eq!(distant_terrain_step(distant_terrain_chunks(step)), step);
        }
    }

    #[test]
    fn saves_from_before_chunk_detail_off_load_as_off() {
        let mut json = serde_json::to_value(GameOptions::default()).unwrap();
        let fields = json.as_object_mut().unwrap();
        fields.remove("chunk_detail_v2");
        fields.insert("chunk_detail".into(), 8.into());
        let settings: GameOptions = serde_json::from_value(json).unwrap();
        assert_eq!(settings.chunk_detail, CHUNK_DETAIL_OFF);
    }

    #[test]
    fn a_chunk_bench_saves_the_players_render_distance_and_reads_their_chunk_detail() {
        let dir = std::env::temp_dir().join(format!("pomme-bench-rd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu(dir.to_str().unwrap(), &mut key_bindings);
        menu.options.render_distance = 12;
        menu.set_bench_render_distance(2);
        menu.options.chunk_detail = 4;
        menu.save_settings(&key_bindings);
        let saved = load_settings(&dir).render_distance;
        let chunk_detail = saved_chunk_detail(&dir);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(saved, 12);
        assert_eq!(menu.options.render_distance, 2);
        assert_eq!(chunk_detail, 4);
    }

    #[test]
    fn menu_background_blur_defaults_to_five_and_clamps_to_ten() {
        let mut legacy = serde_json::to_value(GameOptions::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("menu_background_blurriness");
        let legacy: GameOptions = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.menu_background_blurriness, 5);

        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("menu-blur-clamp", &mut key_bindings);
        menu.set_menu_background_blurriness(42);
        assert_eq!(
            menu.options.menu_background_blurriness,
            MAX_MENU_BACKGROUND_BLURRINESS
        );
    }

    #[test]
    fn chunk_fade_defaults_to_three_quarters_of_a_second_and_clamps_to_two() {
        let mut legacy = serde_json::to_value(GameOptions::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("chunk_fade");
        let legacy: GameOptions = serde_json::from_value(legacy).unwrap();
        assert_eq!(chunk_fade_ms(legacy.chunk_fade), 750);

        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("chunk-fade-clamp", &mut key_bindings);
        menu.set_chunk_fade(42);
        assert_eq!(menu.chunk_fade_ms(), 2000);
    }

    #[test]
    fn damage_tilt_defaults_to_full_strength_and_clamps_to_unit_range() {
        let mut legacy = serde_json::to_value(GameOptions::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("damage_tilt_strength");
        let legacy: GameOptions = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            legacy.damage_tilt_strength, 1.0,
            "legacy settings should default Damage Tilt to vanilla's 100%"
        );

        for (stored, expected) in [(-0.25, 0.0), (0.35, 0.35), (1.25, 1.0)] {
            assert_eq!(
                unit_range(stored),
                expected,
                "stored slider value {stored} should clamp to {expected}"
            );
        }
    }

    #[test]
    fn partial_chat_settings_keep_the_rest() {
        let mut json = serde_json::to_value(GameOptions {
            fov: 90,
            ..GameOptions::default()
        })
        .unwrap();
        json["chat"] = serde_json::json!({ "opacity": 0.3 });
        let loaded: GameOptions = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.fov, 90);
        assert_eq!(
            loaded.chat_options,
            ChatOptions {
                opacity: 0.3,
                ..ChatOptions::default()
            }
        );
    }

    #[test]
    fn chat_settings_sanitize_like_option_instance_set() {
        let default = ChatOptions::default();
        assert_eq!(default.sanitized(), default);
        let invalid = ChatOptions {
            opacity: 1.5,
            scale: -0.1,
            width: f32::NAN,
            delay_secs: 7.0,
            ..default
        };
        assert_eq!(invalid.sanitized(), default);
        for (stored, expected) in [(0.55, 0.5), (6.0, 6.0), (-0.05, 0.0), (-1.0, 0.0)] {
            let chat = ChatOptions {
                delay_secs: stored,
                ..default
            };
            assert_eq!(chat.sanitized().delay_secs, expected, "delay {stored}");
        }
        for tenths in 0..=60 {
            let secs = tenths as f32 / 10.0;
            let chat = ChatOptions {
                delay_secs: secs,
                ..default
            };
            assert_eq!(chat.sanitized().delay_secs, secs, "delay {secs}");
        }
    }

    #[test]
    fn mouse_settings_round_trip() {
        let settings = GameOptions {
            invert_mouse_x: true,
            invert_mouse_y: true,
            ..GameOptions::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: GameOptions = serde_json::from_str(&json).unwrap();
        assert!(loaded.invert_mouse_x);
        assert!(loaded.invert_mouse_y);
    }

    #[test]
    fn inactivity_fps_limit_defaults_to_afk_and_round_trips() {
        let mut legacy = serde_json::to_value(GameOptions::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("inactivity_fps_limit");
        let loaded: GameOptions = serde_json::from_value(legacy).unwrap();
        assert_eq!(loaded.inactivity_fps_limit, InactivityFpsLimit::Afk);

        let settings = GameOptions {
            inactivity_fps_limit: InactivityFpsLimit::Afk.cycle(),
            ..GameOptions::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""inactivity_fps_limit":"minimized""#));
        let loaded: GameOptions = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.inactivity_fps_limit, InactivityFpsLimit::Minimized);
    }

    #[test]
    fn font_variant_settings_round_trip() {
        let settings = GameOptions {
            force_unicode_font: true,
            japanese_glyph_variants: false,
            ..GameOptions::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: GameOptions = serde_json::from_str(&json).unwrap();
        assert!(loaded.force_unicode_font);
        assert!(!loaded.japanese_glyph_variants);
    }

    #[test]
    fn display_mode_settings_are_backward_compatible_and_round_trip() {
        let mut legacy = serde_json::to_value(GameOptions::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("display_mode");
        let legacy: GameOptions = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.display_mode, DisplayMode::Windowed);

        for mode in [
            DisplayMode::Windowed,
            DisplayMode::Borderless,
            DisplayMode::Fullscreen,
        ] {
            let settings = GameOptions {
                display_mode: mode,
                ..GameOptions::default()
            };
            let json = serde_json::to_string(&settings).unwrap();
            let loaded: GameOptions = serde_json::from_str(&json).unwrap();
            assert_eq!(loaded.display_mode, mode);
        }
    }

    #[test]
    fn theme_settings_are_backward_compatible_and_round_trip() {
        let mut legacy = serde_json::to_value(GameOptions::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("theme");
        let legacy: GameOptions = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.theme, PanoramaTheme::Pomme);

        for theme in [
            PanoramaTheme::Pomme,
            PanoramaTheme::Java,
            PanoramaTheme::Bedrock,
        ] {
            let settings = GameOptions {
                theme,
                ..GameOptions::default()
            };
            let json = serde_json::to_string(&settings).unwrap();
            let loaded: GameOptions = serde_json::from_str(&json).unwrap();
            assert_eq!(loaded.theme, theme);
        }
    }
}
