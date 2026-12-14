use std::collections::{HashMap, HashSet};

use glam::DVec3;
use pomme_item::ItemStack;

use super::common::{self, FONT_SIZE, TextWidthFn, WHITE, push_item_icon_with_owner};
use crate::app::input::{Action, KeyBindings};
use crate::entity::wrap_degrees;
use crate::mob_effect::ActiveMobEffects;
use crate::position::BlockPos;
use crate::renderer::pipelines::menu_overlay::{FIRE_OVERLAY_FRAMES, MenuElement, SpriteId};
use crate::ui::boss_bar::BossBarState;
use crate::ui::debug_entries::DebugColumns;
use crate::ui::text::TextSpan;
use crate::world::block::item_model::{ItemHolder, ItemUse};
use crate::world::waypoints::{LocatorDot, PitchDirection, WaypointStyleId};

/// Which bar occupies the slot above the hotbar (vanilla `ContextualInfo`).
pub enum ContextualBarKind<'a> {
    Empty,
    Experience,
    Locator {
        dots: &'a [LocatorDot],
        arrow_frame_1: bool,
    },
    /// Ride-jump charge meter (vanilla `JumpableVehicleBar`).
    // TODO: cooldown overlay when camel/nautilus dash mounts land.
    JumpableVehicle {
        charge: f32,
    },
}

pub struct FrameTimings {
    pub gpu: Vec<(&'static str, f32)>,
    pub pace_ms: f32,
    pub frame_ms: f32,
    pub fence_ms: f32,
    pub acquire_ms: f32,
    pub cull_ms: f32,
    pub draw_ms: f32,
    pub present_ms: f32,
}

type ScoreKey = (String, String);

/// Vanilla `NumberFormat`: how a score's value renders in the sidebar.
/// Styled keeps only the resolved color; a per-score format overrides the
/// objective's, and no format at all means the styled-red default.
#[derive(Clone)]
pub enum ScoreNumberFormat {
    Blank,
    Styled([f32; 4]),
    Fixed(Vec<TextSpan>),
}

/// Vanilla `Team.CollisionRule`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollisionRule {
    #[default]
    Always,
    Never,
    PushOtherTeams,
    PushOwnTeam,
}

/// Vanilla `Team.Visibility`, a team's `nameTagVisibility`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NameTagVisibility {
    #[default]
    Always,
    Never,
    HideForOtherTeams,
    HideForOwnTeam,
}

struct ScoreEntry {
    score: i32,
    display: Option<Vec<TextSpan>>,
    number_format: Option<ScoreNumberFormat>,
}

struct Objective {
    display: Vec<TextSpan>,
    number_format: Option<ScoreNumberFormat>,
}

/// A sidebar row: the name, then its number text.
pub type SidebarRow = (Vec<TextSpan>, Vec<TextSpan>);

#[derive(Default)]
pub struct Scoreboard {
    sidebar: Option<String>,
    objectives: HashMap<String, Objective>,
    scores: HashMap<ScoreKey, ScoreEntry>,
    teams: HashMap<String, ScoreboardTeam>,
}

pub(crate) struct ScoreboardTeam {
    pub(crate) display_name: Vec<TextSpan>,
    prefix: Vec<TextSpan>,
    suffix: Vec<TextSpan>,
    color: [f32; 4],
    /// None for RESET / non-color formatting (no icon fill in the spectator
    /// menu), like vanilla's `PlayerTeam.getColor()` Optional.
    pub(crate) fill_color: Option<u32>,
    collision_rule: CollisionRule,
    name_tag_visibility: NameTagVisibility,
    options: TeamOptions,
    pub(crate) members: HashSet<String>,
}

/// `PlayerTeam.unpackOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TeamOptions {
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
}

impl TeamOptions {
    pub fn unpack(options: u8) -> Self {
        Self {
            friendly_fire: options & 1 != 0,
            see_friendly_invisibles: options & 2 != 0,
        }
    }
}

impl Scoreboard {
    pub fn clear(&mut self) {
        self.sidebar = None;
        self.objectives.clear();
        self.scores.clear();
        self.teams.clear();
    }

    pub fn set_objective(
        &mut self,
        name: String,
        display: Option<Vec<TextSpan>>,
        number_format: Option<ScoreNumberFormat>,
    ) {
        if let Some(display) = display {
            self.objectives.insert(
                name,
                Objective {
                    display,
                    number_format,
                },
            );
        } else {
            self.objectives.remove(&name);
            self.scores.retain(|(objective, _), _| objective != &name);
            if self.sidebar.as_deref() == Some(&name) {
                self.sidebar = None;
            }
        }
    }

    pub fn set_display(&mut self, name: Option<String>) {
        // Vanilla resolves the objective at packet time; an unknown name
        // leaves the slot empty even if the objective arrives later.
        self.sidebar = name.filter(|name| self.objectives.contains_key(name));
    }

    pub fn set_score(
        &mut self,
        owner: String,
        objective: String,
        score: i32,
        display: Option<Vec<TextSpan>>,
        number_format: Option<ScoreNumberFormat>,
    ) {
        // Vanilla drops scores for objectives it doesn't know.
        if !self.objectives.contains_key(&objective) {
            return;
        }
        self.scores.insert(
            (objective, owner),
            ScoreEntry {
                score,
                display,
                number_format,
            },
        );
    }

