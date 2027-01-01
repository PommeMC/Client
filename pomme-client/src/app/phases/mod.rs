use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::time::Instant;

use winit::window::Window;

use crate::app::core::AppCore;
use crate::app::phases::in_game::GameState;
use crate::app::state_slot::StateSlot;
use crate::net::connection::ConnectionHandle;
use crate::renderer::Renderer;
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::singleplayer::World;
use crate::ui::common;

pub mod beacon_beam;
pub mod connecting;
pub mod display;
pub mod end_crystal;
pub mod end_portal;
pub mod flame;
pub mod guardian_beam;
pub mod in_game;
pub mod in_menu;
pub mod leash;
pub mod lightning;
pub mod non_living;
pub mod saving;
pub mod spawner;
pub mod test_instance;

pub struct Gfx {
    // Renderer must be dropped before window, as it holds Vulkan resources that
    // require the window surface to still be alive during cleanup. We do that
    // manually in the `Drop` impl of this struct.
    pub renderer: ManuallyDrop<Renderer>,
    // Window does not require `ManuallyDrop` because it is dropped normally
    // after the renderer by the compiler.
    pub window: Arc<Window>,
    pub last_frame: Instant,
    pub fps_counter: FpsCounter,
}

impl Drop for Gfx {
    fn drop(&mut self) {
        // SAFETY: called inside `drop`, so no code can access `renderer` after
        // this.
        unsafe {
            ManuallyDrop::drop(&mut self.renderer);
        }
    }
}

pub struct Panorama {
    scroll: f32,
}

impl Panorama {
    pub const fn new() -> Self {
        Self { scroll: 0.0 }
    }

    #[inline]
    pub const fn update(&mut self, dt: f32) {
        self.scroll += dt * 0.00556;
        if self.scroll > 1.0 {
            self.scroll -= 1.0;
        }
    }

    #[inline]
    #[must_use]
    pub const fn scroll(&self) -> f32 {
        self.scroll
    }
}

/// How far back the lows look.
const LOWS_WINDOW_SECS: f32 = 2.0;

pub struct FpsCounter {
    frame_count: u32,
    elapsed: f32,
    display_fps: u32,
    window: VecDeque<f32>,
    window_time: f32,
    lows: (u32, u32),
}

impl FpsCounter {
    pub const fn new() -> Self {
        Self {
            frame_count: 0,
            elapsed: 0.0,
            display_fps: 0,
            window: VecDeque::new(),
            window_time: 0.0,
            lows: (0, 0),
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.frame_count += 1;
        self.elapsed += dt;
        self.window.push_back(dt);
        self.window_time += dt;
        while self.window_time > LOWS_WINDOW_SECS && self.window.len() > 1 {
            self.window_time -= self.window.pop_front().unwrap_or_default();
        }
        if self.elapsed >= 1.0 {
            self.display_fps = self.frame_count;
            self.frame_count = 0;
            self.elapsed -= 1.0;
            self.lows = self.compute_lows();
        }
    }

    fn compute_lows(&self) -> (u32, u32) {
        let mut sorted: Vec<f32> = self.window.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let fps = |per| {
            let secs = crate::util::slowest_mean(&sorted, per);
            if secs > 0.0 {
                (1.0 / secs).round() as u32
            } else {
                0
            }
        };
        (fps(100), fps(1000))
    }

    #[inline]
    #[must_use]
    pub const fn display_fps(&self) -> u32 {
        self.display_fps
    }

    /// The frame rate of the slowest 1% and 0.1% of the last two seconds'
    /// frames, updated with `display_fps`.
    #[inline]
    #[must_use]
    pub const fn lows(&self) -> (u32, u32) {
        self.lows
    }
}

#[derive(PartialEq)]
pub enum ConnectionPhase {
    /// Waiting on the integrated server. Singleplayer only.
    StartingWorld,
    Connecting,
    /// Logged in and not yet in play; `world` when it began as
    /// `StartingWorld`.
    Configuring {
        world: bool,
    },
    Loading,
}

impl ConnectionPhase {
    pub fn login_finished(&mut self) {
        match self {
            Self::StartingWorld => *self = Self::Configuring { world: true },
            Self::Connecting => *self = Self::Configuring { world: false },
            Self::Configuring { .. } | Self::Loading => {}
        }
    }

