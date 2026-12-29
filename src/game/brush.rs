//! The paint brush: what is under the cursor, the preview, and the strokes themselves.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use super::ending::NewGame;
use super::overlay::{self, Inks, colour, outlined};
use super::{Me, Orders, Town};
use crate::sim::plan::{Cell, Tool, stamp, swath};
use crate::sim::world::{World, in_map};
use crate::sim::{Order, WIDEST};

/// Where the brush does nothing.
const REFUSED: Color = Color::srgb(0.05, 0.05, 0.07);
/// How often the tint catches up with what has been built.
const SECONDS_BETWEEN_LOOKS: f32 = 0.25;
/// The line around paint that waits to be built.
const OUTLINE: Color = Color::srgb(0.10, 0.09, 0.14);

/// A press that moves further than this many pixels before it is let go is a drag, not a click.
const DRAG: f32 = 10.0;

/// A path that is being laid in straight pieces, from one click to the next.
#[derive(Default)]
struct Line {
    /// Where the next piece starts.
    start: Option<IVec2>,
}

impl Line {
    /// A click sets the first point, or finishes a piece and starts the next one there. Clicking
    /// the last point again ends the path.
    fn press(&mut self, at: IVec2, size: i32) -> Option<(IVec2, IVec2)> {
        let from = self.start.replace(at)?;
        let d = (at - from).abs();
        if d.x.max(d.y) <= size / 2 {
            self.start = None;
        }
        Some((from, at))
    }

    /// Letting go after a drag lays a single piece and ends the path.
    fn drop_at(&mut self, at: IVec2) -> Option<(IVec2, IVec2)> {
        Some((self.start.take()?, at))
    }
}

#[derive(Resource)]
pub struct Brush {
    pub tool: Tool,
    sizes: [i32; 8],
    /// Cell under the cursor, if it is over the ground.
    at: Option<IVec2>,
    last: Option<IVec2>,
    line: Line,
    /// Whether this stroke began by erasing red paint, and so leaves buildings alone.
    only_rally: bool,
}

impl Brush {
    pub fn size(&self) -> i32 {
        self.sizes[self.tool as usize]
    }

    pub fn resize(&mut self, by: i32) {
        let least = match self.tool {
            Tool::Home | Tool::Yard => 5,
            _ => 1,
        };
        let size = &mut self.sizes[self.tool as usize];
        *size = (*size + by).clamp(least, WIDEST);
    }
}

#[derive(Component)]
struct Preview;

#[derive(Component)]
struct Ghost;

pub fn plugin(app: &mut App) {
    app.insert_resource(Brush {
        tool: Tool::Home,
        sizes: [3, 9, 11, 13, 3, 3, 5, 1],
        at: None,
        last: None,
        line: Line::default(),
        only_rally: false,
    })
    .add_observer(|_: On<NewGame>, mut brush: ResMut<Brush>| brush.line = Line::default())
    .add_systems(Startup, setup)
    .add_systems(
        Update,
        (aim, lay_path, paint, show_preview, show_unfinished).chain(),
    );
}

fn setup(mut commands: Commands, mut inks: Inks) {
    overlay::spawn(&mut commands, &mut inks, Ghost, 10.0);
    overlay::spawn(&mut commands, &mut inks, Preview, 50.0);
}

/// Steps along a ray until it dips under the natural ground. Trees and roofs are ignored, so a
/// stroke does not jump around as it passes behind them.
fn pick(world: &World, ray: Ray3d) -> Option<IVec2> {
    let mut previous = 0.0;
    let under = |t: f32| {
        let p = ray.get_point(t);
        let c = ivec2(p.x.floor() as i32, p.z.floor() as i32);
        (in_map(c) && p.y <= world.surface(c) as f32 + 1.0).then_some(c)
    };
    for i in 1..2400 {
        let t = i as f32 * 0.5;
        if under(t).is_some() {
            let (mut lo, mut hi) = (previous, t);
            for _ in 0..6 {
                let mid = (lo + hi) * 0.5;
                if under(mid).is_some() {
                    hi = mid
                } else {
                    lo = mid
                }
            }
            return under(hi);
        }
        previous = t;
    }
    None
}