    pub fn reset_score(&mut self, owner: &str, objective: Option<&str>) {
        self.scores.retain(|(entry_objective, entry_owner), _| {
            entry_owner != owner || objective.is_some_and(|objective| entry_objective != objective)
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_team(
        &mut self,
        name: String,
        display_name: Vec<TextSpan>,
        prefix: Vec<TextSpan>,
        suffix: Vec<TextSpan>,
        color: [f32; 4],
        fill_color: Option<u32>,
        collision_rule: CollisionRule,
        name_tag_visibility: NameTagVisibility,
        options: TeamOptions,
        members: Option<Vec<String>>,
    ) {
        // Vanilla ignores a parameter change for a team it doesn't know;
        // only method ADD creates one.
        if members.is_none() && !self.teams.contains_key(&name) {
            return;
        }
        if let Some(members) = &members {
            self.strip_members(members);
        }
        let team = self.teams.entry(name).or_insert_with(|| ScoreboardTeam {
            display_name: Vec::new(),
            prefix: Vec::new(),
            suffix: Vec::new(),
            color,
            fill_color: None,
            collision_rule,
            name_tag_visibility,
            options,
            members: HashSet::new(),
        });
        team.display_name = display_name;
        team.prefix = prefix;
        team.suffix = suffix;
        team.color = color;
        team.fill_color = fill_color;
        team.collision_rule = collision_rule;
        team.name_tag_visibility = name_tag_visibility;
        team.options = options;
        // ADD unions its player list onto an existing team, like vanilla's
        // addPlayerTeam + per-player addPlayerToTeam.
        if let Some(members) = members {
            team.members.extend(members);
        }
    }

    pub fn update_team_members(&mut self, name: &str, members: Vec<String>, join: bool) {
        // Vanilla ignores joins/leaves for unknown teams without touching
        // other teams' rosters.
        if !self.teams.contains_key(name) {
            return;
        }
        if join {
            self.strip_members(&members);
        }
        if let Some(team) = self.teams.get_mut(name) {
            for member in members {
                if join {
                    team.members.insert(member);
                } else {
                    team.members.remove(&member);
                }
            }
        }
    }

    pub fn remove_team(&mut self, name: &str) {
        self.teams.remove(name);
    }

    pub(crate) fn teams(&self) -> impl Iterator<Item = (&String, &ScoreboardTeam)> {
        self.teams.iter()
    }

    /// Team membership is exclusive: joining players leave their old team.
    fn strip_members(&mut self, members: &[String]) {
        for team in self.teams.values_mut() {
            team.members.retain(|member| !members.contains(member));
        }
    }

    pub fn player_name(&self, name: &str, display: Option<&[TextSpan]>) -> Vec<TextSpan> {
        display
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.line(name, None))
    }

    fn team_of(&self, member: &str) -> Option<(&str, &ScoreboardTeam)> {
        self.teams
            .iter()
            .find(|(_, team)| team.members.contains(member))
            .map(|(name, team)| (name.as_str(), team))
    }

    pub fn team_name(&self, member: &str) -> &str {
        self.team_of(member).map_or("", |(name, _)| name)
    }

    /// Vanilla `EntitySelector.pushableBy(pusher)` tested against `target`,
    /// both by scoreboard name. A team is only allied to itself.
    pub fn pushable_by(&self, pusher: &str, target: &str) -> bool {
        let (own, their) = (self.team_of(pusher), self.team_of(target));
        let rule = |team: Option<(&str, &ScoreboardTeam)>| {
            team.map_or(CollisionRule::Always, |(_, team)| team.collision_rule)
        };
        let (own_rule, their_rule) = (rule(own), rule(their));
        if own_rule == CollisionRule::Never || their_rule == CollisionRule::Never {
            return false;
        }
        let same_team = own.is_some_and(|(own, _)| their.is_some_and(|(their, _)| own == their));
        if (own_rule == CollisionRule::PushOwnTeam || their_rule == CollisionRule::PushOwnTeam)
            && same_team
        {
            return false;
        }
        own_rule != CollisionRule::PushOtherTeams && their_rule != CollisionRule::PushOtherTeams
            || same_team
    }

    /// Vanilla `TeamColor`: a real team chat color if the member belongs to a
    /// team whose formatting carries one, otherwise no owner-derived color.
    /// `Entity.isInvisibleTo`'s team rule: `viewer` sees an invisible
    /// `target` on its own team when the team allows it.
    /// `Entity.doTeamsAllowDamage`: `attacker` may hurt `target` unless they
    /// share a team that has friendly fire off.
    pub fn teams_allow_damage(&self, attacker: &str, target: &str) -> bool {
        match self.team_of(attacker) {
            Some((_, team)) if team.members.contains(target) => team.options.friendly_fire,
            _ => true,
        }
    }

    pub fn sees_friendly_invisible(&self, viewer: &str, target: &str) -> bool {
        self.team_of(target).is_some_and(|(_, team)| {
            team.options.see_friendly_invisibles && team.members.contains(viewer)
        })
    }

    /// `LivingEntityRenderer.shouldShowName`'s team rule for `target`'s name
    /// tag as `viewer` sees it, `visible` being whether `viewer` can see
    /// `target` at all; `None` when `target` is on no team.
    pub fn name_tag_shown(&self, viewer: &str, target: &str, visible: bool) -> Option<bool> {
        let (team_name, team) = self.team_of(target)?;
        let allied = self.team_of(viewer).map(|(own, _)| own == team_name);
        Some(match team.name_tag_visibility {
            NameTagVisibility::Always => visible,
            NameTagVisibility::Never => false,
            NameTagVisibility::HideForOtherTeams => match allied {
                None => visible,
                Some(allied) => allied && (team.options.see_friendly_invisibles || visible),
            },
            NameTagVisibility::HideForOwnTeam => match allied {
                None => visible,
                Some(allied) => !allied && visible,
            },
        })
    }

    pub fn member_team_color(&self, member: &str) -> Option<u32> {
        self.teams
            .values()
            .find(|team| team.members.contains(member))?
            .fill_color
    }

    /// `PlayerTeam.formatNameForTeam`: `owner`'s name, or `display` in its
    /// place, in its team's prefix, colour and suffix.
    pub(crate) fn line(&self, owner: &str, display: Option<&[TextSpan]>) -> Vec<TextSpan> {
        let team = self.team_of(owner).map(|(_, team)| team);
        let mut line = team.map_or_else(Vec::new, |team| team.prefix.clone());
        line.extend(display.map_or_else(
            || {
                vec![TextSpan::new(
                    owner.into(),
                    team.map_or(WHITE, |team| team.color),
                )]
            },
            |display| {
                let mut display = display.to_owned();
                // Vanilla's team color is the root style over the display
                // component too; spans were formatted with a white base, so
                // recolor the base-white ones (an explicitly white-styled
                // span is indistinguishable and rare).
                if let Some(team) = team {
                    for span in &mut display {
                        if span.color == WHITE {
                            span.color = team.color;
                        }
                    }
                }
                display
            },
        ));
        if let Some(team) = team {
            line.extend(team.suffix.clone());
        }
        line
    }

    /// The sidebar objective's title and its rows: sorted by score descending
    /// then owner case-insensitive, `#`-prefixed owners hidden, at most 15,
    /// each number format falling back to the objective's and then to
    /// styled red.
    pub fn sidebar(&self) -> Option<(&[TextSpan], Vec<SidebarRow>)> {
        let objective = self.sidebar.as_ref()?;
        let obj = self.objectives.get(objective)?;
        let mut entries: Vec<_> = self
            .scores
            .iter()
            .filter(|((entry_objective, owner), _)| {
                entry_objective == objective && !owner.starts_with('#')
            })
            .collect();
        entries.sort_by(|((_, a), a_entry), ((_, b), b_entry)| {
            b_entry
                .score
                .cmp(&a_entry.score)
                .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
        });
        entries.truncate(15);
        let rows = entries
            .iter()
            .map(|((_, owner), entry)| {
                let name = self.line(owner, entry.display.as_deref());
                let number = match entry
                    .number_format
                    .as_ref()
                    .or(obj.number_format.as_ref())
                    .cloned()
                    .unwrap_or(ScoreNumberFormat::Styled(super::common::rgb(0xff5555)))
                {
                    ScoreNumberFormat::Blank => Vec::new(),
                    ScoreNumberFormat::Styled(color) => {
                        vec![TextSpan::new(entry.score.to_string(), color)]
                    }
                    ScoreNumberFormat::Fixed(spans) => spans,
                };
                (name, number)
            })
            .collect();
        Some((&obj.display, rows))
    }
}

pub struct DebugInfo<'a> {
    /// [`format_debug_keybind`] for the Debug Options key.
    pub debug_options_key: String,
    pub position: DVec3,
    pub y_rot_deg: f32,
    pub x_rot_deg: f32,
    pub target_block: Option<(
        BlockPos,
        crate::world::block::model::Direction,
        String,
        Vec<String>,
    )>,
    pub chunk_count: u32,
    pub sections_drawn: u32,
    pub triangles_drawn: u32,
    pub occlusion_on: bool,
    /// Mesh-scheduling tiers (visible, margin, hidden) of loaded columns when
    /// the visibility gate is active; `None` while it falls back to meshing
    /// all.
    pub mesh_gate: Option<(u32, u32, u32)>,
    pub gpu_name: &'a str,
    pub vulkan_version: &'a str,
    pub screen_w: u32,
    pub screen_h: u32,
    pub timings: Option<FrameTimings>,
}

/// Vanilla `AttackIndicatorStatus`; the u8 values are its ordinals.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AttackIndicatorMode {
    Off,
    #[default]
    Crosshair,
    Hotbar,
}

impl AttackIndicatorMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Crosshair,
            Self::Crosshair => Self::Hotbar,
            Self::Hotbar => Self::Off,
        }
    }

    /// Short label for the options row (the menu prefixes "Attack Indicator:
    /// ").
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Crosshair => "Crosshair",
            Self::Hotbar => "Hotbar",
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Crosshair => 1,
            Self::Hotbar => 2,
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Off,
            2 => Self::Hotbar,
            _ => Self::Crosshair,
        }
    }
}

/// Per-frame attack-indicator inputs; the caller computes scale and the
/// full-charge state (vanilla `renderMaxAttackIndicator`).
pub struct AttackIndicatorState {
    pub mode: AttackIndicatorMode,
    /// Vanilla `getAttackStrengthScale(0.0)`.
    pub scale: f32,
    pub show_full: bool,
}

const HOTBAR_W: f32 = 182.0;
const HOTBAR_H: f32 = 22.0;
const SELECTION_W: f32 = 24.0;
const SELECTION_H: f32 = 23.0;
const SLOT_STRIDE: f32 = 20.0;

/// Vanilla `Hud.extractItemHotbar`'s offhand slot, on the offhand arm's side
/// of the hotbar: its sprite, the sprite's x and the item's x.
fn offhand_slot(cx: f32, gs: f32, main_hand_right: bool) -> (SpriteId, f32, f32) {
    if main_hand_right {
        (
            SpriteId::HotbarOffhandLeft,
            (cx - (91.0 + 29.0) * gs).round(),
            (cx - (91.0 + 26.0) * gs).round(),
        )
    } else {
        (
            SpriteId::HotbarOffhandRight,
            (cx + 91.0 * gs).round(),
            (cx + (91.0 + 10.0) * gs).round(),
        )
    }
}
const ICON_SIZE: f32 = 9.0;
const ICON_STRIDE: f32 = 8.0;
const XP_BAR_W: f32 = 182.0;
const XP_BAR_H: f32 = 5.0;

/// The hotbar sprite's top-left corner.
fn hotbar_origin(screen_w: f32, screen_h: f32, gs: f32) -> (f32, f32) {
    (
        common::gui_centered(screen_w, HOTBAR_W, gs),
        common::gui_from_bottom(screen_h, HOTBAR_H, gs),
    )
}

/// The hotbar slot under `(x, y)`, for touch selection.
pub fn hotbar_slot_at(screen_w: f32, screen_h: f32, gs: f32, (x, y): (f32, f32)) -> Option<u8> {
    let (hotbar_x, hotbar_y) = hotbar_origin(screen_w, screen_h, gs);
    if y < hotbar_y {
        return None;
    }
    // A 1-unit border, then nine 20-unit slots.
    let slot = ((x - hotbar_x - gs) / (SLOT_STRIDE * gs)).floor();
    (0.0..9.0).contains(&slot).then_some(slot as u8)
}

/// Vanilla `Window.calculateScale`: the largest scale that keeps the screen at
/// least 320x240, capped by `setting` (0 is Auto), then made even while Force
/// Unicode Font is on.
pub fn gui_scale(screen_w: f32, screen_h: f32, setting: u32, enforce_unicode: bool) -> f32 {
    let mut scale = 1;
    while scale != setting
        && screen_w / (scale + 1) as f32 >= 320.0
        && screen_h / (scale + 1) as f32 >= 240.0
    {
        scale += 1;
    }
    if enforce_unicode && scale % 2 != 0 {
        scale += 1;
    }
    scale as f32
}

