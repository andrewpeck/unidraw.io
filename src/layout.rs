//! Converting draw.io cells into grid marks: boxes, labels and orthogonally routed edges.

use std::collections::{HashMap, HashSet};

use crate::parse::{Cell, Geometry, Point, Style};
use crate::render::{E, LineStyle, Mark, N, S, W};
use crate::text::{label_lines, wrap};

mod shapes;
use shapes::Outline;

/// Pixels per character cell.
#[derive(Debug, Clone, Copy)]
pub struct Scale {
    pub col_width: f64,
    pub row_height: f64,
}

/// How to lay out a page.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Pixels per character: the exact scale when not `adaptive`, else the base density.
    pub scale: Scale,
    /// Give every distinct coordinate its own row or column (see [`Axis::adaptive`])
    /// instead of dividing pixels by `scale`.
    pub adaptive: bool,
    /// Also draw layers saved as hidden.
    pub all_layers: bool,
}

/// Maps pixel coordinates to grid cells.
#[derive(Debug, Clone)]
struct Grid {
    cols: Axis,
    rows: Axis,
}

impl Grid {
    fn uniform(unit: Scale) -> Grid {
        Grid {
            cols: Axis::uniform(unit.col_width),
            rows: Axis::uniform(unit.row_height),
        }
    }

    fn cell(&self, point: Point) -> (i32, i32) {
        (self.cols.cell(point.0), self.rows.cell(point.1))
    }

    /// Fractional cell coordinates of a pixel position.
    fn exact(&self, point: Point) -> Point {
        (self.cols.exact(point.0), self.rows.exact(point.1))
    }

    /// The pixel position of a cell (the inverse of [`Grid::cell`]).
    fn pixel(&self, cell: (i32, i32)) -> Point {
        (
            self.cols.pixel(f64::from(cell.0)),
            self.rows.pixel(f64::from(cell.1)),
        )
    }
}

/// One axis of a [`Grid`]: clusters of significant pixel coordinates (`lo..=hi`) pinned to
/// cells, interpolated linearly between them and at `unit` pixels per cell beyond them.
/// With no clusters it is plain division by `unit`.
#[derive(Debug, Clone)]
struct Axis {
    unit: f64,
    stops: Vec<(f64, f64, i32)>,
}

impl Axis {
    fn uniform(unit: f64) -> Axis {
        Axis {
            unit,
            stops: Vec::new(),
        }
    }

    /// Every distinct coordinate (those within a third of a cell count as one) gets its own
    /// cell, spaced in proportion to the pixel gap with long gaps compressed, and each
    /// `(from, to, cells)` span ends at least `cells` after it starts.
    fn adaptive(unit: f64, coords: &[f64], spans: &[(f64, f64, i32)]) -> Axis {
        let mut sorted: Vec<f64> = coords.iter().copied().filter(|v| v.is_finite()).collect();
        sorted.sort_by(f64::total_cmp);
        let clusters = sorted
            .iter()
            .fold(Vec::<(f64, f64)>::new(), |mut clusters, &v| {
                match clusters.last_mut() {
                    Some(last) if v - last.0 <= unit / 3.0 => last.1 = v,
                    _ => clusters.push((v, v)),
                }
                clusters
            });
        let index = |v: f64| clusters.partition_point(|c| c.1 < v);
        let needs: HashMap<usize, Vec<(usize, i32)>> =
            spans
                .iter()
                .fold(HashMap::new(), |mut needs, &(from, to, cells)| {
                    let (i, j) = (index(from), index(to));
                    if i < j && j < clusters.len() {
                        needs.entry(j).or_default().push((i, cells));
                    }
                    needs
                });
        let cells =
            clusters
                .iter()
                .enumerate()
                .fold(Vec::<i32>::new(), |mut cells, (j, &(lo, _))| {
                    let base = match j.checked_sub(1) {
                        Some(i) => cells[i] + gap(lo - clusters[i].1, unit),
                        None => 0,
                    };
                    let need = needs
                        .get(&j)
                        .into_iter()
                        .flatten()
                        .map(|&(i, d)| cells[i] + d)
                        .max()
                        .unwrap_or(base);
                    cells.push(base.max(need));
                    cells
                });
        Axis {
            unit,
            stops: clusters
                .iter()
                .zip(cells)
                .map(|(&(lo, hi), cell)| (lo, hi, cell))
                .collect(),
        }
    }

    fn exact(&self, v: f64) -> f64 {
        let next = self.stops.partition_point(|s| s.1 < v);
        let before = next.checked_sub(1).map(|i| self.stops[i]);
        match (before, self.stops.get(next)) {
            (_, Some(&(lo, _, cell))) if lo <= v => f64::from(cell),
            (None, Some(&(lo, _, cell))) => f64::from(cell) - (lo - v) / self.unit,
            (Some((_, hi, cell)), None) => f64::from(cell) + (v - hi) / self.unit,
            (Some((_, hi, a)), Some(&(lo, _, b))) => {
                f64::from(a) + (v - hi) / (lo - hi) * f64::from(b - a)
            }
            (None, None) => v / self.unit,
        }
    }

    fn cell(&self, v: f64) -> i32 {
        self.exact(v).round() as i32
    }

    /// The pixel position of a (fractional) cell: the inverse of [`Axis::exact`], taking a
    /// cluster's middle for its own cell.
    fn pixel(&self, cell: f64) -> f64 {
        let next = self.stops.partition_point(|s| f64::from(s.2) < cell);
        let before = next.checked_sub(1).map(|i| self.stops[i]);
        match (before, self.stops.get(next)) {
            (_, Some(&(lo, hi, at))) if f64::from(at) == cell => (lo + hi) / 2.0,
            (None, Some(&(lo, _, at))) => lo - (f64::from(at) - cell) * self.unit,
            (Some((_, hi, at)), None) => hi + (cell - f64::from(at)) * self.unit,
            (Some((_, hi, a)), Some(&(lo, _, b))) => {
                hi + (cell - f64::from(a)) / f64::from(b - a) * (lo - hi)
            }
            (None, None) => cell * self.unit,
        }
    }
}

/// Cells between neighbouring coordinates: in proportion to the pixels, at least one, and
/// beyond three only half as many again, so empty space shrinks.
fn gap(pixels: f64, unit: f64) -> i32 {
    let cells = ((pixels / unit).round() as i32).max(1);
    if cells > 3 {
        3 + (cells - 2) / 2
    } else {
        cells
    }
}

/// Inclusive grid rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    c0: i32,
    r0: i32,
    c1: i32,
    r1: i32,
}