fn aim(
    window: Single<&Window>,
    camera: Single<(&Camera, &GlobalTransform)>,
    hovered: Query<&Hovered>,
    town: Res<Town>,
    mut brush: ResMut<Brush>,
) {
    let (camera, transform) = *camera;
    let over_ui = hovered.iter().any(|h| h.get());
    brush.at = window
        .cursor_position()
        .filter(|_| !over_ui)
        .and_then(|p| camera.viewport_to_world(transform, p).ok())
        .and_then(|ray| pick(&town.0.world, ray))
        .map(|c| match brush.tool {
            // Buildings settle on every other voxel, which keeps their walls straighter.
            Tool::Home | Tool::Yard => c / 2 * 2,
            _ => c,
        });
}

/// Paths go in straight lines from click to click. Escape, a right click or another tool ends one.
fn lay_path(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window>,
    mut brush: ResMut<Brush>,
    mut orders: ResMut<Orders>,
    mut left_from: Local<Option<Vec2>>,
    mut right_from: Local<Option<Vec2>>,
) {
    let cursor = window.cursor_position();
    let dragged = |from: Option<Vec2>| {
        from.zip(cursor)
            .is_some_and(|(from, to)| from.distance(to) > DRAG)
    };
    if mouse.just_pressed(MouseButton::Right) {
        *right_from = cursor;
    }
    // Dragging with the right button turns the camera, which leaves the path alone.
    let right_click = mouse.just_released(MouseButton::Right) && !dragged(*right_from);
    if brush.tool != Tool::Path || keys.just_pressed(KeyCode::Escape) || right_click {
        brush.line = Line::default();
        *left_from = None;
        return;
    }
    let size = brush.size();
    let mut pieces = Vec::new();
    if mouse.just_pressed(MouseButton::Left) {
        // A press on a button or panel is not a point.
        *left_from = cursor.filter(|_| brush.at.is_some());
        if let Some(at) = brush.at {
            pieces.extend(brush.line.press(at, size));
        }
    }
    if mouse.just_released(MouseButton::Left)
        && dragged(left_from.take())
        && let Some(at) = brush.at
    {
        pieces.extend(brush.line.drop_at(at));
    }
    for (from, to) in pieces {
        let tool = Tool::Path;
        orders.0.push(Order::Paint {
            tool,
            from,
            to,
            size,
        });
    }
}

fn paint(
    mouse: Res<ButtonInput<MouseButton>>,
    town: Res<Town>,
    me: Res<Me>,
    mut brush: ResMut<Brush>,
    mut orders: ResMut<Orders>,
) {
    if brush.tool == Tool::Path {
        brush.last = None;
        return;
    }
    if mouse.just_pressed(MouseButton::Left) {
        brush.last = brush.at;
        brush.only_rally = brush.tool == Tool::Erase
            && brush.at.is_some_and(|c| {
                let mut under = stamp(c, brush.size()).into_iter();
                under.any(|q| town.0.is_rally(me.0, q))
            });
    } else if !mouse.pressed(MouseButton::Left) {
        brush.last = None;
    }
    // A press that began on a button never turns into a stroke.
    let (Some(from), Some(to)) = (brush.last, brush.at) else {
        return;
    };
    if from == to && !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let (tool, size) = (brush.tool, brush.size());
    orders.0.push(if brush.only_rally {
        Order::EraseRally { from, to, size }
    } else {
        Order::Paint {
            tool,
            from,
            to,
            size,
        }
    });
    brush.last = Some(to);
}