/// Vanilla `ScreenEffectRenderer.submitWater`: underwater.png tiled 4x and
/// scrolled by the look direction, alpha 0.1, tinted by the local lightmap
/// brightness.
pub fn build_underwater_overlay(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    brightness: f32,
    yaw_deg: f32,
    pitch_deg: f32,
) {
    elements.push(MenuElement::UnderwaterOverlay {
        w: screen_w,
        h: screen_h,
        u0: -yaw_deg / 64.0,
        v0: pitch_deg / 64.0,
        brightness,
    });
}

const FIRE_OVERLAY_Z: f32 = -0.5;
const FIRE_OVERLAY_OFFSET: [f32; 2] = [0.24, -0.3];
const FIRE_OVERLAY_TILT: f32 = std::f32::consts::PI / 18.0;

/// Vanilla `ScreenEffectRenderer.submitFire`: two unit quads half a block
/// ahead of the eye, offset and tilted either way, seen through the hand
/// projection. Corners are returned in screen pixels, in `buildQuad` order.
fn fire_overlay_quads(screen_w: f32, screen_h: f32, hud_fov: f32) -> [[[f32; 2]; 4]; 2] {
    let tan_half_fov = (hud_fov / 2.0).tan();
    let aspect = screen_w / screen_h;
    [
        (FIRE_OVERLAY_OFFSET[0], -FIRE_OVERLAY_TILT),
        (-FIRE_OVERLAY_OFFSET[0], FIRE_OVERLAY_TILT),
    ]
    .map(|(offset_x, tilt)| {
        let (sin, cos) = tilt.sin_cos();
        [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| {
            let view_x = x * cos + FIRE_OVERLAY_Z * sin + offset_x;
            let view_y = y + FIRE_OVERLAY_OFFSET[1];
            let depth = -(-x * sin + FIRE_OVERLAY_Z * cos);
            let ndc_x = view_x / depth / (tan_half_fov * aspect);
            let ndc_y = view_y / depth / tan_half_fov;
            [
                (ndc_x + 1.0) / 2.0 * screen_w,
                (1.0 - ndc_y) / 2.0 * screen_h,
            ]
        })
    })
}

/// Vanilla `ScreenEffectRenderer.submit`'s fire: the `fire_1` flames over
/// the view while the player burns, animated one frame per tick.
pub fn build_fire_overlay(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    hud_fov: f32,
    tick_count: u64,
) {
    elements.push(MenuElement::FireOverlay {
        frame: (tick_count % u64::from(FIRE_OVERLAY_FRAMES)) as u8,
        quads: fire_overlay_quads(screen_w, screen_h, hud_fov),
    });
}

/// Vanilla `Hud.extractCameraOverlays`: vignette, equippable camera overlay
/// (pumpkin), and nether-portal overlay, drawn under the rest of the HUD.
/// TODO: powder snow, spyglass, nausea overlays; the portal/nausea projection
/// spin warp lives in GameRenderer and is also unimplemented.
pub fn build_camera_overlays(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    vignette_brightness: Option<f32>,
    pumpkin: bool,
    portal_intensity: f32,
    border_warning: f32,
) {
    if let Some(brightness) = vignette_brightness {
        elements.push(MenuElement::Vignette {
            w: screen_w,
            h: screen_h,
            brightness,
            warning: border_warning,
        });
    }
    if pumpkin {
        elements.push(MenuElement::PumpkinOverlay {
            w: screen_w,
            h: screen_h,
        });
    }
    if portal_intensity > 0.0 {
        // Vanilla Hud.extractPortalOverlay's alpha curve (0.2 floor).
        let mut a = portal_intensity;
        if a < 1.0 {
            a *= a;
            a *= a;
            a = a * 0.8 + 0.2;
        }
        elements.push(MenuElement::Image {
            x: 0.0,
            y: 0.0,
            w: screen_w,
            h: screen_h,
            sprite: SpriteId::NetherPortal,
            tint: [1.0, 1.0, 1.0, a],
        });
    }
}

/// Vanilla `Hud.extractSleepOverlay`: full-screen 0x101020 fill fading in over
/// counter 0..100 and out over 100..110.
pub fn build_sleep_overlay(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    sleep_timer: u32,
) {
    if sleep_timer == 0 {
        return;
    }
    let mut amount = sleep_timer as f32 / 100.0;
    if amount > 1.0 {
        amount = 1.0 - (sleep_timer as f32 - 100.0) / 10.0;
    }
    elements.push(MenuElement::SleepOverlay {
        w: screen_w,
        h: screen_h,
        amount,
    });
}

/// Vanilla `Hud.setOverlayMessage`'s `overlayMessageTime`: how long the action
/// bar stays up.
pub(crate) const ACTION_BAR_TICKS: u64 = 60;

