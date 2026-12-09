//! Outlines for shapes beyond plain boxes and diamonds: ellipses, triangles, trapezoids,
//! parallelograms, tags (step and off-page connector), processes, cylinders and partial
//! rectangles. Slanted shapes are built in one canonical orientation and then turned, so one
//! generator covers all four directions.

use super::{Dir, Rect, glyph, line, quarter_turn, rect_lines};
use crate::parse::Style;
use crate::render::{E, LineStyle, Mark, N, S, W};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Outline {
    Ellipse,
    /// A triangle pointing this way.
    Triangle(Dir),
    /// A trapezoid whose narrow side faces this way.
    Trapezoid(Dir),
    /// Slanted sides on the left and right, or on the top and bottom when `turned`.
    Parallelogram {
        turned: bool,
    },
    /// A box with a point on its `tip` side, and a matching notch opposite when `notch`.
    Tag {
        tip: Dir,
        notch: bool,
    },
    /// A box with a second line inside each side.
    Process,
    /// A box with a lid.
    Cylinder,
    /// A rectangle drawing only these sides (`N | E | S | W`).
    Partial(u8),
}

/// The outline a style asks for, if it isn't a plain box.
pub(super) fn outline_of(style: &Style) -> Option<Outline> {
    let turns = direction_turns(style) + quarter_turn(style);
    let turn = |dir: Dir| (0..turns.rem_euclid(4)).fold(dir, |d, _| d.clockwise());
    let side = |key: &str, bit: u8| if style.get(key) == Some("0") { 0 } else { bit };
    Some(
        if style.is_shape("ellipse") || style.is_shape("doubleEllipse") {
            Outline::Ellipse
        } else if style.is_shape("triangle") {
            Outline::Triangle(turn(Dir::East))
        } else if style.is_shape("trapezoid") {
            Outline::Trapezoid(turn(Dir::North))
        } else if style.is_shape("parallelogram") {
            Outline::Parallelogram {
                turned: turns.rem_euclid(2) == 1,
            }
        } else if style.is_shape("step") {
            Outline::Tag {
                tip: turn(Dir::East),
                notch: true,
            }
        } else if style.is_shape("offPageConnector") {
            Outline::Tag {
                tip: turn(Dir::South),
                notch: false,
            }
        } else if style.is_shape("process") {
            Outline::Process
        } else if style.is_shape("cylinder") || style.is_shape("cylinder3") {
            Outline::Cylinder
        } else if style.is_shape("partialRectangle") || style.is_shape("tableRow") {
            Outline::Partial(
                side("top", N) | side("right", E) | side("bottom", S) | side("left", W),
            )
        } else {
            return None;
        },
    )
}

/// Quarter turns clockwise that draw.io's `direction` applies (`east` is unturned).
fn direction_turns(style: &Style) -> i32 {
    match style.get("direction") {
        Some("south") => 1,
        Some("west") => 2,
        Some("north") => 3,
        _ => 0,
    }
}

impl Outline {
    /// Shapes whose sides are straight box lines all round, which edges route around.
    pub(super) fn rectangular(self) -> bool {
        matches!(self, Outline::Process | Outline::Cylinder)
    }

    /// Extra columns and rows a shape needs around its label, beyond a plain box's.
    pub(super) fn extra_room(self) -> (i32, i32) {
        match self {
            Outline::Process | Outline::Triangle(_) | Outline::Trapezoid(_) => (2, 0),
            Outline::Parallelogram { .. } => (2, 0),
            Outline::Tag { notch, .. } => (2 + i32::from(notch), 0),
            Outline::Cylinder => (0, 1),
            Outline::Ellipse | Outline::Partial(_) => (0, 0),
        }
    }

    /// The outline's marks; shapes too small for their outline fall back to a box.
    pub(super) fn marks(self, rect: Rect, style: LineStyle) -> Vec<Mark> {
        let drawn = match self {
            Outline::Ellipse => ellipse(rect, style),
            Outline::Triangle(tip) => {
                turned(rect, Turn::pointing(tip), triangle, TRIANGLE_TIPS, style)
            }
            Outline::Trapezoid(narrow) => {
                turned(rect, Turn::narrowing(narrow), trapezoid, TAG_TIPS, style)
            }
            // A turned parallelogram's slants span its whole width, which one-column-per-row
            // slants can't draw; it stays a box.
            Outline::Parallelogram { turned: true } => None,
            Outline::Parallelogram { turned: false } => {
                turned(rect, Turn::NONE, parallelogram, TAG_TIPS, style)
            }
            Outline::Tag { tip, notch } => {
                let shape = |w: i32, h: i32| tag(w, h, notch);
                turned(rect, Turn::pointing(tip), shape, TAG_TIPS, style)
            }
            Outline::Process => process(rect, style),
            Outline::Cylinder => cylinder(rect, style),
            Outline::Partial(sides) => Some(partial(rect, sides, style)),
        };
        drawn.unwrap_or_else(|| rect_lines(rect, style))
    }

