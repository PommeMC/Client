use super::*;
use crate::app::input::controls::MAX_SPRINT_WINDOW;
macro_rules! define_option_ids {
    ($($id:ident),* $(,)?) => {
        /// Stable control identities, shared by rows, input and option descriptors.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum OptionId { $($id),* }
        impl OptionId {
            #[cfg(test)]
            pub(super) const ALL: &[Self] = &[$(Self::$id),*];
        }
    };
}
define_option_ids! {
    Fov,
    Online,
    SkinCustomization,
    MusicSounds,
    VideoSettings,
    Controls,
    Language,
    ChatSettings,
    ResourcePacks,
    AccessibilitySettings,
    TelemetryData,
    CreditsAttribution,
    PommeSettings,
    Performance,
    Shaders,
    Updates,
    ClientUpdates,
    FullscreenResolution,
    MaxFramerate,
    VSync,
    InactivityFpsLimit,
    GuiScale,
    Fullscreen,
    ExclusiveFullscreen,
    Brightness,
    GraphicsBackend,
    Graphics,
    BiomeBlend,
    RenderDistance,
    PrioritizeChunkUpdates,
    SimulationDistance,
    SmoothLighting,
    Clouds,
    ChunkDetail,
    DistantTerrain,
    Particles,
    MipmapLevels,
    EntityShadows,
    EntityDistance,
    MenuBackgroundBlur,
    CloudRange,
    CutoutLeaves,
    ImprovedTransparency,
    TextureFiltering,
    MaxAnisotropy,
    WeatherRadius,
    ShaderPack,
    ShowAutosaveIndicator,
    Vignette,
    AttackIndicator,
    ChunkFadeIn,
    MouseSettings,
    KeyBinds,
    Sneak,
    Sprint,
    AttackDestroy,
    UseItemPlaceBlock,
    AutoJump,
    SprintWindow,
    OperatorItemsTab,
    Sensitivity,
    ScrollSensitivity,
    DiscreteScrolling,
    InvertMouseX,
    InvertMouseY,
    AllowCursorChanges,
    RawInput,
    Chat,
    Colors,
    WebLinks,
    PromptOnLinks,
    ChatTextOpacity,
    TextBackgroundOpacity,
    ChatTextSize,
    LineSpacing,
    ChatDelay,
    Width,
    FocusedHeight,
    UnfocusedHeight,
    Narrator,
    CommandSuggestions,
    HideMatchedNames,
    ReducedDebugInfo,
    OnlyShowSecureChat,
    SaveUnsentChats,
    ForceUnicodeFont,
    JapaneseGlyphVariants,
    ShowSubtitles,
    HighContrast,
    BackgroundForChatOnly,
    NotificationTime,
    ViewBobbing,
    DistortionEffects,
    FovEffects,
    DarknessPulsing,
    DamageTilt,
    GlintSpeed,
    GlintStrength,
    HideLightningFlashes,
    DarkLoadingScreen,
    PanoramaScrollSpeed,
    HideSplashTexts,
    NarratorHotkey,
    RotateWithMinecart,
    HighContrastOutlines,
    MasterVolume,
    Music,
    JukeboxNoteBlocks,
    Weather,
    Blocks,
    HostileCreatures,
    FriendlyCreatures,
    Players,
    AmbientEnvironment,
    VoiceSpeech,
    Ui,
    Device,
    DirectionalAudio,
    MusicFrequency,
    MusicToast,
    Cape,
    Jacket,
    LeftSleeve,
    RightSleeve,
    LeftPantsLeg,
    RightPantsLeg,
    Hat,
    MainHand,
    RealmsNotifications,
    AllowServerListings,
    ShowOnlineStatus,
    ShowCurrentServer,
}

/// How a widget edits its stored value. A zero slider step is continuous.
/// `Action` covers buttons and the options not editable yet, and is the
/// default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OptionKind {
    Toggle,
    Cycle,
    Slider { min: f32, max: f32, step: f32 },
    Action,
}