#[allow(clippy::too_many_arguments)]
pub fn build_hud(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    selected_slot: u8,
    health: f32,
    absorption: f32,
    max_health: f32,
    hardcore: bool,
    food: u32,
    armor: u32,
    // Gated to survival by the caller.
    air_bubbles: Option<AirBubbles>,
    eyes_in_water: bool,
    // (health, max health) of the ridden living vehicle, if any.
    vehicle_health: Option<(f32, f32)>,
    tick: u64,
    experience_level: i32,
    experience_progress: f32,
    bar: ContextualBarKind<'_>,
    game_mode: u8,
    spectator_crosshair: bool,
    hotbar: &[ItemStack],
    offhand: &ItemStack,
    // The main hand's and the offhand's use, as their icons' models read it.
    item_uses: [Option<ItemUse>; 2],
    main_hand_right: bool,
    tool_highlight_timer: u32,
    action_bar: Option<(&[TextSpan], u64)>,
    spans_width_fn: super::common::SpansWidthFn<'_>,
    scoreboard: &Scoreboard,
    effects: &ActiveMobEffects,
    // Vanilla `Screen.showsActiveEffects`: the open screen lists them instead.
    screen_shows_effects: bool,
    boss_bars: &BossBarState,
    first_person: bool,
    gs: f32,
    attack: &AttackIndicatorState,
    text_width_fn: TextWidthFn,
) {
    let cx = common::gui_half_width(screen_w, gs);
    let cy = common::gui_half_height(screen_h, gs);

    // TODO: vanilla also hides it for the F3 3D-crosshair entry.
    if first_person && (game_mode != 3 || spectator_crosshair) {
        build_crosshair(elements, screen_w, screen_h, cx, cy, gs, attack);
    }

    // The bar geometry also anchors the status rows and XP bar below.
    let hotbar_w = HOTBAR_W * gs;
    let hotbar_h = HOTBAR_H * gs;
    let (hotbar_x, hotbar_y) = hotbar_origin(screen_w, screen_h, gs);

    // Vanilla `Hud.extractHotbarAndDecorations`: spectators get the spectator
    // command bar (pushed by the caller) instead of the item hotbar.
    if game_mode != 3 {
        elements.push(MenuElement::Image {
            x: hotbar_x,
            y: hotbar_y,
            w: hotbar_w,
            h: hotbar_h,
            sprite: SpriteId::Hotbar,
            tint: WHITE,
        });

        let sel_w = SELECTION_W * gs;
        let sel_h = SELECTION_H * gs;
        let sel_x = (hotbar_x - 1.0 * gs + selected_slot as f32 * SLOT_STRIDE * gs).round();
        let sel_y = (hotbar_y - 1.0 * gs).round();
        elements.push(MenuElement::Image {
            x: sel_x,
            y: sel_y,
            w: sel_w,
            h: sel_h,
            sprite: SpriteId::HotbarSelection,
            tint: WHITE,
        });

        let item_size = 16.0 * gs;
        let item_y = (hotbar_y + 3.0 * gs).round();
        // The player owns its hotbar's icons (`Gui.extractSlot`).
        let player = |using, selected| {
            Some(ItemHolder {
                using,
                selected,
                right_handed: main_hand_right,
            })
        };
        for (i, item) in hotbar.iter().enumerate().take(9) {
            if let ItemStack::Present(data) = item {
                let ix = (hotbar_x + 3.0 * gs + i as f32 * SLOT_STRIDE * gs).round();
                let selected = i == selected_slot as usize;
                let using = item_uses[0].filter(|_| selected);
                let owner = player(using, selected);
                push_item_icon_with_owner(elements, ix, item_y, item_size, gs, data, owner);
            }
        }

        if let ItemStack::Present(data) = offhand {
            let (sprite, sprite_x, item_x) = offhand_slot(cx, gs, main_hand_right);
            elements.push(MenuElement::Image {
                x: sprite_x,
                y: common::gui_from_bottom(screen_h, 23.0, gs),
                w: 29.0 * gs,
                h: 24.0 * gs,
                sprite,
                tint: WHITE,
            });
            let owner = player(item_uses[1], false);
            push_item_icon_with_owner(elements, item_x, item_y, item_size, gs, data, owner);
        }
    }

    // Vanilla `Hud.extractItemHotbar`: 18x18 indicator on the main-hand side
    // of the hotbar, bottom-up fill, plain alpha (no invert, no full-charge
    // sprite). Spectators get the SpectatorGui hotbar instead
    // (`extractHotbarAndDecorations`).
    if game_mode != 3 && attack.mode == AttackIndicatorMode::Hotbar && attack.scale < 1.0 {
        let y = common::gui_from_bottom(screen_h, 20.0, gs);
        let x = if main_hand_right {
            (cx + (91.0 + 6.0) * gs).round()
        } else {
            (cx - (91.0 + 22.0) * gs).round()
        };
        let progress = (attack.scale * 19.0) as i32;
        elements.push(MenuElement::Image {
            x,
            y,
            w: 18.0 * gs,
            h: 18.0 * gs,
            sprite: SpriteId::HotbarAttackIndicatorBackground,
            tint: WHITE,
        });
        if progress > 0 {
            // Vanilla blits the (0, 18-progress, 18, progress) sub-rect at
            // (x, y + 18 - progress): the bottom rows of a full-size draw.
            elements.push(MenuElement::ScissorPush {
                x,
                y: (y + (18 - progress) as f32 * gs).round(),
                w: 18.0 * gs,
                h: (progress as f32 * gs).round(),
            });
            elements.push(MenuElement::Image {
                x,
                y,
                w: 18.0 * gs,
                h: 18.0 * gs,
                sprite: SpriteId::HotbarAttackIndicatorProgress,
                tint: WHITE,
            });
            elements.push(MenuElement::ScissorPop);
        }
    }

    // Vanilla `Hud.extractSelectedItemName`: rarity-colored, italic for
    // custom names, alpha `timer * 256 / 10` (10-tick fade), y = height - 59
    // (+14 when the player can't be hurt). Spectators get none.
    if tool_highlight_timer > 0
        && game_mode != 3
        && let Some(ItemStack::Present(data)) = hotbar.get(selected_slot as usize)
    {
        let alpha = (tool_highlight_timer as f32 * 256.0 / 10.0 / 255.0).min(1.0);
        let mut spans = super::common::styled_hover_name(data);
        for span in &mut spans {
            span.color[3] *= alpha;
        }
        let mut y = common::gui_from_bottom(screen_h, 59.0, gs);
        if game_mode == 1 {
            y += 14.0 * gs;
        }
        elements.push(MenuElement::McText {
            x: cx,
            y,
            spans,
            scale: FONT_SIZE * gs,
            centered: true,
            shadow: true,
        });
    }

    if let Some((spans, ticks)) = action_bar {
        let alpha = ((ACTION_BAR_TICKS - ticks).min(20) as f32) / 20.0;
        let spans = crate::ui::text::with_alpha(spans, alpha);
        elements.push(MenuElement::McText {
            x: cx,
            // Vanilla translates to height - 68 and draws at local y -4.
            y: common::gui_from_bottom(screen_h, 72.0, gs),
            spans,
            scale: FONT_SIZE * gs,
            centered: true,
            shadow: true,
        });
    }

    if !screen_shows_effects {
        build_effect_icons(elements, screen_w, gs, effects);
    }

    build_boss_bars(elements, screen_w, screen_h, gs, boss_bars);

    build_scoreboard(
        elements,
        screen_w,
        screen_h,
        gs,
        scoreboard,
        text_width_fn,
        spans_width_fn,
    );

    let status_bar_y = (hotbar_y - (XP_BAR_H + 1.0 + 2.0) * gs).round();
    // Vanilla Hud shares one Random across heart jitter, food shake and bubble
    // wobble, seeded once per frame; `tickCount * 312871` wraps at 32 bits.
    let mut hud_rng = crate::util::JavaRandom::new((tick as i32).wrapping_mul(312871) as i64);
    // Vanilla getVehicleMaxHearts: (maxHealth + 0.5) / 2 hearts, capped at 30.
    let vehicle_hearts = vehicle_health.map_or(0, |(_, max)| ((max + 0.5) as i32 / 2).min(30));
    let vehicle_rows = (vehicle_hearts + 9) / 10;
    let is_survival = crate::player::is_survival(game_mode);
    if is_survival {
        let absorption_halves = absorption.ceil().max(0.0) as i32;
        let layout = heart_layout(max_health, health, absorption_halves);
        build_hearts(
            elements,
            hotbar_x,
            status_bar_y,
            &layout,
            health,
            absorption_halves,
            hardcore,
            &mut hud_rng,
            gs,
        );
        // Mount hearts replace the food bar (vanilla extractPlayerHealth).
        // TODO: food shake consumes from hud_rng between hearts and bubbles in
        // vanilla.
        if vehicle_hearts == 0 {
            build_status_bar(
                elements,
                hotbar_x + hotbar_w,
                status_bar_y,
                food as f32,
                true,
                SpriteId::FoodEmpty,
                SpriteId::FoodFull,
                SpriteId::FoodHalf,
                gs,
            );
        }

        if armor > 0 {
            // Vanilla `yLineBase - (rows - 1) * rowHeight - 10`.
            let armor_y =
                (status_bar_y - ((layout.rows - 1) * layout.row_height + 10) as f32 * gs).round();
            build_status_bar(
                elements,
                hotbar_x,
                armor_y,
                armor as f32,
                false,
                SpriteId::ArmorEmpty,
                SpriteId::ArmorFull,
                SpriteId::ArmorHalf,
                gs,
            );
        }
    }

    // Vanilla draws these outside the canHurtPlayer gate, so creative shows
    // mount hearts too.
    if let Some((vehicle_hp, _)) = vehicle_health
        && vehicle_hearts > 0
    {
        build_vehicle_hearts(
            elements,
            hotbar_x + hotbar_w,
            status_bar_y,
            vehicle_hearts,
            vehicle_hp,
            gs,
        );
    }

    let bar_w = XP_BAR_W * gs;
    let bar_h = XP_BAR_H * gs;
    let bar_x = (cx - bar_w / 2.0).round();
    let bar_y = (hotbar_y - bar_h - 2.0 * gs).round();

    let bar_background = match bar {
        ContextualBarKind::Experience => Some(SpriteId::ExperienceBarBackground),
        ContextualBarKind::Locator { .. } => Some(SpriteId::LocatorBarBackground),
        ContextualBarKind::JumpableVehicle { .. } => Some(SpriteId::JumpBarBackground),
        ContextualBarKind::Empty => None,
    };
    if let Some(sprite) = bar_background {
        elements.push(MenuElement::Image {
            x: bar_x,
            y: bar_y,
            w: bar_w,
            h: bar_h,
            sprite,
            tint: WHITE,
        });
    }

    // Left-clipped progress fill; the scissored full-width draw is pixel-
    // equivalent to vanilla's UV sub-rect blit at identical scale.
    let bar_fill = match bar {
        // Vanilla ExperienceBar: (int)(experienceProgress * 183).
        ContextualBarKind::Experience => Some((
            (experience_progress.clamp(0.0, 1.0) * 183.0) as i32,
            SpriteId::ExperienceBarProgress,
        )),
        // Vanilla JumpableVehicleBar: Mth.lerpDiscrete(scale, 0, 182).
        ContextualBarKind::JumpableVehicle { charge } => Some((
            (charge.clamp(0.0, 1.0) * 181.0).floor() as i32 + i32::from(charge > 0.0),
            SpriteId::JumpBarProgress,
        )),
        _ => None,
    };
    if let Some((fill_px, sprite)) = bar_fill
        && fill_px > 0
    {
        elements.push(MenuElement::ScissorPush {
            x: bar_x,
            y: bar_y,
            w: (fill_px as f32 * gs).round(),
            h: bar_h,
        });
        elements.push(MenuElement::Image {
            x: bar_x,
            y: bar_y,
            w: bar_w,
            h: bar_h,
            sprite,
            tint: WHITE,
        });
        elements.push(MenuElement::ScissorPop);
    }

    // Vanilla draws the level number over whichever bar is showing, between
    // the background and the locator dots.
    if is_survival && experience_level > 0 {
        let text = experience_level.to_string();
        let fs = FONT_SIZE * gs;
        let ty = (bar_y - 6.0 * gs).round();
        let shadow = [0.0, 0.0, 0.0, 1.0];
        let main = [0.5, 1.0, 0.125, 1.0];
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            elements.push(MenuElement::Text {
                x: (cx + dx * gs).round(),
                y: (ty + dy * gs).round(),
                text: text.clone(),
                scale: fs,
                color: shadow,
                centered: true,
            });
        }
        elements.push(MenuElement::Text {
            x: cx,
            y: ty,
            text,
            scale: fs,
            color: main,
            centered: true,
        });
    }

    if let ContextualBarKind::Locator {
        dots,
        arrow_frame_1,
    } = bar
    {
        build_locator_dots(elements, bar_x, bar_y, gs, dots, arrow_frame_1);
    }

    if let Some(bubbles) = air_bubbles {
        // Vanilla getAirBubbleYLine: one 10px slot above the topmost mount
        // heart row (or the food bar when there is no mount).
        let bubble_y = (status_bar_y
            - (ICON_SIZE * 2.0 + 1.0) * gs
            - (vehicle_rows.max(1) - 1) as f32 * 10.0 * gs)
            .round();
        let icon_size = ICON_SIZE * gs;
        let wobbling = bubbles.empty == 10 && tick.is_multiple_of(2);
        for b in 1..=10i32 {
            let mut y = bubble_y;
            let sprite = if b <= bubbles.full {
                SpriteId::AirFull
            } else if bubbles.is_popping && b == bubbles.popping_pos && eyes_in_water {
                SpriteId::AirBursting
            } else if b <= 10 - bubbles.empty {
                continue;
            } else {
                if wobbling {
                    y += hud_rng.next_int(2) as f32 * gs;
                }
                SpriteId::AirEmpty
            };
            let x = icon_row_x_rtl(hotbar_x + hotbar_w, b - 1, gs);
            elements.push(MenuElement::Image {
                x,
                y,
                w: icon_size,
                h: icon_size,
                sprite,
                tint: WHITE,
            });
        }
    }
}

