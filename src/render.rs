//! Character grid: merges line strokes into box-drawing characters and overlays glyphs.

use std::collections::HashMap;

pub const N: u8 = 1;
pub const E: u8 = 2;
pub const S: u8 = 4;
pub const W: u8 = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LineStyle {
    pub heavy: bool,
    pub double: bool,
    pub dashed: bool,
    pub rounded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// Line arms (`N | E | S | W`) leaving the centre of a cell.
    Line {
        col: i32,
        row: i32,
        arms: u8,
        style: LineStyle,
    },
    /// A character drawn over any lines, later glyphs winning.
    Glyph { col: i32, row: i32, ch: char },
}

impl Mark {
    pub fn pos(&self) -> (i32, i32) {
        match *self {
            Mark::Line { col, row, .. } | Mark::Glyph { col, row, .. } => (col, row),
        }
    }
}

/// Render marks to text, shifted so the top-left mark is at the origin.
pub fn render(marks: &[Mark]) -> String {
    let Some(min_col) = marks.iter().map(|m| m.pos().0).min() else {
        return String::new();
    };
    let max_col = marks.iter().map(|m| m.pos().0).max().unwrap_or(min_col);
    let min_row = marks.iter().map(|m| m.pos().1).min().unwrap_or(0);
    let max_row = marks.iter().map(|m| m.pos().1).max().unwrap_or(min_row);

    let mut lines: HashMap<(i32, i32), (u8, LineStyle)> = HashMap::new();
    let mut glyphs: HashMap<(i32, i32), char> = HashMap::new();
    for mark in marks {
        match *mark {
            Mark::Line {
                col,
                row,
                arms,
                style,
            } => {
                let blank = LineStyle {
                    heavy: false,
                    double: false,
                    dashed: true,
                    rounded: true,
                };
                let entry = lines.entry((col, row)).or_insert((0, blank));
                entry.0 |= arms;
                entry.1.heavy |= style.heavy;
                entry.1.double |= style.double;
                entry.1.dashed &= style.dashed;
                entry.1.rounded &= style.rounded;
            }
            Mark::Glyph { col, row, ch } => {
                glyphs.insert((col, row), ch);
            }
        }
    }

    (min_row..=max_row)
        .map(|row| {
            let text: String = (min_col..=max_col)
                .map(|col| match glyphs.get(&(col, row)) {
                    Some(&ch) => ch,
                    None => lines
                        .get(&(col, row))
                        .map_or(' ', |&(arms, style)| line_char(arms, style)),
                })
                .collect();
            text.trim_end().to_string() + "\n"
        })
        .collect()
}

const LIGHT: [char; 16] = [
    ' ', '│', '─', '└', '│', '│', '┌', '├', '─', '┘', '─', '┴', '┐', '┤', '┬', '┼',
];
const DOUBLE: [char; 16] = [
    ' ', '║', '═', '╚', '║', '║', '╔', '╠', '═', '╝', '═', '╩', '╗', '╣', '╦', '╬',
];
const HEAVY: [char; 16] = [
    ' ', '┃', '━', '┗', '┃', '┃', '┏', '┣', '━', '┛', '━', '┻', '┓', '┫', '┳', '╋',
];

pub fn line_char(arms: u8, style: LineStyle) -> char {
    let arms = arms & 0xF;
    if style.double {
        return DOUBLE[arms as usize];
    }
    let vertical = arms & (E | W) == 0;
    let horizontal = arms & (N | S) == 0;
    match (style.dashed, style.heavy) {
        (true, false) if vertical => return '┆',
        (true, false) if horizontal => return '┄',
        (true, true) if vertical => return '┇',
        (true, true) if horizontal => return '┅',
        _ => {}
    }
    if style.rounded && !style.heavy {
        match arms {
            x if x == N | E => return '╰',
            x if x == E | S => return '╭',
            x if x == N | W => return '╯',
            x if x == S | W => return '╮',
            _ => {}
        }
    }
    if style.heavy {
        HEAVY[arms as usize]
    } else {
        LIGHT[arms as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(col: i32, row: i32, arms: u8) -> Mark {
        Mark::Line {
            col,
            row,
            arms,
            style: LineStyle::default(),
        }
    }

    #[test]
    fn merges_arms() {
        let marks = [
            line(0, 0, E),
            line(1, 0, W | E),
            line(1, 0, S),
            line(2, 0, W),
            line(1, 1, N),
        ];
        assert_eq!(render(&marks), "─┬─\n │\n");
    }

    #[test]
    fn glyph_wins_and_offsets() {
        let marks = [
            line(-2, 5, E | W),
            Mark::Glyph {
                col: -2,
                row: 5,
                ch: 'x',
            },
        ];
        assert_eq!(render(&marks), "x\n");
    }

    #[test]
    fn styles() {
        let rounded = LineStyle {
            rounded: true,
            ..LineStyle::default()
        };
        let heavy = LineStyle {
            heavy: true,
            ..LineStyle::default()
        };
        let dashed = LineStyle {
            dashed: true,
            ..LineStyle::default()
        };
        assert_eq!(line_char(E | S, rounded), '╭');
        assert_eq!(line_char(E | S | W, rounded), '┬');
        assert_eq!(line_char(N | S | E | W, heavy), '╋');
        assert_eq!(line_char(E | W, dashed), '┄');
        assert_eq!(line_char(N | S, dashed), '┆');
        assert_eq!(line_char(N | E, dashed), '└');
        let double = LineStyle {
            double: true,
            ..LineStyle::default()
        };
        assert_eq!(line_char(E | W, double), '═');
        assert_eq!(line_char(N | E | S, double), '╠');
    }

    #[test]
    fn empty_and_precedence() {
        assert_eq!(render(&[]), "");
        let double = LineStyle {
            double: true,
            heavy: true,
            ..LineStyle::default()
        };
        // Double wins over heavy; dashed corners stay solid.
        assert_eq!(line_char(E | W, double), '═');
        let heavy_dashed = LineStyle {
            heavy: true,
            dashed: true,
            ..LineStyle::default()
        };
        assert_eq!(line_char(S | E, heavy_dashed), '┏');
        assert_eq!(line_char(N | S, heavy_dashed), '┇');
        // A lone arm still draws a full line.
        assert_eq!(line_char(N, LineStyle::default()), '│');
        assert_eq!(line_char(W, LineStyle::default()), '─');
    }

    #[test]
    fn merged_styles() {
        let heavy = LineStyle {
            heavy: true,
            ..LineStyle::default()
        };
        let dashed = LineStyle {
            dashed: true,
            ..LineStyle::default()
        };
        let marks = [
            Mark::Line {
                col: 0,
                row: 0,
                arms: E | W,
                style: dashed,
            },
            Mark::Line {
                col: 0,
                row: 0,
                arms: N | S,
                style: heavy,
            },
        ];
        // Any heavy contributor makes the junction heavy; dashed needs all to be dashed.
        assert_eq!(render(&marks), "╋\n");
    }

    #[test]
    fn trailing_spaces_trimmed() {
        let marks = [
            Mark::Glyph {
                col: 0,
                row: 0,
                ch: 'a',
            },
            Mark::Glyph {
                col: 4,
                row: 1,
                ch: 'b',
            },
        ];
        assert_eq!(render(&marks), "a\n    b\n");
    }
}