/// A continuous 0 to 1 slider.
const UNIT_SLIDER: OptionKind = OptionKind::Slider {
    min: 0.0,
    max: 1.0,
    step: 0.0,
};

impl OptionId {
    /// Widget behavior and numeric range, before applying contextual server
    /// limits.
    pub fn kind(self) -> OptionKind {
        match self {
            Self::Fov => OptionKind::Slider {
                min: 30.0,
                max: 110.0,
                step: 1.0,
            },
            Self::MaxFramerate => OptionKind::Slider {
                min: 10.0,
                max: MAX_FRAMERATE_UNLIMITED as f32,
                step: 10.0,
            },
            Self::RenderDistance => OptionKind::Slider {
                min: 2.0,
                max: 32.0,
                step: 1.0,
            },
            Self::SimulationDistance => OptionKind::Slider {
                min: 5.0,
                max: 32.0,
                step: 1.0,
            },
            Self::ChunkDetail => OptionKind::Slider {
                min: CHUNK_DETAIL_MIN as f32,
                max: CHUNK_DETAIL_OFF as f32,
                step: 1.0,
            },
            // Off, then 32 to 256 chunks 16 apart; the screen moves it by step.
            Self::DistantTerrain => OptionKind::Slider {
                min: 0.0,
                max: 256.0,
                step: 16.0,
            },
            Self::MenuBackgroundBlur => OptionKind::Slider {
                min: 0.0,
                max: MAX_MENU_BACKGROUND_BLURRINESS as f32,
                step: 1.0,
            },
            Self::ChunkFadeIn => OptionKind::Slider {
                min: 0.0,
                max: f32::from(MAX_CHUNK_FADE),
                step: 1.0,
            },
            Self::SprintWindow => OptionKind::Slider {
                min: 0.0,
                max: f32::from(MAX_SPRINT_WINDOW),
                step: 1.0,
            },
            Self::ChatDelay => OptionKind::Slider {
                min: 0.0,
                max: 6.0,
                step: 0.1,
            },
            Self::Brightness
            | Self::Sensitivity
            | Self::ChatTextOpacity
            | Self::TextBackgroundOpacity
            | Self::ChatTextSize
            | Self::LineSpacing
            | Self::Width
            | Self::FocusedHeight
            | Self::UnfocusedHeight
            | Self::FovEffects
            | Self::DamageTilt
            | Self::MasterVolume
            | Self::Music
            | Self::JukeboxNoteBlocks
            | Self::Weather
            | Self::Blocks
            | Self::HostileCreatures
            | Self::FriendlyCreatures
            | Self::Players
            | Self::AmbientEnvironment
            | Self::VoiceSpeech
            | Self::Ui => UNIT_SLIDER,
            Self::Sneak
            | Self::Sprint
            | Self::AttackDestroy
            | Self::UseItemPlaceBlock
            | Self::AutoJump
            | Self::OperatorItemsTab
            | Self::HideLightningFlashes
            | Self::ClientUpdates
            | Self::VSync
            | Self::EntityShadows
            | Self::ShowAutosaveIndicator
            | Self::Vignette
            | Self::InvertMouseX
            | Self::InvertMouseY
            | Self::Colors
            | Self::WebLinks
            | Self::PromptOnLinks
            | Self::CommandSuggestions
            | Self::OnlyShowSecureChat
            | Self::SaveUnsentChats
            | Self::ForceUnicodeFont
            | Self::JapaneseGlyphVariants
            | Self::ShowSubtitles
            | Self::ViewBobbing
            | Self::Cape
            | Self::Jacket
            | Self::LeftSleeve
            | Self::RightSleeve
            | Self::LeftPantsLeg
            | Self::RightPantsLeg
            | Self::Hat
            | Self::MainHand
            | Self::ShowOnlineStatus
            | Self::ShowCurrentServer => OptionKind::Toggle,
            Self::InactivityFpsLimit
            | Self::GuiScale
            | Self::Fullscreen
            | Self::Clouds
            | Self::ShaderPack
            | Self::AttackIndicator
            | Self::Chat => OptionKind::Cycle,
            _ => OptionKind::Action,
        }
    }
    /// Current scalar value; toggles use 0/1 and cycles use their saved
    /// ordinal.
    pub fn get(self, options: &GameOptions) -> Option<f32> {
        match self {
            Self::Fov => Some(options.fov as f32),
            Self::MaxFramerate => Some(options.max_framerate as f32),
            Self::Sneak => Some(flag(options.controls.toggle_crouch)),
            Self::Sprint => Some(flag(options.controls.toggle_sprint)),
            Self::AttackDestroy => Some(flag(options.controls.toggle_attack)),
            Self::UseItemPlaceBlock => Some(flag(options.controls.toggle_use)),
            Self::AutoJump => Some(flag(options.controls.auto_jump)),
            Self::OperatorItemsTab => Some(flag(options.controls.operator_items_tab)),
            Self::HideLightningFlashes => Some(flag(options.hide_lightning_flashes)),
            Self::ClientUpdates => Some(flag(options.nightly_builds)),
            Self::ChunkFadeIn => Some(f32::from(options.chunk_fade)),
            Self::SprintWindow => Some(f32::from(options.controls.sprint_window)),
            Self::InactivityFpsLimit => Some(flag(
                options.inactivity_fps_limit == InactivityFpsLimit::Afk,
            )),
            Self::VSync => Some(flag(options.vsync)),
            Self::GuiScale => Some(options.gui_scale_setting as f32),
            Self::Fullscreen => Some(options.display_mode.to_u8() as f32),
            Self::Brightness => Some(options.brightness),
            Self::RenderDistance => Some(options.render_distance as f32),
            Self::SimulationDistance => Some(options.simulation_distance as f32),
            Self::Clouds => Some(options.cloud_mode.to_u8() as f32),
            Self::ChunkDetail => Some(options.chunk_detail as f32),
            Self::DistantTerrain => Some(options.distant_terrain as f32),
            Self::EntityShadows => Some(flag(options.entity_shadows)),
            Self::MenuBackgroundBlur => Some(options.menu_background_blurriness as f32),
            Self::ShowAutosaveIndicator => Some(flag(options.show_autosave_indicator)),
            Self::Vignette => Some(flag(options.vignette)),
            Self::AttackIndicator => Some(options.attack_indicator.to_u8() as f32),
            Self::Sensitivity => Some(options.sensitivity),
            Self::InvertMouseX => Some(flag(options.invert_mouse_x)),
            Self::InvertMouseY => Some(flag(options.invert_mouse_y)),
            Self::Chat => Some(match options.chat_options.visibility {
                crate::ui::chat::ChatVisibilitySetting::Full => 0.0,
                crate::ui::chat::ChatVisibilitySetting::System => 1.0,
                crate::ui::chat::ChatVisibilitySetting::Hidden => 2.0,
            }),
            Self::Colors => Some(flag(options.chat_options.colors)),
            Self::WebLinks => Some(flag(options.chat_options.links)),
            Self::PromptOnLinks => Some(flag(options.chat_options.links_prompt)),
            Self::ChatTextOpacity => Some(options.chat_options.opacity),
            Self::TextBackgroundOpacity => Some(options.chat_options.text_background_opacity),
            Self::ChatTextSize => Some(options.chat_options.scale),
            Self::LineSpacing => Some(options.chat_options.line_spacing),
            Self::ChatDelay => Some(options.chat_options.delay_secs),
            Self::Width => Some(options.chat_options.width),
            Self::FocusedHeight => Some(options.chat_options.height_focused),
            Self::UnfocusedHeight => Some(options.chat_options.height_unfocused),
            Self::CommandSuggestions => Some(flag(options.chat_options.auto_suggestions)),
            Self::OnlyShowSecureChat => Some(flag(options.chat_options.only_secure)),
            Self::SaveUnsentChats => Some(flag(options.chat_options.save_drafts)),
            Self::ForceUnicodeFont => Some(flag(options.force_unicode_font)),
            Self::JapaneseGlyphVariants => Some(flag(options.japanese_glyph_variants)),
            Self::ShowSubtitles => Some(flag(options.show_subtitles)),
            Self::ViewBobbing => Some(flag(options.view_bobbing)),
            Self::FovEffects => Some(options.fov_effect_scale),
            Self::DamageTilt => Some(options.damage_tilt_strength),
            Self::MasterVolume => Some(options.master_volume),
            Self::Music => Some(options.music_volume),
            Self::JukeboxNoteBlocks => Some(options.jukebox_volume),
            Self::Weather => Some(options.weather_volume),
            Self::Blocks => Some(options.blocks_volume),
            Self::HostileCreatures => Some(options.hostile_volume),
            Self::FriendlyCreatures => Some(options.friendly_volume),
            Self::Players => Some(options.players_volume),
            Self::AmbientEnvironment => Some(options.ambient_volume),
            Self::VoiceSpeech => Some(options.voice_volume),
            Self::Ui => Some(options.ui_volume),
            Self::Cape => Some(flag(options.skin_cape)),
            Self::Jacket => Some(flag(options.skin_jacket)),
            Self::LeftSleeve => Some(flag(options.skin_left_sleeve)),
            Self::RightSleeve => Some(flag(options.skin_right_sleeve)),
            Self::LeftPantsLeg => Some(flag(options.skin_left_pants)),
            Self::RightPantsLeg => Some(flag(options.skin_right_pants)),
            Self::Hat => Some(flag(options.skin_hat)),
            Self::MainHand => Some(flag(options.skin_main_hand_right)),
            Self::ShowOnlineStatus => Some(flag(options.show_online_status)),
            Self::ShowCurrentServer => Some(flag(options.show_current_server)),
            _ => None,
        }
    }