    /// Where the label goes inside the shape.
    pub(super) fn label_area(self, rect: Rect) -> Rect {
        let inner = Rect {
            c0: rect.c0 + 1,
            r0: rect.r0 + 1,
            c1: rect.c1 - 1,
            r1: rect.r1 - 1,
        };
        let point = (rect.r1 - rect.r0) / 2;
        match self {
            Outline::Process => Rect {
                c0: rect.c0 + 2,
                c1: rect.c1 - 2,
                ..inner
            },
            Outline::Cylinder => Rect {
                r0: rect.r0 + 2,
                ..inner
            },
            Outline::Triangle(Dir::East) => Rect {
                c1: (rect.c0 + point).min(inner.c1),
                ..inner
            },
            Outline::Triangle(Dir::West) => Rect {
                c0: (rect.c1 - point).max(inner.c0),
                ..inner
            },
            Outline::Tag { tip, notch } if tip.horizontal() => {
                let point = point.min((rect.c1 - rect.c0 - 2) / (1 + i32::from(notch)));
                let notch_room = if notch { point } else { 0 };
                match tip {
                    Dir::East => Rect {
                        c0: inner.c0 + notch_room,
                        c1: rect.c1 - point - 1,
                        ..inner
                    },
                    _ => Rect {
                        c0: rect.c0 + point + 1,
                        c1: inner.c1 - notch_room,
                        ..inner
                    },
                }
            }
            _ => inner,
        }
    }
}

/// A piece of a canonical outline.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece {
    /// Box-drawing arms, merged with whatever else is drawn there.
    Line(u8),
    /// A slant falling to the right, `╲`.
    Fall,
    /// A slant rising to the right, `╱`.
    Rise,
    /// The point of a triangle or tag.
    Tip,
}

type Pieces = Vec<(i32, i32, Piece)>;

/// How a canonical outline lands on the real rectangle: transposed, then mirrored.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Turn {
    transpose: bool,
    flip_x: bool,
    flip_y: bool,
}

impl Turn {
    const NONE: Turn = Turn {
        transpose: false,
        flip_x: false,
        flip_y: false,
    };

    /// For outlines drawn pointing east.
    fn pointing(dir: Dir) -> Turn {
        match dir {
            Dir::East => Turn::NONE,
            Dir::West => Turn {
                flip_x: true,
                ..Turn::NONE
            },
            Dir::South => Turn {
                transpose: true,
                ..Turn::NONE
            },
            Dir::North => Turn {
                transpose: true,
                flip_y: true,
                ..Turn::NONE
            },
        }
    }

    /// For outlines drawn narrow at the top.
    fn narrowing(dir: Dir) -> Turn {
        match dir {
            Dir::North => Turn::NONE,
            Dir::South => Turn {
                flip_y: true,
                ..Turn::NONE
            },
            Dir::West => Turn {
                transpose: true,
                ..Turn::NONE
            },
            Dir::East => Turn {
                transpose: true,
                flip_x: true,
                ..Turn::NONE
            },
        }
    }

    /// The canonical (width, height) to draw for a real rectangle.
    fn canonical(self, rect: Rect) -> (i32, i32) {
        let (w, h) = (rect.c1 - rect.c0, rect.r1 - rect.r0);
        if self.transpose { (h, w) } else { (w, h) }
    }

    fn place(self, rect: Rect, (x, y): (i32, i32)) -> (i32, i32) {
        let (w, h) = (rect.c1 - rect.c0, rect.r1 - rect.r0);
        let (ax, ay) = if self.transpose { (y, x) } else { (x, y) };
        let ax = if self.flip_x { w - ax } else { ax };
        let ay = if self.flip_y { h - ay } else { ay };
        (rect.c0 + ax, rect.r0 + ay)
    }