    /// Login is done: vanilla's login listener titles a disconnect
    /// `connect.failed`, its common listener `disconnect.lost`.
    pub fn logged_in(&self) -> bool {
        matches!(self, Self::Configuring { .. } | Self::Loading)
    }
}

pub enum AppPhase {
    Setup {
        quick_play: Option<crate::app::QuickPlay>,
        /// The window and its renderer, once `resumed` has started loading
        /// them.
        loading: Option<Box<Loading>>,
    },
    InMenu {
        gfx: Gfx,
        panorama: Panorama,
    },
    Connecting {
        gfx: Gfx,
        panorama: Panorama,
        connect_phase: ConnectionPhase,
        connection: ConnectionHandle,
        game: GameState,
        /// The integrated server, when this is a singleplayer session.
        world: Option<World>,
    },
    InGame {
        gfx: Gfx,
        connection: ConnectionHandle,
        game: GameState,
        world: Option<World>,
    },
    /// Waiting on the integrated server to finish saving. Singleplayer only.
    SavingWorld {
        gfx: Gfx,
        panorama: Panorama,
        world: World,
        then: AfterSaving,
    },
}

/// A window showing the splash while its renderer loads.
pub struct Loading {
    /// Declared before `window`, so its Vulkan resources go before the
    /// surface's window does.
    pub boot: crate::renderer::RendererBoot,
    pub window: Arc<Window>,
    pub next_frame: Instant,
}

/// Where a save leads, so closing the window can wait for it too.
#[derive(Clone, Copy, PartialEq)]
pub enum AfterSaving {
    Menu,
    Quit,
}

impl AppPhase {
    /// In a world with no screen, chat or pause menu over it.
    pub fn world_has_pointer(&self) -> bool {
        matches!(self, AppPhase::InGame { game, .. } if game.world_has_pointer())
    }

    pub fn gfx_mut(&mut self) -> Option<&mut Gfx> {
        match self {
            AppPhase::Setup { .. } => None,
            AppPhase::InMenu { gfx, .. } => Some(gfx),
            AppPhase::Connecting { gfx, .. } => Some(gfx),
            AppPhase::InGame { gfx, .. } => Some(gfx),
            AppPhase::SavingWorld { gfx, .. } => Some(gfx),
        }
    }
}

impl StateSlot<AppPhase> {
    pub fn gfx_mut(&mut self) -> Option<&mut Gfx> {
        self.get_mut().gfx_mut()
    }
}

/// Panorama, blur and one centred line. With a button this is vanilla's
/// `ConnectScreen` (status at `height / 2 - 50`, the button at
/// `height / 4 + 132`); without, `GenericMessageScreen` (the line at
/// `height / 2 - lineHeight / 2`). Returns whether the button was clicked.
pub fn draw_status(
    core: &mut AppCore,
    dt: f32,
    gfx: &mut Gfx,
    panorama: &mut Panorama,
    text: &str,
    button: Option<&str>,
) -> bool {
    panorama.update(dt);

    let sw = gfx.renderer.screen_width() as f32;
    let sh = gfx.renderer.screen_height() as f32;
    let gs = core.menu.gui_scale(sw, sh);
    let fs = common::FONT_SIZE * gs;
    let cx = sw / 2.0;
    let cy = sh / 2.0;

    let cursor = core.input.cursor_pos();
    let mut elements = vec![MenuElement::BlurBackground];

    elements.push(MenuElement::Text {
        x: cx,
        y: cy - if button.is_some() { 50.0 } else { 4.0 } * gs,
        text: text.into(),
        scale: fs,
        color: common::WHITE,
        centered: true,
    });

    let mut clicked = false;
    if let Some(label) = button {
        clicked = common::push_button(
            &mut elements,
            cursor,
            cx - 100.0 * gs,
            sh / 4.0 + 132.0 * gs,
            200.0 * gs,
            common::BTN_H * gs,
            gs,
            fs,
            label,
            true,
        ) && core.input.left_just_pressed();
    }

    core.input.clear_just_pressed_actions();

    if let Err(e) = gfx
        .renderer
        .render_menu(&gfx.window, panorama.scroll(), elements, cursor, None)
    {
        tracing::error!("Render error: {e}");
    }

    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_is_logged_in_from_configuration_on() {
        use ConnectionPhase::*;
        for (phase, logged_in) in [
            (StartingWorld, false),
            (Connecting, false),
            (Configuring { world: false }, true),
            (Configuring { world: true }, true),
            (Loading, true),
        ] {
            assert_eq!(phase.logged_in(), logged_in);
        }

        let after_login = |mut phase: ConnectionPhase| {
            phase.login_finished();
            phase
        };
        assert!(after_login(Connecting) == Configuring { world: false });
        assert!(after_login(StartingWorld) == Configuring { world: true });
    }

    #[test]
    fn one_slow_frame_sets_both_lows() {
        let mut counter = FpsCounter::new();
        for _ in 0..99 {
            counter.update(0.01);
        }
        counter.update(0.02);
        assert_eq!(counter.display_fps(), 100);
        assert_eq!(counter.lows(), (50, 50));
    }
}
