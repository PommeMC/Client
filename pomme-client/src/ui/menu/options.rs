use super::*;
use crate::app::core::AppCore;
use crate::app::input::controls::MAX_SPRINT_WINDOW;
use crate::app::input::{InputKey, NOT_BOUND};
use crate::app::phases::in_game::GameState;
use crate::chat_component::ComponentText;
use crate::renderer::Renderer;
use crate::resources::packs::{Pack, PackCompat};
use crate::ui::common::BTN_H;
use crate::ui::text::TextSpan;

/// `KeyBindsList.KeyEntry`'s collision stripe.
const COLLISION_STRIPE: [f32; 4] = common::rgb(0xffff00);

/// A row in a vanilla-style options list: 25px pitch, a 310px `Big` widget, or
/// two 150px widgets per `Pair` (`PairLeft` for an odd trailing widget).
pub(super) enum OptRow<'a> {
    Header(&'a str),
    Big(&'a str),
    Pair(&'a str, &'a str),
    PairLeft(&'a str),
    /// One 150px widget centred on the screen.
    Center(&'a str),
}

/// `OptionsScreen`'s `HeaderAndFooterLayout(61, 33)`, in GUI units: the title
/// and the first row stacked 8 apart and centred in the header, the other
/// rows a two-column grid of 150-wide cells padded 4 each side and below,
/// and Done centred in the footer. Vertical centring rounds half up, as
/// `AbstractChildWrapper.setY` does.
struct RootLayout {
    title_y: f32,
    header_row_y: f32,
    grid_y: f32,
    done_y: f32,
}

impl RootLayout {
    const HEADER_H: f32 = 61.0;
    const HEADER_SPACING: f32 = 8.0;
    /// A grid cell: the 150-wide button and its padding.
    const CELL_W: f32 = 158.0;
    /// Two buttons 8 apart, which the header row and the grid inside its
    /// padding both are.
    const ROW_W: f32 = 308.0;
    const ROW_PITCH: f32 = 24.0;

    /// For a screen `height` GUI units tall with `grid_rows` rows under the
    /// header's.
    fn new(height: f32, grid_rows: usize) -> Self {
        let line_h = common::LINE_HEIGHT as f32;
        let stacked = line_h + Self::HEADER_SPACING + BTN_H;
        let title_y = ((Self::HEADER_H - stacked) / 2.0).round();
        let footer_y = height - HEADER_FOOTER_H;
        // `HeaderAndFooterLayout.arrangeElements`: 30 under the header, or
        // higher where the grid wouldn't clear the footer.
        let grid_h = Self::ROW_PITCH * grid_rows as f32;
        Self {
            title_y,
            header_row_y: title_y + line_h + Self::HEADER_SPACING,
            grid_y: (Self::HEADER_H + 30.0).min(footer_y - grid_h),
            done_y: footer_y + ((HEADER_FOOTER_H - BTN_H) / 2.0).round(),
        }
    }

    fn row_y(&self, row: usize) -> f32 {
        match row.checked_sub(1) {
            None => self.header_row_y,
            Some(grid_row) => self.grid_y + Self::ROW_PITCH * grid_row as f32,
        }
    }
}

fn option_enabled(label: &str, disabled: &[&str]) -> bool {
    !disabled.iter().any(|prefix| label.starts_with(prefix))
}

/// Widget labels a row builds; `Header` rows are text, not widgets. Only the
/// disable-list guard needs this, so it is debug-only.
#[cfg(debug_assertions)]
fn row_labels<'a>(row: &OptRow<'a>) -> Vec<&'a str> {
    match row {
        OptRow::Header(_) => Vec::new(),
        OptRow::Big(a) | OptRow::PairLeft(a) | OptRow::Center(a) => vec![*a],
        OptRow::Pair(a, b) => vec![*a, *b],
    }
}

fn compat_label(compat: PackCompat) -> (&'static str, [f32; 4]) {
    match compat {
        PackCompat::Compatible => ("Compatible", [0.33, 0.87, 0.33, 1.0]),
        PackCompat::TooOld => ("Made for an older version", COL_RED),
        PackCompat::TooNew => ("Made for a newer version", COL_RED),
        PackCompat::Unknown => ("Compatibility unknown", COL_DIM),
    }
}

impl ResourcePackRow {
    fn new(pack: &Pack, enabled: bool, is_server: bool) -> Self {
        Self {
            id: pack.id().clone(),
            name: pack.location().title.plain_text(),
            description: pack.metadata().description.plain_text(),
            compat: pack.metadata().compatibility,
            is_server,
            enabled,
        }
    }
}

fn available_resource_packs<'a>(
    packs: impl Iterator<Item = &'a Pack>,
    selected_ids: &[PackId],
    is_server: impl Fn(&PackId) -> bool,
) -> Vec<ResourcePackRow> {
    packs
        .filter(|pack| !pack.enablement_config().required)
        .filter(|pack| !is_server(pack.id()))
        .map(|pack| ResourcePackRow::new(pack, selected_ids.contains(pack.id()), false))
        .collect()
}

fn selected_resource_packs<'a>(
    selected_ids: &[PackId],
    get_pack: impl Fn(&PackId) -> Option<&'a Pack>,
    is_server: impl Fn(&PackId) -> bool,
) -> Vec<ResourcePackRow> {
    selected_ids
        .iter()
        .filter_map(get_pack)
        .filter(|pack| !pack.enablement_config().required || is_server(pack.id()))
        .map(|pack| ResourcePackRow::new(pack, true, is_server(pack.id())))
        .collect()
}

pub(crate) fn sync_resource_packs(core: &mut AppCore) {
    let revision = core.resource_completion_revision();
    if core.menu.resource_completion_revision != revision {
        let packs = core.completed_resource_packs();
        let selected_ids = core.completed_resource_ids();
        let active = selected_resource_packs(
            selected_ids,
            |id| packs.iter().find(|pack| pack.id() == id),
            |id| core.is_completed_server_resource_pack(id),
        );
        let available = available_resource_packs(packs.iter(), selected_ids, |id| {
            core.is_completed_server_resource_pack(id)
        });
        core.menu.active_packs = active;
        core.menu.available_packs = available;
        core.menu.resource_completion_revision = revision;
    }
    let revision = core.asset_reload_revision();
    if core.menu.asset_reload_revision != revision {
        core.menu.reload_assets = false;
        core.menu.reload_fonts = false;
        core.menu.asset_reload_revision = revision;
    }
}

pub(crate) fn apply_resource_pack_options(
    core: &mut AppCore,
    renderer: &mut Renderer,
    game: Option<&mut GameState>,
) {
    if std::mem::take(&mut core.menu.rescan_packs) {
        core.rescan_resource_packs();
        core.menu.available_packs = available_resource_packs(
            core.resource_catalog().available_packs(),
            core.completed_resource_ids(),
            |id| core.is_server_resource_pack(id),
        );
    }
    let toggle = core.menu.pack_toggle.take();
    if std::mem::take(&mut core.menu.reload_assets) || toggle.is_some() {
        if let Err(error) = core.reload_resource_selection(toggle, renderer, game) {
            tracing::warn!(%error, "Resource pack activation or asset refresh failed");
        }
        sync_resource_packs(core);
    }
}

// Chat option label prefixes, shared by the labels and their handlers.
const CHAT_VISIBILITY: &str = "Chat:";
const CHAT_COLORS: &str = "Colors:";
const CHAT_LINKS: &str = "Web Links:";
const CHAT_LINKS_PROMPT: &str = "Prompt on Links:";
const CHAT_OPACITY: &str = "Chat Text Opacity:";
const TEXT_BACKGROUND_OPACITY: &str = "Text Background Opacity:";
const CHAT_SCALE: &str = "Chat Text Size:";
const CHAT_LINE_SPACING: &str = "Line Spacing:";
const CHAT_DELAY: &str = "Chat Delay:";
const MENU_BACKGROUND_BLUR: &str = "Menu Background Blur:";
const CHUNK_DETAIL: &str = "Chunk Detail:";
const DISTANT_TERRAIN: &str = "Distant Terrain:";
const SHADER_PACK: &str = "Shader Pack:";
const CLIENT_UPDATES: &str = "Client Updates:";

/// The Client Updates button's value and hover text on `channel`.
fn client_updates_text(channel: Channel) -> (&'static str, &'static str) {
    match channel {
        Channel::Stable => (
            "Weekly",
            "Updates once a week, when the game starts. Each weekly release has been played \
             for a few days first. Switching back from Daily keeps the current build until the \
             next weekly release.",
        ),
        Channel::Nightly => (
            "Daily",
            "Updates every day, when the game starts. You get new features and fixes sooner, \
             but daily builds have only passed automated checks and may have bugs.",
        ),
    }
}
const HIDE_SKY_FLASHES: &str = "Hide Sky Flashes:";
const CHUNK_FADE: &str = "Chunk Fade:";
const INACTIVITY_FPS_LIMIT: &str = "Reduce fps when:";

/// Vanilla `genericValueOrOffLabel`.
fn menu_background_blur_label(radius: u8) -> String {
    if radius == 0 {
        format!("{MENU_BACKGROUND_BLUR} OFF")
    } else {
        format!("{MENU_BACKGROUND_BLUR} {radius}")
    }
}
const CHAT_WIDTH: &str = "Width:";
const CHAT_HEIGHT_FOCUSED: &str = "Focused Height:";
const CHAT_HEIGHT_UNFOCUSED: &str = "Unfocused Height:";
const AUTO_SUGGESTIONS: &str = "Command Suggestions:";
const HIDE_MATCHED_NAMES: &str = "Hide Matched Names:";
const ONLY_SHOW_SECURE_CHAT: &str = "Only Show Secure Chat:";
const SAVE_CHAT_DRAFTS: &str = "Save Unsent Chats:";
const FORCE_UNICODE_FONT: &str = "Force Unicode Font:";
const JAPANESE_GLYPH_VARIANTS: &str = "Japanese Glyph Variants:";
const INVERT_MOUSE_X: &str = "Invert Mouse X:";
const SNEAK: &str = "Sneak:";
const SPRINT: &str = "Sprint:";
const ATTACK: &str = "Attack/Destroy:";
const USE: &str = "Use Item/Place Block:";
const AUTO_JUMP: &str = "Auto-Jump:";
const SPRINT_WINDOW: &str = "Sprint Window:";
const OPERATOR_ITEMS_TAB: &str = "Operator Items Tab:";
const INVERT_MOUSE_Y: &str = "Invert Mouse Y:";

/// The `chatDelay` slider's `IntRange(0, 60)`, in tenths of a second.
const CHAT_DELAY_MAX_TENTHS: i32 = 60;

/// A `ToggleKeyMapping`'s option value, `options.key.toggle` or `.hold`.
fn hold_or_toggle(toggles: bool) -> &'static str {
    if toggles { "Toggle" } else { "Hold" }
}

fn on_off(value: bool) -> &'static str {
    if value { "ON" } else { "OFF" }
}

const BRIGHTNESS: &str = "Brightness:";

/// Vanilla `gamma`'s label: named at 0, 50 and 100, a number otherwise.
fn brightness_label(brightness: f32) -> String {
    match (brightness * 100.0) as i32 {
        0 => format!("{BRIGHTNESS} Moody"),
        50 => format!("{BRIGHTNESS} Default"),
        100 => format!("{BRIGHTNESS} Bright"),
        value => format!("{BRIGHTNESS} {value}"),
    }
}

/// A chunk-distance slider's label, which reads as off at its `off` end.
fn chunks_label(prefix: &str, chunks: u32, off: bool) -> String {
    if off {
        format!("{prefix} {}", on_off(false))
    } else {
        format!("{prefix} {chunks} chunks")
    }
}

/// Vanilla `Options::percentValueOrOffLabel`.
fn percent_or_off_label(prefix: &str, value: f32) -> String {
    if value <= 0.0 {
        format!("{prefix} OFF")
    } else {
        percent_label(prefix, value.into())
    }
}

/// Vanilla `Options.percentValueLabel`, which truncates.
fn percent_label(prefix: &str, value: f64) -> String {
    format!("{prefix} {}%", (value * 100.0) as i32)
}

fn chat_opacity_label(opacity: f32) -> String {
    percent_label(CHAT_OPACITY, f64::from(opacity) * 0.9 + 0.1)
}

fn chat_scale_label(scale: f32) -> String {
    if scale == 0.0 {
        format!("{CHAT_SCALE} OFF")
    } else {
        percent_label(CHAT_SCALE, scale.into())
    }
}

fn chat_delay_label(secs: f32) -> String {
    if secs <= 0.0 {
        format!("{CHAT_DELAY} None")
    } else {
        format!("{CHAT_DELAY} {secs:.1} second(s)")
    }
}

/// `IntRangeBase.toSliderValue` on the delay's tenths.
fn chat_delay_slider(secs: f32) -> f32 {
    match (secs * 10.0) as i32 {
        0 => 0.0,
        CHAT_DELAY_MAX_TENTHS => 1.0,
        n => (n as f32 + 0.5) / (CHAT_DELAY_MAX_TENTHS + 1) as f32,
    }
}