    fn arms(self, arms: u8) -> u8 {
        let has = |bit: u8| arms & bit != 0;
        let (n, e, s, w) = (has(N), has(E), has(S), has(W));
        // Transposing swaps the axes: east becomes south and north becomes west.
        let (n, e, s, w) = if self.transpose {
            (w, s, e, n)
        } else {
            (n, e, s, w)
        };
        let (e, w) = if self.flip_x { (w, e) } else { (e, w) };
        let (n, s) = if self.flip_y { (s, n) } else { (n, s) };
        [(n, N), (e, E), (s, S), (w, W)]
            .iter()
            .filter(|(set, _)| *set)
            .fold(0, |bits, (_, bit)| bits | bit)
    }

    /// Transposing keeps a slant's direction; each mirror flips it.
    fn slant(self, falling: bool) -> char {
        match falling == (self.flip_x == self.flip_y) {
            true => '╲',
            false => '╱',
        }
    }

    /// Where a canonical east-facing point ends up facing.
    fn tip(self) -> Dir {
        match (self.transpose, self.flip_x, self.flip_y) {
            (false, false, _) => Dir::East,
            (false, true, _) => Dir::West,
            (true, _, false) => Dir::South,
            (true, _, true) => Dir::North,
        }
    }
}

/// Point characters facing east, west, south and north.
const TRIANGLE_TIPS: [char; 4] = ['▷', '◁', '▽', '△'];
const TAG_TIPS: [char; 4] = ['>', '<', 'v', '^'];

/// Draw a canonical outline turned onto `rect`, if it fits.
fn turned(
    rect: Rect,
    turn: Turn,
    shape: impl Fn(i32, i32) -> Option<Pieces>,
    tips: [char; 4],
    style: LineStyle,
) -> Option<Vec<Mark>> {
    let (w, h) = turn.canonical(rect);
    let pieces = shape(w, h)?;
    let tip = match turn.tip() {
        Dir::East => tips[0],
        Dir::West => tips[1],
        Dir::South => tips[2],
        Dir::North => tips[3],
    };
    Some(
        pieces
            .into_iter()
            .map(|(x, y, piece)| {
                let at = turn.place(rect, (x, y));
                match piece {
                    Piece::Line(arms) => line(at, turn.arms(arms), style),
                    Piece::Fall => glyph(at, turn.slant(true)),
                    Piece::Rise => glyph(at, turn.slant(false)),
                    Piece::Tip => glyph(at, tip),
                }
            })
            .collect(),
    )
}

/// A straight run of box line from `from` to `to` along row `y`.
fn run(from: i32, to: i32, y: i32) -> impl Iterator<Item = (i32, i32, Piece)> {
    (from..=to).map(move |x| (x, y, Piece::Line(E | W)))
}

/// Pointing east: a flat back, slants falling and rising one column per row to the point,
/// and a stub out to the right-hand edge when the shape is wider than its slants.
fn triangle(w: i32, h: i32) -> Option<Pieces> {
    if w < 2 || h < 2 {
        return None;
    }
    let mid = h / 2;
    let x = |k: i32| (1 + k).min(w);
    // Where the slant can't move further right it continues straight down.
    let slope = |k: i32, piece: Piece| match k > 0 && x(k) == x(k - 1) {
        true => Piece::Line(N | S),
        false => piece,
    };
    let tip = x(mid);
    let back = (0..=h).map(|y| {
        let arms = (if y > 0 { N } else { 0 }) | (if y < h { S } else { 0 });
        (0, y, Piece::Line(arms))
    });
    let upper = (0..mid).map(|k| (x(k), k, slope(k, Piece::Fall)));
    let lower = (0..h - mid).map(|k| (x(k), h - k, slope(k, Piece::Rise)));
    let stub = (tip + 1..=w).map(|c| (c, mid, Piece::Line(W | if c < w { E } else { 0 })));
    Some(
        back.chain(upper)
            .chain(lower)
            .chain([(tip, mid, Piece::Tip)])
            .chain(stub)
            .collect(),
    )
}

/// Narrow at the top: slanted shoulders one column per row, then straight sides.
fn trapezoid(w: i32, h: i32) -> Option<Pieces> {
    let inset = h.min((w - 2) / 2);
    if inset < 1 || h < 2 {
        return None;
    }
    let left = |y: i32| (inset - y).max(0);
    let sides = (0..=h).flat_map(|y| {
        let end = if y < h { S } else { 0 };
        match y <= inset {
            true => [(left(y), y, Piece::Rise), (w - left(y), y, Piece::Fall)],
            false => [
                (0, y, Piece::Line(N | end | if y == h { E } else { 0 })),
                (w, y, Piece::Line(N | end | if y == h { W } else { 0 })),
            ],
        }
    });
    Some(
        sides
            .chain(run(left(0) + 1, w - left(0) - 1, 0))
            .chain(run(left(h) + 1, w - left(h) - 1, h))
            .collect(),
    )
}