/// Vanilla `Hud.extractEffects`: active effect icons anchored to the top-right,
/// beneficial on the first row, everything else (harmful and neutral) on the
/// second.
fn build_effect_icons(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    gs: f32,
    effects: &ActiveMobEffects,
) {
    if effects.is_empty() {
        return;
    }
    let mut beneficial_count = 0;
    let mut harmful_count = 0;
    for instance in effects.sorted_desc() {
        if !instance.show_icon {
            continue;
        }
        let Some(info) = crate::mob_effect::info(instance.effect_id) else {
            continue;
        };
        let (n, y_gui) = if info.beneficial {
            beneficial_count += 1;
            (beneficial_count, 1.0)
        } else {
            harmful_count += 1;
            (harmful_count, 27.0)
        };
        let x_gui = -25.0 * n as f32;
        let background = if instance.ambient {
            SpriteId::EffectBackgroundAmbient
        } else {
            SpriteId::EffectBackground
        };
        elements.push(MenuElement::Image {
            x: (screen_w + x_gui * gs).round(),
            y: (y_gui * gs).round(),
            w: 24.0 * gs,
            h: 24.0 * gs,
            sprite: background,
            tint: WHITE,
        });
        let mut alpha = 1.0f32;
        if !instance.ambient && instance.ends_within(200) {
            let d = instance.duration as f32;
            let used_seconds = 10 - instance.duration / 20;
            alpha = (d / 10.0 / 5.0 * 0.5).clamp(0.0, 0.5)
                + (d * std::f32::consts::PI / 5.0).cos()
                    * (used_seconds as f32 / 10.0 * 0.25).clamp(0.0, 0.25);
            alpha = alpha.clamp(0.0, 1.0);
        }
        elements.push(MenuElement::Image {
            x: (screen_w + (x_gui + 3.0) * gs).round(),
            y: ((y_gui + 3.0) * gs).round(),
            w: 18.0 * gs,
            h: 18.0 * gs,
            sprite: SpriteId::MobEffect(instance.effect_id as u8),
            tint: [1.0, 1.0, 1.0, alpha],
        });
    }
}

/// Vanilla `BossHealthOverlay.extractRenderState`: bars centered at the top
/// starting y=12, name centered 9 above each bar, rows 19 apart, stopping
/// once past a third of the screen (checked after drawing, so at least one
/// bar always shows). Per bar: colored background, notched background, then
/// progress variants of both cropped to the fill width.
fn build_boss_bars(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    boss_bars: &BossBarState,
) {
    const BAR_WIDTH: f32 = 182.0;
    const BAR_HEIGHT: f32 = 5.0;
    let x = common::gui_half_width(screen_w, gs) - 91.0 * gs;
    let w = BAR_WIDTH * gs;
    let h = BAR_HEIGHT * gs;
    let mut y_units = 12.0;
    for bar in boss_bars.iter() {
        let y = (y_units * gs).round();
        let bar_image = |sprite| MenuElement::Image {
            x,
            y,
            w,
            h,
            sprite,
            tint: WHITE,
        };
        elements.push(bar_image(SpriteId::BossBarBackground(bar.color)));
        if bar.overlay != 0 {
            elements.push(bar_image(SpriteId::BossBarNotchedBackground(
                bar.overlay - 1,
            )));
        }
        let progress = bar.progress();
        // Vanilla `Mth.lerpDiscrete(progress, 0, 182)`: any nonzero progress
        // fills at least one pixel.
        let fill_px =
            (progress * (BAR_WIDTH - 1.0)).floor() + if progress > 0.0 { 1.0 } else { 0.0 };
        if fill_px > 0.0 {
            elements.push(MenuElement::ScissorPush {
                x,
                y,
                w: (fill_px * gs).round(),
                h,
            });
            elements.push(bar_image(SpriteId::BossBarProgress(bar.color)));
            if bar.overlay != 0 {
                elements.push(bar_image(SpriteId::BossBarNotchedProgress(bar.overlay - 1)));
            }
            elements.push(MenuElement::ScissorPop);
        }
        elements.push(MenuElement::McText {
            x: common::gui_half_width(screen_w, gs),
            y: ((y_units - 9.0) * gs).round(),
            spans: bar.name.clone(),
            scale: FONT_SIZE * gs,
            centered: true,
            shadow: true,
        });
        y_units += 10.0 + 9.0;
        if y_units >= (common::gui_size(screen_h, gs) / 3.0).floor() {
            break;
        }
    }
}

/// Vanilla `Hud.displayScoreboardSidebar`: the [`Scoreboard::sidebar`]
/// rows, block anchored at `height/2 + rowsHeight/3`, title background 0.4
/// over rows 0.3, no text shadow.
fn build_scoreboard(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    scoreboard: &Scoreboard,
    text_width_fn: TextWidthFn,
    spans_width_fn: super::common::SpansWidthFn<'_>,
) {
    let Some((title, rows)) = scoreboard.sidebar() else {
        return;
    };
    let fs = FONT_SIZE * gs;
    let rows: Vec<(Vec<TextSpan>, Vec<TextSpan>, f32)> = rows
        .into_iter()
        .map(|(name, number)| {
            let number_w = spans_width_fn(&number, fs);
            (name, number, number_w)
        })
        .collect();

    let title_w = spans_width_fn(title, fs);
    let spacer_w = text_width_fn(": ", fs);
    let width = rows.iter().fold(title_w, |width, (name, _, number_w)| {
        let extra = if *number_w > 0.0 {
            spacer_w + number_w
        } else {
            0.0
        };
        width.max(spans_width_fn(name, fs) + extra)
    });

    let line_h = 9.0 * gs;
    let height = rows.len() as f32 * line_h;
    let bottom = common::gui_half_height(screen_h, gs) + height / 3.0;
    let header_y = bottom - height;
    let left = screen_w - width - 3.0 * gs;
    let right = screen_w - 1.0 * gs;
    let bg_x = left - 2.0 * gs;
    elements.push(MenuElement::Rect {
        x: bg_x,
        y: header_y - line_h - gs,
        w: right - bg_x,
        h: line_h,
        corner_radius: 0.0,
        color: [0.0, 0.0, 0.0, 0.4],
    });
    elements.push(MenuElement::Rect {
        x: bg_x,
        y: header_y - gs,
        w: right - bg_x,
        h: bottom - (header_y - gs),
        corner_radius: 0.0,
        color: [0.0, 0.0, 0.0, 0.3],
    });
    elements.push(MenuElement::McText {
        x: left + width / 2.0 - title_w / 2.0,
        y: header_y - line_h,
        spans: title.to_vec(),
        scale: fs,
        centered: false,
        shadow: false,
    });
    for (index, (name, number, number_w)) in rows.iter().enumerate() {
        let row_y = bottom - (rows.len() - index) as f32 * line_h;
        elements.push(MenuElement::McText {
            x: left,
            y: row_y,
            spans: name.clone(),
            scale: fs,
            centered: false,
            shadow: false,
        });
        if *number_w > 0.0 {
            elements.push(MenuElement::McText {
                x: right - number_w,
                y: row_y,
                spans: number.clone(),
                scale: fs,
                centered: false,
                shadow: false,
            });
        }
    }
}

/// Vanilla `Gui.SAVING_LEVEL`, shared by the indicator and the saving screen.
pub fn saving_level_text() -> &'static str {
    crate::lang::translate("menu.savingLevel").unwrap_or("Saving world")
}

/// Vanilla `Hud.extractSavingIndicator`: "Saving world" text 5 GUI units from
/// the bottom-right, faded by `alpha`. No backdrop rect: vanilla's
/// `getBackgroundColor(0.0f)` is 0 under default options.
pub fn build_saving_indicator(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    alpha: f32,
    text_width_fn: TextWidthFn,
) {
    let text = saving_level_text();
    let fs = FONT_SIZE * gs;
    let w = text_width_fn(text, fs);
    let mut span = TextSpan::new(text.into(), WHITE);
    span.color[3] *= alpha;
    elements.push(MenuElement::McText {
        x: (screen_w - w - 5.0 * gs).round(),
        // Vanilla `guiHeight - lineHeight(9) - 5`.
        y: common::gui_from_bottom(screen_h, 14.0, gs),
        spans: vec![span],
        scale: fs,
        centered: false,
        shadow: true,
    });
}

/// Right-aligned status icon x, matching vanilla `xRight - i * 8 - 9`.
fn icon_row_x_rtl(x_right: f32, i: i32, gs: f32) -> f32 {
    (x_right - i as f32 * ICON_STRIDE * gs - ICON_SIZE * gs).round()
}

pub struct AirBubbles {
    pub full: i32,
    pub popping_pos: i32,
    pub empty: i32,
    pub is_popping: bool,
}