fn show_preview(
    mut commands: Commands,
    brush: Res<Brush>,
    town: Res<Town>,
    me: Res<Me>,
    mut meshes: ResMut<Assets<Mesh>>,
    preview: Single<Entity, With<Preview>>,
    mut shown: Local<Option<(IVec2, IVec2, Tool, i32, usize, u64)>>,
) {
    // The rally brush runs dry once there is a cell for every soldier.
    let room = match brush.tool {
        Tool::Rally => town.0.rally_room(me.0),
        _ => 0,
    };
    let wanted = brush.at.map(|c| {
        let from = brush.line.start.unwrap_or(c);
        (from, c, brush.tool, brush.size(), room, town.0.revision)
    });
    if *shown == wanted {
        return;
    }
    *shown = wanted;
    let mesh = wanted.and_then(|(from, c, tool, size, ..)| {
        let under = swath(from, c, size);
        let takes = if tool == Tool::Path {
            let t = &town.0;
            let open = under.iter().copied();
            open.filter(|q| t.plan.can_paint(&t.world, me.0, tool, *q))
                .collect()
        } else {
            town.0.brush_reach(me.0, tool, c, size)
        };
        let cells: Vec<(IVec2, Color, f32)> = under
            .into_iter()
            .map(|q| {
                if takes.contains(&q) {
                    (q, colour(tool), 0.6)
                } else {
                    (q, REFUSED, 0.75)
                }
            })
            .collect();
        outlined(&town.0.world, &cells, Color::WHITE)
    });
    overlay::show(&mut commands, &mut meshes, *preview, mesh);
}

/// Tints ground the player painted that villagers have not finished yet.
fn show_unfinished(
    mut commands: Commands,
    town: Res<Town>,
    me: Res<Me>,
    time: Res<Time<Real>>,
    mut meshes: ResMut<Assets<Mesh>>,
    ghost: Single<Entity, With<Ghost>>,
    mut seen: Local<(u64, f32)>,
    mut shown: Local<Vec<(IVec2, i32, Tool)>>,
) {
    // New paint shows at once. The rest follows the builders, who put down voxels all the time.
    let (revision, since) = &mut *seen;
    *since += time.delta_secs();
    if *revision == town.0.revision && *since < SECONDS_BETWEEN_LOOKS {
        return;
    }
    (*revision, *since) = (town.0.revision, 0.0);
    let cells = town.0.unfinished_cells(me.0).into_iter();
    let cells = cells.filter_map(|c| {
        let tool = match town.0.plan.get(c) {
            Cell::Path => Tool::Path,
            Cell::Home => Tool::Home,
            Cell::Yard => Tool::Yard,
            Cell::Farm => Tool::Farm,
            Cell::Wall | Cell::Gate => Tool::Wall,
            Cell::Empty => return None,
        };
        Some((c, town.0.world.top(c), tool))
    });
    let mut cells: Vec<(IVec2, i32, Tool)> = cells.collect();
    cells.sort_unstable_by_key(|(c, ..)| (c.y, c.x));
    if *shown == cells {
        return;
    }
    let tinted: Vec<(IVec2, Color, f32)> = cells
        .iter()
        .map(|(c, _, tool)| (*c, colour(*tool), 0.7))
        .collect();
    let mesh = outlined(&town.0.world, &tinted, OUTLINE);
    overlay::show(&mut commands, &mut meshes, *ghost, mesh);
    *shown = cells;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_goes_from_click_to_click_until_its_end_is_clicked_again() {
        let (a, b, c) = (ivec2(0, 0), ivec2(20, 0), ivec2(20, 15));
        let mut line = Line::default();
        assert_eq!(line.press(a, 3), None);
        assert_eq!(line.press(b, 3), Some((a, b)));
        assert_eq!(line.press(c, 3), Some((b, c)));
        assert_eq!(line.press(c, 3), Some((c, c)));
        assert_eq!(line.start, None);
    }

    #[test]
    fn a_drag_lays_one_piece() {
        let (a, b) = (ivec2(0, 0), ivec2(20, 7));
        let mut line = Line::default();
        line.press(a, 3);
        assert_eq!(line.drop_at(b), Some((a, b)));
        assert_eq!(line.start, None);
    }
}