/// Leaning right: the top shifted right by the slant, sides rising one column per row.
fn parallelogram(w: i32, h: i32) -> Option<Pieces> {
    let slant = h.min((w - 2) / 2);
    if slant < 1 || h < 2 {
        return None;
    }
    let left = |y: i32| (slant - y).max(0);
    let right = |y: i32| w - y.min(slant);
    let sides = (0..=h).flat_map(|y| {
        let end = if y < h { S } else { 0 };
        match y <= slant {
            true => [(left(y), y, Piece::Rise), (right(y), y, Piece::Rise)],
            false => [
                (0, y, Piece::Line(N | end | if y == h { E } else { 0 })),
                (
                    w - slant,
                    y,
                    Piece::Line(N | end | if y == h { W } else { 0 }),
                ),
            ],
        }
    });
    Some(
        sides
            .chain(run(left(0) + 1, right(0) - 1, 0))
            .chain(run(left(h) + 1, right(h) - 1, h))
            .collect(),
    )
}

/// Pointing east: a box whose right side comes to a point at the middle row (flattened into
/// a short straight side when the box is too narrow for full slants), with a matching notch
/// in the left side when `notch`.
fn tag(w: i32, h: i32, notch: bool) -> Option<Pieces> {
    let mid = h / 2;
    let point = mid.min((w - 2) / (1 + i32::from(notch)));
    if h < 2 || point < 1 {
        return None;
    }
    let body = w - point;
    let left = |y: i32| match notch {
        true => y.min(h - y).min(point),
        false => 0,
    };
    let left_side = (0..=h).map(|y| match notch {
        true if y == mid => (point, y, Piece::Tip),
        true if y < point => (y, y, Piece::Fall),
        true if y > h - point => (h - y, y, Piece::Rise),
        true => (point, y, Piece::Line(N | S)),
        false => {
            let arms = (if y > 0 { N } else { 0 })
                | (if y < h { S } else { 0 })
                | (if y == 0 || y == h { E } else { 0 });
            (0, y, Piece::Line(arms))
        }
    });
    let right_side = (0..=h).map(|y| match y {
        _ if y == mid => (w, y, Piece::Tip),
        _ if y < point => (body + y, y, Piece::Fall),
        _ if y > h - point => (body + (h - y), y, Piece::Rise),
        _ => (w, y, Piece::Line(N | S)),
    });
    Some(
        left_side
            .chain(right_side)
            .chain(run(left(0) + 1, body - 1, 0))
            .chain(run(left(h) + 1, body - 1, h))
            .collect(),
    )
}

/// Rounded ends: `( )` sides on a three-row ellipse, `╱ ╲` shoulders on taller ones.
fn ellipse(rect: Rect, style: LineStyle) -> Option<Vec<Mark>> {
    let (w, h) = (rect.c1 - rect.c0, rect.r1 - rect.r0);
    let rounded = LineStyle {
        rounded: true,
        ..style
    };
    if w < 4 || h < 2 {
        return Some(rect_lines(rect, rounded));
    }
    let (c0, r0, c1, r1) = (rect.c0, rect.r0, rect.c1, rect.r1);
    let arcs = [
        line((c0 + 1, r0), E | S, rounded),
        line((c1 - 1, r0), W | S, rounded),
        line((c0 + 1, r1), N | E, rounded),
        line((c1 - 1, r1), N | W, rounded),
    ];
    let runs =
        (c0 + 2..=c1 - 2).flat_map(|c| [line((c, r0), E | W, style), line((c, r1), E | W, style)]);
    let sides: Vec<Mark> = match h {
        2 => vec![glyph((c0, r0 + 1), '('), glyph((c1, r0 + 1), ')')],
        _ => [
            glyph((c0, r0 + 1), '╱'),
            glyph((c1, r0 + 1), '╲'),
            glyph((c0, r1 - 1), '╲'),
            glyph((c1, r1 - 1), '╱'),
        ]
        .into_iter()
        .chain(
            (r0 + 2..=r1 - 2)
                .flat_map(|r| [line((c0, r), N | S, style), line((c1, r), N | S, style)]),
        )
        .collect(),
    };
    Some(arcs.into_iter().chain(runs).chain(sides).collect())
}