/// None when the air row is hidden (full air and not underwater).
pub fn air_bubbles(air_supply: i32, eyes_in_water: bool) -> Option<AirBubbles> {
    let max_air = crate::player::MAX_AIR_SUPPLY;
    if !eyes_in_water && air_supply >= max_air {
        return None;
    }
    let air = air_supply.clamp(0, max_air);
    let bubble_count =
        |offset: i32| -> i32 { (((air + offset) * 10 + max_air - 1) / max_air).clamp(0, 10) };
    let full = bubble_count(-2);
    let popping_pos = bubble_count(0);
    let empty_delay = if air == 0 || !eyes_in_water { 0 } else { 1 };
    Some(AirBubbles {
        full,
        popping_pos,
        empty: 10 - bubble_count(empty_delay),
        is_popping: full != popping_pos,
    })
}

fn locator_dot_sprite(style: WaypointStyleId, index: usize) -> SpriteId {
    const DEFAULT: [SpriteId; 4] = [
        SpriteId::LocatorDotDefault0,
        SpriteId::LocatorDotDefault1,
        SpriteId::LocatorDotDefault2,
        SpriteId::LocatorDotDefault3,
    ];
    match style {
        WaypointStyleId::Default => DEFAULT[index.min(3)],
        WaypointStyleId::Bowtie => {
            if index == 0 {
                SpriteId::LocatorDotBowtie
            } else {
                DEFAULT[(index - 1).min(3)]
            }
        }
        WaypointStyleId::Missing => SpriteId::LocatorDotMissing,
    }
}

fn build_locator_dots(
    elements: &mut Vec<MenuElement>,
    bar_x: f32,
    bar_y: f32,
    gs: f32,
    dots: &[LocatorDot],
    arrow_frame_1: bool,
) {
    // Vanilla centers dots on ceil((gui_w - 9) / 2) while the bar's left edge
    // is (gui_w - 182) / 2; the offset between them is 87 GUI px at any width.
    for dot in dots {
        let c = dot.color;
        let tint = [
            (c >> 16 & 0xFF) as f32 / 255.0,
            (c >> 8 & 0xFF) as f32 / 255.0,
            (c & 0xFF) as f32 / 255.0,
            (c >> 24) as f32 / 255.0,
        ];
        elements.push(MenuElement::Image {
            x: (bar_x + (87 + dot.dot_position) as f32 * gs).round(),
            y: (bar_y - 2.0 * gs).round(),
            w: 9.0 * gs,
            h: 9.0 * gs,
            sprite: locator_dot_sprite(dot.style, dot.sprite_index),
            tint,
        });
        let arrow = match dot.pitch {
            PitchDirection::None => None,
            PitchDirection::Up => Some((
                -6.0,
                if arrow_frame_1 {
                    SpriteId::LocatorArrowUp1
                } else {
                    SpriteId::LocatorArrowUp0
                },
            )),
            PitchDirection::Down => Some((
                6.0,
                if arrow_frame_1 {
                    SpriteId::LocatorArrowDown1
                } else {
                    SpriteId::LocatorArrowDown0
                },
            )),
        };
        if let Some((dy, sprite)) = arrow {
            elements.push(MenuElement::Image {
                x: (bar_x + (88 + dot.dot_position) as f32 * gs).round(),
                y: (bar_y + dy * gs).round(),
                w: 7.0 * gs,
                h: 5.0 * gs,
                sprite,
                tint: WHITE,
            });
        }
    }
}

/// Vanilla `Hud.extractCrosshair`: the 15x15 crosshair and, in Crosshair
/// mode, the attack indicator below it, all INVERT-blended
/// (`RenderPipelines.CROSSHAIR`).
fn build_crosshair(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cx: f32,
    cy: f32,
    gs: f32,
    attack: &AttackIndicatorState,
) {
    elements.push(MenuElement::ImageInvert {
        x: common::gui_centered(screen_w, 15.0, gs),
        y: common::gui_centered(screen_h, 15.0, gs),
        w: 15.0 * gs,
        h: 15.0 * gs,
        sprite: SpriteId::Crosshair,
        tint: WHITE,
    });

    if attack.mode != AttackIndicatorMode::Crosshair {
        return;
    }
    // Vanilla: x = w/2 - 8, y = h/2 - 7 + 16.
    let ix = (cx - 8.0 * gs).round();
    let iy = (cy + 9.0 * gs).round();
    if attack.show_full {
        elements.push(MenuElement::ImageInvert {
            x: ix,
            y: iy,
            w: 16.0 * gs,
            h: 16.0 * gs,
            sprite: SpriteId::CrosshairAttackIndicatorFull,
            tint: WHITE,
        });
    } else if attack.scale < 1.0 {
        let progress = (attack.scale * 17.0) as i32;
        elements.push(MenuElement::ImageInvert {
            x: ix,
            y: iy,
            w: 16.0 * gs,
            h: 4.0 * gs,
            sprite: SpriteId::CrosshairAttackIndicatorBackground,
            tint: WHITE,
        });
        if progress > 0 {
            // Vanilla blits the (0, 0, progress, 4) sub-rect; scissoring the
            // full-size draw to `progress` px is identical.
            elements.push(MenuElement::ScissorPush {
                x: ix,
                y: iy,
                w: (progress as f32 * gs).round(),
                h: 4.0 * gs,
            });
            elements.push(MenuElement::ImageInvert {
                x: ix,
                y: iy,
                w: 16.0 * gs,
                h: 4.0 * gs,
                sprite: SpriteId::CrosshairAttackIndicatorProgress,
                tint: WHITE,
            });
            elements.push(MenuElement::ScissorPop);
        }
    }
}

struct HeartLayout {
    health_containers: i32,
    absorption_containers: i32,
    rows: i32,
    row_height: i32,
}

/// Vanilla `Hud.extractPlayerHealth` layout math.
fn heart_layout(max_health: f32, health: f32, absorption_halves: i32) -> HeartLayout {
    // TODO: also max with displayHealth once the damage-flash blink exists.
    let max_health = max_health.max(health.ceil());
    let health_containers = (max_health as f64 / 2.0).ceil() as i32;
    let rows = ((max_health + absorption_halves as f32) / 2.0 / 10.0).ceil() as i32;
    HeartLayout {
        health_containers,
        absorption_containers: (absorption_halves as f64 / 2.0).ceil() as i32,
        rows,
        row_height: (10 - (rows - 2)).max(3),
    }
}

/// Vanilla `Hud.extractHearts`: health and absorption hearts share one
/// 10-per-row grid, absorption occupying the container indices past the
/// health containers and wrapping upward into new rows.
///
/// `y_row_bottom` is the BOTTOM of the bottom row; vanilla's `yLineBase` is
/// its top, so `y_row_bottom - icon_size` ≡ `yLineBase * gs` and vanilla's
/// downward-growing y offsets map unchanged.
/// `Hud.HeartType`, without the blinking sprites.
// TODO: the blinking sprites, and the poisoned, withered and frozen types.
#[derive(Clone, Copy)]
enum HeartType {
    Container,
    Normal,
    Absorbing,
}

