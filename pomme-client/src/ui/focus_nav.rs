//! Vanilla `ContainerEventHandler.handleArrowNavigation`: the widget an arrow
//! key moves the focus to, by where the widgets sit.

use winit::keyboard::KeyCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn of_key(key: KeyCode) -> Option<Self> {
        Some(match key {
            KeyCode::ArrowUp => Self::Up,
            KeyCode::ArrowDown => Self::Down,
            KeyCode::ArrowLeft => Self::Left,
            KeyCode::ArrowRight => Self::Right,
            _ => return None,
        })
    }

    fn vertical(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// A coordinate on this direction's axis, growing the way it points.
    fn along(self, coordinate: i32) -> i32 {
        match self {
            Self::Down | Self::Right => coordinate,
            Self::Up | Self::Left => -coordinate,
        }
    }
}

/// A `ScreenRectangle` seen from one direction: its first and last pixel
/// along it, the far one growing that way, and its span across it.
#[derive(Clone, Copy)]
struct Seen {
    near: i32,
    far: i32,
    across: [i32; 2],
}

impl Seen {
    fn new([x, y, w, h]: [i32; 4], direction: Direction) -> Self {
        let (start, length, side, breadth) = if direction.vertical() {
            (y, h, x, w)
        } else {
            (x, w, y, h)
        };
        let ends = [start, start + length - 1].map(|end| direction.along(end));
        Self {
            near: ends[0].min(ends[1]),
            far: ends[0].max(ends[1]),
            across: [side, side + breadth - 1],
        }
    }

    fn center(self) -> i32 {
        (self.across[0] + self.across[1]) / 2
    }
}

/// The index in `rects` (`[x, y, width, height]`, in the screen's child order)
/// of the widget `direction` leads to from `focused`, or from outside the
/// `screen` when nothing is. `accepts` is `AbstractWidget.isActive`.
pub fn arrow_target(
    rects: &[[i32; 4]],
    focused: Option<usize>,
    screen: [i32; 2],
    direction: Direction,
    accepts: impl Fn(usize) -> bool,
) -> Option<usize> {
    // `getBorderForArrowNavigation`: the one pixel strip past the focused
    // widget, or before the screen's first.
    let from = match focused {
        Some(index) => {
            let mut from = Seen::new(rects[index], direction);
            (from.near, from.far) = (from.far + 1, from.far + 1);
            from
        }
        None => {
            let mut from = Seen::new([0, 0, screen[0], screen[1]], direction);
            (from.near, from.far) = (from.near - 1, from.near - 1);
            from
        }
    };
    let others = || {
        rects
            .iter()
            .enumerate()
            .filter(|&(index, _)| Some(index) != focused)
            .map(|(index, &rect)| (index, Seen::new(rect, direction)))
    };

    let mut ahead: Vec<_> = others()
        .filter(|(_, child)| {
            child.across[0].max(from.across[0]) <= child.across[1].min(from.across[1])
                && (child.near > from.near || child.near == from.near && child.far > from.far)
        })
        .collect();
    ahead.sort_by_key(|(_, child)| (child.near, child.across[0]));
    if let Some(&(index, _)) = ahead.iter().find(|&&(index, _)| accepts(index)) {
        return Some(index);
    }

    // `nextFocusPathVaguelyInDirection`: the closest side facing this one.
    let mut vaguely: Vec<_> = others()
        .filter(|(_, child)| child.near > from.far)
        .collect();
    vaguely.sort_by_key(|(_, child)| {
        let along = i64::from(child.near - from.far);
        let across = i64::from(child.center() - from.center());
        along * along + across * across
    });
    vaguely
        .into_iter()
        .map(|(index, _)| index)
        .find(|&index| accepts(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wide widget over a row of two, and one far off to the side below.
    const RECTS: [[i32; 4]; 4] = [
        [10, 10, 100, 20],
        [10, 40, 45, 20],
        [65, 40, 45, 20],
        [200, 70, 20, 20],
    ];

    fn target(focused: Option<usize>, direction: Direction) -> Option<usize> {
        arrow_target(&RECTS, focused, [320, 240], direction, |_| true)
    }

    #[test]
    fn arrows_follow_the_layout() {
        assert_eq!(target(None, Direction::Down), Some(0));
        assert_eq!(target(Some(0), Direction::Down), Some(1));
        assert_eq!(target(Some(1), Direction::Right), Some(2));
        assert_eq!(target(Some(2), Direction::Up), Some(0));
        assert_eq!(target(Some(0), Direction::Up), None);
    }

    #[test]
    fn without_an_overlap_the_closest_side_wins() {
        assert_eq!(target(Some(2), Direction::Right), Some(3));
    }

    #[test]
    fn inactive_widgets_are_passed_over() {
        let next = arrow_target(&RECTS, Some(0), [320, 240], Direction::Down, |i| i != 1);
        assert_eq!(next, Some(2));
    }
}