impl Rect {
    fn center(&self) -> (i32, i32) {
        ((self.c0 + self.c1) / 2, (self.r0 + self.r1) / 2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PxRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Hidden,
    Text,
    Box,
    Swimlane,
    Image,
    Rhombus,
    /// A bordered shape no bigger than one cell, drawn as this single character.
    Dot(char),
    /// A curly brace, its tip pointing this way.
    Brace(Dir),
    /// One of the other outlined shapes (ellipse, triangle, trapezoid, …).
    Outline(Outline),
}

impl Kind {
    fn bordered(self) -> bool {
        matches!(
            self,
            Kind::Box | Kind::Swimlane | Kind::Image | Kind::Rhombus | Kind::Outline(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Dir {
    North,
    East,
    South,
    West,
}

impl Dir {
    fn bit(self) -> u8 {
        match self {
            Dir::North => N,
            Dir::East => E,
            Dir::South => S,
            Dir::West => W,
        }
    }

    fn opposite(self) -> Dir {
        match self {
            Dir::North => Dir::South,
            Dir::East => Dir::West,
            Dir::South => Dir::North,
            Dir::West => Dir::East,
        }
    }

    fn horizontal(self) -> bool {
        matches!(self, Dir::East | Dir::West)
    }

    fn arrow(self) -> char {
        match self {
            Dir::North => '▲',
            Dir::East => '▶',
            Dir::South => '▼',
            Dir::West => '◀',
        }
    }

    fn between(from: (i32, i32), to: (i32, i32)) -> Dir {
        match (to.0 - from.0, to.1 - from.1) {
            (dx, _) if dx > 0 => Dir::East,
            (dx, _) if dx < 0 => Dir::West,
            (_, dy) if dy < 0 => Dir::North,
            _ => Dir::South,
        }
    }

    fn clockwise(self) -> Dir {
        match self {
            Dir::North => Dir::East,
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            Dir::West => Dir::North,
        }
    }

    fn step(self) -> (i32, i32) {
        match self {
            Dir::North => (0, -1),
            Dir::East => (1, 0),
            Dir::South => (0, 1),
            Dir::West => (-1, 0),
        }
    }
}

/// Grid cells an edge passes through, in order.
type Path = Vec<(i32, i32)>;

/// Marks tagged with their paint order.
type Layered = Vec<(usize, Mark)>;

/// One end of an edge.
#[derive(Debug, Clone, Copy)]
enum End {
    /// A shape, an optional fixed connection point, and whether it is a diamond
    /// (which only connects at its four points).
    Shape(Rect, Option<Point>, bool),
    Point((i32, i32)),
}

/// Cells already carrying a horizontal or vertical run, which new edge lanes avoid.
#[derive(Debug, Clone, Default)]
struct Lanes {
    horizontal: HashSet<(i32, i32)>,
    vertical: HashSet<(i32, i32)>,
}

impl Lanes {
    /// Add every step of `path` to the matching set.
    fn with_path(mut self, path: &[(i32, i32)]) -> Lanes {
        for pair in path.windows(2) {
            let set = match Dir::between(pair[0], pair[1]).horizontal() {
                true => &mut self.horizontal,
                false => &mut self.vertical,
            };
            set.extend([pair[0], pair[1]]);
        }
        self
    }

    /// Add the four sides of a box.
    fn with_rect(mut self, rect: Rect) -> Lanes {
        for c in rect.c0..=rect.c1 {
            self.horizontal.extend([(c, rect.r0), (c, rect.r1)]);
        }
        for r in rect.r0..=rect.r1 {
            self.vertical.extend([(rect.c0, r), (rect.c1, r)]);
        }
        self
    }
}

/// All marks for a page.
pub fn layout(cells: &[Cell], math: bool, options: Options) -> Vec<Mark> {
    let Options {
        scale,
        adaptive,
        all_layers,
    } = options;
    let by_id: HashMap<&str, &Cell> = cells.iter().map(|c| (c.id.as_str(), c)).collect();
    let grid = match adaptive {
        true => adaptive_grid(cells, &by_id, scale, math, all_layers),
        false => Grid::uniform(scale),
    };
    let vertices: Vec<(&Cell, Kind, Rect)> = cells
        .iter()
        .filter(|c| c.vertex && shown(c, &by_id, all_layers) && !is_edge_child(c, &by_id))
        .filter_map(|c| {
            let px = shape_rect(c, &by_id)?;
            let tiny = px.w <= scale.col_width && px.h <= scale.row_height;
            let shape = match kind_of(&c.style) {
                bordered if bordered.bordered() && tiny => Kind::Dot(dot_char(&c.style)),
                Kind::Outline(Outline::Partial(sides)) => {
                    Kind::Outline(Outline::Partial(table_grid(c, &by_id).unwrap_or(sides)))
                }
                other => other,
            };
            let rect = match shape {
                Kind::Dot(_) => {
                    let (col, row) = to_cell((px.x + px.w / 2.0, px.y + px.h / 2.0), &grid);
                    Rect {
                        c0: col,
                        r0: row,
                        c1: col,
                        r1: row,
                    }
                }
                _ => to_grid(px, shape.bordered(), &grid),
            };
            Some((c, shape, rect))
        })
        .collect();
    let rects: HashMap<&str, (Rect, Kind)> = vertices
        .iter()
        .map(|&(c, shape, rect)| (c.id.as_str(), (rect, shape)))
        .collect();
    let box_lanes = vertices
        .iter()
        .filter(|(_, shape, _)| match shape {
            Kind::Box | Kind::Swimlane | Kind::Image => true,
            Kind::Outline(outline) => outline.rectangular(),
            _ => false,
        })
        .fold(Lanes::default(), |lanes, &(_, _, rect)| {
            lanes.with_rect(rect)
        });
    let box_borders: HashSet<(i32, i32)> = box_lanes
        .horizontal
        .union(&box_lanes.vertical)
        .copied()
        .collect();
    let (edges, _) = cells
        .iter()
        .filter(|c| c.edge && shown(c, &by_id, all_layers))
        .fold(
            (Vec::new(), box_lanes),
            |(mut done, lanes), c| match edge_marks(c, &by_id, &rects, &box_borders, &grid, &lanes)
            {
                Some((path, marks)) => {
                    let lanes = lanes.with_path(&path);
                    done.push((c, path, marks));
                    (done, lanes)
                }
                None => (done, lanes),
            },
        );

    let line_cells: HashSet<(i32, i32)> = edges
        .iter()
        .flat_map(|(_, path, _): &(&Cell, Path, Vec<Mark>)| path.iter().copied())
        .collect();
    let placed: Vec<(&Cell, Kind, Rect)> = vertices
        .iter()
        .map(|&(c, shape, rect)| match (shape, shape_rect(c, &by_id)) {
            (Kind::Dot(_), Some(px)) => (c, shape, snap_dot(rect, px, &line_cells, &grid)),
            _ => (c, shape, rect),
        })
        .collect();

    let paint = paint_order(cells);
    let z = |cell: &Cell| paint.get(cell.id.as_str()).copied().unwrap_or(0);
    let borders: Vec<(usize, Mark)> = placed
        .iter()
        .flat_map(|&(c, shape, rect)| {
            border_marks(c, shape, rect)
                .into_iter()
                .map(move |m| (z(c), m))
        })
        .collect();
    // An edge's end cells on a box border stay visible even under that box, so
    // attached edges keep their junction.
    let edge_lines = edges
        .iter()
        .flat_map(|(c, path, marks): &(&Cell, Path, Vec<Mark>)| {
            let pinned: Vec<(i32, i32)> = [path[0], path[path.len() - 1]]
                .into_iter()
                .filter(|p| box_borders.contains(p))
                .collect();
            marks.iter().map(move |m| match pinned.contains(&m.pos()) {
                true => (usize::MAX, m.clone()),
                false => (z(c), m.clone()),
            })
        });
    let label_of = |&(c, shape, rect): &(&Cell, Kind, Rect)| {
        let anchor_row =
            shape_rect(c, &by_id).map(|px| to_cell((0.0, text_anchor(c, px)), &grid).1);
        (z(c), vertex_label(c, shape, rect, anchor_row, math))
    };
    let (free, boxed): (Vec<_>, Vec<_>) = placed
        .iter()
        .partition(|(_, shape, _)| *shape == Kind::Text);
    let box_labels: Vec<(usize, Mark)> = boxed
        .iter()
        .map(&label_of)
        .flat_map(|(depth, marks)| marks.into_iter().map(move |m| (depth, m)))
        .collect();
    let taken: HashSet<(i32, i32)> = borders
        .iter()
        .chain(
            box_labels
                .iter()
                .filter(|(_, m)| !matches!(m, Mark::Glyph { ch: ' ', .. })),
        )
        .map(|(_, m)| m.pos())
        .collect();
    let free_texts: Vec<(usize, Vec<Mark>)> = free.iter().map(label_of).collect();
    let (text_labels, taken) = place_texts(&free_texts, taken);
    let labels: Vec<EdgeLabel> = edges
        .iter()
        .flat_map(|(edge, path, _)| edge_labels(edge, path, cells, &paint, scale, math))
        .collect();
    // Opaque shapes hide what was painted before them; the topmost one per cell counts.
    let cover: HashMap<(i32, i32), Cover> = placed
        .iter()
        // A table's rows and cells never hide its grid.
        .filter(|(c, shape, _)| {
            let table_part = c.style.is_shape("tableRow") || table_grid(c, &by_id).is_some();
            opaque(c, *shape) && !table_part
        })
        .filter_map(|&(c, shape, _)| {
            let outline = to_grid(shape_rect(c, &by_id)?, false, &grid);
            Some(cover_cells(shape, outline, z(c), !adaptive))
        })
        .flatten()
        .fold(HashMap::new(), |mut cover, (p, next)| {
            let entry = cover.entry(p).or_insert(next);
            if next.z > entry.z {
                *entry = next;
            }
            cover
        });
    // Edge labels also keep clear of arrowheads.
    let arrowheads = edges
        .iter()
        .flat_map(|(_, _, marks): &(&Cell, Path, Vec<Mark>)| {
            marks
                .iter()
                .filter(|m| matches!(m, Mark::Glyph { .. }))
                .map(Mark::pos)
        });
    let taken: HashSet<(i32, i32)> = taken.into_iter().chain(arrowheads).collect();
    let edge_labels = place_labels(&labels, taken, &cover);

    borders
        .into_iter()
        .chain(edge_lines)
        .chain(box_labels)
        .chain(text_labels)
        .chain(edge_labels)
        .filter_map(|(depth, m)| match cover.get(&m.pos()) {
            Some(top) if depth < top.z => hide_under(m, top),
            _ => Some(m),
        })
        .collect()
}

/// How the topmost opaque shape over a cell hides earlier marks there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cover {
    z: usize,
    /// Strictly inside the shape: earlier marks vanish.
    inside: bool,
    /// On its outline: earlier lines lose these arms (the ones pointing inwards).
    inward: u8,
    /// On its outline, earlier text stays. With a fixed grid, shapes grown to fit overlap
    /// their neighbours' labels; the adaptive grid gives them room, so it hides text there.
    keep_text: bool,
}

/// What remains of an earlier mark under `top`: nothing inside the shape; on its outline,
/// lines keep only the arms that don't point into the shape, and text is hidden unless
/// `keep_text`.
fn hide_under(mark: Mark, top: &Cover) -> Option<Mark> {
    match mark {
        _ if top.inside => None,
        Mark::Line {
            col,
            row,
            arms,
            style,
        } => {
            let kept = arms & !top.inward;
            (kept != 0).then_some(Mark::Line {
                col,
                row,
                arms: kept,
                style,
            })
        }
        glyph if top.keep_text => Some(glyph),
        Mark::Glyph { .. } => None,
    }
}

/// The grid lines a draw.io table draws around one of its cells (the cells themselves draw
/// none): between rows unless the table has `rowLines=0`, between columns unless
/// `columnLines=0`. `None` for a cell that isn't in a table row.
fn table_grid(cell: &Cell, by_id: &HashMap<&str, &Cell>) -> Option<u8> {
    let row = parent_of(cell, by_id).filter(|p| p.style.is_shape("tableRow"))?;
    let table = parent_of(row, by_id).filter(|p| p.style.is_shape("table"))?;
    let rows = if table.style.get("rowLines") == Some("0") {
        0
    } else {
        N | S
    };
    let columns = if table.style.get("columnLines") == Some("0") {
        0
    } else {
        E | W
    };
    Some(rows | columns)
}

/// Move a dot onto a line that touches its pixel box (draw.io dots usually sit on a line),
/// preferring the closest such cell; otherwise leave it where it is.
fn snap_dot(dot: Rect, px: PxRect, line_cells: &HashSet<(i32, i32)>, grid: &Grid) -> Rect {
    let (c0, r0) = to_cell((px.x, px.y), grid);
    let (c1, r1) = to_cell((px.x + px.w, px.y + px.h), grid);
    (c0..=c1)
        .flat_map(|c| (r0..=r1).map(move |r| (c, r)))
        .filter(|cell| line_cells.contains(cell))
        .min_by_key(|&(c, r)| (c - dot.c0).abs() + (r - dot.r0).abs())
        .map_or(dot, |(c, r)| Rect {
            c0: c,
            r0: r,
            c1: c,
            r1: r,
        })
}

/// Whether a cell and every ancestor (layers, containers) is visible; with `all_layers`,
/// layers saved as hidden count as visible.
fn shown(cell: &Cell, by_id: &HashMap<&str, &Cell>, all_layers: bool) -> bool {
    let parent = parent_of(cell, by_id);
    let layer = parent.is_some_and(|p| p.parent.is_none());
    (cell.visible || (all_layers && layer)) && parent.is_none_or(|p| shown(p, by_id, all_layers))
}

/// draw.io's paint order: depth-first from the root, siblings in document order, so later
/// layers and children are painted above earlier ones and their containers.
fn paint_order(cells: &[Cell]) -> HashMap<&str, usize> {
    let ids: HashSet<&str> = cells.iter().map(|c| c.id.as_str()).collect();
    let children: HashMap<&str, Vec<&str>> =
        cells.iter().fold(HashMap::new(), |mut children, c| {
            let parent = c
                .parent
                .as_deref()
                .filter(|p| ids.contains(p))
                .unwrap_or("");
            children.entry(parent).or_default().push(c.id.as_str());
            children
        });
    let mut order = HashMap::new();
    let mut stack: Vec<&str> = children
        .get("")
        .into_iter()
        .flatten()
        .rev()
        .copied()
        .collect();
    while let Some(id) = stack.pop() {
        if order.contains_key(id) {
            continue;
        }
        order.insert(id, order.len());
        stack.extend(children.get(id).into_iter().flatten().rev());
    }
    order
}

/// Filled shapes hide what is behind them; draw.io fills vertices unless `fillColor=none`,
/// and a shape drawn with less than full opacity lets things show through.
fn opaque(cell: &Cell, shape: Kind) -> bool {
    let solid = |key: &str| cell.style.num(key).unwrap_or(100.0) >= 100.0;
    matches!(
        shape,
        Kind::Box | Kind::Image | Kind::Rhombus | Kind::Outline(_)
    ) && cell.style.get("fillColor") != Some("none")
        && solid("opacity")
        && solid("fillOpacity")
}

/// The cells a shape's true outline (before any minimum-size growth) covers. A shape too
/// small to have an inside covers nothing.
fn cover_cells(
    shape: Kind,
    outline: Rect,
    depth: usize,
    keep_text: bool,
) -> Vec<((i32, i32), Cover)> {
    if outline.c1 - outline.c0 < 2 || outline.r1 - outline.r0 < 2 {
        return Vec::new();
    }
    let mid = (outline.r0 + outline.r1) / 2;
    let max_inset = ((outline.c1 - outline.c0) / 2 - 1).max(0);
    (outline.r0..=outline.r1)
        .flat_map(|r| {
            let inset = match shape {
                Kind::Rhombus => (r - mid).abs().min(max_inset),
                _ => 0,
            };
            let (left, right) = (outline.c0 + inset, outline.c1 - inset);
            (left..=right).map(move |c| {
                let inward = match shape {
                    // A diamond's slanted outline is drawn as glyphs; nothing to merge.
                    Kind::Rhombus => 0,
                    _ => {
                        (if c == left { E } else { 0 })
                            | (if c == right { W } else { 0 })
                            | (if r == outline.r0 { S } else { 0 })
                            | (if r == outline.r1 { N } else { 0 })
                    }
                };
                let inside = c > left && c < right && r > outline.r0 && r < outline.r1;
                let cover = Cover {
                    z: depth,
                    inside,
                    inward,
                    keep_text,
                };
                ((c, r), cover)
            })
        })
        .collect()
}

/// The adaptive grid for a page: the coordinates that matter (shape edges, free-text anchors,
/// tiny-shape centres, edge waypoints, loose ends and fixed connection points) each get their
/// own cell, and shapes get enough room for their labels.
fn adaptive_grid(
    cells: &[Cell],
    by_id: &HashMap<&str, &Cell>,
    scale: Scale,
    math: bool,
    all_layers: bool,
) -> Grid {
    let shapes: Vec<(&Cell, Kind, PxRect)> = cells
        .iter()
        .filter(|c| c.vertex && shown(c, by_id, all_layers) && !is_edge_child(c, by_id))
        .filter_map(|c| Some((c, kind_of(&c.style), shape_rect(c, by_id)?)))
        .filter(|(_, shape, _)| *shape != Kind::Hidden)
        .collect();
    let tiny = |shape: Kind, px: &PxRect| {
        shape.bordered() && px.w <= scale.col_width && px.h <= scale.row_height
    };
    let edges: Vec<&Cell> = cells
        .iter()
        .filter(|c| c.edge && shown(c, by_id, all_layers))
        .collect();
    let points: Vec<Point> = edges
        .iter()
        .flat_map(|edge| edge_points(edge, by_id))
        .collect();
    let gaps: Vec<(PxRect, PxRect, i32, i32)> = edges
        .iter()
        .filter_map(|edge| edge_gap(edge, cells, by_id, math))
        .collect();

    let mut xs: Vec<f64> = points.iter().map(|p| p.0).collect();
    let mut widths = Vec::new();
    for &(c, shape, px) in &shapes {
        let (left, right, mid) = (px.x, px.x + px.w, px.x + px.w / 2.0);
        match shape {
            _ if tiny(shape, &px) => xs.push(mid),
            Kind::Text => {
                xs.push(match c.style.get("align") {
                    Some("left") => left,
                    Some("right") => right,
                    _ => mid,
                });
                // Free text isn't squeezed below the characters its drawn width holds at
                // its font size (text that overflows its box in draw.io doesn't stretch the
                // layout).
                let longest = label_lines(&c.value, c.style.flag("html"), math)
                    .iter()
                    .map(|l| l.chars().count() as i32)
                    .max();
                if let Some(longest) = longest {
                    let drawn = (px.w / (0.6 * font_size(c))).round() as i32;
                    xs.extend([left, right]);
                    widths.push((left, right, longest.min(drawn)));
                }
            }
            _ => {
                xs.extend([left, right]);
                widths.push((left, right, min_width(c, shape, math)));
            }
        }
    }
    // Side-by-side shapes joined by an edge leave room for it (and its label) between them.
    for &(a, b, cols_needed, _) in &gaps {
        let (left, right) = if a.x <= b.x { (a, b) } else { (b, a) };
        if left.x + left.w < right.x {
            widths.push((left.x + left.w, right.x, cols_needed));
        }
    }
    let cols = Axis::adaptive(scale.col_width, &xs, &widths);

    let mut ys: Vec<f64> = points.iter().map(|p| p.1).collect();
    let mut heights = Vec::new();
    for &(c, shape, px) in &shapes {
        let (top, bottom, mid) = (px.y, px.y + px.h, px.y + px.h / 2.0);
        let lines = label_lines(&c.value, c.style.flag("html"), math);
        match shape {
            _ if tiny(shape, &px) => ys.push(mid),
            Kind::Text if lines.len() > 1 => {
                ys.extend([mid, top, bottom]);
                heights.push((top, bottom, lines.len() as i32));
            }
            // Single-line free text is pinned where its alignment puts it.
            Kind::Text => ys.push(text_anchor(c, px)),
            _ => {
                let inner = cols.cell(px.x + px.w) - cols.cell(px.x) - 1;
                ys.extend([top, bottom]);
                heights.push((top, bottom, min_height(c, shape, &lines, inner)));
                heights.extend(label_band(c, cells, by_id, (top, bottom), &lines, inner));
            }
        }
    }
    for &(a, b, _, rows_needed) in &gaps {
        let (upper, lower) = if a.y <= b.y { (a, b) } else { (b, a) };
        if upper.y + upper.h < lower.y {
            heights.push((upper.y + upper.h, lower.y, rows_needed));
        }
    }
    let rows = Axis::adaptive(scale.row_height, &ys, &heights);
    Grid { cols, rows }
}

/// A container's top- or bottom-aligned label needs its rows clear of the children: the span
/// from its edge to the nearest child must hold the (wrapped) label and the border.
fn label_band(
    container: &Cell,
    cells: &[Cell],
    by_id: &HashMap<&str, &Cell>,
    (top, bottom): (f64, f64),
    lines: &[String],
    inner: i32,
) -> Option<(f64, f64, i32)> {
    if lines.is_empty() || label_outside(&container.style) {
        return None;
    }
    // Its content: child cells, and any other shape drawn inside it.
    let outer = shape_rect(container, by_id)?;
    let inside = |r: &PxRect| {
        r.x >= outer.x
            && r.y > outer.y
            && r.x + r.w <= outer.x + outer.w
            && r.y + r.h <= outer.y + outer.h
    };
    let children: Vec<PxRect> = cells
        .iter()
        .filter(|c| c.vertex && c.id != container.id && kind_of(&c.style) != Kind::Text)
        .filter(|c| !is_edge_child(c, by_id))
        .filter_map(|c| shape_rect(c, by_id))
        .filter(|r| inside(r))
        .collect();
    let count = match container.style.get("whiteSpace") {
        Some("wrap") => wrap(lines, inner.max(1) as usize).len(),
        _ => lines.len(),
    } as i32;
    match container.style.get("verticalAlign") {
        Some("top") => {
            let first = children.iter().map(|r| r.y).fold(f64::INFINITY, f64::min);
            (first > top && first.is_finite()).then_some((top, first, count + 1))
        }
        Some("bottom") => {
            let last = children
                .iter()
                .map(|r| r.y + r.h)
                .fold(f64::NEG_INFINITY, f64::max);
            (last < bottom && last.is_finite()).then_some((last, bottom, count + 1))
        }
        _ => None,
    }
}

/// For an edge joining two shapes: both shapes' drawn rectangles and the columns and rows
/// it needs between them: at least 3 (border, line, arrowhead), more for its labels (padded
/// by a space each side, plus the arrowhead).
fn edge_gap(
    edge: &Cell,
    cells: &[Cell],
    by_id: &HashMap<&str, &Cell>,
    math: bool,
) -> Option<(PxRect, PxRect, i32, i32)> {
    let shape = |id: Option<&str>| {
        by_id
            .get(id?)
            .filter(|t| t.vertex)
            .and_then(|t| shape_rect(t, by_id))
    };
    let (source, target) = (
        shape(edge.source.as_deref())?,
        shape(edge.target.as_deref())?,
    );
    let labels: Vec<Vec<String>> = std::iter::once(edge)
        .chain(
            cells
                .iter()
                .filter(|c| c.vertex && c.parent.as_deref() == Some(edge.id.as_str())),
        )
        .map(|c| label_lines(&c.value, c.style.flag("html"), math))
        .filter(|lines| !lines.is_empty())
        .collect();
    let width = labels
        .iter()
        .flatten()
        .map(|l| l.chars().count() as i32 + 4)
        .max()
        .unwrap_or(0);
    let lines = labels.iter().map(|l| l.len() as i32 + 2).max().unwrap_or(0);
    Some((source, target, width.max(3), lines.max(3)))
}

/// Pixel positions an edge pins down: waypoints, loose ends and fixed connection points.
fn edge_points(edge: &Cell, by_id: &HashMap<&str, &Cell>) -> Vec<Point> {
    let Some(g) = edge.geometry.as_ref() else {
        return Vec::new();
    };
    let origin = edge_origin(edge, by_id);
    let at = |(x, y): Point| (origin.0 + x, origin.1 + y);
    let end = |terminal: Option<&str>, point: Option<Point>, prefix: &str| {
        let shape = terminal
            .and_then(|id| by_id.get(id))
            .filter(|t| t.vertex)
            .and_then(|t| Some((t, shape_rect(t, by_id)?)));
        match shape {
            Some((t, px)) => constraint_of(&edge.style, prefix).map(|fixed| {
                let (fx, fy) = turn_point(fixed, &t.style);
                (px.x + fx * px.w, px.y + fy * px.h)
            }),
            None => point.map(at),
        }
    };
    g.points
        .iter()
        .map(|&p| at(p))
        .chain(end(edge.source.as_deref(), g.source_point, "exit"))
        .chain(end(edge.target.as_deref(), g.target_point, "entry"))
        .collect()
}

/// The pixel row free text is pinned to: half a line in from the edge it is aligned to, or
/// its middle.
fn text_anchor(cell: &Cell, px: PxRect) -> f64 {
    let half_line = 0.6 * font_size(cell);
    match cell.style.get("verticalAlign") {
        Some("top") => (px.y + half_line).min(px.y + px.h / 2.0),
        Some("bottom") => (px.y + px.h - half_line).max(px.y + px.h / 2.0),
        _ => px.y + px.h / 2.0,
    }
}

/// A label's font size in pixels: the largest inline `font-size: Npx`, else the style's
/// `fontSize`, else draw.io's default of 12.
fn font_size(cell: &Cell) -> f64 {
    let inline = cell
        .value
        .split("font-size:")
        .skip(1)
        .filter_map(|rest| {
            let digits: String = rest
                .trim_start()
                .chars()
                .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
                .collect();
            rest.trim_start()[digits.len()..]
                .starts_with("px")
                .then(|| digits.parse::<f64>().ok())
                .flatten()
        })
        .fold(None, |most: Option<f64>, size| {
            Some(most.map_or(size, |m| m.max(size)))
        });
    inline
        .or_else(|| cell.style.num("fontSize"))
        .filter(|size| *size > 0.0)
        .unwrap_or(12.0)
}

/// Whether `labelPosition`/`verticalLabelPosition` put a shape's label outside it.
fn label_outside(style: &Style) -> bool {
    matches!(style.get("labelPosition"), Some("left" | "right"))
        || matches!(style.get("verticalLabelPosition"), Some("top" | "bottom"))
}

/// The span (right minus left column) a shape needs for its label: the longest word (line,
/// when it doesn't wrap) plus one for the border; more for a diamond's slanted sides or a
/// swimlane's padded title.
fn min_width(cell: &Cell, shape: Kind, math: bool) -> i32 {
    let lines = label_lines(&cell.value, cell.style.flag("html"), math);
    let length = |text: &str| text.chars().count() as i32;
    let widest = match cell.style.get("whiteSpace") {
        Some("wrap") => lines
            .iter()
            .flat_map(|l| l.split_whitespace())
            .map(length)
            .max(),
        _ => lines.iter().map(|l| length(l)).max(),
    }
    .unwrap_or(0);
    let needed = match shape {
        _ if label_outside(&cell.style) => 2,
        Kind::Swimlane => length(&lines.join(" ")) + 3,
        Kind::Rhombus => widest + 3,
        Kind::Outline(outline) => widest + 1 + outline.extra_room().0,
        Kind::Image if lines.is_empty() => length("[image]") + 1,
        _ => widest + 1,
    };
    needed.max(2)
}

/// Rows a shape needs for its label wrapped to `inner` columns, plus the border.
fn min_height(cell: &Cell, shape: Kind, lines: &[String], inner: i32) -> i32 {
    let count = match cell.style.get("whiteSpace") {
        Some("wrap") => wrap(lines, inner.max(1) as usize).len(),
        _ => lines.len(),
    } as i32;
    match shape {
        _ if label_outside(&cell.style) => 2,
        Kind::Swimlane => 2,
        Kind::Outline(outline) => (count + 1 + outline.extra_room().1).max(2),
        _ => (count + 1).max(2),
    }
}

fn kind_of(style: &Style) -> Kind {
    if style.is_shape("group") {
        Kind::Hidden
    } else if style.is_shape("curlyBracket") {
        // draw.io's brace points left (right when flipped), then turns with the shape.
        let tip = if style.flag("flipH") {
            Dir::East
        } else {
            Dir::West
        };
        Kind::Brace(match quarter_turn(style) {
            1 => tip.clockwise(),
            -1 => tip.clockwise().opposite(),
            _ => tip,
        })
    } else if style.is_shape("swimlane") {
        Kind::Swimlane
    } else if style.is_shape("image") {
        Kind::Image
    } else if style.is_shape("rhombus") || style.is_shape("hexagon") {
        // draw.io's hexagon is a diamond with a flat top and bottom, as wide ones are drawn.
        Kind::Rhombus
    } else if style.is_shape("text")
        || style.is_shape("edgeLabel")
        || style.get("strokeColor") == Some("none")
    {
        Kind::Text
    } else if let Some(outline) = shapes::outline_of(style) {
        Kind::Outline(outline)
    } else {
        Kind::Box
    }
}

fn dot_char(style: &Style) -> char {
    if style.is_shape("ellipse") || style.is_shape("doubleEllipse") {
        '●'
    } else if style.is_shape("rhombus") {
        '◆'
    } else {
        '■'
    }
}

fn line_style(style: &Style) -> LineStyle {
    LineStyle {
        heavy: style.num("strokeWidth").unwrap_or(1.0) >= 2.0,
        double: style.is_shape("link"),
        dashed: style.flag("dashed"),
        rounded: style.flag("rounded")
            || style.is_shape("ellipse")
            || style.is_shape("doubleEllipse"),
    }
}

fn is_edge_child(cell: &Cell, by_id: &HashMap<&str, &Cell>) -> bool {
    parent_of(cell, by_id).is_some_and(|p| p.edge)
}

fn parent_of<'a>(cell: &Cell, by_id: &HashMap<&str, &'a Cell>) -> Option<&'a Cell> {
    by_id.get(cell.parent.as_deref()?).copied()
}

/// Absolute pixel rectangle of a vertex, resolving coordinates relative to parent vertices.
fn px_rect(cell: &Cell, by_id: &HashMap<&str, &Cell>) -> Option<PxRect> {
    let g = cell.geometry.as_ref()?;
    let parent = parent_of(cell, by_id)
        .filter(|p| p.vertex)
        .and_then(|p| px_rect(p, by_id));
    Some(match parent {
        Some(p) if g.relative => PxRect {
            x: p.x + g.x * p.w,
            y: p.y + g.y * p.h,
            w: g.width,
            h: g.height,
        },
        Some(p) => PxRect {
            x: p.x + g.x,
            y: p.y + g.y,
            w: g.width,
            h: g.height,
        },
        None => PxRect {
            x: g.x,
            y: g.y,
            w: g.width,
            h: g.height,
        },
    })
}

/// Quarter turns a shape is rotated by: 1 for 90° clockwise, -1 for 90° counter-clockwise,
/// 0 otherwise (other angles are drawn upright).
fn quarter_turn(style: &Style) -> i32 {
    let degrees = style
        .num("rotation")
        .unwrap_or(0.0)
        .rem_euclid(360.0)
        .round() as i32;
    match degrees {
        90 => 1,
        270 => -1,
        _ => 0,
    }
}

/// The rectangle a shape is drawn in: draw.io stores the unrotated size, so a quarter turn
/// swaps width and height about the centre. Free text stays horizontal.
fn shape_rect(cell: &Cell, by_id: &HashMap<&str, &Cell>) -> Option<PxRect> {
    let px = px_rect(cell, by_id)?;
    let turned = quarter_turn(&cell.style) != 0 && kind_of(&cell.style) != Kind::Text;
    Some(match turned {
        true => PxRect {
            x: px.x + (px.w - px.h) / 2.0,
            y: px.y + (px.h - px.w) / 2.0,
            w: px.h,
            h: px.w,
        },
        false => px,
    })
}

/// A fixed connection point, given as fractions of the unrotated shape, on the drawn shape.
fn turn_point((fx, fy): Point, style: &Style) -> Point {
    match quarter_turn(style) {
        1 => (1.0 - fy, fx),
        -1 => (fy, 1.0 - fx),
        _ => (fx, fy),
    }
}

/// Pixel offset of the coordinate space an edge's points live in.
fn edge_origin(edge: &Cell, by_id: &HashMap<&str, &Cell>) -> Point {
    parent_of(edge, by_id)
        .filter(|p| p.vertex)
        .and_then(|p| px_rect(p, by_id))
        .map_or((0.0, 0.0), |p| (p.x, p.y))
}

fn to_cell(point: Point, grid: &Grid) -> (i32, i32) {
    grid.cell(point)
}

/// Grid rectangle; bordered shapes are grown to keep at least one interior cell.
fn to_grid(px: PxRect, bordered: bool, grid: &Grid) -> Rect {
    let (c0, r0) = to_cell((px.x, px.y), grid);
    let (c1, r1) = to_cell((px.x + px.w, px.y + px.h), grid);
    let min = if bordered { 2 } else { 0 };
    Rect {
        c0,
        r0,
        c1: c1.max(c0 + min),
        r1: r1.max(r0 + min),
    }
}

fn line(cell: (i32, i32), arms: u8, style: LineStyle) -> Mark {
    Mark::Line {
        col: cell.0,
        row: cell.1,
        arms,
        style,
    }
}

fn glyph(cell: (i32, i32), ch: char) -> Mark {
    Mark::Glyph {
        col: cell.0,
        row: cell.1,
        ch,
    }
}

fn rect_lines(rect: Rect, style: LineStyle) -> Vec<Mark> {
    let horizontal = (rect.c0..=rect.c1).flat_map(|c| {
        let arms = (if c > rect.c0 { W } else { 0 }) | (if c < rect.c1 { E } else { 0 });
        let corner = c == rect.c0 || c == rect.c1;
        [
            line((c, rect.r0), arms | if corner { S } else { 0 }, style),
            line((c, rect.r1), arms | if corner { N } else { 0 }, style),
        ]
    });
    let vertical = (rect.r0 + 1..rect.r1).flat_map(|r| {
        [
            line((rect.c0, r), N | S, style),
            line((rect.c1, r), N | S, style),
        ]
    });
    horizontal.chain(vertical).collect()
}

/// A diamond: `╱─╲` on top, `<` and `>` at the middle row, `╲─╱` at the bottom.
fn diamond_lines(rect: Rect, style: LineStyle) -> Vec<Mark> {
    let mid = (rect.r0 + rect.r1) / 2;
    let max_inset = ((rect.c1 - rect.c0) / 2 - 1).max(0);
    (rect.r0..=rect.r1)
        .flat_map(|r| {
            let inset = (r - mid).abs().min(max_inset);
            let (left, right) = (rect.c0 + inset, rect.c1 - inset);
            let (left_ch, right_ch) = match r.cmp(&mid) {
                std::cmp::Ordering::Less => ('╱', '╲'),
                std::cmp::Ordering::Equal => ('<', '>'),
                std::cmp::Ordering::Greater => ('╲', '╱'),
            };
            let flat = (r == rect.r0 || r == rect.r1) && r != mid;
            let run = (left + 1..right)
                .filter(move |_| flat)
                .map(move |c| line((c, r), E | W, style));
            [glyph((left, r), left_ch), glyph((right, r), right_ch)]
                .into_iter()
                .chain(run)
        })
        .collect()
}

/// A curly brace along the middle of `rect`: ends curling away from the tip, and the tip
/// sticking out one cell at the centre.
fn brace_lines(rect: Rect, tip: Dir, style: LineStyle) -> Vec<Mark> {
    let curl = tip.opposite().bit();
    let (center_col, center_row) = rect.center();
    let (dx, dy) = tip.step();
    let tip_cell = (center_col, center_row);
    let (cells, ends, along): (Vec<(i32, i32)>, [u8; 2], u8) = match tip.horizontal() {
        true => (
            (rect.r0..=rect.r1).map(|r| (center_col, r)).collect(),
            [S, N],
            N | S,
        ),
        false => (
            (rect.c0..=rect.c1).map(|c| (c, center_row)).collect(),
            [E, W],
            E | W,
        ),
    };
    let last = cells.len().saturating_sub(1);
    cells
        .iter()
        .enumerate()
        .map(|(i, &at)| {
            let arms = match i {
                0 if last > 0 => ends[0] | curl,
                i if i == last && last > 0 => ends[1] | curl,
                _ if at == tip_cell => along | tip.bit(),
                _ => along,
            };
            line(at, arms, style)
        })
        .chain([line(
            (tip_cell.0 + dx, tip_cell.1 + dy),
            tip.opposite().bit(),
            style,
        )])
        .collect()
}

fn border_marks(cell: &Cell, shape: Kind, rect: Rect) -> Vec<Mark> {
    match shape {
        Kind::Box | Kind::Swimlane | Kind::Image => rect_lines(rect, line_style(&cell.style)),
        Kind::Rhombus => diamond_lines(rect, line_style(&cell.style)),
        Kind::Outline(outline) => outline.marks(rect, line_style(&cell.style)),
        Kind::Brace(tip) => brace_lines(
            rect,
            tip,
            LineStyle {
                rounded: true,
                ..line_style(&cell.style)
            },
        ),
        Kind::Hidden | Kind::Text | Kind::Dot(_) => Vec::new(),
    }
}

/// Place lines of text in an inclusive area according to draw.io alignment keywords.
/// With `clip`, lines that don't fit the area's height are dropped; width always overflows.
fn text_marks(lines: &[String], area: Rect, align: &str, valign: &str, clip: bool) -> Vec<Mark> {
    let width = area.c1 - area.c0 + 1;
    let height = area.r1 - area.r0 + 1;
    let shown = match clip {
        true => &lines[..lines.len().min(height.max(0) as usize)],
        false => lines,
    };
    let count = shown.len() as i32;
    let top = match valign {
        "top" => area.r0,
        "bottom" => area.r1 - count + 1,
        _ => area.r0 + (height - count).div_euclid(2),
    };
    shown
        .iter()
        .zip(top..)
        .flat_map(|(text, row)| {
            let len = text.chars().count() as i32;
            let left = match align {
                "left" => area.c0,
                "right" => area.c1 - len + 1,
                _ => area.c0 + (width - len).div_euclid(2),
            };
            text.chars()
                .zip(left..)
                .map(move |(ch, col)| glyph((col, row), ch))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The area beside a shape that `labelPosition`/`verticalLabelPosition` move its label to.
fn outside_area(rect: Rect, style: &Style) -> Option<Rect> {
    let (w, h) = (rect.c1 - rect.c0, rect.r1 - rect.r0);
    let horizontal = match style.get("labelPosition") {
        Some("left") => Some((rect.c0 - w - 1, rect.c0 - 1)),
        Some("right") => Some((rect.c1 + 1, rect.c1 + w + 1)),
        _ => None,
    };
    let vertical = match style.get("verticalLabelPosition") {
        Some("top") => Some((rect.r0 - h - 1, rect.r0 - 1)),
        Some("bottom") => Some((rect.r1 + 1, rect.r1 + h + 1)),
        _ => None,
    };
    if horizontal.is_none() && vertical.is_none() {
        return None;
    }
    let (c0, c1) = horizontal.unwrap_or((rect.c0, rect.c1));
    let (r0, r1) = vertical.unwrap_or((rect.r0, rect.r1));
    Some(Rect { c0, r0, c1, r1 })
}

/// `anchor_row` is the row free text is pinned to (see [`text_anchor`]): its first line for
/// top alignment, its last for bottom, its middle otherwise.
fn vertex_label(
    cell: &Cell,
    shape: Kind,
    rect: Rect,
    anchor_row: Option<i32>,
    math: bool,
) -> Vec<Mark> {
    let style = &cell.style;
    let lines = label_lines(&cell.value, style.flag("html"), math);
    let align = style.get("align").unwrap_or("center");
    let valign = style.get("verticalAlign").unwrap_or("middle");
    let wrapped = |area: Rect| match style.get("whiteSpace") {
        Some("wrap") => wrap(&lines, (area.c1 - area.c0 + 1).max(1) as usize),
        _ => lines.clone(),
    };
    let inner = match shape {
        Kind::Outline(outline) => outline.label_area(rect),
        Kind::Rhombus => Rect {
            c0: rect.c0 + 2,
            r0: rect.r0 + 1,
            c1: rect.c1 - 2,
            r1: rect.r1 - 1,
        },
        _ => Rect {
            c0: rect.c0 + 1,
            r0: rect.r0 + 1,
            c1: rect.c1 - 1,
            r1: rect.r1 - 1,
        },
    };
    let outside = outside_area(rect, style).filter(|_| shape != Kind::Swimlane);
    let placeholder = match (shape, outside.is_some() || lines.is_empty()) {
        (Kind::Image, true) => {
            text_marks(&["[image]".to_string()], inner, "center", "middle", true)
        }
        (Kind::Dot(ch), _) => vec![glyph((rect.c0, rect.r0), ch)],
        _ => Vec::new(),
    };
    let label = match (shape, outside) {
        (Kind::Hidden, _) => Vec::new(),
        (_, Some(area)) => text_marks(&wrapped(area), area, align, valign, false),
        (Kind::Dot(_), None) => {
            let right = Rect {
                c0: rect.c0 + 2,
                c1: rect.c0 + 2,
                ..rect
            };
            text_marks(&lines, right, "left", "middle", false)
        }
        (Kind::Box | Kind::Image | Kind::Rhombus | Kind::Outline(_), None) => {
            text_marks(&wrapped(inner), inner, align, valign, true)
        }
        (Kind::Text, None) => {
            let area = Rect {
                c1: (rect.c1 - 1).max(rect.c0),
                r1: (rect.r1 - 1).max(rect.r0),
                ..rect
            };
            // Pin to the anchor row rather than aligning within the rounded rows.
            let area = match anchor_row {
                Some(row) => Rect {
                    r0: row,
                    r1: row,
                    ..area
                },
                None => area,
            };
            text_marks(&wrapped(area), area, align, valign, false)
        }
        (Kind::Brace(_), None) => text_marks(&wrapped(rect), rect, align, valign, false),
        (Kind::Swimlane, None) if lines.is_empty() => Vec::new(),
        (Kind::Swimlane, None) => {
            let title = vec![format!(" {} ", lines.join(" "))];
            let top = Rect {
                c0: rect.c0 + 1,
                c1: rect.c1 - 1,
                r1: rect.r0,
                ..rect
            };
            text_marks(&title, top, "center", "top", true)
        }
    };
    placeholder.into_iter().chain(label).collect()
}

fn edge_end(
    terminal: Option<&str>,
    point: Option<Point>,
    fixed: Option<Point>,
    origin: Point,
    rects: &HashMap<&str, (Rect, Kind)>,
    by_id: &HashMap<&str, &Cell>,
    grid: &Grid,
) -> Option<End> {
    match terminal.and_then(|id| Some((id, *rects.get(id)?))) {
        Some((_, (rect, Kind::Dot(_)))) => Some(End::Point((rect.c0, rect.r0))),
        Some((id, (rect, shape))) => {
            // Re-express a fixed point as a fraction of the grid rectangle, so it lands on the
            // same cell as anything else at that pixel position.
            let terminal_cell = by_id.get(id);
            let px = terminal_cell.and_then(|t| shape_rect(t, by_id));
            let fixed = fixed.zip(px).map(|(fixed, px)| {
                let style = terminal_cell.map(|t| &t.style);
                let (fx, fy) = style.map_or(fixed, |st| turn_point(fixed, st));
                let (gx, gy) = grid.exact((px.x + fx * px.w, px.y + fy * px.h));
                let fraction = |v: f64, lo: i32, hi: i32| match hi > lo {
                    true => (v - f64::from(lo)) / f64::from(hi - lo),
                    false => 0.5,
                };
                (
                    fraction(gx, rect.c0, rect.c1),
                    fraction(gy, rect.r0, rect.r1),
                )
            });
            Some(End::Shape(rect, fixed, shape == Kind::Rhombus))
        }
        None => point.map(|(x, y)| End::Point(to_cell((origin.0 + x, origin.1 + y), grid))),
    }
}

fn constraint_of(style: &Style, prefix: &str) -> Option<Point> {
    Some((
        style.num(&format!("{prefix}X"))?,
        style.num(&format!("{prefix}Y"))?,
    ))
}

fn anchor(end: End) -> (i32, i32) {
    match end {
        End::Shape(rect, ..) => rect.center(),
        End::Point(cell) => cell,
    }
}

/// Direction of the dominant axis from `from` to `to`, measured in drawing pixels (the
/// adaptive grid stretches and squeezes cells, so cell counts would mislead).
fn dominant(from: (i32, i32), to: (i32, i32), grid: &Grid) -> Dir {
    let ((x0, y0), (x1, y1)) = (grid.pixel(from), grid.pixel(to));
    let (dx, dy) = (x1 - x0, y1 - y0);
    match (dx.abs() >= dy.abs(), dx >= 0.0, dy >= 0.0) {
        (true, true, _) => Dir::East,
        (true, false, _) => Dir::West,
        (false, _, true) => Dir::South,
        (false, _, false) => Dir::North,
    }
}

fn side_cell(rect: Rect, side: Dir, along: Option<i32>) -> (i32, i32) {
    let (cx, cy) = rect.center();
    let row = along
        .unwrap_or(cy)
        .clamp(rect.r0 + 1, (rect.r1 - 1).max(rect.r0 + 1));
    let col = along
        .unwrap_or(cx)
        .clamp(rect.c0 + 1, (rect.c1 - 1).max(rect.c0 + 1));
    match side {
        Dir::North => (col, rect.r0),
        Dir::South => (col, rect.r1),
        Dir::East => (rect.c1, row),
        Dir::West => (rect.c0, row),
    }
}

/// Middle of the shared interior span of two ranges, if any.
fn overlap(a: (i32, i32), b: (i32, i32)) -> Option<i32> {
    let lo = a.0.max(b.0) + 1;
    let hi = a.1.min(b.1) - 1;
    (lo <= hi).then_some((lo + hi) / 2)
}

/// A fixed connection point, snapped onto the nearest side when it lies inside the shape.
fn fixed_port(rect: Rect, fx: f64, fy: f64, grid: &Grid) -> ((i32, i32), Dir) {
    let (fx, fy) = (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0));
    let ((left, top), (right, bottom)) = (
        grid.pixel((rect.c0, rect.r0)),
        grid.pixel((rect.c1, rect.r1)),
    );
    let (width, height) = (right - left, bottom - top);
    let side = [
        (fx * width, Dir::West),
        ((1.0 - fx) * width, Dir::East),
        (fy * height, Dir::North),
        ((1.0 - fy) * height, Dir::South),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map_or(Dir::East, |(_, side)| side);
    let col = rect.c0 + (fx * f64::from(rect.c1 - rect.c0)).round() as i32;
    let row = rect.r0 + (fy * f64::from(rect.r1 - rect.r0)).round() as i32;
    let cell = match side {
        Dir::West => (rect.c0, row),
        Dir::East => (rect.c1, row),
        Dir::North => (col, rect.r0),
        Dir::South => (col, rect.r1),
    };
    (cell, side)
}

/// Where an edge leaves (or enters) a shape, and the direction pointing away from it.
/// `other` is the shape at the far end (with its diamond flag) when there are no waypoints.
fn port(
    end: End,
    toward: (i32, i32),
    other: Option<(Rect, bool)>,
    grid: &Grid,
) -> ((i32, i32), Option<Dir>) {
    let (rect, fixed, pointed) = match end {
        End::Point(cell) => return (cell, None),
        End::Shape(rect, fixed, pointed) => (rect, fixed, pointed),
    };
    if let Some((fx, fy)) = fixed {
        let (cell, side) = fixed_port(rect, fx, fy, grid);
        return (cell, Some(side));
    }
    let side = dominant(rect.center(), toward, grid);
    if pointed {
        return (side_cell(rect, side, None), Some(side));
    }
    if let Some((o, o_pointed)) = other {
        let apart_h = o.c0 > rect.c1 || o.c1 < rect.c0;
        let apart_v = o.r0 > rect.r1 || o.r1 < rect.r0;
        // A diamond only connects at its points, so line up with its middle when possible.
        let (o_col, o_row) = o.center();
        let point_row = (o_pointed && (rect.r0 + 1..rect.r1).contains(&o_row)).then_some(o_row);
        let point_col = (o_pointed && (rect.c0 + 1..rect.c1).contains(&o_col)).then_some(o_col);
        let shared_row = point_row.or(overlap((rect.r0, rect.r1), (o.r0, o.r1)));
        let shared_col = point_col.or(overlap((rect.c0, rect.c1), (o.c0, o.c1)));
        if let (true, Some(row)) = (apart_h, shared_row) {
            let side = if o.c0 > rect.c1 { Dir::East } else { Dir::West };
            return (side_cell(rect, side, Some(row)), Some(side));
        }
        if let (true, Some(col)) = (apart_v, shared_col) {
            let side = if o.r0 > rect.r1 {
                Dir::South
            } else {
                Dir::North
            };
            return (side_cell(rect, side, Some(col)), Some(side));
        }
    }
    let (along, lo, hi) = match side.horizontal() {
        true => (toward.1, rect.r0 + 1, rect.r1 - 1),
        false => (toward.0, rect.c0 + 1, rect.c1 - 1),
    };
    let hint = (other.is_none() && (lo..=hi).contains(&along)).then_some(along);
    (side_cell(rect, side, hint), Some(side))
}

/// The position strictly between `from` and `to` closest to their midpoint for which
/// `free` holds; the midpoint itself when none is free.
fn pick_lane(from: i32, to: i32, free: impl Fn(i32) -> bool) -> i32 {
    let (lo, hi) = (from.min(to) + 1, from.max(to) - 1);
    let ideal = (from + to) / 2;
    (0..=(hi - lo).max(0))
        .flat_map(|d| [ideal - d, ideal + d])
        .find(|&m| (lo..=hi).contains(&m) && free(m))
        .unwrap_or(ideal)
}

/// Orthogonal path (every grid cell) from `start` through `waypoints` to `end`. The middle
/// run of a Z-shaped route avoids runs already in `lanes`.
fn route(
    start: (i32, i32),
    start_dir: Option<Dir>,
    waypoints: &[(i32, i32)],
    end: (i32, i32),
    end_dir: Option<Dir>,
    grid: &Grid,
    lanes: &Lanes,
) -> Path {
    let targets: Vec<(i32, i32)> = waypoints.iter().copied().chain([end]).collect();
    let mut horizontal = start_dir
        .unwrap_or_else(|| dominant(start, targets[0], grid))
        .horizontal();
    let mut corners = vec![start];
    for (i, &q) in targets.iter().enumerate() {
        let p = *corners.last().unwrap_or(&start);
        if p.0 == q.0 || p.1 == q.1 {
            horizontal = p.1 == q.1 && p.0 != q.0 || (p == q && horizontal);
            corners.push(q);
            continue;
        }
        let arrive_horizontal = (i + 1 == targets.len())
            .then_some(end_dir)
            .flatten()
            .map(Dir::horizontal);
        let (top, bottom) = (p.1.min(q.1), p.1.max(q.1));
        let (left, right) = (p.0.min(q.0), p.0.max(q.0));
        horizontal = match (horizontal, arrive_horizontal) {
            (true, Some(true)) => {
                let mid = pick_lane(p.0, q.0, |c| {
                    (top..=bottom).all(|r| !lanes.vertical.contains(&(c, r)))
                });
                corners.extend([(mid, p.1), (mid, q.1)]);
                true
            }
            (false, Some(false)) => {
                let mid = pick_lane(p.1, q.1, |r| {
                    (left..=right).all(|c| !lanes.horizontal.contains(&(c, r)))
                });
                corners.extend([(p.0, mid), (q.0, mid)]);
                false
            }
            (true, _) => {
                corners.push((q.0, p.1));
                false
            }
            (false, _) => {
                corners.push((p.0, q.1));
                true
            }
        };
        corners.push(q);
    }
    corners.windows(2).fold(vec![start], |mut cells, pair| {
        let (dx, dy) = Dir::between(pair[0], pair[1]).step();
        let mut at = pair[0];
        while at != pair[1] {
            at = (at.0 + dx, at.1 + dy);
            cells.push(at);
        }
        cells
    })
}

/// Shift a segment between two waypoints by one row (or column) when it would run along a
/// line already drawn in the same direction, towards the side its exact position rounded
/// away from, provided that row is free.
fn nudge_waypoints(waypoints: &[(i32, i32)], exact: &[Point], lanes: &Lanes) -> Vec<(i32, i32)> {
    let mut out = waypoints.to_vec();
    for i in 1..out.len() {
        let (a, b) = (out[i - 1], out[i]);
        let horizontal = a.1 == b.1 && a.0 != b.0;
        let vertical = a.0 == b.0 && a.1 != b.1;
        if !horizontal && !vertical {
            continue;
        }
        let cells = |offset: i32| -> Vec<(i32, i32)> {
            match horizontal {
                true => (a.0.min(b.0)..=a.0.max(b.0))
                    .map(|c| (c, a.1 + offset))
                    .collect(),
                false => (a.1.min(b.1)..=a.1.max(b.1))
                    .map(|r| (a.0 + offset, r))
                    .collect(),
            }
        };
        let used = match horizontal {
            true => &lanes.horizontal,
            false => &lanes.vertical,
        };
        if !cells(0).iter().any(|cell| used.contains(cell)) {
            continue;
        }
        let (rounded, precise) = match horizontal {
            true => (a.1, exact[i - 1].1),
            false => (a.0, exact[i - 1].0),
        };
        let step = if precise < f64::from(rounded) { -1 } else { 1 };
        if cells(step).iter().any(|cell| used.contains(cell)) {
            continue;
        }
        let shift = |p: (i32, i32)| match horizontal {
            true => (p.0, p.1 + step),
            false => (p.0 + step, p.1),
        };
        out[i - 1] = shift(a);
        out[i] = shift(b);
    }
    out
}

/// How draw.io routes an orthogonal edge between two shapes that are apart both ways, with
/// no waypoints or fixed connection points: out of the source's left or right side (whichever
/// faces the target) at its middle row, across to the target's middle column, and into its
/// top or bottom (whichever faces the source).
type Port = ((i32, i32), Option<Dir>);
fn diagonal_ports(source: End, target: End, waypoints: &[(i32, i32)]) -> Option<(Port, Port)> {
    let (End::Shape(from, None, _), End::Shape(to, None, _)) = (source, target) else {
        return None;
    };
    let apart_h = to.c0 > from.c1 || to.c1 < from.c0;
    let apart_v = to.r0 > from.r1 || to.r1 < from.r0;
    if !waypoints.is_empty() || !apart_h || !apart_v {
        return None;
    }
    let out = if to.c0 > from.c1 {
        Dir::East
    } else {
        Dir::West
    };
    let into = if to.r0 > from.r1 {
        Dir::North
    } else {
        Dir::South
    };
    Some((
        (side_cell(from, out, None), Some(out)),
        (side_cell(to, into, None), Some(into)),
    ))
}

/// Slide a port along its side when another line already runs out of that spot, so the two
/// edges don't merge; it stays put when the whole side is busy. Fixed connection points and
/// diamond points never move.
fn spread_port(cell: (i32, i32), dir: Option<Dir>, end: End, lanes: &Lanes) -> (i32, i32) {
    let (End::Shape(rect, None, false), Some(dir)) = (end, dir) else {
        return cell;
    };
    let (dx, dy) = dir.step();
    let used = match dir.horizontal() {
        true => &lanes.horizontal,
        false => &lanes.vertical,
    };
    let busy = |at: (i32, i32)| used.contains(&(at.0 + dx, at.1 + dy));
    if !busy(cell) {
        return cell;
    }
    let (lo, hi) = match dir.horizontal() {
        true => (rect.r0 + 1, rect.r1 - 1),
        false => (rect.c0 + 1, rect.c1 - 1),
    };
    (1..=(hi - lo).max(0))
        .flat_map(|d| [d, -d])
        .map(|d| match dir.horizontal() {
            true => (cell.0, cell.1 + d),
            false => (cell.0 + d, cell.1),
        })
        .filter(|at| (lo..=hi).contains(&if dir.horizontal() { at.1 } else { at.0 }))
        .find(|&at| !busy(at))
        .unwrap_or(cell)
}

/// An end one row (or column) off the port it heads straight into is moved in line with it,
/// so rounding doesn't add a one-cell jog: a loose end freely, a shape's port only along its
/// side. Fixed connection points and diamond points never move; the other end lines up with
/// them instead.
fn line_up(cell: (i32, i32), end: End, port_cell: (i32, i32), port_dir: Option<Dir>) -> (i32, i32) {
    let on_side = |rect: Rect, horizontal: bool| match horizontal {
        true => {
            (cell.0 == rect.c0 || cell.0 == rect.c1)
                && (rect.r0 + 1..rect.r1).contains(&port_cell.1)
        }
        false => {
            (cell.1 == rect.r0 || cell.1 == rect.r1)
                && (rect.c0 + 1..rect.c1).contains(&port_cell.0)
        }
    };
    match (end, port_dir) {
        (End::Shape(rect, None, false), Some(dir))
            if dir.horizontal() && (cell.1 - port_cell.1).abs() == 1 && on_side(rect, true) =>
        {
            (cell.0, port_cell.1)
        }
        (End::Shape(rect, None, false), Some(dir))
            if !dir.horizontal() && (cell.0 - port_cell.0).abs() == 1 && on_side(rect, false) =>
        {
            (port_cell.0, cell.1)
        }
        (End::Point(_), Some(dir)) if dir.horizontal() && (cell.1 - port_cell.1).abs() == 1 => {
            (cell.0, port_cell.1)
        }
        (End::Point(_), Some(dir)) if !dir.horizontal() && (cell.0 - port_cell.0).abs() == 1 => {
            (port_cell.0, cell.1)
        }
        _ => cell,
    }
}

/// The routed path of an edge plus its line and arrowhead marks.
fn edge_marks(
    edge: &Cell,
    by_id: &HashMap<&str, &Cell>,
    rects: &HashMap<&str, (Rect, Kind)>,
    box_borders: &HashSet<(i32, i32)>,
    grid: &Grid,
    lanes: &Lanes,
) -> Option<(Path, Vec<Mark>)> {
    let geometry = edge.geometry.clone().unwrap_or_default();
    let origin = edge_origin(edge, by_id);
    let style = &edge.style;
    let source = edge_end(
        edge.source.as_deref(),
        geometry.source_point,
        constraint_of(style, "exit"),
        origin,
        rects,
        by_id,
        grid,
    )?;
    let target = edge_end(
        edge.target.as_deref(),
        geometry.target_point,
        constraint_of(style, "entry"),
        origin,
        rects,
        by_id,
        grid,
    )?;
    // Waypoints in fractional grid units, so a nudge can follow the rounding direction.
    let exact: Vec<Point> = geometry
        .points
        .iter()
        .map(|&(x, y)| grid.exact((origin.0 + x, origin.1 + y)))
        .collect();
    let snapped: Vec<(i32, i32)> = geometry
        .points
        .iter()
        .map(|&(x, y)| to_cell((origin.0 + x, origin.1 + y), grid))
        .collect();
    let waypoints = nudge_waypoints(&snapped, &exact, lanes);

    let shape_of = |end: End| match end {
        End::Shape(rect, _, pointed) => Some((rect, pointed)),
        End::Point(_) => None,
    };
    let (source_other, target_other) = match waypoints.is_empty() {
        true => (shape_of(target), shape_of(source)),
        false => (None, None),
    };
    let ((start, start_dir), (finish, finish_dir)) =
        match diagonal_ports(source, target, &waypoints) {
            // draw.io's own route, which may overlap other edges just as it does there.
            Some(ports) => ports,
            None => {
                let first = waypoints.first().copied().unwrap_or(anchor(target));
                let last = waypoints.last().copied().unwrap_or(anchor(source));
                let (start, start_dir) = port(source, first, source_other, grid);
                let (finish, finish_dir) = port(target, last, target_other, grid);
                let (start, finish) = match waypoints.is_empty() {
                    true => {
                        let start = line_up(start, source, finish, finish_dir);
                        (start, line_up(finish, target, start, start_dir))
                    }
                    false => (start, finish),
                };
                // A straight edge keeps its ports; otherwise each slides off a spot in use.
                let straight = start.0 == finish.0 || start.1 == finish.1;
                let (start, finish) = match straight {
                    true => (start, finish),
                    false => (
                        spread_port(start, start_dir, source, lanes),
                        spread_port(finish, finish_dir, target, lanes),
                    ),
                };
                ((start, start_dir), (finish, finish_dir))
            }
        };
    let path = route(
        start, start_dir, &waypoints, finish, finish_dir, grid, lanes,
    );
    if path.len() < 2 {
        return None;
    }

    let link = style.is_shape("link");
    let end_arrow = !link && style.get("endArrow") != Some("none");
    let start_arrow = !link && style.get("startArrow").is_some_and(|a| a != "none");
    // Arrowheads sit outside a shape's border, including for loose ends drawn onto one.
    let at_border =
        |end: End, cell: (i32, i32)| matches!(end, End::Shape(..)) || box_borders.contains(&cell);
    let trim_start = start_arrow && at_border(source, path[0]) && path.len() > 2;
    let trim_end = end_arrow
        && at_border(target, path[path.len() - 1])
        && path.len() - usize::from(trim_start) > 2;
    let drawn = &path[usize::from(trim_start)..path.len() - usize::from(trim_end)];

    let lstyle = line_style(style);
    let lines = drawn.windows(2).flat_map(|pair| {
        let dir = Dir::between(pair[0], pair[1]);
        [
            line(pair[0], dir.bit(), lstyle),
            line(pair[1], dir.opposite().bit(), lstyle),
        ]
    });
    let arrows = [
        end_arrow.then(|| {
            let n = drawn.len();
            glyph(
                drawn[n - 1],
                Dir::between(drawn[n - 2], drawn[n - 1]).arrow(),
            )
        }),
        start_arrow.then(|| glyph(drawn[0], Dir::between(drawn[1], drawn[0]).arrow())),
    ];
    let marks = lines.chain(arrows.into_iter().flatten()).collect();
    Some((path, marks))
}

/// Grid cell of a label on an edge: `x` (-1..1) positions it along the path, `y` shifts it
/// perpendicular to the local segment and `offset` shifts it by pixels, as in draw.io.
fn label_cell(path: &[(i32, i32)], geometry: &Geometry, scale: Scale) -> (i32, i32) {
    let t = (geometry.x.clamp(-1.0, 1.0) + 1.0) / 2.0;
    let index = (t * (path.len() - 1) as f64).round() as usize;
    let (col, row) = path[index];
    let (prev, next) = (
        path[index.saturating_sub(1)],
        path[(index + 1).min(path.len() - 1)],
    );
    let (dx, dy) = Dir::between(prev, next).step();
    let (ox, oy) = geometry.offset.unwrap_or((0.0, 0.0));
    let shift_x = f64::from(dy) * geometry.y + ox;
    let shift_y = -f64::from(dx) * geometry.y + oy;
    (
        col + (shift_x / scale.col_width).round() as i32,
        row + (shift_y / scale.row_height).round() as i32,
    )
}

/// Text attached to an edge, the cell draw.io would centre it on, and the edge's path.
struct EdgeLabel<'a> {
    z: usize,
    lines: Vec<String>,
    at: (i32, i32),
    path: &'a [(i32, i32)],
}

/// The edge's own label and any child label cells along it.
fn edge_labels<'a>(
    edge: &Cell,
    path: &'a [(i32, i32)],
    cells: &[Cell],
    paint: &HashMap<&str, usize>,
    scale: Scale,
    math: bool,
) -> Vec<EdgeLabel<'a>> {
    let children = cells
        .iter()
        .filter(|c| c.vertex && c.visible && c.parent.as_deref() == Some(edge.id.as_str()));
    std::iter::once(edge)
        .chain(children)
        .map(|cell| {
            let geometry = cell.geometry.clone().unwrap_or_default();
            EdgeLabel {
                z: paint.get(cell.id.as_str()).copied().unwrap_or(0),
                lines: label_lines(&cell.value, cell.style.flag("html"), math),
                at: label_cell(path, &geometry, scale),
                path,
            }
        })
        .filter(|label| !label.lines.is_empty())
        .collect()
}

/// A label centred on `at`, padded with a space each side when it sits on its own line.
fn label_marks(label: &EdgeLabel, at: (i32, i32)) -> Vec<Mark> {
    let on_line = label.path.contains(&at);
    let lines: Vec<String> = label
        .lines
        .iter()
        .map(|l| match on_line {
            true => format!(" {l} "),
            false => l.clone(),
        })
        .collect();
    let area = Rect {
        c0: at.0,
        r0: at.1,
        c1: at.0,
        r1: at.1,
    };
    text_marks(&lines, area, "center", "middle", false)
}

/// Nudge each free-text label to the nearest spot (one column sideways, or up to two rows up
/// or down) where it covers no cell in `taken` (box borders, shape text, earlier labels);
/// it stays put when there is none. Returns the marks and the cells now taken.
fn place_texts(
    texts: &[(usize, Vec<Mark>)],
    taken: HashSet<(i32, i32)>,
) -> (Layered, HashSet<(i32, i32)>) {
    const NUDGES: [(i32, i32); 7] = [(0, 0), (1, 0), (-1, 0), (0, -1), (0, 1), (0, -2), (0, 2)];
    texts.iter().fold(
        (Vec::new(), taken),
        |(mut out, mut used), (depth, marks)| {
            let options = NUDGES.map(|(dx, dy)| {
                marks
                    .iter()
                    .map(|m| match *m {
                        Mark::Glyph { col, row, ch } => Mark::Glyph {
                            col: col + dx,
                            row: row + dy,
                            ch,
                        },
                        ref line => line.clone(),
                    })
                    .collect::<Vec<_>>()
            });
            let chosen = options
                .iter()
                .find(|option| option.iter().all(|m| !used.contains(&m.pos())))
                .unwrap_or(&options[0])
                .clone();
            used.extend(chosen.iter().map(Mark::pos));
            out.extend(chosen.into_iter().map(|m| (*depth, m)));
            (out, used)
        },
    )
}

/// Place each label at the first of a few nearby spots (a column either side, then up to two
/// rows up or down) where it covers no cell in `taken` (box borders, shape text, arrowheads,
/// earlier labels) and isn't inside a shape painted over it; where it is when none is free.
/// Placed labels are never hidden.
fn place_labels(
    labels: &[EdgeLabel],
    taken: HashSet<(i32, i32)>,
    cover: &HashMap<(i32, i32), Cover>,
) -> Vec<(usize, Mark)> {
    let (marks, _) = labels
        .iter()
        .fold((Vec::new(), taken), |(mut marks, mut used), label| {
            let candidates = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1), (0, -2), (0, 2)]
                .map(|(dx, dy)| label_marks(label, (label.at.0 + dx, label.at.1 + dy)));
            let chosen = candidates
                .iter()
                .find(|option| {
                    option.iter().all(|m| {
                        let hidden = cover
                            .get(&m.pos())
                            .is_some_and(|top| top.inside && top.z > label.z);
                        !used.contains(&m.pos()) && !hidden
                    })
                })
                .unwrap_or(&candidates[0])
                .clone();
            used.extend(chosen.iter().map(Mark::pos));
            // Labels are drawn whole: one that found no free spot overlaps rather than being
            // cut in half by a shape.
            marks.extend(chosen.into_iter().map(|m| (usize::MAX, m)));
            (marks, used)
        });
    marks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render;

    const SCALE: Scale = Scale {
        col_width: 10.0,
        row_height: 20.0,
    };

    const FIXED: Options = Options {
        scale: SCALE,
        adaptive: false,
        all_layers: false,
    };

    fn rect(c0: i32, r0: i32, c1: i32, r1: i32) -> Rect {
        Rect { c0, r0, c1, r1 }
    }

    fn plain_route(
        start: (i32, i32),
        start_dir: Option<Dir>,
        waypoints: &[(i32, i32)],
        end: (i32, i32),
        end_dir: Option<Dir>,
    ) -> Path {
        route(
            start,
            start_dir,
            waypoints,
            end,
            end_dir,
            &Grid::uniform(SCALE),
            &Lanes::default(),
        )
    }

    #[test]
    fn straight_route() {
        let path = plain_route((0, 0), Some(Dir::East), &[], (3, 0), Some(Dir::West));
        assert_eq!(path, vec![(0, 0), (1, 0), (2, 0), (3, 0)]);
    }

    #[test]
    fn z_route() {
        let path = plain_route((0, 0), Some(Dir::East), &[], (4, 2), Some(Dir::West));
        assert_eq!(
            path,
            vec![(0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (3, 2), (4, 2)]
        );
    }

    #[test]
    fn z_route_avoids_used_lane() {
        let lanes = Lanes::default().with_path(&[(2, -1), (2, 0), (2, 1), (2, 2), (2, 3)]);
        let path = route(
            (0, 0),
            Some(Dir::East),
            &[],
            (5, 2),
            Some(Dir::West),
            &Grid::uniform(SCALE),
            &lanes,
        );
        assert_eq!(
            path,
            vec![
                (0, 0),
                (1, 0),
                (1, 1),
                (1, 2),
                (2, 2),
                (3, 2),
                (4, 2),
                (5, 2)
            ]
        );
    }

    #[test]
    fn l_route() {
        let path = plain_route((0, 0), Some(Dir::East), &[], (2, 2), Some(Dir::North));
        assert_eq!(path, vec![(0, 0), (1, 0), (2, 0), (2, 1), (2, 2)]);
    }

    #[test]
    fn waypoint_route() {
        let path = plain_route((0, 0), Some(Dir::South), &[(0, 2), (2, 2)], (2, 0), None);
        assert_eq!(
            path,
            vec![(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)]
        );
    }

    #[test]
    fn ports_use_overlap() {
        let a = rect(0, 0, 4, 4);
        let b = rect(10, 2, 14, 8);
        let (cell, dir) = port(
            End::Shape(a, None, false),
            b.center(),
            Some((b, false)),
            &Grid::uniform(SCALE),
        );
        assert_eq!((cell, dir), ((4, 3), Some(Dir::East)));
        // Facing a diamond, aim at its middle row (3) instead of the overlap's middle (2).
        let d = rect(10, 0, 14, 6);
        let (cell, _) = port(
            End::Shape(a, None, false),
            d.center(),
            Some((d, false)),
            &Grid::uniform(SCALE),
        );
        assert_eq!(cell, (4, 2));
        let (cell, dir) = port(
            End::Shape(a, None, false),
            d.center(),
            Some((d, true)),
            &Grid::uniform(SCALE),
        );
        assert_eq!((cell, dir), ((4, 3), Some(Dir::East)));
    }

    #[test]
    fn busy_ports_slide_along_the_side() {
        let side = rect(0, 0, 4, 6);
        let lanes = Lanes::default().with_path(&[(4, 3), (5, 3), (6, 3)]);
        let end = End::Shape(side, None, false);
        assert_eq!(spread_port((4, 3), Some(Dir::East), end, &lanes), (4, 4));
        assert_eq!(spread_port((4, 2), Some(Dir::East), end, &lanes), (4, 2));
        // Fixed points stay put.
        let fixed = End::Shape(side, Some((1.0, 0.5)), false);
        assert_eq!(spread_port((4, 3), Some(Dir::East), fixed, &lanes), (4, 3));
    }

    #[test]
    fn diagonal_edges_route_like_drawio() {
        let a = rect(0, 0, 10, 4);
        let below_right = rect(20, 10, 30, 14);
        let ((start, out), (finish, into)) = diagonal_ports(
            End::Shape(a, None, false),
            End::Shape(below_right, None, false),
            &[],
        )
        .unwrap();
        // Out of the right side at the middle row, into the top at the middle column.
        assert_eq!(
            (start, out, finish, into),
            ((10, 2), Some(Dir::East), (25, 10), Some(Dir::North))
        );
        let ((start, out), (finish, into)) = diagonal_ports(
            End::Shape(below_right, None, false),
            End::Shape(a, None, false),
            &[],
        )
        .unwrap();
        assert_eq!(
            (start, out, finish, into),
            ((20, 12), Some(Dir::West), (5, 4), Some(Dir::South))
        );
        // Only when apart both ways, with no waypoints or fixed points.
        let beside = rect(20, 0, 30, 4);
        let shape = |r| End::Shape(r, None, false);
        assert!(diagonal_ports(shape(a), shape(beside), &[]).is_none());
        assert!(diagonal_ports(shape(a), shape(below_right), &[(15, 2)]).is_none());
        let fixed = End::Shape(a, Some((1.0, 0.5)), false);
        assert!(diagonal_ports(fixed, shape(below_right), &[]).is_none());
    }

    #[test]
    fn grid_pixels_invert_cells() {
        let axis = Axis::adaptive(14.0, &[0.0, 10.0, 280.0], &[]);
        for px in [0.0, 10.0, 280.0] {
            assert_eq!(axis.pixel(axis.exact(px)), px);
        }
        assert_eq!(axis.pixel(f64::from(axis.cell(280.0)) + 2.0), 308.0);
        assert_eq!(Axis::uniform(7.0).pixel(3.0), 21.0);
    }

    #[test]
    fn interior_fixed_port_snaps_to_nearest_side() {
        let r = rect(0, 0, 10, 4);
        // 0.456 across, 0.81 down: closest to the bottom side.
        assert_eq!(
            fixed_port(r, 0.456, 0.81, &Grid::uniform(SCALE)),
            ((5, 4), Dir::South)
        );
        assert_eq!(
            fixed_port(r, 0.1, 0.5, &Grid::uniform(SCALE)),
            ((0, 2), Dir::West)
        );
        assert_eq!(
            fixed_port(r, 1.0, 0.5, &Grid::uniform(SCALE)),
            ((10, 2), Dir::East)
        );
    }

    #[test]
    fn diamond_ports_use_points() {
        let d = rect(0, 0, 10, 4);
        let (cell, dir) = port(
            End::Shape(d, None, true),
            (30, 3),
            None,
            &Grid::uniform(SCALE),
        );
        assert_eq!((cell, dir), ((10, 2), Some(Dir::East)));
    }

    #[test]
    fn label_offsets() {
        let path: Path = (0..=10).map(|c| (c, 5)).collect();
        let geometry = Geometry {
            x: -0.2,
            offset: Some((20.0, -40.0)),
            ..Geometry::default()
        };
        assert_eq!(label_cell(&path, &geometry, SCALE), (6, 3));
        let below = Geometry {
            y: -20.0,
            ..Geometry::default()
        };
        assert_eq!(label_cell(&path, &below, SCALE), (5, 6));
    }

    #[test]
    fn labels_move_off_taken_cells() {
        let path: Path = (0..=6).map(|c| (c, 2)).collect();
        let label = EdgeLabel {
            z: 0,
            lines: vec!["ab".to_string()],
            at: (3, 2),
            path: &path,
        };
        let free: Vec<Mark> = place_labels(
            std::slice::from_ref(&label),
            HashSet::new(),
            &HashMap::new(),
        )
        .into_iter()
        .map(|(_, m)| m)
        .collect();
        assert_eq!(render(&free), " ab\n");
        let blocked: HashSet<(i32, i32)> = [(3, 2), (3, 1)].into_iter().collect();
        let moved = place_labels(std::slice::from_ref(&label), blocked, &HashMap::new());
        assert!(moved.iter().all(|(_, m)| m.pos().1 == 3), "{moved:?}");
    }

    #[test]
    fn tiny_shapes_become_glyphs() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" style="ellipse;" vertex="1" parent="1"><mxGeometry x="16" y="16" width="7" height="7" as="geometry"/></mxCell>
            <mxCell id="b" style="ellipse;" vertex="1" parent="1"><mxGeometry x="26" y="16" width="7" height="7" as="geometry"/></mxCell>
            <mxCell id="c" style="rounded=0;" vertex="1" parent="1"><mxGeometry x="46" y="16" width="5" height="5" as="geometry"/></mxCell>
            <mxCell id="e" style="endArrow=none;" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="0" y="20" as="sourcePoint"/><mxPoint x="60" y="20" as="targetPoint"/></mxGeometry></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        assert_eq!(render(&layout(&cells, false, FIXED)), "──●●─■─\n");
    }

    #[test]
    fn loose_arrows_stop_at_box_borders() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="b" style="" vertex="1" parent="1"><mxGeometry x="50" y="0" width="30" height="40" as="geometry"/></mxCell>
            <mxCell id="in" style="" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="0" y="20" as="sourcePoint"/><mxPoint x="50" y="20" as="targetPoint"/></mxGeometry></mxCell>
            <mxCell id="out" style="endArrow=none;startArrow=classic;" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="80" y="20" as="sourcePoint"/><mxPoint x="120" y="20" as="targetPoint"/></mxGeometry></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        assert_eq!(
            render(&layout(&cells, false, FIXED)),
            "     ┌──┐\n────▶│  │◀───\n     └──┘\n"
        );
    }