/// A box with a second line just inside each side.
fn process(rect: Rect, style: LineStyle) -> Option<Vec<Mark>> {
    if rect.c1 - rect.c0 < 4 {
        return None;
    }
    let inner = [rect.c0 + 1, rect.c1 - 1].into_iter().flat_map(|c| {
        (rect.r0..=rect.r1).map(move |r| {
            let arms = (if r > rect.r0 { N } else { 0 }) | (if r < rect.r1 { S } else { 0 });
            line((c, r), arms, style)
        })
    });
    Some(rect_lines(rect, style).into_iter().chain(inner).collect())
}

/// A rounded box with a lid: a line across just below the top.
fn cylinder(rect: Rect, style: LineStyle) -> Option<Vec<Mark>> {
    if rect.r1 - rect.r0 < 3 {
        return None;
    }
    let rounded = LineStyle {
        rounded: true,
        ..style
    };
    let lid = (rect.c0..=rect.c1).map(|c| {
        let arms = (if c > rect.c0 { W } else { 0 }) | (if c < rect.c1 { E } else { 0 });
        line((c, rect.r0 + 1), arms, style)
    });
    Some(rect_lines(rect, rounded).into_iter().chain(lid).collect())
}

/// Only the enabled sides of a rectangle; corners join where two meet.
fn partial(rect: Rect, sides: u8, style: LineStyle) -> Vec<Mark> {
    let across = |r: i32| {
        (rect.c0..=rect.c1).map(move |c| {
            let arms = (if c > rect.c0 { W } else { 0 }) | (if c < rect.c1 { E } else { 0 });
            line((c, r), arms, style)
        })
    };
    let down = |c: i32| {
        (rect.r0..=rect.r1).map(move |r| {
            let arms = (if r > rect.r0 { N } else { 0 }) | (if r < rect.r1 { S } else { 0 });
            line((c, r), arms, style)
        })
    };
    let mut marks = Vec::new();
    if sides & N != 0 {
        marks.extend(across(rect.r0));
    }
    if sides & S != 0 {
        marks.extend(across(rect.r1));
    }
    if sides & W != 0 {
        marks.extend(down(rect.c0));
    }
    if sides & E != 0 {
        marks.extend(down(rect.c1));
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render;

    fn rect(c0: i32, r0: i32, c1: i32, r1: i32) -> Rect {
        Rect { c0, r0, c1, r1 }
    }

    fn draw(outline: Outline, r: Rect) -> String {
        render(&outline.marks(r, LineStyle::default()))
    }

    #[test]
    fn styles_choose_outlines() {
        let of = |style: &str| outline_of(&Style::parse(style));
        assert_eq!(of("ellipse;"), Some(Outline::Ellipse));
        assert_eq!(of("triangle;"), Some(Outline::Triangle(Dir::East)));
        assert_eq!(
            of("triangle;direction=south;"),
            Some(Outline::Triangle(Dir::South))
        );
        assert_eq!(
            of("triangle;direction=north;rotation=90;"),
            Some(Outline::Triangle(Dir::East))
        );
        assert_eq!(of("shape=trapezoid;"), Some(Outline::Trapezoid(Dir::North)));
        assert_eq!(
            of("shape=trapezoid;direction=south;"),
            Some(Outline::Trapezoid(Dir::East))
        );
        assert_eq!(
            of("shape=parallelogram;direction=west;"),
            Some(Outline::Parallelogram { turned: false })
        );
        assert_eq!(
            of("shape=parallelogram;direction=north;"),
            Some(Outline::Parallelogram { turned: true })
        );
        assert_eq!(
            of("shape=offPageConnector;"),
            Some(Outline::Tag {
                tip: Dir::South,
                notch: false
            })
        );
        assert_eq!(
            of("shape=step;"),
            Some(Outline::Tag {
                tip: Dir::East,
                notch: true
            })
        );
        assert_eq!(of("shape=process;"), Some(Outline::Process));
        assert_eq!(of("shape=cylinder3;"), Some(Outline::Cylinder));
        assert_eq!(
            of("shape=partialRectangle;top=0;left=0;"),
            Some(Outline::Partial(E | S))
        );
        assert_eq!(
            of("shape=tableRow;top=0;left=0;bottom=0;right=0;"),
            Some(Outline::Partial(0))
        );
        assert_eq!(of("rounded=1;"), None);
    }

    #[test]
    fn turns_map_points_arms_and_slants() {
        let r = rect(10, 20, 14, 22);
        let south = Turn::pointing(Dir::South);
        assert_eq!(south.canonical(r), (2, 4));
        assert_eq!(south.place(r, (1, 3)), (13, 21));
        assert_eq!(south.arms(E | N), S | W);
        assert_eq!((south.slant(true), south.tip()), ('╲', Dir::South));
        let west = Turn::pointing(Dir::West);
        assert_eq!(west.place(r, (0, 1)), (14, 21));
        assert_eq!(west.arms(E), W);
        assert_eq!((west.slant(true), west.tip()), ('╱', Dir::West));
        let north = Turn::pointing(Dir::North);
        assert_eq!(north.tip(), Dir::North);
        assert_eq!(north.place(r, (0, 0)), (10, 22));
        assert_eq!(Turn::narrowing(Dir::East).place(r, (0, 0)), (14, 20));
    }

    #[test]
    fn outlines() {
        assert_eq!(
            draw(Outline::Triangle(Dir::East), rect(0, 0, 5, 4)),
            "│╲\n│ ╲\n│  ▷──\n│ ╱\n│╱\n"
        );
        assert_eq!(
            draw(Outline::Trapezoid(Dir::North), rect(0, 0, 6, 2)),
            "  ╱─╲\n ╱   ╲\n╱─────╲\n"
        );
        assert_eq!(
            draw(Outline::Parallelogram { turned: false }, rect(0, 0, 7, 2)),
            "  ╱────╱\n ╱    ╱\n╱────╱\n"
        );
        assert_eq!(
            draw(
                Outline::Tag {
                    tip: Dir::East,
                    notch: false
                },
                rect(0, 0, 6, 2)
            ),
            "┌────╲\n│     >\n└────╱\n"
        );
        assert_eq!(
            draw(
                Outline::Tag {
                    tip: Dir::East,
                    notch: true
                },
                rect(0, 0, 6, 2)
            ),
            "╲────╲\n >    >\n╱────╱\n"
        );
        assert_eq!(
            draw(Outline::Ellipse, rect(0, 0, 6, 2)),
            " ╭───╮\n(     )\n ╰───╯\n"
        );
        assert_eq!(
            draw(Outline::Ellipse, rect(0, 0, 6, 4)),
            " ╭───╮\n╱     ╲\n│     │\n╲     ╱\n ╰───╯\n"
        );
        assert_eq!(
            draw(Outline::Process, rect(0, 0, 5, 2)),
            "┌┬──┬┐\n││  ││\n└┴──┴┘\n"
        );
        assert_eq!(
            draw(Outline::Cylinder, rect(0, 0, 4, 3)),
            "╭───╮\n├───┤\n│   │\n╰───╯\n"
        );
        assert_eq!(
            draw(Outline::Partial(S | W), rect(0, 0, 3, 2)),
            "│\n│\n└───\n"
        );
    }

    #[test]
    fn too_small_falls_back_to_a_box() {
        let small = rect(0, 0, 2, 1);
        let boxed = render(&rect_lines(small, LineStyle::default()));
        for outline in [
            Outline::Triangle(Dir::East),
            Outline::Trapezoid(Dir::North),
            Outline::Parallelogram { turned: false },
            Outline::Tag {
                tip: Dir::East,
                notch: true,
            },
            Outline::Process,
            Outline::Cylinder,
            Outline::Parallelogram { turned: true },
        ] {
            assert_eq!(draw(outline, small), boxed, "{outline:?}");
        }
    }

    #[test]
    fn label_areas() {
        let r = rect(0, 0, 10, 4);
        assert_eq!(Outline::Process.label_area(r), rect(2, 1, 8, 3));
        assert_eq!(Outline::Cylinder.label_area(r), rect(1, 2, 9, 3));
        assert_eq!(Outline::Triangle(Dir::East).label_area(r), rect(1, 1, 2, 3));
        assert_eq!(
            Outline::Tag {
                tip: Dir::East,
                notch: false
            }
            .label_area(r),
            rect(1, 1, 7, 3)
        );
        assert_eq!(Outline::Ellipse.label_area(r), rect(1, 1, 9, 3));
    }
}