/// `IntRangeBase.fromSliderValue`, back to seconds.
fn chat_delay_from_slider(slider: f32) -> f32 {
    let slider = if slider >= 1.0 { 0.99999 } else { slider };
    (slider * (CHAT_DELAY_MAX_TENTHS + 1) as f32).floor() / 10.0
}

impl MainMenu {
    /// Selects or deselects a pack as a click on its row does; the game or
    /// menu loop applies it on its next frame.
    pub(crate) fn toggle_resource_pack(&mut self, id: PackId, enable: bool) {
        self.pack_toggle = Some((id, enable));
        self.reload_assets = true;
    }

    pub(super) fn build_options(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        // Sub-screens reached from here (Language/Accessibility/Chat) return
        // to Options.
        self.settings_back = Screen::Options;
        let fov_label = if self.fov == 70 {
            "FOV: Normal".to_string()
        } else if self.fov >= 110 {
            "FOV: Quake Pro".to_string()
        } else {
            format!("FOV: {}", self.fov)
        };
        // The first row is the header's (`RootLayout`).
        let rows: Vec<OptRow> = vec![
            OptRow::Pair(&fov_label, "Online..."),
            OptRow::Pair("Skin Customization...", "Music & Sounds..."),
            OptRow::Pair("Video Settings...", "Controls..."),
            OptRow::Pair("Language...", "Chat Settings..."),
            OptRow::Pair("Resource Packs...", "Accessibility Settings..."),
            OptRow::Pair("Telemetry Data...", "Credits & Attribution..."),
            // The one way into Pomme's own settings (Pomme-only), as a last
            // grid row so the others keep their order.
            OptRow::Center("Pomme Settings..."),
        ];

        let nav: &[(&str, Screen)] = &[
            ("Online...", Screen::OptionsOnline),
            ("Skin Customization...", Screen::OptionsSkinCustomization),
            ("Music & Sounds...", Screen::OptionsMusicSounds),
            ("Video Settings...", Screen::OptionsVideo),
            ("Controls...", Screen::OptionsControls),
            ("Language...", Screen::OptionsLanguage),
            ("Chat Settings...", Screen::OptionsChatSettings),
            ("Resource Packs...", Screen::OptionsResourcePacks),
            ("Accessibility Settings...", Screen::OptionsAccessibility),
            ("Telemetry Data...", Screen::OptionsTelemetry),
            ("Credits & Attribution...", Screen::OptionsCredits),
            ("Pomme Settings...", Screen::OptionsPomme),
        ];

        let fov_frac = (self.fov as f32 - 30.0) / 80.0;
        let sliders: &[(&str, f32)] = &[("FOV:", fov_frac)];
        // Nav rows are disabled only where the target is a `build_options_stub`
        // page; screens with real (if inert) controls stay reachable.
        let disabled = &["Language...", "Telemetry Data..."];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Options",
            Screen::Main,
            &rows,
            nav,
            sliders,
            disabled,
            false,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    fn view_bobbing_label(&self) -> &'static str {
        if self.view_bobbing {
            "View Bobbing: ON"
        } else {
            "View Bobbing: OFF"
        }
    }

    /// Vanilla `chunkSectionFadeInTime`'s label and slider position.
    fn chunk_fade_slider(&self) -> (String, f32) {
        let label = if self.chunk_fade == 0 {
            format!("{CHUNK_FADE} None")
        } else {
            format!(
                "{CHUNK_FADE} {:.2} second(s)",
                self.chunk_fade_ms() as f32 / 1000.0
            )
        };
        (
            label,
            f32::from(self.chunk_fade) / f32::from(super::MAX_CHUNK_FADE),
        )
    }

    /// The Menu Background Blur slider's label and position.
    fn menu_background_blur_slider(&self) -> (String, f32) {
        let radius = self.menu_background_blurriness;
        (
            menu_background_blur_label(radius),
            f32::from(radius) / f32::from(MAX_MENU_BACKGROUND_BLURRINESS),
        )
    }