    #[test]
    fn opaque_boxes_hide_what_is_behind_them() {
        let model = |fill: &str| {
            format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="e" style="endArrow=none;" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="0" y="20" as="sourcePoint"/><mxPoint x="90" y="20" as="targetPoint"/></mxGeometry></mxCell>
            <mxCell id="b" style="{fill}" vertex="1" parent="1"><mxGeometry x="30" y="0" width="30" height="40" as="geometry"/></mxCell>
            <mxCell id="2" parent="0" visible="0"/>
            <mxCell id="h" value="hidden" style="text;" vertex="1" parent="2"><mxGeometry x="0" y="60" width="60" height="20" as="geometry"/></mxCell>
        </root></mxGraphModel>"#
            )
        };
        let draw = |fill: &str| {
            let cells = crate::parse::parse_cells(&model(fill)).unwrap();
            render(&layout(&cells, false, FIXED))
        };
        // Line drawn first, then a filled box on top: the line goes behind the box.
        assert_eq!(draw(""), "   ┌──┐\n───┤  ├───\n   └──┘\n");
        // A semi-transparent box lets it show through.
        assert_eq!(draw("opacity=70;"), "   ┌──┐\n───┼──┼───\n   └──┘\n");
        // The hidden layer's text only appears when hidden layers are requested.
        let cells = crate::parse::parse_cells(&model("")).unwrap();
        assert!(
            render(&layout(
                &cells,
                false,
                Options {
                    all_layers: true,
                    ..FIXED
                },
            ))
            .contains("hidden")
        );
        // A transparent box lets the line show through.
        assert_eq!(draw("fillColor=none;"), "   ┌──┐\n───┼──┼───\n   └──┘\n");
    }

    #[test]
    fn stacked_thin_boxes_keep_their_labels() {
        // One-row boxes overlap once grown to three rows; none has a real inside, so none
        // hides the label of the one before it.
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="AA" style="" vertex="1" parent="1"><mxGeometry x="0" y="0" width="60" height="20" as="geometry"/></mxCell>
            <mxCell id="b" value="BB" style="" vertex="1" parent="1"><mxGeometry x="0" y="20" width="60" height="20" as="geometry"/></mxCell>
            <mxCell id="c" value="CC" style="" vertex="1" parent="1"><mxGeometry x="0" y="40" width="60" height="20" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        let text = render(&layout(&cells, false, FIXED));
        assert!(
            text.contains("AA") && text.contains("BB") && text.contains("CC"),
            "{text}"
        );
    }

    #[test]
    fn adjoining_boxes_still_join() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" style="" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="b" style="" vertex="1" parent="1"><mxGeometry x="40" y="0" width="40" height="40" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        assert_eq!(
            render(&layout(&cells, false, FIXED)),
            "┌───┬───┐\n│   │   │\n└───┴───┘\n"
        );
    }

    #[test]
    fn adaptive_axis_separates_close_coordinates() {
        // 10px apart at 14px per cell: distinct cells; 3px apart: one cell.
        let axis = Axis::adaptive(14.0, &[1000.0, 1003.0, 1010.0, 1024.0], &[]);
        assert_eq!(axis.cell(1000.0), axis.cell(1003.0));
        assert_eq!(axis.cell(1010.0), axis.cell(1000.0) + 1);
        assert_eq!(axis.cell(1024.0), axis.cell(1000.0) + 2);
        // Halfway between two stops interpolates; beyond them it is `unit` per cell.
        assert_eq!(axis.exact(1017.0), axis.exact(1010.0) + 0.5);
        assert_eq!(axis.exact(1052.0), axis.exact(1024.0) + 2.0);
    }

    #[test]
    fn adaptive_axis_compresses_gaps_and_honours_spans() {
        // 280px is 20 cells at 14px; compressed to 3 + 18/2 = 12.
        let axis = Axis::adaptive(14.0, &[0.0, 280.0], &[]);
        assert_eq!(axis.cell(280.0) - axis.cell(0.0), 12);
        // A span can demand more room than the pixels give.
        let roomy = Axis::adaptive(14.0, &[0.0, 14.0, 28.0], &[(0.0, 28.0, 5)]);
        assert_eq!(roomy.cell(28.0) - roomy.cell(0.0), 5);
    }

    #[test]
    fn adaptive_grid_keeps_close_lines_apart() {
        // Two loose lines 10px apart share a row at 14px per row with a fixed grid.
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" style="endArrow=none;" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="0" y="890" as="sourcePoint"/><mxPoint x="70" y="890" as="targetPoint"/></mxGeometry></mxCell>
            <mxCell id="b" style="endArrow=none;" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="0" y="900" as="sourcePoint"/><mxPoint x="70" y="900" as="targetPoint"/></mxGeometry></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        let unit = Scale {
            col_width: 7.0,
            row_height: 14.0,
        };
        let draw = |adaptive: bool| {
            let options = Options {
                scale: unit,
                adaptive,
                all_layers: false,
            };
            render(&layout(&cells, false, options))
        };
        assert_eq!(draw(false).lines().count(), 1);
        // 70px is 10 cells, compressed to 3 + 8/2.
        assert_eq!(draw(true), "────────\n────────\n");
    }

    #[test]
    fn adaptive_grid_fits_labels() {
        // A 40px-wide box can't hold "Controller" at 7px per column; the grid widens it.
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="Controller" style="whiteSpace=wrap;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="30" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        let options = Options {
            scale: Scale {
                col_width: 7.0,
                row_height: 14.0,
            },
            adaptive: true,
            all_layers: false,
        };
        assert_eq!(
            render(&layout(&cells, false, options)),
            "┌──────────┐\n│Controller│\n└──────────┘\n"
        );
    }

    #[test]
    fn paint_order_is_depth_first() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="2" parent="0"/>
            <mxCell id="top" vertex="1" parent="2"/>
            <mxCell id="bottom" vertex="1" parent="1"/>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        let order = paint_order(&cells);
        assert!(order["bottom"] < order["2"] && order["2"] < order["top"]);
    }

    #[test]
    fn dots_snap_onto_touching_line() {
        let lines: HashSet<(i32, i32)> = (0..10).map(|c| (c, 4)).collect();
        // Spans y 63..70 with rows of 20px: centre row 3, bottom touches row 4 (y=70 -> 3.5).
        let px = PxRect {
            x: 40.0,
            y: 63.0,
            w: 7.0,
            h: 7.0,
        };
        let dot = rect(4, 3, 4, 3);
        assert_eq!(
            snap_dot(dot, px, &lines, &Grid::uniform(SCALE)),
            rect(4, 4, 4, 4)
        );
        assert_eq!(
            snap_dot(dot, px, &HashSet::new(), &Grid::uniform(SCALE)),
            dot
        );
    }

    #[test]
    fn loose_end_lines_up_with_port() {
        let loose = End::Point((0, 3));
        assert_eq!(line_up((0, 3), loose, (8, 4), Some(Dir::West)), (0, 4));
        assert_eq!(line_up((0, 2), loose, (8, 4), Some(Dir::West)), (0, 2));
        // A shape's port slides along its side into line, but not past its corners.
        let attached = End::Shape(rect(0, 0, 2, 6), None, false);
        assert_eq!(line_up((2, 3), attached, (8, 4), Some(Dir::West)), (2, 4));
        assert_eq!(line_up((2, 5), attached, (8, 6), Some(Dir::West)), (2, 5));
        // A diamond's point never moves.
        let diamond = End::Shape(rect(0, 0, 2, 6), None, true);
        assert_eq!(line_up((2, 3), diamond, (8, 4), Some(Dir::West)), (2, 3));
        // Nor does a fixed connection point: the other end comes to it instead.
        let fixed = End::Shape(rect(0, 0, 2, 6), Some((1.0, 0.75)), false);
        assert_eq!(line_up((2, 5), fixed, (8, 4), Some(Dir::West)), (2, 5));
        let target = End::Shape(rect(8, 0, 12, 6), None, false);
        assert_eq!(line_up((8, 4), target, (2, 5), Some(Dir::East)), (8, 5));
    }

    #[test]
    fn free_text_centres_on_pixel_middle() {
        // A 30px-tall label centred at y=46 sits on row 2 (46/20 = 2.3), level with a line
        // at y=46, although its rounded rows (1..2) would centre it on row 1.
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="t" value="label" style="text;align=left;verticalAlign=middle;" vertex="1" parent="1"><mxGeometry x="60" y="31" width="60" height="30" as="geometry"/></mxCell>
            <mxCell id="e" edge="1" parent="1"><mxGeometry relative="1" as="geometry">
              <mxPoint x="0" y="46" as="sourcePoint"/><mxPoint x="40" y="46" as="targetPoint"/></mxGeometry></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        assert_eq!(render(&layout(&cells, false, FIXED)), "────▶ label\n");
    }

    #[test]
    fn waypoint_segments_move_off_used_rows() {
        let lanes = Lanes::default().with_path(&(0..=10).map(|c| (c, 4)).collect::<Vec<_>>());
        let snapped = [(2, 4), (8, 4)];
        // 4.3 rounded down to 4, so the segment moves down; 3.7 rounded up, so it moves up.
        let below = [(2.0, 4.3), (8.0, 4.3)];
        assert_eq!(
            nudge_waypoints(&snapped, &below, &lanes),
            vec![(2, 5), (8, 5)]
        );
        let above = [(2.0, 3.7), (8.0, 3.7)];
        assert_eq!(
            nudge_waypoints(&snapped, &above, &lanes),
            vec![(2, 3), (8, 3)]
        );
        // A free row is left alone.
        let free = [(2, 6), (8, 6)];
        assert_eq!(nudge_waypoints(&free, &below, &lanes), free.to_vec());
    }

    #[test]
    fn tables_draw_their_grid() {
        let model = |table_style: &str| {
            format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="t" style="shape=table;{table_style}" vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="80" as="geometry"/></mxCell>
            <mxCell id="r1" style="shape=tableRow;top=0;left=0;bottom=0;right=0;" vertex="1" parent="t"><mxGeometry x="0" y="0" width="80" height="40" as="geometry"/></mxCell>
            <mxCell id="a" value="a" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;" vertex="1" parent="r1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="b" value="b" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;" vertex="1" parent="r1"><mxGeometry x="40" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="r2" style="shape=tableRow;top=0;left=0;bottom=0;right=0;" vertex="1" parent="t"><mxGeometry x="0" y="40" width="80" height="40" as="geometry"/></mxCell>
            <mxCell id="c" value="c" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;" vertex="1" parent="r2"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="d" value="d" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;" vertex="1" parent="r2"><mxGeometry x="40" y="0" width="40" height="40" as="geometry"/></mxCell>
        </root></mxGraphModel>"#
            )
        };
        let draw = |table_style: &str| {
            let cells = crate::parse::parse_cells(&model(table_style)).unwrap();
            render(&layout(&cells, false, FIXED))
        };
        assert_eq!(
            draw(""),
            "┌───┬───┐\n│ a │ b │\n├───┼───┤\n│ c │ d │\n└───┴───┘\n"
        );
        // Without column lines, only rows are separated.
        assert_eq!(
            draw("columnLines=0;"),
            "┌───────┐\n│ a   b │\n├───────┤\n│ c   d │\n└───────┘\n"
        );
    }

    #[test]
    fn outside_label_area() {
        let style = Style::parse("verticalLabelPosition=bottom;labelPosition=right;");
        assert_eq!(
            outside_area(rect(0, 0, 4, 2), &style),
            Some(rect(5, 3, 9, 5))
        );
        assert_eq!(outside_area(rect(0, 0, 4, 2), &Style::default()), None);
    }

    fn cell_with(value: &str, style: &str, geometry: (f64, f64, f64, f64)) -> Cell {
        Cell {
            id: "c".into(),
            value: value.into(),
            style: Style::parse(style),
            vertex: true,
            visible: true,
            geometry: Some(Geometry {
                x: geometry.0,
                y: geometry.1,
                width: geometry.2,
                height: geometry.3,
                ..Geometry::default()
            }),
            ..Cell::default()
        }
    }

    #[test]
    fn quarter_turns_and_points() {
        let turn = |r: &str| quarter_turn(&Style::parse(&format!("rotation={r};")));
        assert_eq!(
            [
                turn("90"),
                turn("-90"),
                turn("270"),
                turn("-270"),
                turn("180"),
                turn("45")
            ],
            [1, -1, -1, 1, 0, 0]
        );
        assert_eq!(quarter_turn(&Style::default()), 0);
        // The right-hand midpoint of a shape turned clockwise ends up at the bottom.
        let clockwise = Style::parse("rotation=90;");
        assert_eq!(turn_point((1.0, 0.5), &clockwise), (0.5, 1.0));
        assert_eq!(turn_point((0.5, 0.0), &clockwise), (1.0, 0.5));
        let anticlockwise = Style::parse("rotation=-90;");
        assert_eq!(turn_point((1.0, 0.5), &anticlockwise), (0.5, 0.0));
        assert_eq!(turn_point((0.3, 0.7), &Style::default()), (0.3, 0.7));
    }

    #[test]
    fn shape_rect_swaps_turned_shapes_but_not_text() {
        let by_id = HashMap::new();
        let tall = cell_with("", "rotation=-90;", (100.0, 0.0, 20.0, 100.0));
        let turned = shape_rect(&tall, &by_id).unwrap();
        assert_eq!(
            (turned.x, turned.y, turned.w, turned.h),
            (60.0, 40.0, 100.0, 20.0)
        );
        let text = cell_with("t", "text;rotation=-90;", (100.0, 0.0, 20.0, 100.0));
        assert_eq!(shape_rect(&text, &by_id).unwrap().w, 20.0);
    }

    #[test]
    fn font_sizes() {
        let plain = cell_with("x", "", (0.0, 0.0, 1.0, 1.0));
        assert_eq!(font_size(&plain), 12.0);
        let styled = cell_with("x", "fontSize=9;", (0.0, 0.0, 1.0, 1.0));
        assert_eq!(font_size(&styled), 9.0);
        let inline = cell_with(
            r#"<span style="font-size: 6px">a</span><font style="font-size:8px">b</font>"#,
            "fontSize=20;",
            (0.0, 0.0, 1.0, 1.0),
        );
        assert_eq!(font_size(&inline), 8.0);
        let em = cell_with(
            r#"<span style="font-size: 2em">a</span>"#,
            "",
            (0.0, 0.0, 1.0, 1.0),
        );
        assert_eq!(font_size(&em), 12.0);
    }

    #[test]
    fn text_anchors_follow_alignment() {
        let px = PxRect {
            x: 0.0,
            y: 100.0,
            w: 50.0,
            h: 40.0,
        };
        let anchor = |style: &str| text_anchor(&cell_with("t", style, (0.0, 0.0, 0.0, 0.0)), px);
        assert_eq!(anchor("text;verticalAlign=top;"), 100.0 + 7.2);
        assert_eq!(anchor("text;verticalAlign=bottom;"), 140.0 - 7.2);
        assert_eq!(anchor("text;"), 120.0);
        // A box shorter than a line anchors at its middle.
        let short = PxRect { h: 10.0, ..px };
        let top = text_anchor(
            &cell_with("t", "verticalAlign=top;", (0.0, 0.0, 0.0, 0.0)),
            short,
        );
        assert_eq!(top, 105.0);
    }

    #[test]
    fn gaps_compress() {
        assert_eq!(
            [gap(1.0, 14.0), gap(14.0, 14.0), gap(42.0, 14.0)],
            [1, 1, 3]
        );
        assert_eq!(
            [gap(56.0, 14.0), gap(84.0, 14.0), gap(280.0, 14.0)],
            [4, 5, 12]
        );
    }

    #[test]
    fn uniform_axis_is_division() {
        let axis = Axis::uniform(10.0);
        assert_eq!(
            (axis.cell(14.0), axis.cell(15.0), axis.cell(-6.0)),
            (1, 2, -1)
        );
        assert_eq!(axis.exact(25.0), 2.5);
        let empty = Axis::adaptive(10.0, &[], &[]);
        assert_eq!(empty.cell(35.0), 4);
    }

    #[test]
    fn braces_point_their_tip() {
        let draw = |tip: Dir, r: Rect| {
            render(&brace_lines(
                r,
                tip,
                LineStyle {
                    rounded: true,
                    ..LineStyle::default()
                },
            ))
        };
        assert_eq!(draw(Dir::West, rect(1, 0, 1, 4)), " ╭\n │\n─┤\n │\n ╰\n");
        assert_eq!(draw(Dir::East, rect(0, 0, 0, 4)), "╮\n│\n├─\n│\n╯\n");
        assert_eq!(draw(Dir::North, rect(0, 1, 4, 1)), "  │\n╭─┴─╮\n");
        assert_eq!(draw(Dir::South, rect(0, 0, 4, 0)), "╰─┬─╯\n  │\n");
    }

    #[test]
    fn brace_kinds_from_style() {
        let kind = |style: &str| kind_of(&Style::parse(style));
        assert_eq!(kind("shape=curlyBracket;"), Kind::Brace(Dir::West));
        assert_eq!(kind("shape=curlyBracket;flipH=1;"), Kind::Brace(Dir::East));
        assert_eq!(
            kind("shape=curlyBracket;rotation=90;"),
            Kind::Brace(Dir::North)
        );
        assert_eq!(
            kind("shape=curlyBracket;rotation=-90;"),
            Kind::Brace(Dir::South)
        );
        assert_eq!(
            kind("shape=curlyBracket;flipH=1;rotation=90;"),
            Kind::Brace(Dir::South)
        );
    }

    #[test]
    fn kinds_and_line_styles() {
        let kind = |style: &str| kind_of(&Style::parse(style));
        assert_eq!(kind("group;"), Kind::Hidden);
        assert_eq!(kind("swimlane;"), Kind::Swimlane);
        assert_eq!(kind("shape=image;"), Kind::Image);
        assert_eq!(kind("rhombus;"), Kind::Rhombus);
        assert_eq!(kind("text;"), Kind::Text);
        assert_eq!(kind("edgeLabel;"), Kind::Text);
        assert_eq!(kind("rounded=1;strokeColor=none;"), Kind::Text);
        assert_eq!(kind("ellipse;"), Kind::Outline(Outline::Ellipse));
        assert_eq!(kind("hexagon;"), Kind::Rhombus);
        assert_eq!(kind("shape=mxgraph.electrical.resistor;"), Kind::Box);
        let ls = |style: &str| line_style(&Style::parse(style));
        assert!(ls("ellipse;").rounded && ls("doubleEllipse;").rounded && ls("rounded=1;").rounded);
        assert!(ls("strokeWidth=2;").heavy && !ls("strokeWidth=1.5;").heavy);
        assert!(ls("shape=link;").double && ls("dashed=1;").dashed);
    }

    #[test]
    fn opacity_and_fill_decide_opaque() {
        let shape = |style: &str| cell_with("", style, (0.0, 0.0, 1.0, 1.0));
        assert!(opaque(&shape(""), Kind::Box));
        assert!(!opaque(&shape("fillColor=none;"), Kind::Box));
        assert!(!opaque(&shape("opacity=50;"), Kind::Box));
        assert!(!opaque(&shape("fillOpacity=20;"), Kind::Image));
        assert!(opaque(&shape("opacity=100;"), Kind::Rhombus));
        assert!(!opaque(&shape(""), Kind::Text));
        assert!(!opaque(&shape(""), Kind::Swimlane));
    }

    #[test]
    fn covers_have_inside_and_inward_outline() {
        let cells: HashMap<(i32, i32), Cover> = cover_cells(Kind::Box, rect(0, 0, 3, 2), 7, false)
            .into_iter()
            .collect();
        assert!(cells[&(1, 1)].inside && cells[&(2, 1)].inside);
        assert_eq!(cells[&(0, 1)].inward, E);
        assert_eq!(cells[&(3, 0)].inward, W | S);
        assert!(!cells[&(0, 1)].inside);
        // Too thin to have an inside: covers nothing.
        assert!(cover_cells(Kind::Box, rect(0, 0, 5, 1), 7, false).is_empty());
        // Diamonds hide inside their slanted outline only.
        let diamond: HashMap<(i32, i32), Cover> =
            cover_cells(Kind::Rhombus, rect(0, 0, 8, 4), 1, false)
                .into_iter()
                .collect();
        assert!(!diamond.contains_key(&(0, 0)) && diamond[&(4, 2)].inside);
    }

    #[test]
    fn hiding_under_covers() {
        let top = Cover {
            z: 5,
            inside: false,
            inward: E,
            keep_text: false,
        };
        let crossing = line((0, 0), E | W, LineStyle::default());
        assert_eq!(
            hide_under(crossing, &top),
            Some(line((0, 0), W, LineStyle::default()))
        );
        assert_eq!(
            hide_under(line((0, 0), E, LineStyle::default()), &top),
            None
        );
        assert_eq!(hide_under(glyph((0, 0), 'x'), &top), None);
        let keep = Cover {
            keep_text: true,
            ..top
        };
        assert_eq!(
            hide_under(glyph((0, 0), 'x'), &keep),
            Some(glyph((0, 0), 'x'))
        );
        let inside = Cover {
            inside: true,
            ..keep
        };
        assert_eq!(hide_under(glyph((0, 0), 'x'), &inside), None);
    }

    #[test]
    fn free_text_moves_off_taken_cells() {
        let text = vec![(0, vec![glyph((0, 0), 'a'), glyph((1, 0), 'b')])];
        let (placed, used) = place_texts(&text, HashSet::new());
        assert_eq!(
            placed.iter().map(|(_, m)| m.pos()).collect::<Vec<_>>(),
            vec![(0, 0), (1, 0)]
        );
        assert!(used.contains(&(1, 0)));
        // Starting on a border: shift one column right.
        let (placed, _) = place_texts(&text, [(0, 0)].into_iter().collect());
        assert_eq!(placed[0].1.pos(), (1, 0));
        // Both sideways spots blocked: up a row.
        let blocked = [(0, 0), (2, 0), (-1, 0)].into_iter().collect();
        let (placed, _) = place_texts(&text, blocked);
        assert_eq!(placed[0].1.pos(), (0, -1));
    }

    #[test]
    fn outside_areas_left_and_top() {
        let style = Style::parse("labelPosition=left;verticalLabelPosition=top;");
        assert_eq!(
            outside_area(rect(10, 10, 14, 12), &style),
            Some(rect(5, 7, 9, 9))
        );
        assert!(label_outside(&style));
        assert!(!label_outside(&Style::parse("labelPosition=center;")));
    }

    #[test]
    fn min_sizes() {
        let boxed = cell_with(
            "Controller unit",
            "whiteSpace=wrap;",
            (0.0, 0.0, 10.0, 10.0),
        );
        assert_eq!(min_width(&boxed, Kind::Box, false), 11);
        let unwrapped = cell_with("Controller unit", "", (0.0, 0.0, 10.0, 10.0));
        assert_eq!(min_width(&unwrapped, Kind::Box, false), 16);
        assert_eq!(min_width(&unwrapped, Kind::Rhombus, false), 18);
        assert_eq!(min_width(&unwrapped, Kind::Swimlane, false), 18);
        let image = cell_with("", "shape=image;", (0.0, 0.0, 10.0, 10.0));
        assert_eq!(min_width(&image, Kind::Image, false), 8);
        let lines = vec!["Controller unit".to_string()];
        assert_eq!(min_height(&boxed, Kind::Box, &lines, 10), 3);
        assert_eq!(min_height(&boxed, Kind::Box, &lines, 20), 2);
        let outside = cell_with("x", "verticalLabelPosition=bottom;", (0.0, 0.0, 10.0, 10.0));
        assert_eq!(min_height(&outside, Kind::Box, &lines, 1), 2);
    }

    #[test]
    fn edge_gaps_reserve_room() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="b" vertex="1" parent="1"><mxGeometry x="60" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="plain" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="named" value="two words" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="loose" edge="1" source="a" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        let by_id: HashMap<&str, &Cell> = cells.iter().map(|c| (c.id.as_str(), c)).collect();
        let gap_of = |id: &str| edge_gap(by_id[id], &cells, &by_id, false).map(|g| (g.2, g.3));
        assert_eq!(gap_of("plain"), Some((3, 3)));
        assert_eq!(gap_of("named"), Some((13, 3)));
        assert_eq!(gap_of("loose"), None);
    }

    #[test]
    fn container_label_bands() {
        let model = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="top" value="Title" style="verticalAlign=top;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="200" height="100" as="geometry"/></mxCell>
            <mxCell id="kid" vertex="1" parent="1"><mxGeometry x="20" y="10" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="mid" value="Middle" vertex="1" parent="1"><mxGeometry x="300" y="0" width="200" height="100" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let cells = crate::parse::parse_cells(model).unwrap();
        let by_id: HashMap<&str, &Cell> = cells.iter().map(|c| (c.id.as_str(), c)).collect();
        let title = vec!["Title".to_string()];
        assert_eq!(
            label_band(by_id["top"], &cells, &by_id, (0.0, 100.0), &title, 20),
            Some((0.0, 10.0, 2))
        );
        // Middle-aligned labels and empty containers reserve nothing.
        assert_eq!(
            label_band(by_id["mid"], &cells, &by_id, (0.0, 100.0), &title, 20),
            None
        );
        assert_eq!(
            label_band(by_id["kid"], &cells, &by_id, (10.0, 50.0), &[], 5),
            None
        );
    }

    #[test]
    fn diamond_outline() {
        let text = render(&diamond_lines(rect(0, 0, 8, 4), LineStyle::default()));
        assert_eq!(text, "  ╱───╲\n ╱     ╲\n<       >\n ╲     ╱\n  ╲───╱\n");
    }

    #[test]
    fn route_helpers() {
        assert_eq!(overlap((0, 4), (2, 8)), Some(3));
        assert_eq!(overlap((0, 2), (2, 8)), None);
        assert_eq!(dominant((0, 0), (5, 1), &Grid::uniform(SCALE)), Dir::East);
        // Cells are twice as tall as wide, so 3 rows beat 5 columns.
        assert_eq!(dominant((0, 0), (5, 3), &Grid::uniform(SCALE)), Dir::South);
        assert_eq!(
            dominant((0, 0), (-1, -4), &Grid::uniform(SCALE)),
            Dir::North
        );
        let r = rect(0, 0, 10, 4);
        assert_eq!(side_cell(r, Dir::North, Some(99)), (9, 0));
        assert_eq!(side_cell(r, Dir::West, None), (0, 2));
        assert_eq!(Dir::West.clockwise(), Dir::North);
        assert_eq!(Dir::between((3, 3), (3, 1)), Dir::North);
    }
}