impl HeartType {
    /// `getSprite`, with `blink` false.
    fn sprite(self, hardcore: bool, half: bool) -> SpriteId {
        use SpriteId::*;
        let [full, half_sprite, hardcore_full, hardcore_half] = match self {
            Self::Container => [
                HeartContainer,
                HeartContainer,
                HeartContainerHardcore,
                HeartContainerHardcore,
            ],
            Self::Normal => [HeartFull, HeartHalf, HeartHardcoreFull, HeartHardcoreHalf],
            Self::Absorbing => [
                HeartAbsorbingFull,
                HeartAbsorbingHalf,
                HeartAbsorbingHardcoreFull,
                HeartAbsorbingHardcoreHalf,
            ],
        };
        match (hardcore, half) {
            (false, false) => full,
            (false, true) => half_sprite,
            (true, false) => hardcore_full,
            (true, true) => hardcore_half,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_hearts(
    elements: &mut Vec<MenuElement>,
    x_left: f32,
    y_row_bottom: f32,
    layout: &HeartLayout,
    health: f32,
    absorption_halves: i32,
    hardcore: bool,
    rng: &mut crate::util::JavaRandom,
    gs: f32,
) {
    let icon_size = ICON_SIZE * gs;
    let current_health = health.ceil().max(0.0) as i32;
    let max_health_halves = layout.health_containers * 2;
    for i in (0..layout.health_containers + layout.absorption_containers).rev() {
        let x = (x_left + (i % 10 * 8) as f32 * gs).round();
        let mut y_off = -(i / 10 * layout.row_height);
        if current_health + absorption_halves <= 4 {
            y_off += rng.next_int(2);
        }
        // TODO: regen wave (i < health_containers && i == heart_offset_index
        // => y_off -= 2) once mob effects are tracked.
        let y = (y_row_bottom - icon_size + y_off as f32 * gs).round();
        let mut push = |sprite| {
            elements.push(MenuElement::Image {
                x,
                y,
                w: icon_size,
                h: icon_size,
                sprite,
                tint: WHITE,
            });
        };
        push(HeartType::Container.sprite(hardcore, false));
        let halves = i * 2;
        if i >= layout.health_containers {
            // TODO: WITHERED replaces ABSORBING under the wither effect.
            let ah = halves - max_health_halves;
            if ah < absorption_halves {
                push(HeartType::Absorbing.sprite(hardcore, ah + 1 == absorption_halves));
            }
        }
        // TODO: blinking old-health overlay.
        if halves < current_health {
            push(HeartType::Normal.sprite(hardcore, halves + 1 == current_health));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_status_bar(
    elements: &mut Vec<MenuElement>,
    x_start: f32,
    y: f32,
    value: f32,
    right_to_left: bool,
    bg: SpriteId,
    full: SpriteId,
    half: SpriteId,
    gs: f32,
) {
    let icon_size = ICON_SIZE * gs;
    let stride = ICON_STRIDE * gs;
    // Ceil like vanilla so a partial heart still shows while alive.
    let halves = value.ceil().max(0.0) as u32;
    let full_icons = (halves / 2) as u8;
    let has_half = halves % 2 == 1;

    for i in 0..10u8 {
        let x = if right_to_left {
            icon_row_x_rtl(x_start, i as i32, gs)
        } else {
            (x_start + i as f32 * stride).round()
        };
        let iy = (y - icon_size).round();

        elements.push(MenuElement::Image {
            x,
            y: iy,
            w: icon_size,
            h: icon_size,
            sprite: bg,
            tint: WHITE,
        });

        let overlay = if i < full_icons {
            Some(full)
        } else if i == full_icons && has_half {
            Some(half)
        } else {
            None
        };
        if let Some(sprite) = overlay {
            elements.push(MenuElement::Image {
                x,
                y: iy,
                w: icon_size,
                h: icon_size,
                sprite,
                tint: WHITE,
            });
        }
    }
}

/// Vanilla `Hud.extractVehicleHealth`: right-aligned mount hearts in rows of
/// 10 stacked 10px apart, bottom row first; no blink or hardcore variants.
fn build_vehicle_hearts(
    elements: &mut Vec<MenuElement>,
    x_right: f32,
    y: f32,
    hearts: i32,
    health: f32,
    gs: f32,
) {
    let icon_size = ICON_SIZE * gs;
    let current = health.ceil() as i32;
    let mut remaining = hearts;
    let mut row_y = y;
    let mut base_health = 0;
    while remaining > 0 {
        let row_hearts = remaining.min(10);
        remaining -= row_hearts;
        let iy = (row_y - icon_size).round();
        for i in 0..row_hearts {
            let x = icon_row_x_rtl(x_right, i, gs);
            let mut push = |sprite| {
                elements.push(MenuElement::Image {
                    x,
                    y: iy,
                    w: icon_size,
                    h: icon_size,
                    sprite,
                    tint: WHITE,
                });
            };
            push(SpriteId::HeartVehicleContainer);
            let halves = i * 2 + 1 + base_health;
            if halves < current {
                push(SpriteId::HeartVehicleFull);
            }
            if halves == current {
                push(SpriteId::HeartVehicleHalf);
            }
        }
        row_y -= 10.0 * gs;
        base_health += 20;
    }
}

/// The F3 lines not yet on debug entries, after the entries' lines.
pub fn build_debug_overlay(columns: &mut DebugColumns, info: &DebugInfo<'_>) {
    let pos = info.position;
    let bx = pos.x.floor() as i32;
    let by = pos.y.floor() as i32;
    let bz = pos.z.floor() as i32;
    let cx = bx.div_euclid(16);
    let cz = bz.div_euclid(16);

    let mut left_lines: Vec<String> = vec![
        "Pomme".to_owned(),
        String::new(),
        format!("XYZ: {:.3} / {:.5} / {:.3}", pos.x, pos.y, pos.z),
        format!("Block: {} {} {}", bx, by, bz),
        format!(
            "Chunk: {} {} in [{}, {}]",
            bx.rem_euclid(16),
            bz.rem_euclid(16),
            cx,
            cz
        ),
        facing_line(info.y_rot_deg, info.x_rot_deg),
        String::new(),
        format!("Chunks: {} loaded", info.chunk_count),
        format!(
            "Sections drawn: {} (occlusion {}), {}k triangles",
            info.sections_drawn,
            if info.occlusion_on { "on" } else { "off" },
            info.triangles_drawn / 1000
        ),
        match info.mesh_gate {
            Some((vis, margin, hidden)) => {
                format!("Mesh gate: vis {vis} / margin {margin} / hidden {hidden}")
            }
            None => "Mesh gate: off (meshing all)".to_string(),
        },
    ];

    if let Some((target, face, name, props)) = &info.target_block {
        left_lines.push(String::new());
        left_lines.push(format!(
            "Targeted Block: {}, {}, {}",
            target.x, target.y, target.z
        ));
        left_lines.push(format!("minecraft:{name}"));
        left_lines.extend(props.iter().cloned());
        left_lines.push(format!("Face: {:?}", face));
    }

    columns.left.extend(left_lines);

    let mut right_lines: Vec<String> = vec![
        info.vulkan_version.to_string(),
        format!("GPU: {}", info.gpu_name),
        format!("Display: {}x{}", info.screen_w, info.screen_h),
    ];

    if let Some(t) = &info.timings {
        right_lines.push(String::new());
        right_lines.push(format!("Pace: {:.2}ms", t.pace_ms));
        right_lines.push(format!("Frame: {:.2}ms", t.frame_ms));
        right_lines.push(format!("  Fence: {:.2}ms", t.fence_ms));
        right_lines.push(format!("  Acquire: {:.2}ms", t.acquire_ms));
        right_lines.push(format!("  Cull: {:.2}ms", t.cull_ms));
        right_lines.push(format!("  Draw: {:.2}ms", t.draw_ms));
        right_lines.push(format!("  Present: {:.2}ms", t.present_ms));
        if !t.gpu.is_empty() {
            let gpu_total: f32 = t.gpu.iter().map(|(_, ms)| ms).sum();
            right_lines.push(format!("GPU: {gpu_total:.2}ms"));
        }
        for (name, ms) in &t.gpu {
            right_lines.push(format!("  {name}: {ms:.2}ms"));
        }
    }
    columns.right.extend(right_lines);

    // TODO: the "Debug charts" lines before it, once Pomme has the charts.
    columns.left.push(String::new());
    columns
        .left
        .push(format!("To edit: press {}", info.debug_options_key));
}

/// Vanilla `DebugScreenOverlay.formatKeybind`: `[F3+key]`, without the
/// modifier when it's unbound.
pub fn format_debug_keybind(bindings: &KeyBindings, action: Action) -> String {
    let modifier = bindings
        .inputs_for_action(Action::DebugModifier)
        .next()
        .map_or_else(String::new, |key| format!("{}+", key.display_name()));
    format!("[{modifier}{}]", bindings.key_name(action))
}

/// Vanilla `DebugEntryPosition`: the direction, which way it points, and
/// both angles wrapped to [-180, 180).
fn facing_line(y_rot_deg: f32, x_rot_deg: f32) -> String {
    let (direction, towards) = facing(y_rot_deg);
    format!(
        "Facing: {direction} ({towards}) ({:.1} / {:.1})",
        wrap_degrees(y_rot_deg),
        wrap_degrees(x_rot_deg)
    )
}

/// Vanilla `Direction.fromYRot`.
fn facing(y_rot_deg: f32) -> (&'static str, &'static str) {
    match ((y_rot_deg / 90.0 + 0.5).floor() as i32) & 3 {
        0 => ("south", "Towards positive Z"),
        1 => ("west", "Towards negative X"),
        2 => ("north", "Towards negative Z"),
        _ => ("east", "Towards positive X"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fire_overlay_sits_in_the_lower_half_of_the_view() {
        let [right, left] = fire_overlay_quads(1280.0, 720.0, 70f32.to_radians());
        let min_y = |quad: &[[f32; 2]; 4]| quad.iter().map(|c| c[1]).fold(f32::MAX, f32::min);
        let center_x = |quad: &[[f32; 2]; 4]| quad.iter().map(|c| c[0]).sum::<f32>() / 4.0;
        assert!(min_y(&right) > 0.0 && min_y(&left) > 0.0);
        assert!(center_x(&right) > 640.0 && center_x(&left) < 640.0);
        assert!(((center_x(&right) - 640.0) + (center_x(&left) - 640.0)).abs() < 1.0);
    }

    fn heart_sprites(hardcore: bool, health: f32, absorption_halves: i32) -> Vec<SpriteId> {
        let layout = heart_layout(20.0, health, absorption_halves);
        let mut elements = Vec::new();
        let mut rng = crate::util::JavaRandom::new(0);
        build_hearts(
            &mut elements,
            0.0,
            0.0,
            &layout,
            health,
            absorption_halves,
            hardcore,
            &mut rng,
            1.0,
        );
        elements
            .into_iter()
            .filter_map(|e| match e {
                MenuElement::Image { sprite, .. } => Some(sprite),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn hardcore_hearts_use_hardcore_sprites() {
        let sprites = heart_sprites(true, 19.0, 2);
        for expected in [
            SpriteId::HeartContainerHardcore,
            SpriteId::HeartHardcoreFull,
            SpriteId::HeartHardcoreHalf,
            SpriteId::HeartAbsorbingHardcoreFull,
        ] {
            assert!(sprites.contains(&expected), "{expected:?}");
        }
        assert!(!sprites.contains(&SpriteId::HeartContainer));
        assert!(!sprites.contains(&SpriteId::HeartFull));
        let normal = heart_sprites(false, 19.0, 2);
        assert!(normal.contains(&SpriteId::HeartContainer));
        assert!(!normal.contains(&SpriteId::HeartContainerHardcore));
    }

    #[test]
    fn facing_angles_wrap_like_vanilla() {
        assert_eq!(
            facing_line(400.0, 0.0),
            "Facing: south (Towards positive Z) (40.0 / 0.0)"
        );
        assert_eq!(
            facing_line(-190.0, 90.0),
            "Facing: north (Towards negative Z) (170.0 / 90.0)"
        );
        assert_eq!(facing(44.9).0, "south");
        assert_eq!(facing(45.0).0, "west");
    }

    #[test]
    fn offhand_slot_sits_on_the_offhand_arms_side() {
        let cx = 400.0;
        assert_eq!(
            offhand_slot(cx, 1.0, true),
            (SpriteId::HotbarOffhandLeft, 280.0, 283.0)
        );
        assert_eq!(
            offhand_slot(cx, 1.0, false),
            (SpriteId::HotbarOffhandRight, 491.0, 501.0)
        );
        assert_eq!(
            offhand_slot(cx, 2.0, true),
            (SpriteId::HotbarOffhandLeft, 160.0, 166.0)
        );
        assert_eq!(
            offhand_slot(cx, 2.0, false),
            (SpriteId::HotbarOffhandRight, 582.0, 602.0)
        );
    }

    #[test]
    fn gui_scale_matches_window_calculate_scale() {
        // 720p fits 3, 1080p fits 4.
        assert_eq!(gui_scale(1280.0, 720.0, 0, false), 3.0);
        assert_eq!(gui_scale(1920.0, 1080.0, 0, false), 4.0);
        assert_eq!(gui_scale(1280.0, 720.0, 2, false), 2.0);
        assert_eq!(gui_scale(1280.0, 720.0, 5, false), 3.0);
    }

    #[test]
    fn force_unicode_font_makes_the_gui_scale_even() {
        assert_eq!(gui_scale(1280.0, 720.0, 0, true), 4.0);
        assert_eq!(gui_scale(1280.0, 720.0, 3, true), 4.0);
        assert_eq!(gui_scale(1280.0, 720.0, 5, true), 4.0);
        assert_eq!(gui_scale(1920.0, 1080.0, 1, true), 2.0);
        assert_eq!(gui_scale(1920.0, 1080.0, 0, true), 4.0);
    }

    fn add_team(scoreboard: &mut Scoreboard, name: &str, rule: CollisionRule, members: &[&str]) {
        scoreboard.set_team(
            name.into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            None,
            rule,
            NameTagVisibility::Always,
            TeamOptions {
                see_friendly_invisibles: true,
                ..Default::default()
            },
            Some(members.iter().map(|m| (*m).into()).collect()),
        );
    }

    /// `Entity.doTeamsAllowDamage`: teammates are spared unless friendly
    /// fire is on; anyone else may be hurt.
    #[test]
    fn teammates_are_spared_without_friendly_fire() {
        let mut scoreboard = Scoreboard::default();
        add_team(&mut scoreboard, "red", CollisionRule::Always, &["a", "b"]);
        assert!(!scoreboard.teams_allow_damage("a", "b"));
        assert!(scoreboard.teams_allow_damage("a", "c"));
        assert!(scoreboard.teams_allow_damage("c", "a"));
        scoreboard.set_team(
            "red".into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            None,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions::unpack(1),
            None,
        );
        assert!(scoreboard.teams_allow_damage("a", "b"));
    }

    #[test]
    fn pushable_by_follows_team_collision_rules() {
        let pushable = |own: CollisionRule, their: CollisionRule, same_team: bool| {
            let mut scoreboard = Scoreboard::default();
            if same_team {
                add_team(&mut scoreboard, "a", own, &["pusher", "target"]);
            } else {
                add_team(&mut scoreboard, "a", own, &["pusher"]);
                add_team(&mut scoreboard, "b", their, &["target"]);
            }
            scoreboard.pushable_by("pusher", "target")
        };
        use CollisionRule::*;

        assert!(Scoreboard::default().pushable_by("pusher", "target"));
        assert!(pushable(Always, Always, false));
        assert!(!pushable(Never, Always, false));
        assert!(!pushable(Always, Never, false));
        assert!(!pushable(Never, Never, true));
        assert!(pushable(PushOwnTeam, Always, false));
        assert!(!pushable(PushOwnTeam, PushOwnTeam, true));
        assert!(!pushable(PushOtherTeams, Always, false));
        assert!(!pushable(Always, PushOtherTeams, false));
        assert!(pushable(PushOtherTeams, PushOtherTeams, true));

        // A teamless target is never an ally, so PUSH_OTHER_TEAMS still blocks.
        let mut scoreboard = Scoreboard::default();
        add_team(&mut scoreboard, "a", PushOtherTeams, &["pusher"]);
        assert!(!scoreboard.pushable_by("pusher", "target"));
    }

    #[test]
    fn teammates_see_friendly_invisibles_when_the_team_allows() {
        let mut scoreboard = Scoreboard::default();
        add_team(
            &mut scoreboard,
            "a",
            CollisionRule::Always,
            &["viewer", "mate"],
        );
        add_team(&mut scoreboard, "b", CollisionRule::Always, &["stranger"]);
        assert!(scoreboard.sees_friendly_invisible("viewer", "mate"));
        assert!(!scoreboard.sees_friendly_invisible("viewer", "stranger"));
        assert!(!scoreboard.sees_friendly_invisible("loner", "mate"));

        scoreboard.set_team(
            "a".into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            None,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions {
                see_friendly_invisibles: false,
                ..Default::default()
            },
            None,
        );
        assert!(!scoreboard.sees_friendly_invisible("viewer", "mate"));
    }

    #[test]
    fn a_teams_name_tag_visibility_decides_who_sees_its_names() {
        let shown = |visibility, viewer_team: Option<&str>, visible| {
            let mut scoreboard = Scoreboard::default();
            add_team(&mut scoreboard, "a", CollisionRule::Always, &["target"]);
            scoreboard.teams.get_mut("a").unwrap().name_tag_visibility = visibility;
            match viewer_team {
                Some("a") => scoreboard
                    .teams
                    .get_mut("a")
                    .unwrap()
                    .members
                    .insert("viewer".into()),
                Some(team) => {
                    add_team(&mut scoreboard, team, CollisionRule::Always, &["viewer"]);
                    true
                }
                None => true,
            };
            scoreboard.name_tag_shown("viewer", "target", visible)
        };
        use NameTagVisibility::*;

        assert_eq!(
            Scoreboard::default().name_tag_shown("viewer", "target", true),
            None
        );
        assert_eq!(shown(Always, Some("b"), true), Some(true));
        assert_eq!(shown(Always, None, false), Some(false));
        assert_eq!(shown(Never, Some("a"), true), Some(false));
        assert_eq!(shown(HideForOtherTeams, Some("b"), true), Some(false));
        assert_eq!(shown(HideForOtherTeams, None, true), Some(true));
        // The team sees its own invisible members' names.
        assert_eq!(shown(HideForOtherTeams, Some("a"), false), Some(true));
        assert_eq!(shown(HideForOwnTeam, Some("a"), true), Some(false));
        assert_eq!(shown(HideForOwnTeam, Some("b"), true), Some(true));
    }

    fn add_colored_team(scoreboard: &mut Scoreboard, name: &str, fill: Option<u32>) {
        scoreboard.set_team(
            name.into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            fill,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions {
                see_friendly_invisibles: true,
                ..Default::default()
            },
            Some(vec!["Player".into()]),
        );
    }

    #[test]
    fn member_team_color_matches_scoreboard_team_chat_color() {
        let mut scoreboard = Scoreboard::default();
        add_colored_team(&mut scoreboard, "red", Some(0xAA0000));
        assert_eq!(scoreboard.member_team_color("Player"), Some(0xAA0000));
        assert_eq!(scoreboard.member_team_color("Other"), None);
    }

    #[test]
    fn member_team_color_is_none_for_reset_or_non_color_formatting() {
        let mut scoreboard = Scoreboard::default();
        add_colored_team(&mut scoreboard, "reset", None);
        assert_eq!(scoreboard.member_team_color("Player"), None);
    }

    #[test]
    fn member_team_color_tracks_membership_and_team_lifecycle() {
        let mut scoreboard = Scoreboard::default();
        add_colored_team(&mut scoreboard, "red", Some(0xFF5555));
        assert_eq!(scoreboard.member_team_color("Player"), Some(0xFF5555));

        scoreboard.update_team_members("red", vec!["Player".into()], false);
        assert_eq!(scoreboard.member_team_color("Player"), None);

        scoreboard.update_team_members("red", vec!["Player".into()], true);
        assert_eq!(scoreboard.member_team_color("Player"), Some(0xFF5555));

        scoreboard.remove_team("red");
        assert_eq!(scoreboard.member_team_color("Player"), None);
    }
}