    /// Writes one option. Actions have no stored value and return false.
    pub fn set(self, options: &mut GameOptions, value: f32) -> bool {
        match self {
            Self::Fov => options.fov = value as u32,
            Self::MaxFramerate => options.max_framerate = value as u32,
            Self::Sneak => options.controls.toggle_crouch = value != 0.0,
            Self::Sprint => options.controls.toggle_sprint = value != 0.0,
            Self::AttackDestroy => options.controls.toggle_attack = value != 0.0,
            Self::UseItemPlaceBlock => options.controls.toggle_use = value != 0.0,
            Self::AutoJump => options.controls.auto_jump = value != 0.0,
            Self::OperatorItemsTab => options.controls.operator_items_tab = value != 0.0,
            Self::HideLightningFlashes => options.hide_lightning_flashes = value != 0.0,
            Self::ClientUpdates => options.nightly_builds = value != 0.0,
            Self::ChunkFadeIn => options.chunk_fade = (value as u8).min(MAX_CHUNK_FADE),
            Self::SprintWindow => {
                options.controls.sprint_window = (value as u8).min(MAX_SPRINT_WINDOW)
            }
            Self::InactivityFpsLimit => {
                options.inactivity_fps_limit = if value == 1.0 {
                    InactivityFpsLimit::Afk
                } else {
                    InactivityFpsLimit::Minimized
                }
            }
            Self::VSync => options.vsync = value != 0.0,
            Self::GuiScale => options.gui_scale_setting = value as u32,
            Self::Fullscreen => options.display_mode = DisplayMode::from_u8(value as u8),
            Self::Brightness => options.brightness = value,
            Self::RenderDistance => options.render_distance = value as u32,
            Self::SimulationDistance => options.simulation_distance = value as u32,
            Self::Clouds => options.cloud_mode = CloudMode::from_u8(value as u8),
            Self::ChunkDetail => options.chunk_detail = value as u32,
            Self::DistantTerrain => {
                options.distant_terrain = distant_terrain_chunks(distant_terrain_step(value as u32))
            }
            Self::EntityShadows => options.entity_shadows = value != 0.0,
            Self::MenuBackgroundBlur => options.menu_background_blurriness = value as u8,
            Self::ShowAutosaveIndicator => options.show_autosave_indicator = value != 0.0,
            Self::Vignette => options.vignette = value != 0.0,
            Self::AttackIndicator => {
                options.attack_indicator = AttackIndicatorMode::from_u8(value as u8)
            }
            Self::Sensitivity => options.sensitivity = value,
            Self::InvertMouseX => options.invert_mouse_x = value != 0.0,
            Self::InvertMouseY => options.invert_mouse_y = value != 0.0,
            Self::Chat => {
                options.chat_options.visibility = match value as u8 {
                    1 => crate::ui::chat::ChatVisibilitySetting::System,
                    2 => crate::ui::chat::ChatVisibilitySetting::Hidden,
                    _ => crate::ui::chat::ChatVisibilitySetting::Full,
                }
            }
            Self::Colors => options.chat_options.colors = value != 0.0,
            Self::WebLinks => options.chat_options.links = value != 0.0,
            Self::PromptOnLinks => options.chat_options.links_prompt = value != 0.0,
            Self::ChatTextOpacity => options.chat_options.opacity = value,
            Self::TextBackgroundOpacity => options.chat_options.text_background_opacity = value,
            Self::ChatTextSize => options.chat_options.scale = value,
            Self::LineSpacing => options.chat_options.line_spacing = value,
            Self::ChatDelay => options.chat_options.delay_secs = value,
            Self::Width => options.chat_options.width = value,
            Self::FocusedHeight => options.chat_options.height_focused = value,
            Self::UnfocusedHeight => options.chat_options.height_unfocused = value,
            Self::CommandSuggestions => options.chat_options.auto_suggestions = value != 0.0,
            Self::OnlyShowSecureChat => options.chat_options.only_secure = value != 0.0,
            Self::SaveUnsentChats => options.chat_options.save_drafts = value != 0.0,
            Self::ForceUnicodeFont => options.force_unicode_font = value != 0.0,
            Self::JapaneseGlyphVariants => options.japanese_glyph_variants = value != 0.0,
            Self::ShowSubtitles => options.show_subtitles = value != 0.0,
            Self::ViewBobbing => options.view_bobbing = value != 0.0,
            Self::FovEffects => options.fov_effect_scale = value,
            Self::DamageTilt => options.damage_tilt_strength = value,
            Self::MasterVolume => options.master_volume = value,
            Self::Music => options.music_volume = value,
            Self::JukeboxNoteBlocks => options.jukebox_volume = value,
            Self::Weather => options.weather_volume = value,
            Self::Blocks => options.blocks_volume = value,
            Self::HostileCreatures => options.hostile_volume = value,
            Self::FriendlyCreatures => options.friendly_volume = value,
            Self::Players => options.players_volume = value,
            Self::AmbientEnvironment => options.ambient_volume = value,
            Self::VoiceSpeech => options.voice_volume = value,
            Self::Ui => options.ui_volume = value,
            Self::Cape => options.skin_cape = value != 0.0,
            Self::Jacket => options.skin_jacket = value != 0.0,
            Self::LeftSleeve => options.skin_left_sleeve = value != 0.0,
            Self::RightSleeve => options.skin_right_sleeve = value != 0.0,
            Self::LeftPantsLeg => options.skin_left_pants = value != 0.0,
            Self::RightPantsLeg => options.skin_right_pants = value != 0.0,
            Self::Hat => options.skin_hat = value != 0.0,
            Self::MainHand => options.skin_main_hand_right = value != 0.0,
            Self::ShowOnlineStatus => options.show_online_status = value != 0.0,
            Self::ShowCurrentServer => options.show_current_server = value != 0.0,
            _ => return false,
        }
        tracing::trace!(option = ?self, value, "Changed game option");
        true
    }
}

/// A toggle's value as `get` reports it.
fn flag(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}