    fn show_subtitles_label(&self) -> &'static str {
        if self.show_subtitles {
            "Show Subtitles: ON"
        } else {
            "Show Subtitles: OFF"
        }
    }

    /// Value count minus one for the discrete sliders, which Left/Right step
    /// one value at a time; `None` for the unit sliders, which nudge by
    /// `1 / (width - 8)` (`OptionInstanceSliderButton.keyPressed`).
    fn discrete_slider_span(&self, prefix: &str) -> Option<f32> {
        Some(match prefix {
            "Render Distance:" => self.render_distance_max() as f32 - 2.0,
            CHUNK_DETAIL => super::CHUNK_DETAIL_SPAN,
            DISTANT_TERRAIN => super::DISTANT_TERRAIN_STEPS as f32,
            "Simulation Distance:" => 27.0,
            "Max Framerate:" => 25.0,
            "FOV:" => 80.0,
            CHAT_DELAY => CHAT_DELAY_MAX_TENTHS as f32,
            MENU_BACKGROUND_BLUR => f32::from(MAX_MENU_BACKGROUND_BLURRINESS),
            CHUNK_FADE => f32::from(super::MAX_CHUNK_FADE),
            SPRINT_WINDOW => f32::from(MAX_SPRINT_WINDOW),
            _ => return None,
        })
    }

    fn slider_key_step(&self, prefix: &str, w: f32, gs: f32) -> f32 {
        self.discrete_slider_span(prefix)
            .map_or(gs / (w - 8.0 * gs), |span| 1.0 / span)
    }

    /// Upper bound of the render distance slider: vanilla's 32, or past it
    /// to a server's larger view distance (Pomme-only). The server's own
    /// value caps only the distance drawn, as in vanilla.
    pub(crate) fn render_distance_max(&self) -> u32 {
        self.server_render_distance.max(32)
    }

    pub(super) fn build_options_video(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let fullscreen_label = match self.display_mode {
            DisplayMode::Windowed => "Fullscreen: Windowed",
            DisplayMode::Borderless => "Fullscreen: Borderless",
            DisplayMode::Fullscreen => "Fullscreen: Exclusive",
        };
        let rd = format!("Render Distance: {} chunks", self.render_distance);
        let sd = format!("Simulation Distance: {} chunks", self.simulation_distance);
        let mf = if self.max_framerate >= super::MAX_FRAMERATE_UNLIMITED {
            "Max Framerate: Unlimited".to_string()
        } else {
            format!("Max Framerate: {} fps", self.max_framerate)
        };
        let gui_label = if self.gui_scale_setting == 0 {
            "GUI Scale: Auto".to_string()
        } else {
            format!("GUI Scale: {}", self.gui_scale_setting)
        };
        let vsync_label = if self.vsync {
            "VSync: ON"
        } else {
            "VSync: OFF"
        };
        let clouds_label = format!("Clouds: {}", self.cloud_mode.label());
        let inactivity_label = format!(
            "{INACTIVITY_FPS_LIMIT} {}",
            self.inactivity_fps_limit.label()
        );
        let attack_label = format!("Attack Indicator: {}", self.attack_indicator.label());
        let vignette_label = if self.vignette {
            "Vignette: ON"
        } else {
            "Vignette: OFF"
        };
        let autosave_label = if self.show_autosave_indicator {
            "Show Autosave Indicator: ON"
        } else {
            "Show Autosave Indicator: OFF"
        };
        let entity_shadows_label = if self.entity_shadows {
            "Entity Shadows: ON"
        } else {
            "Entity Shadows: OFF"
        };
        let (blur_label, blur_frac) = self.menu_background_blur_slider();
        let (fade_label, fade_frac) = self.chunk_fade_slider();
        let brightness = brightness_label(self.brightness);
        let rows: Vec<OptRow> = vec![
            OptRow::Header("Display"),
            OptRow::Big("Fullscreen Resolution: Current"),
            OptRow::Pair(&mf, vsync_label),
            OptRow::Pair(&inactivity_label, &gui_label),
            OptRow::Pair(fullscreen_label, "Exclusive Fullscreen: OFF"),
            OptRow::Pair(&brightness, "Graphics Backend: Default"),
            OptRow::Header("Quality"),
            OptRow::Big("Graphics: Fancy"),
            OptRow::Pair("Biome Blend: 5x5", &rd),
            // TODO: static stub, not wired (see mesher::enqueue).
            OptRow::Pair("Prioritize Chunk Updates: None", &sd),
            OptRow::Pair("Smooth Lighting: ON", &clouds_label),
            OptRow::Pair("Particles: All", "Mipmap Levels: 4"),
            OptRow::Pair(entity_shadows_label, "Entity Distance: 100%"),
            OptRow::Pair(&blur_label, "Cloud Range: 128"),
            OptRow::Pair("Cutout Leaves: Fancy", "Improved Transparency: OFF"),
            OptRow::Pair("Texture Filtering: None", "Max Anisotropy: 1"),
            OptRow::PairLeft("Weather Radius: 10"),
            OptRow::Header("Preferences"),
            OptRow::Pair(autosave_label, vignette_label),
            OptRow::Pair(&attack_label, &fade_label),
        ];
        let rd_frac = ((self.render_distance as f32 - 2.0)
            / (self.render_distance_max() as f32 - 2.0))
            .clamp(0.0, 1.0);
        let sd_frac = (self.simulation_distance as f32 - 5.0) / 27.0;
        let mf_frac = (self.max_framerate as f32 - 10.0) / 250.0;
        let sliders: &[(&str, f32)] = &[
            ("Render Distance:", rd_frac),
            ("Simulation Distance:", sd_frac),
            ("Max Framerate:", mf_frac),
            (BRIGHTNESS, self.brightness),
            (MENU_BACKGROUND_BLUR, blur_frac),
            (CHUNK_FADE, fade_frac),
        ];
        let disabled = &[
            "Fullscreen Resolution:",
            "Exclusive Fullscreen:",
            "Graphics Backend:",
            "Graphics:",
            "Biome Blend:",
            "Prioritize Chunk Updates:",
            "Simulation Distance:",
            "Smooth Lighting:",
            "Particles:",
            "Mipmap Levels:",
            "Entity Distance:",
            "Cloud Range:",
            "Cutout Leaves:",
            "Improved Transparency:",
            "Texture Filtering:",
            "Max Anisotropy:",
            "Weather Radius:",
        ];
        let tooltips: &[(&str, &str)] = &[
            (INACTIVITY_FPS_LIMIT, self.inactivity_fps_limit.tooltip()),
            (
                CHUNK_FADE,
                "How long in seconds chunks should fade in when they're first rendered, if at all.",
            ),
        ];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Video Settings",
            Screen::Options,
            &rows,
            &[],
            sliders,
            disabled,
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    /// Pomme's own settings (Pomme-only): everything the options screens
    /// have no place for, one sub-screen per category, laid out as Controls
    /// lays out its own.
    pub(super) fn build_options_pomme(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let mut rows = vec![OptRow::Pair("Performance...", "Shaders...")];
        // Phones and tablets don't update themselves (`update::enabled`).
        if cfg!(not(mobile)) {
            rows.push(OptRow::PairLeft("Updates..."));
        }
        let nav: &[(&str, Screen)] = &[
            ("Performance...", Screen::OptionsPommePerformance),
            ("Shaders...", Screen::OptionsPommeShaders),
            ("Updates...", Screen::OptionsPommeUpdates),
        ];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Pomme Settings",
            Screen::Options,
            &rows,
            nav,
            &[],
            &[],
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    /// Pomme Settings' Performance category (Pomme-only).
    pub(super) fn build_options_pomme_performance(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let cd = chunks_label(
            CHUNK_DETAIL,
            self.chunk_detail,
            self.chunk_detail >= super::CHUNK_DETAIL_OFF,
        );
        let dt = chunks_label(
            DISTANT_TERRAIN,
            self.distant_terrain,
            self.distant_terrain == 0,
        );
        let rows = [OptRow::Pair(&cd, &dt)];
        let cd_frac = (self.chunk_detail.saturating_sub(super::CHUNK_DETAIL_MIN) as f32
            / super::CHUNK_DETAIL_SPAN)
            .clamp(0.0, 1.0);
        let dt_frac = super::distant_terrain_step(self.distant_terrain) as f32
            / super::DISTANT_TERRAIN_STEPS as f32;
        let sliders: &[(&str, f32)] = &[(CHUNK_DETAIL, cd_frac), (DISTANT_TERRAIN, dt_frac)];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Performance",
            Screen::OptionsPomme,
            &rows,
            &[],
            sliders,
            &[],
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    /// Pomme Settings' Shaders category (Pomme-only).
    pub(super) fn build_options_pomme_shaders(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let shader_label = format!(
            "{SHADER_PACK} {}",
            self.shader_pack.as_deref().unwrap_or("OFF")
        );
        let rows = [OptRow::PairLeft(&shader_label)];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Shaders",
            Screen::OptionsPomme,
            &rows,
            &[],
            &[],
            &[],
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    /// Pomme Settings' Updates category (Pomme-only).
    pub(super) fn build_options_pomme_updates(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let (value, tooltip) = client_updates_text(self.update_channel());
        let label = format!("{CLIENT_UPDATES} {value}");
        let rows = [OptRow::PairLeft(&label)];
        let tooltips: &[(&str, &str)] = &[(CLIENT_UPDATES, tooltip)];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Updates",
            Screen::OptionsPomme,
            &rows,
            &[],
            &[],
            &[],
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_controls(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        // TODO: 26.3's Quit Shortcuts option, between Sprint Window and
        // Operator Items Tab.
        let o = self.controls;
        let sneak = format!("{SNEAK} {}", hold_or_toggle(o.toggle_crouch));
        let sprint = format!("{SPRINT} {}", hold_or_toggle(o.toggle_sprint));
        let attack = format!("{ATTACK} {}", hold_or_toggle(o.toggle_attack));
        let use_item = format!("{USE} {}", hold_or_toggle(o.toggle_use));
        let auto_jump = format!("{AUTO_JUMP} {}", on_off(o.auto_jump));
        let sprint_window = if o.sprint_window == 0 {
            format!("{SPRINT_WINDOW} {}", on_off(false))
        } else {
            format!("{SPRINT_WINDOW} {}", o.sprint_window)
        };
        let operator_tab = format!("{OPERATOR_ITEMS_TAB} {}", on_off(o.operator_items_tab));
        let rows: Vec<OptRow> = vec![
            OptRow::Pair("Mouse Settings...", "Key Binds..."),
            OptRow::Pair(&sneak, &sprint),
            OptRow::Pair(&attack, &use_item),
            OptRow::Pair(&auto_jump, &sprint_window),
            OptRow::PairLeft(&operator_tab),
        ];
        let nav: &[(&str, Screen)] = &[
            ("Mouse Settings...", Screen::OptionsMouse),
            ("Key Binds...", Screen::OptionsKeybinds),
        ];
        let sliders: &[(&str, f32)] = &[(
            SPRINT_WINDOW,
            f32::from(o.sprint_window) / f32::from(MAX_SPRINT_WINDOW),
        )];
        let tooltips: &[(&str, &str)] = &[(
            SPRINT_WINDOW,
            "Time window in ticks where double-tapping the forward key activates sprint.",
        )];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Controls",
            Screen::Options,
            &rows,
            nav,
            sliders,
            &[],
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_mouse(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let sensitivity_label = if self.sensitivity <= 0.0 {
            "Sensitivity: *yawn*".to_string()
        } else if self.sensitivity >= 1.0 {
            "Sensitivity: HYPERSPEED!!!".to_string()
        } else {
            format!("Sensitivity: {}%", (self.sensitivity * 200.0) as u32)
        };
        let invert_x_label = format!("{INVERT_MOUSE_X} {}", on_off(self.invert_mouse_x));
        let invert_y_label = format!("{INVERT_MOUSE_Y} {}", on_off(self.invert_mouse_y));
        let rows: Vec<OptRow> = vec![
            OptRow::Pair(&sensitivity_label, "Scroll Sensitivity: 1.00"),
            OptRow::Pair("Discrete Scrolling: OFF", &invert_x_label),
            OptRow::Pair(&invert_y_label, "Allow Cursor Changes: ON"),
            OptRow::PairLeft("Raw Input: ON"),
        ];
        let sliders: &[(&str, f32)] = &[("Sensitivity:", self.sensitivity)];
        let disabled = &[
            "Scroll Sensitivity:",
            "Discrete Scrolling:",
            "Allow Cursor Changes:",
            "Raw Input:",
        ];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Mouse Settings",
            Screen::OptionsControls,
            &rows,
            &[],
            sliders,
            disabled,
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_keybinds(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &mut KeyBindings,
    ) -> MainMenuResult {
        let capturing = input.binding_capture || self.action_binding.is_some();
        if let Some(action) = self.action_binding
            && let Some(&pressed) = input.binding_presses.first()
        {
            // KeyBindsScreen.keyPressed: Escape unbinds.
            let inputs = if pressed == InputKey::Keyboard(winit::keyboard::KeyCode::Escape) {
                Vec::new()
            } else {
                vec![pressed]
            };
            key_bindings.set(action, inputs);
            self.end_binding_capture();
            self.save_settings(key_bindings);
        }
        // The accepting press must not also activate a widget or navigate back;
        // scrolling still works, as in vanilla.
        let neutral_input = MenuInput {
            cursor: input.cursor,
            dt: input.dt,
            scroll_delta: input.scroll_delta,
            ..MenuInput::default()
        };
        let input = if capturing { &neutral_input } else { input };

        if input.escape {
            self.set_screen(Screen::OptionsControls, key_bindings);
            return empty_result();
        }

        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let btn_h = BTN_H * gs;
        let mut any_hovered = false;
        let mut any_clicked = false;
        let mut elements = vec![MenuElement::BlurBackground];

        self.focus_advance(input);
        let ctx = &mut self.make_focus_ctx(input);

        let mut entries: Vec<_> = key_bindings
            .iter()
            .filter(|binding| binding.action.listed())
            .map(|binding| {
                let action = binding.action;
                (
                    action,
                    binding.inputs.first().copied(),
                    key_bindings.is_default(action),
                )
            })
            .collect();
        entries.sort_by(|(left, ..), (right, ..)| left.compare_ui(*right));
        let categories: Vec<_> = entries
            .chunk_by(|(left, ..), (right, ..)| left.category() == right.category())
            .collect();

        let chrome = push_screen_chrome(&mut elements, sw, sh, gs, "Key Binds");

        // KeyBindsList: 20-high entries in a 340-wide row over the content
        // area, the first 2 below its top, plus 4 of content padding.
        let list_y = chrome.content_top;
        let list_h = chrome.content_bottom - list_y;
        let rows = entries.len() + categories.len();
        let total_h = rows as f32 * btn_h + 4.0 * gs;
        let (row_cursor, row_clicked) = self.scroll_list(input, sw, list_y, list_h, total_h, btn_h);

        let cx = sw / 2.0;
        let label_x = cx - 168.0 * gs;
        let scrollbar_x = cx + 178.0 * gs;
        any_hovered |=
            self.drag_scrollbar(input, scrollbar_x, list_y, list_h, total_h, gs, 32.0 * gs);
        let reset_w = 50.0 * gs;
        let reset_x = scrollbar_x - reset_w - 10.0 * gs;
        let change_w = 75.0 * gs;
        let change_x = reset_x - 5.0 * gs - change_w;
        let label_scroll = common::LabelScroll {
            text_width_fn,
            time_secs: self.created.elapsed().as_secs_f64(),
        };
        // Names sit level with the button labels; category names a pixel
        // higher.
        let text_dy = (btn_h - fs) / 2.0 + 1.0;

        push_scrollbar(
            &mut elements,
            scrollbar_x,
            list_y,
            list_h,
            total_h,
            self.scroll_offset,
            gs,
            32.0 * gs,
        );
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: list_y,
            w: sw,
            h: list_h,
        });
        let mut y = list_y + 2.0 * gs - self.scroll_offset;
        for category in categories {
            elements.push(MenuElement::Text {
                x: cx,
                y: y + text_dy - gs,
                text: category[0].0.category().display_name().into_owned(),
                scale: fs,
                color: WHITE,
                centered: true,
            });
            y += btn_h;

            for &(action, bound, is_default) in category {
                elements.push(MenuElement::Text {
                    x: label_x,
                    y: y + text_dy,
                    text: action.display_name().into_owned(),
                    scale: fs,
                    color: WHITE,
                    centered: false,
                });

                // KeyEntry.refreshEntry: a bound key collides with every other
                // mapping on it, unless both are at their defaults.
                let collisions: Vec<_> = bound
                    .map(|bound| {
                        Action::ALL
                            .iter()
                            .filter_map(|other| entries.iter().find(|(a, ..)| a == other))
                            .filter(|&&(other, other_bound, other_default)| {
                                other != action
                                    && other_bound == Some(bound)
                                    && !(other_default && is_default)
                            })
                            .map(|&(other, ..)| other.display_name())
                            .collect()
                    })
                    .unwrap_or_default();

                // TODO: Display and edit more than the first input per action.
                let name = bound.map_or_else(|| NOT_BOUND.resolve(), |input| input.display_name());
                let yellow = common::rgb(0xffff55);
                let mut spans = vec![TextSpan::new(name.into_owned(), WHITE)];
                if !collisions.is_empty() {
                    spans.insert(0, TextSpan::new("[ ".into(), yellow));
                    spans.push(TextSpan::new(" ]".into(), yellow));
                }
                if self.action_binding == Some(action) {
                    for span in &mut spans {
                        span.color = WHITE;
                        span.underline = true;
                    }
                    spans.insert(0, TextSpan::new("> ".into(), yellow));
                    spans.push(TextSpan::new(" <".into(), yellow));
                }
                if !collisions.is_empty()
                    && common::hit_test(row_cursor, [change_x, y, change_w, btn_h])
                {
                    let text = crate::lang::translate("controls.keybinds.duplicateKeybinds")
                        .unwrap_or("This key is also used for:\n%s")
                        .replace("%s", &collisions.join(", "));
                    common::push_wrapped_tooltip(
                        &mut elements,
                        input.cursor,
                        sw,
                        sh,
                        gs,
                        text,
                        WHITE,
                        common::TOOLTIP_WRAP,
                        text_width_fn,
                    );
                }
                if push_button_label_f(
                    &mut elements,
                    ctx,
                    &mut any_hovered,
                    row_cursor,
                    row_clicked,
                    change_x,
                    y,
                    change_w,
                    btn_h,
                    gs,
                    common::WidgetLabel::Spans(spans),
                    true,
                    Some(&label_scroll),
                ) {
                    self.action_binding = Some(action);
                    any_clicked = true;
                }

                if push_button_f(
                    &mut elements,
                    ctx,
                    &mut any_hovered,
                    row_cursor,
                    row_clicked,
                    reset_x,
                    y,
                    reset_w,
                    btn_h,
                    gs,
                    "Reset",
                    !is_default,
                ) {
                    key_bindings.reset(action);
                    self.save_settings(key_bindings);
                    any_clicked = true;
                }
                if !collisions.is_empty() {
                    elements.push(MenuElement::Rect {
                        x: change_x - 6.0 * gs,
                        y: y + gs,
                        w: 3.0 * gs,
                        h: 17.0 * gs,
                        corner_radius: 0.0,
                        color: COLLISION_STRIPE,
                    });
                }
                y += btn_h;
            }
        }
        elements.push(MenuElement::ScissorPop);

        let footer_w = FOOTER_PAIR_W * gs;
        let gap = FOOTER_PAIR_GAP * gs;
        if push_footer_button(
            &mut elements,
            ctx,
            &mut any_hovered,
            input,
            &chrome,
            cx - footer_w - gap / 2.0,
            footer_w,
            gs,
            "Reset Keys",
            !key_bindings.all_default(),
        ) {
            key_bindings.reset_all();
            self.save_settings(key_bindings);
            any_clicked = true;
        }

        if push_footer_button(
            &mut elements,
            ctx,
            &mut any_hovered,
            input,
            &chrome,
            cx + gap / 2.0,
            footer_w,
            gs,
            "Done",
            true,
        ) {
            self.set_screen(Screen::OptionsControls, key_bindings);
            let mut result = empty_result();
            result.clicked_button = true;
            return result;
        }

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: any_clicked,
        }
    }

    pub(super) fn build_options_chat(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let o = self.chat_options;
        let chat = format!("{CHAT_VISIBILITY} {}", o.visibility.label());
        let colors = format!("{CHAT_COLORS} {}", on_off(o.colors));
        let links = format!("{CHAT_LINKS} {}", on_off(o.links));
        let prompt = format!("{CHAT_LINKS_PROMPT} {}", on_off(o.links_prompt));
        let opacity = chat_opacity_label(o.opacity);
        let bg_opacity = percent_label(TEXT_BACKGROUND_OPACITY, o.text_background_opacity.into());
        let scale = chat_scale_label(o.scale);
        let spacing = percent_label(CHAT_LINE_SPACING, o.line_spacing.into());
        let delay = chat_delay_label(o.delay_secs);
        let width = format!("{CHAT_WIDTH} {}px", o.width_px() as i32);
        let focused = format!("{CHAT_HEIGHT_FOCUSED} {}px", o.height_px(true) as i32);
        let unfocused = format!("{CHAT_HEIGHT_UNFOCUSED} {}px", o.height_px(false) as i32);
        let suggestions = format!("{AUTO_SUGGESTIONS} {}", on_off(o.auto_suggestions));
        let hide_matched = format!("{HIDE_MATCHED_NAMES} ON");
        let secure = format!("{ONLY_SHOW_SECURE_CHAT} {}", on_off(o.only_secure));
        let drafts = format!("{SAVE_CHAT_DRAFTS} {}", on_off(o.save_drafts));
        let rows: Vec<OptRow> = vec![
            OptRow::Pair(&chat, &colors),
            OptRow::Pair(&links, &prompt),
            OptRow::Pair(&opacity, &bg_opacity),
            OptRow::Pair(&scale, &spacing),
            OptRow::Pair(&delay, &width),
            OptRow::Pair(&focused, &unfocused),
            OptRow::Pair("Narrator: OFF", &suggestions),
            OptRow::Pair(&hide_matched, "Reduced Debug Info: OFF"),
            OptRow::Pair(&secure, &drafts),
        ];
        let sliders: &[(&str, f32)] = &[
            (CHAT_OPACITY, o.opacity),
            (TEXT_BACKGROUND_OPACITY, o.text_background_opacity),
            (CHAT_SCALE, o.scale),
            (CHAT_LINE_SPACING, o.line_spacing),
            (CHAT_DELAY, chat_delay_slider(o.delay_secs)),
            (CHAT_WIDTH, o.width),
            (CHAT_HEIGHT_FOCUSED, o.height_focused),
            (CHAT_HEIGHT_UNFOCUSED, o.height_unfocused),
        ];
        // TODO: the menu tooltip wraps at 40% of the screen width and drops
        // `\n`; vanilla `Tooltip.create` splits lines and wraps at 170px.
        let tooltips: &[(&str, &str)] = &[
            (
                HIDE_MATCHED_NAMES,
                "3rd-party Servers may send chat messages in non-standard formats.\nWith this option on, hidden players will be matched based on chat sender names.",
            ),
            (
                ONLY_SHOW_SECURE_CHAT,
                "Only display messages from other players that can be verified to have been sent by that player, and have not been modified.",
            ),
            (
                SAVE_CHAT_DRAFTS,
                "Unsent messages will be saved and can be sent the next time chat is opened.",
            ),
        ];
        let disabled = &["Narrator:", HIDE_MATCHED_NAMES, "Reduced Debug Info:"];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Chat Settings",
            self.settings_back.clone_screen(),
            &rows,
            &[],
            sliders,
            disabled,
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    /// Vanilla `FontOptionsScreen`, opened from the Language screen.
    pub(super) fn build_options_font(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let force_unicode = format!("{FORCE_UNICODE_FONT} {}", on_off(self.force_unicode_font));
        let japanese_variants = format!(
            "{JAPANESE_GLYPH_VARIANTS} {}",
            on_off(self.japanese_glyph_variants)
        );
        let rows = [OptRow::Pair(&force_unicode, &japanese_variants)];
        let tooltips: &[(&str, &str)] = &[(
            JAPANESE_GLYPH_VARIANTS,
            "Uses Japanese variants of CJK characters in the default font.",
        )];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Font Settings",
            Screen::OptionsLanguage,
            &rows,
            &[],
            &[],
            &[],
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_accessibility(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let fov_effect_label = if self.fov_effect_scale <= 0.0 {
            "FOV Effects: OFF".to_string()
        } else {
            format!("FOV Effects: {}%", (self.fov_effect() * 100.0).round())
        };
        let damage_tilt_label = if self.damage_tilt_strength <= 0.0 {
            "Damage Tilt: OFF".to_string()
        } else {
            format!(
                "Damage Tilt: {}%",
                (self.damage_tilt_strength * 100.0).round()
            )
        };
        let glint_speed_label = percent_or_off_label("Glint Speed:", self.glint_speed);
        let glint_strength_label = percent_or_off_label("Glint Strength:", self.glint_strength);
        let o = self.chat_options;
        let bg_opacity = percent_label(TEXT_BACKGROUND_OPACITY, o.text_background_opacity.into());
        let chat_opacity = chat_opacity_label(o.opacity);
        let spacing = percent_label(CHAT_LINE_SPACING, o.line_spacing.into());
        let delay = chat_delay_label(o.delay_secs);
        let (blur_label, blur_frac) = self.menu_background_blur_slider();
        let hide_flashes = format!("{HIDE_SKY_FLASHES} {}", on_off(self.hide_lightning_flashes));
        let rows: Vec<OptRow> = vec![
            OptRow::Pair("Narrator: OFF", self.show_subtitles_label()),
            OptRow::Pair("High Contrast: OFF", &blur_label),
            OptRow::Pair(&bg_opacity, "Background for Chat Only: OFF"),
            OptRow::Pair(&chat_opacity, &spacing),
            OptRow::Pair(&delay, "Notification Time: 10.0s"),
            OptRow::Pair(self.view_bobbing_label(), "Distortion Effects: 100%"),
            OptRow::Pair(&fov_effect_label, "Darkness Pulsing: 100%"),
            OptRow::Pair(&damage_tilt_label, &glint_speed_label),
            OptRow::Pair(&glint_strength_label, &hide_flashes),
            OptRow::Pair("Dark Loading Screen: OFF", "Panorama Scroll Speed: 100%"),
            OptRow::Pair("Hide Splash Texts: OFF", "Narrator Hotkey: ON"),
            OptRow::Pair("Rotate with Minecart: OFF", "High Contrast Outlines: OFF"),
        ];
        let back = self.settings_back.clone_screen();
        let sliders: &[(&str, f32)] = &[
            (TEXT_BACKGROUND_OPACITY, o.text_background_opacity),
            (CHAT_OPACITY, o.opacity),
            (CHAT_LINE_SPACING, o.line_spacing),
            (CHAT_DELAY, chat_delay_slider(o.delay_secs)),
            ("FOV Effects:", self.fov_effect_scale),
            ("Damage Tilt:", self.damage_tilt_strength),
            ("Glint Speed:", self.glint_speed),
            ("Glint Strength:", self.glint_strength),
            (MENU_BACKGROUND_BLUR, blur_frac),
        ];
        let disabled = &[
            "Narrator:",
            "High Contrast:",
            "Background for Chat Only:",
            "Notification Time:",
            "Distortion Effects:",
            "Darkness Pulsing:",
            "Dark Loading Screen:",
            "Panorama Scroll Speed:",
            "Hide Splash Texts:",
            "Narrator Hotkey:",
            "Rotate with Minecart:",
            "High Contrast Outlines:",
        ];
        let tooltips: &[(&str, &str)] = &[(
            HIDE_SKY_FLASHES,
            "Prevents Lightning Bolts or other environmental effects from making the sky flash. \
             The sources of flashes themselves will still be visible.",
        )];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Accessibility Settings",
            back,
            &rows,
            &[],
            sliders,
            disabled,
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_music(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let pct = |v: f32| -> String {
            let p = (v * 100.0).round() as u32;
            if p == 0 {
                "OFF".to_string()
            } else {
                format!("{p}%")
            }
        };
        let master = format!("Master Volume: {}", pct(self.master_volume));
        let music = format!("Music: {}", pct(self.music_volume));
        let jukebox = format!("Jukebox/Note Blocks: {}", pct(self.jukebox_volume));
        let weather = format!("Weather: {}", pct(self.weather_volume));
        let blocks = format!("Blocks: {}", pct(self.blocks_volume));
        let hostile = format!("Hostile Creatures: {}", pct(self.hostile_volume));
        let friendly = format!("Friendly Creatures: {}", pct(self.friendly_volume));
        let players = format!("Players: {}", pct(self.players_volume));
        let ambient = format!("Ambient/Environment: {}", pct(self.ambient_volume));
        let voice = format!("Voice/Speech: {}", pct(self.voice_volume));
        let ui = format!("UI: {}", pct(self.ui_volume));
        let rows: Vec<OptRow> = vec![
            OptRow::Big(&master),
            OptRow::Pair(&music, &jukebox),
            OptRow::Pair(&weather, &blocks),
            OptRow::Pair(&hostile, &friendly),
            OptRow::Pair(&players, &ambient),
            OptRow::Pair(&voice, &ui),
            OptRow::Big("Device: Default"),
            OptRow::Pair(self.show_subtitles_label(), "Directional Audio: OFF"),
            OptRow::Pair("Music Frequency: Normal", "Music Toast: ON"),
        ];
        let sliders: &[(&str, f32)] = &[
            ("Master Volume:", self.master_volume),
            ("Music:", self.music_volume),
            ("Jukebox/Note Blocks:", self.jukebox_volume),
            ("Weather:", self.weather_volume),
            ("Blocks:", self.blocks_volume),
            ("Hostile Creatures:", self.hostile_volume),
            ("Friendly Creatures:", self.friendly_volume),
            ("Players:", self.players_volume),
            ("Ambient/Environment:", self.ambient_volume),
            ("Voice/Speech:", self.voice_volume),
            ("UI:", self.ui_volume),
        ];
        let disabled = &[
            "Device:",
            "Directional Audio:",
            "Music Frequency:",
            "Music Toast:",
        ];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Music & Sounds",
            Screen::Options,
            &rows,
            &[],
            sliders,
            disabled,
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_skin(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let cape = if self.skin_cape {
            "Cape: ON"
        } else {
            "Cape: OFF"
        };
        let jacket = if self.skin_jacket {
            "Jacket: ON"
        } else {
            "Jacket: OFF"
        };
        let left_sleeve = if self.skin_left_sleeve {
            "Left Sleeve: ON"
        } else {
            "Left Sleeve: OFF"
        };
        let right_sleeve = if self.skin_right_sleeve {
            "Right Sleeve: ON"
        } else {
            "Right Sleeve: OFF"
        };
        let left_pants = if self.skin_left_pants {
            "Left Pants Leg: ON"
        } else {
            "Left Pants Leg: OFF"
        };
        let right_pants = if self.skin_right_pants {
            "Right Pants Leg: ON"
        } else {
            "Right Pants Leg: OFF"
        };
        let hat = if self.skin_hat { "Hat: ON" } else { "Hat: OFF" };
        let main_hand = if self.skin_main_hand_right {
            "Main Hand: Right"
        } else {
            "Main Hand: Left"
        };
        let rows: Vec<OptRow> = vec![
            OptRow::Pair(cape, jacket),
            OptRow::Pair(left_sleeve, right_sleeve),
            OptRow::Pair(left_pants, right_pants),
            OptRow::Pair(hat, main_hand),
        ];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Skin Customization",
            Screen::Options,
            &rows,
            &[],
            &[],
            &[],
            true,
            &[],
            text_width_fn,
            key_bindings,
        )
    }

    pub(super) fn build_options_online(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let online_status_label = if self.show_online_status {
            "Show Online Status: ON"
        } else {
            "Show Online Status: OFF"
        };
        let current_server_label = if self.show_current_server {
            "Show Current Server: ON"
        } else {
            "Show Current Server: OFF"
        };
        let rows: Vec<OptRow> = vec![
            OptRow::Pair("Realms Notifications: ON", "Allow Server Listings: ON"),
            OptRow::Pair(online_status_label, current_server_label),
        ];
        let tooltips: &[(&str, &str)] = &[
            (
                "Realms Notifications:",
                "Receive notifications about Realms updates",
            ),
            (
                "Allow Server Listings:",
                "Allow servers to list your name in their player list",
            ),
            (
                "Show Online Status:",
                "Allow friends to see when you're online",
            ),
            (
                "Show Current Server:",
                "Allow friends to see which server you're on",
            ),
        ];
        let disabled = &[
            "Realms Notifications:",
            "Allow Server Listings:",
            "Show Online Status:",
            "Show Current Server:",
        ];
        self.build_options_grid(
            sw,
            sh,
            input,
            "Online Options...",
            Screen::Options,
            &rows,
            &[],
            &[],
            disabled,
            true,
            tooltips,
            text_width_fn,
            key_bindings,
        )
    }

    /// An options screen: `rows` under its title and over Done. With
    /// `options_list` they scroll as an `OptionsList` between the shared
    /// header and footer; without, they take the Options screen's own layout
    /// ([`RootLayout`]), the first in its header and the rest in its grid.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_options_grid(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        title: &str,
        back: Screen,
        rows: &[OptRow],
        nav: &[(&str, Screen)],
        sliders: &[(&'static str, f32)],
        disabled: &[&str],
        options_list: bool,
        tooltips: &[(&str, &str)],
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        if input.escape {
            self.set_screen(back.clone_screen(), key_bindings);
            return empty_result();
        }

        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let big_w = 310.0 * gs;
        let small_w = 150.0 * gs;
        let row_h = 25.0 * gs;
        let lh = 9.0 * gs;
        let btn_dy = (row_h - btn_h) / 2.0;
        let cx = sw / 2.0;
        let root = (!options_list)
            .then(|| RootLayout::new(common::gui_size(sh, gs), rows.len().saturating_sub(1)));
        let done_w = 200.0 * gs;
        let (left_x, right_x, center_x, done_x) = if root.is_some() {
            let left_x = common::gui_aligned(sw, RootLayout::ROW_W, gs, 0.5);
            let cell_w = RootLayout::CELL_W * gs;
            (
                left_x,
                left_x + cell_w,
                left_x + cell_w / 2.0,
                common::gui_aligned(sw, 200.0, gs, 0.5),
            )
        } else {
            let left_x = cx - 155.0 * gs;
            (
                left_x,
                left_x + 160.0 * gs,
                cx - small_w / 2.0,
                cx - done_w / 2.0,
            )
        };
        let cursor = input.cursor;
        let clicked = input.clicked;

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        let mut any_clicked = false;

        let (content_top, content_bottom, done_y);

        if let Some(root) = &root {
            content_top = RootLayout::HEADER_H * gs;
            content_bottom = sh - HEADER_FOOTER_H * gs;
            done_y = root.done_y * gs;

            common::push_menu_background(&mut elements, sw, sh);

            elements.push(MenuElement::Text {
                x: common::gui_half_width(sw, gs),
                y: root.title_y * gs,
                text: title.into(),
                scale: fs,
                color: WHITE,
                centered: true,
            });
        } else {
            let chrome = push_screen_chrome(&mut elements, sw, sh, gs, title);
            content_top = chrome.content_top;
            content_bottom = chrome.content_bottom;
            done_y = chrome.done_y;
        }

        let content_pad = if options_list { 4.0 * gs } else { 0.0 };
        // Vertical advance per row (vanilla OptionsList: 25px pitch; headers
        // pad above).
        let header_pad_top = |i: usize| if i == 0 { 0.0 } else { 2.0 * lh };
        let row_advance = |i: usize, row: &OptRow| -> f32 {
            match row {
                OptRow::Header(_) => header_pad_top(i) + lh + 4.0 * gs,
                _ => row_h,
            }
        };
        let grid_h: f32 = rows
            .iter()
            .enumerate()
            .map(|(i, row)| row_advance(i, row))
            .sum();
        let content_h = content_bottom - content_top;
        let list_h = grid_h + content_pad;
        let scrollable = options_list && list_h > content_h;
        // `AbstractSelectionList.scrollBarX`: 8 right of the 310-wide rows.
        let scrollbar_x = cx + 163.0 * gs;
        if scrollable {
            let max_scroll = (list_h - content_h).max(0.0);
            if common::hit_test(cursor, [0.0, content_top, sw, content_h]) {
                self.scroll_offset -= input.scroll_delta * 20.0 * gs;
            }
            self.scroll_offset = self.scroll_offset.clamp(0.0, max_scroll);
            any_hovered |= self.drag_scrollbar(
                input,
                scrollbar_x,
                content_top,
                content_h,
                list_h,
                gs,
                32.0 * gs,
            );
        } else {
            self.scroll_offset = 0.0;
        }
        let scroll = if scrollable { self.scroll_offset } else { 0.0 };
        let top_y = content_top + content_pad - scroll;
        let mut slider_results: Vec<(&str, f32)> = Vec::new();
        let label_scroll = common::LabelScroll {
            text_width_fn,
            time_secs: self.created.elapsed().as_secs_f64(),
        };

        if options_list {
            elements.push(MenuElement::ScissorPush {
                x: 0.0,
                y: content_top,
                w: sw,
                h: content_bottom - content_top,
            });
        }

        // Rewording a label would silently re-enable its control, so catch a
        // prefix that no longer matches anything.
        #[cfg(debug_assertions)]
        {
            for p in disabled {
                debug_assert!(
                    rows.iter().flat_map(row_labels).any(|l| l.starts_with(p)),
                    "{title}: disabled prefix {p:?} matches no row",
                );
            }
        }

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);

        let mut y_cursor = top_y;
        for (i, row) in rows.iter().enumerate() {
            let by = match &root {
                Some(root) => root.row_y(i) * gs,
                None => y_cursor + btn_dy,
            };
            let mut widgets: Vec<(&str, f32, f32)> = Vec::new();
            match row {
                OptRow::Header(title) => {
                    let pad_top = header_pad_top(i);
                    elements.push(MenuElement::Text {
                        x: left_x,
                        y: y_cursor + pad_top + (lh - fs) / 2.0,
                        text: (*title).into(),
                        scale: fs,
                        color: WHITE,
                        centered: false,
                    });
                }
                OptRow::Big(label) => widgets.push((*label, left_x, big_w)),
                OptRow::Pair(a, b) => {
                    widgets.push((*a, left_x, small_w));
                    widgets.push((*b, right_x, small_w));
                }
                OptRow::PairLeft(a) => widgets.push((*a, left_x, small_w)),
                OptRow::Center(a) => widgets.push((*a, center_x, small_w)),
            }
            for (label, bx, bw) in widgets {
                let enabled = option_enabled(label, disabled);
                let hit = common::hit_test(cursor, [bx, by, bw, btn_h]);
                let hovered = enabled && hit;
                // Vanilla keys tooltips off `isHovered`, which ignores `active`
                // (`AbstractWidget.extractTooltipForNextRenderPass`).
                // TODO: a widget focused from the keyboard shows its tooltip
                // too, placed by `BelowOrAboveWidgetTooltipPositioner`.
                if hit && let Some((_, tip)) = tooltips.iter().find(|(p, _)| label.starts_with(p)) {
                    let widget = (by, btn_h);
                    common::push_widget_tooltip(&mut elements, cursor, sw, sh, gs, tip, widget);
                }
                if let Some((prefix, value)) = sliders.iter().find(|(p, _)| label.starts_with(p)) {
                    let prev_focus = ctx.focus;
                    let focused = ctx.focused(enabled, hovered);
                    // `setFocused` only re-arms editing when focus moves, so
                    // re-clicking a locked slider leaves it locked.
                    if focused && ctx.focus != prev_focus {
                        self.slider_can_change_value = true;
                    }
                    if focused && ctx.activate {
                        self.slider_can_change_value = !self.slider_can_change_value;
                    }
                    let is_active = self.active_slider == Some(*prefix);
                    let result = common::push_slider(
                        &mut elements,
                        cursor,
                        input.clicked,
                        input.mouse_held,
                        bx,
                        by,
                        bw,
                        btn_h,
                        gs,
                        fs,
                        label,
                        *value,
                        enabled,
                        focused,
                        self.slider_can_change_value,
                        is_active,
                        &label_scroll,
                    );
                    any_hovered |= result.hovered;
                    if result.dragging {
                        self.active_slider = Some(*prefix);
                    }
                    if let Some(v) = result.new_value {
                        slider_results.push((prefix, v));
                    }
                    let steps = input.arrow_steps();
                    if focused && self.slider_can_change_value && steps != 0 {
                        let step = self.slider_key_step(prefix, bw, gs);
                        slider_results
                            .push((prefix, (*value + steps as f32 * step).clamp(0.0, 1.0)));
                    }
                    // `onRelease`: the click sound the press skipped. Also
                    // covers a press and release inside one frame.
                    if !input.mouse_held && (is_active || result.dragging) {
                        self.active_slider = None;
                        any_clicked = true;
                    }
                    continue;
                }

                let focused = ctx.focused(enabled, hovered);
                let draw_cursor =
                    helpers::focus_cursor(focused, hovered, bx, by, bw, btn_h, cursor);
                common::push_button_scrolling(
                    &mut elements,
                    draw_cursor,
                    bx,
                    by,
                    bw,
                    btn_h,
                    gs,
                    fs,
                    label,
                    enabled,
                    &label_scroll,
                );
                any_hovered |= hovered;
                if (clicked && hovered) || (focused && ctx.activate) {
                    any_clicked = true;
                    if let Some((_, target)) = nav.iter().find(|(l, _)| *l == label) {
                        if matches!(target, Screen::OptionsResourcePacks) {
                            self.rescan_packs = true;
                        }
                        self.set_screen(target.clone_screen(), key_bindings);
                        if matches!(self.screen, Screen::OptionsResourcePacks) {
                            self.focused_field = Some(0);
                            self.pack_search.set_focused(true);
                        }
                    }
                    if label.starts_with("GUI Scale:") {
                        // Capped at what Auto resolves to, as vanilla's range
                        // is.
                        let max =
                            crate::ui::hud::gui_scale(sw, sh, 0, self.force_unicode_font) as u32;
                        self.gui_scale_setting = (self.gui_scale_setting + 1) % (max + 1);
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Fullscreen:") {
                        self.set_display_mode(self.display_mode.cycle(), key_bindings);
                    }
                    if label.starts_with("Clouds:") {
                        self.cloud_mode = self.cloud_mode.cycle();
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(CLIENT_UPDATES) {
                        self.nightly_builds = !self.nightly_builds;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(SHADER_PACK) {
                        self.shader_pack =
                            next_shader_pack(&self.shader_packs_dir, self.shader_pack.as_deref());
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(INACTIVITY_FPS_LIMIT) {
                        self.inactivity_fps_limit = self.inactivity_fps_limit.cycle();
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Attack Indicator:") {
                        self.attack_indicator = self.attack_indicator.cycle();
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("View Bobbing:") {
                        self.view_bobbing = !self.view_bobbing;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Show Autosave Indicator:") {
                        self.show_autosave_indicator = !self.show_autosave_indicator;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("VSync:") {
                        self.vsync = !self.vsync;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Show Subtitles:") {
                        self.show_subtitles = !self.show_subtitles;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(HIDE_SKY_FLASHES) {
                        self.hide_lightning_flashes = !self.hide_lightning_flashes;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(FORCE_UNICODE_FONT) {
                        self.force_unicode_font = !self.force_unicode_font;
                        self.reload_fonts = true;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(JAPANESE_GLYPH_VARIANTS) {
                        self.japanese_glyph_variants = !self.japanese_glyph_variants;
                        self.reload_fonts = true;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(INVERT_MOUSE_X) {
                        self.invert_mouse_x = !self.invert_mouse_x;
                        self.save_settings(key_bindings);
                    }
                    let controls = &mut self.controls;
                    let control = [
                        (SNEAK, &mut controls.toggle_crouch),
                        (SPRINT, &mut controls.toggle_sprint),
                        (ATTACK, &mut controls.toggle_attack),
                        (USE, &mut controls.toggle_use),
                        (AUTO_JUMP, &mut controls.auto_jump),
                        (OPERATOR_ITEMS_TAB, &mut controls.operator_items_tab),
                    ]
                    .into_iter()
                    .find(|(prefix, _)| label.starts_with(prefix));
                    if let Some((_, value)) = control {
                        *value = !*value;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(INVERT_MOUSE_Y) {
                        self.invert_mouse_y = !self.invert_mouse_y;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Vignette:") {
                        self.vignette = !self.vignette;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Entity Shadows:") {
                        self.entity_shadows = !self.entity_shadows;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Show Online Status:") {
                        self.show_online_status = !self.show_online_status;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Show Current Server:") {
                        self.show_current_server = !self.show_current_server;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(CHAT_VISIBILITY) {
                        self.chat_options.visibility = self.chat_options.visibility.cycle();
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(CHAT_COLORS) {
                        self.chat_options.colors = !self.chat_options.colors;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(CHAT_LINKS) {
                        self.chat_options.links = !self.chat_options.links;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(CHAT_LINKS_PROMPT) {
                        self.chat_options.links_prompt = !self.chat_options.links_prompt;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(AUTO_SUGGESTIONS) {
                        self.chat_options.auto_suggestions = !self.chat_options.auto_suggestions;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(ONLY_SHOW_SECURE_CHAT) {
                        self.chat_options.only_secure = !self.chat_options.only_secure;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with(SAVE_CHAT_DRAFTS) {
                        self.chat_options.save_drafts = !self.chat_options.save_drafts;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Cape:") {
                        self.skin_cape = !self.skin_cape;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Jacket:") {
                        self.skin_jacket = !self.skin_jacket;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Left Sleeve:") {
                        self.skin_left_sleeve = !self.skin_left_sleeve;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Right Sleeve:") {
                        self.skin_right_sleeve = !self.skin_right_sleeve;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Left Pants Leg:") {
                        self.skin_left_pants = !self.skin_left_pants;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Right Pants Leg:") {
                        self.skin_right_pants = !self.skin_right_pants;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Hat:") {
                        self.skin_hat = !self.skin_hat;
                        self.save_settings(key_bindings);
                    }
                    if label.starts_with("Main Hand:") {
                        self.set_main_hand_right(!self.skin_main_hand_right, key_bindings);
                    }
                }
            }
            y_cursor += row_advance(i, row);
        }

        for (prefix, value) in &slider_results {
            let v = *value;
            let span = self.discrete_slider_span(prefix).unwrap_or(1.0);
            match *prefix {
                "Render Distance:" => self.render_distance = (2.0 + v * span).round() as u32,
                CHUNK_DETAIL => {
                    self.chunk_detail = super::CHUNK_DETAIL_MIN + (v * span).round() as u32
                }
                DISTANT_TERRAIN => {
                    self.distant_terrain = super::distant_terrain_chunks((v * span).round() as u32)
                }
                "Simulation Distance:" => {
                    self.simulation_distance = (5.0 + v * span).round() as u32
                }
                "Max Framerate:" => self.max_framerate = 10 + 10 * (v * span).round() as u32,
                "FOV:" => self.fov = (30.0 + v * span).round() as u32,
                MENU_BACKGROUND_BLUR => {
                    self.set_menu_background_blurriness((v * span).round() as u8)
                }
                CHUNK_FADE => self.set_chunk_fade((v * span).round() as u8),
                SPRINT_WINDOW => self.controls.sprint_window = (v * span).round() as u8,
                "FOV Effects:" => self.fov_effect_scale = v,
                "Damage Tilt:" => self.damage_tilt_strength = v,
                "Glint Speed:" => self.glint_speed = v,
                "Glint Strength:" => self.glint_strength = v,
                BRIGHTNESS => self.brightness = v,
                "Sensitivity:" => self.sensitivity = v,
                "Master Volume:" => self.master_volume = v,
                "Music:" => self.music_volume = v,
                "Jukebox/Note Blocks:" => self.jukebox_volume = v,
                "Weather:" => self.weather_volume = v,
                "Blocks:" => self.blocks_volume = v,
                "Hostile Creatures:" => self.hostile_volume = v,
                "Friendly Creatures:" => self.friendly_volume = v,
                "Players:" => self.players_volume = v,
                "Ambient/Environment:" => self.ambient_volume = v,
                "Voice/Speech:" => self.voice_volume = v,
                "UI:" => self.ui_volume = v,
                CHAT_OPACITY => self.chat_options.opacity = v,
                TEXT_BACKGROUND_OPACITY => self.chat_options.text_background_opacity = v,
                CHAT_SCALE => self.chat_options.scale = v,
                CHAT_LINE_SPACING => self.chat_options.line_spacing = v,
                CHAT_DELAY => self.chat_options.delay_secs = chat_delay_from_slider(v),
                CHAT_WIDTH => self.chat_options.width = v,
                CHAT_HEIGHT_FOCUSED => self.chat_options.height_focused = v,
                CHAT_HEIGHT_UNFOCUSED => self.chat_options.height_unfocused = v,
                _ => continue,
            }
            self.settings_dirty = true;
        }

        if options_list {
            elements.push(MenuElement::ScissorPop);
        }

        if scrollable {
            push_scrollbar(
                &mut elements,
                scrollbar_x,
                content_top,
                content_h,
                list_h,
                scroll,
                gs,
                32.0 * gs,
            );
        }

        let done_h = common::hit_test(cursor, [done_x, done_y, done_w, btn_h]);
        let done_focused = ctx.focused(true, done_h);
        let done_cursor =
            helpers::focus_cursor(done_focused, done_h, done_x, done_y, done_w, btn_h, cursor);
        common::push_button_scrolling(
            &mut elements,
            done_cursor,
            done_x,
            done_y,
            done_w,
            btn_h,
            gs,
            fs,
            "Done",
            true,
            &label_scroll,
        );
        any_hovered |= done_h;
        if (clicked && done_h) || (done_focused && ctx.activate) {
            any_clicked = true;
            self.set_screen(back, key_bindings);
        }
        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: any_clicked,
        }
    }

    pub(super) fn build_options_resource_packs(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        if input.escape {
            self.pack_search.clear();
            self.set_screen(Screen::Options, key_bindings);
            return empty_result();
        }

        self.cycle_fields(input, 1);

        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let gap = BTN_GAP * gs;
        let cx = sw / 2.0;
        let cursor = input.cursor;
        let clicked = input.clicked;

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;

        common::push_menu_background(&mut elements, sw, sh);

        let pad = 4.0 * gs;
        let entry_h = 36.0 * gs;
        let entry_gap = 2.0 * gs;
        let small_fs = 6.0 * gs;
        let list_w = 200.0 * gs;
        let list_gap = 15.0 * gs;
        let left_x = cx - list_gap - list_w;
        let right_x = cx + list_gap;
        let text_x = 34.0 * gs;
        let field_h = 15.0 * gs;
        let hover_color: [f32; 4] = [1.0, 1.0, 1.0, 0.1];
        let drag_text = "Drag and drop files into this window to add packs";

        let mut header_y = pad;
        elements.push(MenuElement::Text {
            x: cx,
            y: header_y,
            text: "Select Resource Packs".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        header_y += fs + pad;
        elements.push(MenuElement::Text {
            x: cx,
            y: header_y,
            text: drag_text.into(),
            scale: fs,
            color: COL_DIM,
            centered: true,
        });
        header_y += fs + pad;

        let field_x = cx - list_w / 2.0;
        self.text_field(
            &mut elements,
            TextTarget::PackSearch,
            0,
            input,
            field_x,
            header_y,
            list_w,
            field_h,
            fs,
            gs,
            text_width_fn,
        );
        push_field_hint(
            &mut elements,
            &self.pack_search,
            self.focused_field == Some(0),
            field_x,
            header_y,
            field_h,
            fs,
            gs,
            "Search...",
        );
        header_y += field_h + pad;

        let content_top = header_y;
        let footer_h = HEADER_FOOTER_H * gs;
        let content_bottom = sh - footer_h;
        let done_y = sh - footer_h + (footer_h - btn_h) / 2.0;

        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: content_top,
            w: sw,
            h: content_bottom - content_top,
        });

        let list_top = content_top + pad;
        let label_h = fs * 1.5;

        elements.push(MenuElement::Text {
            x: left_x + list_w / 2.0,
            y: list_top + (label_h - fs) / 2.0,
            text: "Available".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        elements.push(MenuElement::Text {
            x: right_x + list_w / 2.0,
            y: list_top + (label_h - fs) / 2.0,
            text: "Selected".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });

        let entries_top = list_top + label_h + pad;

        let search_lower = self.pack_search.value().to_lowercase();
        let available: Vec<_> = self
            .available_packs
            .iter()
            .filter(|p| {
                !p.enabled
                    && (search_lower.is_empty()
                        || p.name.to_lowercase().contains(&search_lower)
                        || p.description.to_lowercase().contains(&search_lower))
            })
            .cloned()
            .collect();

        let push_entry = |elements: &mut Vec<MenuElement>,
                          any_hovered: &mut bool,
                          panel_x: f32,
                          ey: f32,
                          name: &str,
                          desc: &str,
                          name_color: [f32; 4],
                          compat: PackCompat,
                          interactive: bool|
         -> bool {
            let hovered = interactive && common::hit_test(cursor, [panel_x, ey, list_w, entry_h]);
            if hovered {
                elements.push(MenuElement::Rect {
                    x: panel_x,
                    y: ey,
                    w: list_w,
                    h: entry_h,
                    corner_radius: 0.0,
                    color: hover_color,
                });
            }
            elements.push(MenuElement::Text {
                x: panel_x + text_x,
                y: ey + 4.0 * gs,
                text: name.into(),
                scale: fs,
                color: name_color,
                centered: false,
            });
            elements.push(MenuElement::Text {
                x: panel_x + text_x,
                y: ey + 4.0 * gs + fs + gs,
                text: desc.into(),
                scale: small_fs,
                color: COL_DIM,
                centered: false,
            });
            let (ct, cc) = compat_label(compat);
            elements.push(MenuElement::Text {
                x: panel_x + text_x,
                y: ey + 4.0 * gs + fs + gs + small_fs + gs,
                text: ct.into(),
                scale: small_fs,
                color: cc,
                centered: false,
            });
            *any_hovered |= hovered;
            hovered
        };

        for (i, pack) in available.iter().enumerate() {
            let ey = entries_top + i as f32 * (entry_h + entry_gap);
            if push_entry(
                &mut elements,
                &mut any_hovered,
                left_x,
                ey,
                &pack.name,
                &pack.description,
                WHITE,
                pack.compat,
                true,
            ) && clicked
            {
                self.toggle_resource_pack(pack.id.clone(), true);
            }
        }

        let selected: Vec<_> = self.active_packs.clone();
        let default_offset = selected.len() as f32;

        for (i, pack) in selected.iter().enumerate() {
            let ey = entries_top + i as f32 * (entry_h + entry_gap);
            let is_server = pack.is_server;
            let label = if is_server {
                format!("[Server] {}", pack.name)
            } else {
                pack.name.clone()
            };
            let name_color = if is_server {
                common::COL_DISABLED
            } else {
                WHITE
            };
            if push_entry(
                &mut elements,
                &mut any_hovered,
                right_x,
                ey,
                &label,
                &pack.description,
                name_color,
                pack.compat,
                !is_server,
            ) && clicked
            {
                self.toggle_resource_pack(pack.id.clone(), false);
            }
        }

        push_entry(
            &mut elements,
            &mut any_hovered,
            right_x,
            entries_top + default_offset * (entry_h + entry_gap),
            "Default",
            "The default look and feel of Minecraft",
            WHITE,
            PackCompat::Compatible,
            false,
        );

        elements.push(MenuElement::ScissorPop);

        let btn_w = 150.0 * gs;
        let h = common::push_button(
            &mut elements,
            cursor,
            cx - btn_w - gap / 2.0,
            done_y,
            btn_w,
            btn_h,
            gs,
            fs,
            "Open Pack Folder",
            true,
        );
        any_hovered |= h;
        if clicked && h {
            let _ = open::that_detached(&self.packs_dir);
        }

        let h = common::push_button(
            &mut elements,
            cursor,
            cx + gap / 2.0,
            done_y,
            btn_w,
            btn_h,
            gs,
            fs,
            "Done",
            true,
        );
        any_hovered |= h;
        if clicked && h {
            self.pack_search.clear();
            self.set_screen(Screen::Options, key_bindings);
        }

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_options_stub(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        title: &str,
        back: Screen,
        footer_nav: Option<(&str, Screen)>,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        if input.escape {
            self.set_screen(back.clone_screen(), key_bindings);
            return empty_result();
        }

        let gs = self.gui_scale(sw, sh);
        let cx = sw / 2.0;

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;

        let chrome = push_screen_chrome(&mut elements, sw, sh, gs, title);

        let body_fs = 10.0 * gs;
        elements.push(MenuElement::Text {
            x: cx,
            y: (chrome.content_top + chrome.content_bottom) / 2.0 - body_fs / 2.0,
            text: "Coming soon".into(),
            scale: body_fs,
            color: COL_DIM,
            centered: true,
        });

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);
        let done = if let Some((label, target)) = footer_nav {
            // Vanilla `LanguageSelectScreen`: two buttons in the footer.
            let (w, gap) = (FOOTER_PAIR_W * gs, FOOTER_PAIR_GAP * gs);
            let x = cx - w - gap / 2.0;
            let mut push = |x, label| {
                push_footer_button(
                    &mut elements,
                    &mut ctx,
                    &mut any_hovered,
                    input,
                    &chrome,
                    x,
                    w,
                    gs,
                    label,
                    true,
                )
            };
            if push(x, label) {
                self.set_screen(target, key_bindings);
            }
            push(x + w + gap, "Done")
        } else {
            push_done_button(
                &mut elements,
                &mut ctx,
                &mut any_hovered,
                input,
                &chrome,
                cx,
                gs,
            )
        };
        if done {
            self.set_screen(back, key_bindings);
        }
        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: ctx.fired,
        }
    }
}

/// The pack after `current` in `dir` (folders and zips, by name), wrapping
/// through off.
fn next_shader_pack(dir: &std::path::Path, current: Option<&str>) -> Option<String> {
    let mut packs: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            path.is_dir()
                || path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    packs.sort();
    match current.and_then(|c| packs.iter().position(|p| p == c)) {
        Some(i) => packs.get(i + 1).cloned(),
        None if current.is_some() => None,
        None => packs.into_iter().next(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text_edit::KeyMods;

    #[test]
    fn disabled_prefixes_match_dynamic_option_labels() {
        let disabled = &["Simulation Distance:", "Graphics:"];

        assert!(!option_enabled("Simulation Distance: 12 chunks", disabled));
        assert!(!option_enabled("Graphics: Fancy", disabled));
        assert!(option_enabled("Render Distance: 12 chunks", disabled));
        assert!(option_enabled("Graphics Backend: Default", disabled));
    }

    #[test]
    fn a_server_view_distance_widens_the_render_distance_slider_past_32_only() {
        let mut key_bindings = crate::app::input::KeyBindings::default();
        let mut menu = super::super::test_menu("", &mut key_bindings);
        assert_eq!(menu.render_distance_max(), 32);
        menu.server_render_distance = 10;
        assert_eq!(menu.render_distance_max(), 32);
        menu.server_render_distance = 128;
        assert_eq!(menu.render_distance_max(), 128);
    }

    #[test]
    fn brightness_label_names_its_ends_and_default() {
        assert_eq!(brightness_label(0.0), "Brightness: Moody");
        assert_eq!(brightness_label(0.5), "Brightness: Default");
        assert_eq!(brightness_label(1.0), "Brightness: Bright");
        assert_eq!(brightness_label(0.379), "Brightness: 37");
    }

    #[test]
    fn menu_background_blur_label_is_generic_value_or_off() {
        assert_eq!(menu_background_blur_label(0), "Menu Background Blur: OFF");
        assert_eq!(menu_background_blur_label(5), "Menu Background Blur: 5");
        assert_eq!(menu_background_blur_label(10), "Menu Background Blur: 10");
    }

    #[test]
    fn chat_option_labels_match_vanilla() {
        let o = crate::ui::chat::ChatOptions::default();
        assert_eq!(chat_opacity_label(o.opacity), "Chat Text Opacity: 100%");
        assert_eq!(chat_opacity_label(0.0), "Chat Text Opacity: 10%");
        assert_eq!(
            percent_label(TEXT_BACKGROUND_OPACITY, 0.29_f32.into()),
            "Text Background Opacity: 28%"
        );
        assert_eq!(chat_scale_label(o.scale), "Chat Text Size: 100%");
        assert_eq!(chat_scale_label(0.0), "Chat Text Size: OFF");
        assert_eq!(chat_delay_label(o.delay_secs), "Chat Delay: None");
        assert_eq!(chat_delay_label(0.5), "Chat Delay: 0.5 second(s)");
        assert_eq!(chat_delay_label(6.0), "Chat Delay: 6.0 second(s)");
    }

    #[test]
    fn chat_delay_slider_round_trips_and_steps() {
        let step = 1.0 / CHAT_DELAY_MAX_TENTHS as f32;
        for tenths in 0..=CHAT_DELAY_MAX_TENTHS {
            let secs = tenths as f32 / 10.0;
            let slider = chat_delay_slider(secs);
            assert_eq!(chat_delay_from_slider(slider), secs, "{tenths}");
            let next = chat_delay_from_slider((slider + step).clamp(0.0, 1.0));
            let prev = chat_delay_from_slider((slider - step).clamp(0.0, 1.0));
            let tenths_of = |s: f32| (s * 10.0).round() as i32;
            assert_eq!(tenths_of(next), (tenths + 1).min(CHAT_DELAY_MAX_TENTHS));
            assert_eq!(tenths_of(prev), (tenths - 1).max(0));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn test_slider(
        cursor: (f32, f32),
        mouse_pressed: bool,
        mouse_held: bool,
        enabled: bool,
        focused: bool,
        can_change_value: bool,
        dragging: bool,
    ) -> (common::SliderResult, Vec<MenuElement>) {
        let mut elements = Vec::new();
        let text_width = |_: &str, _: f32| 0.0;
        let scroll = common::LabelScroll {
            text_width_fn: &text_width,
            time_secs: 0.0,
        };
        let result = common::push_slider(
            &mut elements,
            cursor,
            mouse_pressed,
            mouse_held,
            0.0,
            0.0,
            100.0,
            20.0,
            1.0,
            common::FONT_SIZE,
            "FOV: 70",
            0.5,
            enabled,
            focused,
            can_change_value,
            dragging,
            &scroll,
        );
        (result, elements)
    }

    fn sprites(elements: &[MenuElement]) -> Vec<SpriteId> {
        elements
            .iter()
            .filter_map(|e| match e {
                MenuElement::NineSlice { sprite, .. } | MenuElement::Image { sprite, .. } => {
                    Some(*sprite)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn disabled_slider_cannot_hover_or_drag() {
        let (result, _) = test_slider((50.0, 10.0), true, true, false, true, true, true);

        assert!(!result.hovered);
        assert!(!result.dragging);
        assert_eq!(result.new_value, None);
    }

    #[test]
    fn held_mouse_does_not_start_slider_without_press() {
        let (result, _) = test_slider((75.0, 10.0), false, true, true, false, true, false);

        assert!(result.hovered);
        assert!(!result.dragging);
        assert_eq!(result.new_value, None);
    }

    #[test]
    fn focused_slider_highlights_handle_until_locked() {
        let (result, elements) = test_slider((-10.0, -10.0), false, false, true, true, true, false);
        assert!(!result.hovered);
        assert_eq!(
            sprites(&elements),
            [SpriteId::SliderTrack, SpriteId::SliderHandleHover]
        );

        let (_, elements) = test_slider((-10.0, -10.0), false, false, true, true, false, false);
        assert_eq!(
            sprites(&elements),
            [SpriteId::SliderTrackHover, SpriteId::SliderHandle]
        );
    }

    #[test]
    fn active_slider_keeps_drag_capture_outside_its_bounds() {
        let (result, _) = test_slider((150.0, 10.0), false, true, true, true, true, true);

        assert!(!result.hovered);
        assert!(result.dragging);
        assert_eq!(result.new_value, Some(1.0));
    }

    #[test]
    fn binding_capture_replaces_all_inputs_without_activating_done() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-keybind-capture-test", &mut key_bindings);
        menu.set_screen(Screen::OptionsKeybinds, &key_bindings);
        menu.action_binding = Some(Action::Jump);
        menu.build_options_keybinds(
            800.0,
            600.0,
            &MenuInput {
                binding_capture: true,
                binding_presses: vec![
                    InputKey::Mouse(winit::event::MouseButton::Left),
                    InputKey::Keyboard(winit::keyboard::KeyCode::KeyW),
                ],
                cursor: (400.0, 575.0),
                clicked: true,
                enter: true,
                ..MenuInput::default()
            },
            &|_, _| 0.0,
            &mut key_bindings,
        );
        assert!(matches!(menu.screen, Screen::OptionsKeybinds));
        assert!(menu.action_binding.is_none());
        assert!(matches!(
            jump_inputs(&key_bindings),
            [InputKey::Mouse(winit::event::MouseButton::Left)]
        ));
    }

    fn jump_inputs(key_bindings: &KeyBindings) -> &[InputKey] {
        key_bindings
            .iter()
            .find(|entry| entry.action == Action::Jump)
            .unwrap()
            .inputs
    }

    #[test]
    fn escape_capture_unbinds_instead_of_navigating_back() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-keybind-unbind-test", &mut key_bindings);
        menu.set_screen(Screen::OptionsKeybinds, &key_bindings);
        menu.action_binding = Some(Action::Jump);
        menu.build_options_keybinds(
            800.0,
            600.0,
            &MenuInput {
                binding_capture: true,
                binding_presses: vec![InputKey::Keyboard(winit::keyboard::KeyCode::Escape)],
                escape: true,
                ..MenuInput::default()
            },
            &|_, _| 0.0,
            &mut key_bindings,
        );
        assert!(matches!(menu.screen, Screen::OptionsKeybinds));
        assert!(menu.action_binding.is_none());
        assert!(jump_inputs(&key_bindings).is_empty());
        menu.build_options_keybinds(
            800.0,
            600.0,
            &MenuInput {
                escape: true,
                ..MenuInput::default()
            },
            &|_, _| 0.0,
            &mut key_bindings,
        );
        assert!(matches!(menu.screen, Screen::OptionsControls));
    }

    /// Clicks `cursor` on an 800-wide Key Binds screen at GUI scale 1.
    fn click_keybinds(
        menu: &mut MainMenu,
        sh: f32,
        cursor: (f32, f32),
        key_bindings: &mut KeyBindings,
    ) {
        menu.build_options_keybinds(
            800.0,
            sh,
            &MenuInput {
                cursor,
                clicked: true,
                ..MenuInput::default()
            },
            &|_, _| 0.0,
            key_bindings,
        );
    }

    #[test]
    fn dragging_the_scrollbar_scrolls_the_list() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-keybind-scrollbar-test", &mut key_bindings);
        menu.set_screen(Screen::OptionsKeybinds, &key_bindings);
        let mut mouse = |menu: &mut MainMenu, cursor, clicked, mouse_held| {
            let input = MenuInput {
                cursor,
                clicked,
                mouse_held,
                ..MenuInput::default()
            };
            menu.build_options_keybinds(800.0, 600.0, &input, &|_, _| 0.0, &mut key_bindings)
                .cursor_pointer
        };
        // The track is 6 wide, 8 right of the 340-wide rows, and takes the
        // pointer cursor.
        assert!(mouse(&mut menu, (581.0, 50.0), false, false));
        assert!(!mouse(&mut menu, (590.0, 50.0), false, false));
        mouse(&mut menu, (581.0, 50.0), true, true);
        mouse(&mut menu, (581.0, 80.0), false, true);
        let dragged = menu.scroll_offset;
        assert!(dragged >= 30.0, "scrolled {dragged}");
        mouse(&mut menu, (581.0, 590.0), false, true);
        let max = menu.scroll_offset;
        assert!(max > dragged);
        mouse(&mut menu, (581.0, 590.0), false, false);
        mouse(&mut menu, (581.0, 50.0), false, false);
        assert_eq!(menu.scroll_offset, max, "a released bar stays put");
        // A click beside the track doesn't grab it.
        mouse(&mut menu, (590.0, 50.0), true, true);
        mouse(&mut menu, (590.0, 300.0), false, true);
        assert_eq!(menu.scroll_offset, max);
    }

    #[test]
    fn reset_buttons_restore_defaults() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-keybind-reset-test", &mut key_bindings);
        menu.set_screen(Screen::OptionsKeybinds, &key_bindings);
        key_bindings.set(Action::Jump, Vec::new());
        key_bindings.set(Action::DropItem, Vec::new());
        // Jump is the first Movement entry: list top 33, + 2, + a category row.
        click_keybinds(&mut menu, 600.0, (540.0, 65.0), &mut key_bindings);
        assert!(key_bindings.is_default(Action::Jump));
        assert!(!key_bindings.all_default());
        // Reset Keys, left of centre in the footer.
        click_keybinds(&mut menu, 600.0, (300.0, 575.0), &mut key_bindings);
        assert!(key_bindings.all_default());
    }

    #[test]
    fn collisions_mark_both_rows_unless_both_default() {
        let stripes = |menu: &mut MainMenu, key_bindings: &mut KeyBindings| {
            let result = menu.build_options_keybinds(
                800.0,
                2000.0,
                &MenuInput::default(),
                &|_, _| 0.0,
                key_bindings,
            );
            result
                .elements
                .iter()
                .filter(
                    |e| matches!(e, MenuElement::Rect { color, .. } if *color == COLLISION_STRIPE),
                )
                .count()
        };
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-keybind-collision-test", &mut key_bindings);
        menu.set_screen(Screen::OptionsKeybinds, &key_bindings);
        assert_eq!(stripes(&mut menu, &mut key_bindings), 0);
        // Jump keeps its default Space; Drop moving onto it marks both.
        key_bindings.set(
            Action::DropItem,
            vec![InputKey::Keyboard(winit::keyboard::KeyCode::Space)],
        );
        assert_eq!(stripes(&mut menu, &mut key_bindings), 2);
    }

    #[test]
    fn rows_scrolled_under_the_header_ignore_clicks() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-keybind-hidden-row-test", &mut key_bindings);
        menu.set_screen(Screen::OptionsKeybinds, &key_bindings);
        key_bindings.set(Action::Jump, Vec::new());
        menu.scroll_offset = 40.0;
        // Jump's Reset now sits at y 15..35, under the header.
        click_keybinds(&mut menu, 200.0, (540.0, 20.0), &mut key_bindings);
        assert!(!key_bindings.is_default(Action::Jump));
        click_keybinds(&mut menu, 200.0, (540.0, 34.0), &mut key_bindings);
        assert!(key_bindings.is_default(Action::Jump));
    }

    /// An options list of one `Pair` row at 800x600: the left widget spans x
    /// 245..395 and the right one 405..555, both across [`ROW_Y`].
    const ROW_Y: f32 = 50.0;

    struct Grid {
        menu: MainMenu,
        key_bindings: KeyBindings,
        rows: Vec<OptRow<'static>>,
        nav: Vec<(&'static str, Screen)>,
        sliders: Vec<(&'static str, f32)>,
        disabled: Vec<&'static str>,
        tooltips: Vec<(&'static str, &'static str)>,
    }

    impl Grid {
        fn new(left: &'static str, right: &'static str) -> Self {
            let mut key_bindings = KeyBindings::default();
            Self {
                menu: test_menu("pomme-options-focus-test", &mut key_bindings),
                key_bindings,
                rows: vec![OptRow::Pair(left, right)],
                nav: Vec::new(),
                sliders: Vec::new(),
                disabled: Vec::new(),
                tooltips: Vec::new(),
            }
        }

        fn with_slider(left: &'static str, right: &'static str, prefix: &'static str) -> Self {
            let mut grid = Self::new(left, right);
            grid.sliders.push((prefix, 0.5));
            grid
        }

        fn frame(&mut self, input: &MenuInput) -> MainMenuResult {
            let text_width = |_: &str, _: f32| 0.0;
            self.menu.build_options_grid(
                800.0,
                600.0,
                input,
                "Test",
                Screen::Main,
                &self.rows,
                &self.nav,
                &self.sliders,
                &self.disabled,
                true,
                &self.tooltips,
                &text_width,
                &self.key_bindings,
            )
        }

        fn shows(&mut self, input: &MenuInput, sprite: SpriteId) -> bool {
            sprites(&self.frame(input).elements).contains(&sprite)
        }
    }

    fn click(x: f32) -> MenuInput {
        click_at(x, ROW_Y)
    }

    fn click_at(x: f32, y: f32) -> MenuInput {
        MenuInput {
            cursor: (x, y),
            clicked: true,
            mouse_held: true,
            ..Default::default()
        }
    }

    fn key(code: KeyCode) -> MenuInput {
        MenuInput {
            events: vec![TextInputEvent::Key {
                code,
                mods: KeyMods {
                    shift: false,
                    ctrl: false,
                    alt: false,
                    super_key: false,
                },
            }],
            ..Default::default()
        }
    }

    fn tab() -> MenuInput {
        MenuInput {
            tab: true,
            ..Default::default()
        }
    }

    /// A grid whose options save to a folder of its own, gone with the guard.
    fn saving_grid(left: &'static str) -> (Grid, impl Drop) {
        let dir = std::env::temp_dir().join(format!("pomme-options-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let mut grid = Grid::new(left, "Other");
        grid.menu.settings_dir = dir.clone();
        let cleanup = scopeguard::guard((), move |_| {
            let _ = std::fs::remove_dir_all(&dir);
        });
        (grid, cleanup)
    }

    fn saved_settings(grid: &Grid) -> Settings {
        let saved = std::fs::read_to_string(grid.menu.settings_dir.join("options.json")).unwrap();
        serde_json::from_str(&saved).unwrap()
    }

    #[test]
    fn a_controls_button_flips_its_option_and_is_saved() {
        let (mut grid, _cleanup) = saving_grid("Sneak: Hold");
        assert!(grid.frame(&click(300.0)).clicked_button);
        assert!(grid.menu.controls.toggle_crouch);
        assert!(saved_settings(&grid).controls.toggle_crouch);

        for (label, read) in [
            (
                "Sprint: Hold",
                (|o| o.toggle_sprint) as fn(ControlOptions) -> bool,
            ),
            ("Attack/Destroy: Hold", |o| o.toggle_attack),
            ("Use Item/Place Block: Hold", |o| o.toggle_use),
            ("Auto-Jump: OFF", |o| o.auto_jump),
            ("Operator Items Tab: OFF", |o| o.operator_items_tab),
        ] {
            let (mut grid, _cleanup) = saving_grid(label);
            grid.frame(&click(300.0));
            assert!(read(grid.menu.controls), "{label}");
        }
    }

    #[test]
    fn the_controls_screen_labels_follow_its_options() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-controls-labels-test", &mut key_bindings);
        menu.controls = ControlOptions {
            toggle_crouch: true,
            sprint_window: 0,
            ..ControlOptions::default()
        };
        let texts: Vec<String> = menu
            .build_options_controls(
                800.0,
                600.0,
                &MenuInput::default(),
                &|_, _| 0.0,
                &key_bindings,
            )
            .elements
            .into_iter()
            .filter_map(|e| match e {
                MenuElement::Text { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        for label in [
            "Sneak: Toggle",
            "Sprint: Hold",
            "Attack/Destroy: Hold",
            "Use Item/Place Block: Hold",
            "Auto-Jump: OFF",
            "Sprint Window: OFF",
            "Operator Items Tab: OFF",
        ] {
            assert!(texts.iter().any(|text| text == label), "{label}: {texts:?}");
        }
    }

    #[test]
    fn entity_shadows_toggle_preserves_saved_key_bindings() {
        let (mut grid, _cleanup) = saving_grid("Entity Shadows: ON");
        grid.menu.entity_shadows = true;
        grid.key_bindings
            .set(Action::Jump, vec![InputKey::Keyboard(KeyCode::KeyJ)]);
        grid.key_bindings.set(Action::DropItem, Vec::new());

        for enabled in [false, true] {
            assert!(grid.frame(&click(300.0)).clicked_button);
            assert_eq!(grid.menu.entity_shadows, enabled);
            let saved = saved_settings(&grid);
            assert_eq!(saved.entity_shadows, enabled);
            assert_eq!(
                serde_json::to_value(&saved.key_bindings).unwrap(),
                serde_json::to_value(&grid.key_bindings).unwrap()
            );
        }
    }

    #[test]
    fn the_client_updates_button_moves_the_update_channel_and_is_saved() {
        let (mut grid, _cleanup) = saving_grid("Client Updates: Weekly");
        assert_eq!(grid.menu.update_channel(), Channel::Stable);

        assert!(grid.frame(&click(300.0)).clicked_button);
        assert_eq!(grid.menu.update_channel(), Channel::Nightly);
        assert!(saved_settings(&grid).nightly_builds);
    }

    #[test]
    fn mouse_focus_persists_until_another_enabled_option_is_clicked() {
        let mut grid = Grid::new("First", "Second");

        grid.frame(&click(300.0));
        assert_eq!(grid.menu.focus, Some(0));

        let hover_second = MenuInput {
            cursor: (450.0, ROW_Y),
            ..Default::default()
        };
        let result = grid.frame(&hover_second);
        assert_eq!(grid.menu.focus, Some(0));
        let hover_count = sprites(&result.elements)
            .iter()
            .filter(|s| **s == SpriteId::ButtonHover)
            .count();
        assert_eq!(hover_count, 2);

        grid.disabled = vec!["Second"];
        grid.frame(&click(450.0));
        assert_eq!(grid.menu.focus, Some(0));

        grid.disabled.clear();
        grid.frame(&click(450.0));
        assert_eq!(grid.menu.focus, Some(1));
    }

    #[test]
    fn tab_reaches_sliders_and_enter_toggles_keyboard_editing() {
        let mut grid = Grid::with_slider("First", "Sensitivity: 50%", "Sensitivity:");
        let enter = MenuInput {
            enter: true,
            ..Default::default()
        };

        grid.frame(&MenuInput::default());
        grid.frame(&tab());
        assert!(grid.shows(&tab(), SpriteId::SliderHandleHover));
        assert!(!grid.shows(&MenuInput::default(), SpriteId::SliderTrackHover));

        assert!(grid.shows(&enter, SpriteId::SliderTrackHover));
        assert!(!grid.shows(&MenuInput::default(), SpriteId::SliderHandleHover));

        grid.frame(&key(KeyCode::ArrowRight));
        grid.frame(&enter);
        grid.frame(&key(KeyCode::ArrowRight));
        assert_eq!(grid.menu.focus, Some(1));
        // Locked, the first arrow did nothing; unlocked, one step is
        // `1 / (150 - 8)` GUI units.
        assert!((grid.menu.sensitivity - (0.5 + 1.0 / 142.0)).abs() < 1e-6);
    }

    #[test]
    fn discrete_slider_steps_one_value_per_arrow() {
        let mut grid = Grid::with_slider("First", "FOV: 70", "FOV:");

        grid.frame(&MenuInput::default());
        grid.frame(&tab());
        grid.frame(&tab());
        grid.frame(&key(KeyCode::ArrowRight));
        assert_eq!(grid.menu.fov, 71);
    }

    #[test]
    fn gamepad_dpad_steps_a_focused_slider() {
        let mut grid = Grid::with_slider("First", "FOV: 70", "FOV:");
        let dpad_right = MenuInput {
            gamepad_steps: 1,
            ..Default::default()
        };

        grid.frame(&MenuInput::default());
        grid.frame(&tab());
        grid.frame(&tab());
        grid.frame(&dpad_right);
        assert_eq!(grid.menu.fov, 71);
    }

    #[test]
    fn arrow_steps_adds_the_dpad_to_the_keyboard_arrows() {
        let mut input = key(KeyCode::ArrowRight);
        input.gamepad_steps = 1;
        assert_eq!(input.arrow_steps(), 2);
    }

    #[test]
    fn slider_click_then_tab_moves_to_the_next_widget() {
        let mut grid = Grid::with_slider("Sensitivity: 50%", "Second", "Sensitivity:");

        grid.frame(&click(300.0));
        grid.frame(&MenuInput::default());
        grid.frame(&tab());
        assert_eq!(grid.menu.focus, Some(1));
    }

    #[test]
    fn press_and_release_in_one_frame_releases_the_slider() {
        let mut grid = Grid::with_slider("First", "Sensitivity: 50%", "Sensitivity:");
        let tap = MenuInput {
            mouse_held: false,
            ..click(450.0)
        };

        let result = grid.frame(&tap);
        assert!(result.clicked_button);
        assert_eq!(grid.menu.active_slider, None);
        assert_eq!(grid.menu.focus, Some(1));
    }

    #[test]
    fn navigating_away_leaves_the_next_screen_unfocused() {
        let mut grid = Grid::new("First", "Second");
        grid.nav = vec![("First", Screen::OptionsVideo)];

        grid.frame(&click(300.0));
        assert!(matches!(grid.menu.screen, Screen::OptionsVideo));
        assert_eq!(grid.menu.focus, None);
    }

    #[test]
    fn button_click_takes_focus_through_the_shared_helper() {
        let mut ctx = FocusCtx {
            next_index: 0,
            focus: None,
            clicked: true,
            screen_gen: 0,
            activate: false,
            fired: false,
        };
        let mut elements = Vec::new();
        let mut any_hovered = false;
        let fired = push_button_f(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            (10.0, 10.0),
            true,
            0.0,
            0.0,
            100.0,
            20.0,
            1.0,
            "Go",
            true,
        );
        assert!(fired);
        assert_eq!(ctx.focus, Some(0));
    }

    /// Drives every options screen so `build_options_grid`'s debug assertion
    /// checks each screen's rows against its disabled list.
    #[test]
    fn disabled_prefixes_cover_every_options_screen() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-options-coverage-test", &mut key_bindings);
        let input = MenuInput::default();
        let text_width = |_: &str, _: f32| 0.0;
        let tw: common::TextWidthFn = &text_width;
        let (sw, sh) = (1920.0, 1080.0);

        menu.build_options_mouse(sw, sh, &input, tw, &key_bindings);
        menu.build_options(sw, sh, &input, tw, &key_bindings);
        menu.build_options_video(sw, sh, &input, tw, &key_bindings);
        menu.build_options_pomme(sw, sh, &input, tw, &key_bindings);
        menu.build_options_pomme_performance(sw, sh, &input, tw, &key_bindings);
        menu.build_options_pomme_shaders(sw, sh, &input, tw, &key_bindings);
        menu.build_options_pomme_updates(sw, sh, &input, tw, &key_bindings);
        menu.build_options_controls(sw, sh, &input, tw, &key_bindings);
        menu.build_options_chat(sw, sh, &input, tw, &key_bindings);
        menu.build_options_accessibility(sw, sh, &input, tw, &key_bindings);
        menu.build_options_music(sw, sh, &input, tw, &key_bindings);
        menu.build_options_skin(sw, sh, &input, tw, &key_bindings);
        menu.build_options_online(sw, sh, &input, tw, &key_bindings);
    }

    /// Every button frame `w` wide, as `(x, y)`, in build order.
    fn frames(result: &MainMenuResult, w: f32) -> Vec<(f32, f32)> {
        result
            .elements
            .iter()
            .filter_map(|e| match e {
                MenuElement::NineSlice { x, y, w: fw, .. } if *fw == w => Some((*x, *y)),
                _ => None,
            })
            .collect()
    }

    /// The Options screen's button frames `w` wide at 800 by `sh`.
    fn options_frames(menu: &mut MainMenu, sh: f32, w: f32) -> Vec<(f32, f32)> {
        let text_width = |_: &str, _: f32| 0.0;
        let key_bindings = KeyBindings::default();
        let idle = MenuInput::default();
        frames(
            &menu.build_options(800.0, sh, &idle, &text_width, &key_bindings),
            w,
        )
    }

    #[test]
    fn options_lays_out_as_its_header_and_footer_layout_does() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-options-layout-test", &mut key_bindings);

        let rows = options_frames(&mut menu, 600.0, 150.0);
        // FOV and Online in the header, then the grid 30 under it.
        assert_eq!(rows[..2], [(246.0, 29.0), (404.0, 29.0)]);
        assert_eq!(rows[2..4], [(246.0, 91.0), (404.0, 91.0)]);
        assert_eq!(rows[4].1, 115.0);
        // Pomme's row, centred under the five of the grid.
        assert_eq!(rows[12], (325.0, 211.0));
        assert_eq!(options_frames(&mut menu, 600.0, 200.0), [(300.0, 574.0)]);

        // Too short for that: the grid moves up until it clears the footer.
        let rows = options_frames(&mut menu, 240.0, 150.0);
        assert_eq!(rows[1].1, 29.0);
        assert_eq!(rows[2].1, 63.0);
        assert_eq!(rows[12].1, 183.0);
        assert_eq!(options_frames(&mut menu, 240.0, 200.0), [(300.0, 214.0)]);
    }

    #[test]
    fn a_hovered_widget_tooltip_carries_the_widget_it_keeps_clear_of() {
        let mut grid = Grid::new("First", "Second");
        grid.tooltips.push(("First", "tip"));
        let hover = MenuInput {
            cursor: (300.0, ROW_Y),
            ..Default::default()
        };
        let elements = grid.frame(&hover).elements;
        let button = elements.iter().find_map(|e| match e {
            MenuElement::NineSlice { x, y, w, h, .. }
                if common::hit_test(hover.cursor, [*x, *y, *w, *h]) =>
            {
                Some((*y, *h))
            }
            _ => None,
        });
        let tooltip = elements.iter().find_map(|e| match e {
            MenuElement::Tooltip { widget, .. } => Some(*widget),
            _ => None,
        });
        assert!(button.is_some());
        assert_eq!(tooltip, Some(button));
    }

    #[test]
    fn the_pomme_settings_button_opens_its_categories() {
        let mut key_bindings = KeyBindings::default();
        let mut menu = test_menu("pomme-settings-entry-test", &mut key_bindings);
        let (x, y) = *options_frames(&mut menu, 600.0, 150.0)
            .last()
            .expect("the centred row");
        let click = click_at(x + 75.0, y + BTN_H / 2.0);
        menu.build_options(800.0, 600.0, &click, &|_, _| 0.0, &key_bindings);
        assert!(matches!(menu.screen, Screen::OptionsPomme));
    }
}
