//! The icons, as lines on a grid of 16 by 16.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

/// `M` starts a line, `L` continues it, `C` is a curve, `Z` closes. `O` is a circle and `D` a dot: center and radius.
macro_rules! icons {
    ($($name:ident $path:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name),* }

        impl Icon {
            #[cfg(test)]
            const ALL: &'static [Self] = &[$(Self::$name),*];

            fn path(self) -> &'static str {
                match self { $(Self::$name => $path),* }
            }
        }
    };
}

icons! {
    Plus "M8 3L8 13M3 8L13 8";
    Close "M4 4L12 12M12 4L4 12";
    Minimize "M3.5 8L12.5 8";
    Maximize "M3.5 3.5L12.5 3.5 12.5 12.5 3.5 12.5Z";
    Restore "M3.5 5.5L10.5 5.5 10.5 12.5 3.5 12.5ZM5.5 5.5L5.5 3.5 12.5 3.5 12.5 10.5 10.5 10.5";
    ChevronDown "M4 6L8 10 12 6";
    ChevronRight "M6 4L10 8 6 12";
    ArrowLeft "M13 8L3 8M7 4L3 8 7 12";
    ArrowUp "M8 13L8 3M4 7L8 3 12 7";
    ArrowDown "M8 3L8 13M4 9L8 13 12 9";
    Search "O7 7 4M10 10L13.5 13.5";
    ZoomIn "O7 7 4M10 10L13.5 13.5M7 5L7 9M5 7L9 7";
    ZoomOut "O7 7 4M10 10L13.5 13.5M5 7L9 7";
    Undo "M6 3L3 6 6 9M3 6L9.5 6C12.2 6 13 8 13 9.5C13 11 12.2 13 9.5 13L7 13";
    Redo "M10 3L13 6 10 9M13 6L6.5 6C3.8 6 3 8 3 9.5C3 11 3.8 13 6.5 13L9 13";
    New "M4 2L9 2 12.5 5.5 12.5 14 4 14ZM9 2L9 5.5 12.5 5.5";
    Open "M2 12.5L2 3.5 6 3.5 7.5 5.5 13 5.5 13 7.5M2 12.5L4 7.5 14.5 7.5 12.5 12.5Z";
    Save "M2.5 2.5L11 2.5 13.5 5 13.5 13.5 2.5 13.5ZM5 2.5L5 6 10 6 10 2.5M4.5 13.5L4.5 9 11.5 9 11.5 13.5";
    Print "M4.5 5.5L4.5 2.5 11.5 2.5 11.5 5.5M4.5 11.5L2.5 11.5 2.5 5.5 13.5 5.5 13.5 11.5 11.5 11.5M4.5 9L11.5 9 11.5 13.5 4.5 13.5Z";
    Cut "O4.5 11.8 1.9O11.5 11.8 1.9M5.5 10.2L11 2.5M10.5 10.2L5 2.5";
    Copy "M5.5 5.5L13 5.5 13 13.5 5.5 13.5ZM3 10.5L3 2.5 10.5 2.5";
    Paste "M5.5 3.5L3 3.5 3 13.5 13 13.5 13 3.5 10.5 3.5M5.5 2.5L10.5 2.5 10.5 5 5.5 5Z";
    Replace "M3 5.5L12.5 5.5M10 3L12.5 5.5 10 8M13 10.5L3.5 10.5M6 8L3.5 10.5 6 13";
    Wrap "M2.5 4L13.5 4M2.5 8L11.5 8C14 8 14 12 11.5 12L8 12M9.7 10.3L8 12 9.7 13.7M2.5 12L5.5 12";
    List "D3 4 1D3 8 1D3 12 1M6 4L13.5 4M6 8L13.5 8M6 12L13.5 12";
    Numbers "M6.5 4L13.5 4M6.5 8L13.5 8M6.5 12L13.5 12M2.5 3L3.3 2.5 3.3 5.5M2.5 7L3.9 7 2.5 9 3.9 9M2.5 11L3.9 11 3.2 12 3.9 13 2.5 13";
    Link "M6.5 9.5L9.5 6.5M7.5 4.8L9 3.3C10 2.3 11.7 2.3 12.7 3.3C13.7 4.3 13.7 6 12.7 7L11.2 8.5M8.5 11.2L7 12.7C6 13.7 4.3 13.7 3.3 12.7C2.3 11.7 2.3 10 3.3 9L4.8 7.5";
    Table "M2.5 3L13.5 3 13.5 13 2.5 13ZM2.5 6.3L13.5 6.3M2.5 9.7L13.5 9.7M8 3L8 13";
    Eraser "M6 13L2.8 9.8 9.3 3.3 13.2 7.2 7.5 13ZM5.8 6.8L9.8 10.8M6 13L13.5 13";
    Record "D8 8 4";
    Stop "M4.5 4.5L11.5 4.5 11.5 11.5 4.5 11.5Z";
    Play "M5 3.5L12 8 5 12.5Z";
    More "D3.5 8 1.1D8 8 1.1D12.5 8 1.1";
    Pin "M5.5 2.5L10.5 2.5M6.2 2.5L6.2 7 4.5 9.5 11.5 9.5 9.8 7 9.8 2.5M8 9.5L8 14";
    Split "M2.5 3L13.5 3 13.5 13 2.5 13ZM8 3L8 13";
    Palette "M8 2.5C4.5 2.5 2.5 5 2.5 8C2.5 11 5 13.5 8 13.5C9.5 13.5 9.6 12.4 9.1 11.6C8.6 10.6 9.2 9.7 10.4 9.7L11.8 9.7C13 9.7 13.5 8.8 13.5 7.7C13.5 4.6 11 2.5 8 2.5D5.4 8.2 0.8D6.6 5.4 0.8D9.8 5.4 0.8";
    Check "M3.5 8.5L6.5 11.5 12.5 4.5";
    Selection "M3 3L13 3M3 13L13 13M5 6L11 6 11 10 5 10Z";
    Warning "M8 2.5L14 13 2 13ZM8 6.5L8 9.5D8 11.3 0.7";
    Info "O8 8 5.5M8 7.5L8 11D8 5.4 0.7";
    Folder "M2 12.5L2 3.5 6.5 3.5 8 5.5 14 5.5 14 12.5Z";
    Trash "M3 4.5L13 4.5M6 4.5L6 2.8 10 2.8 10 4.5M4.2 4.5L4.8 13.5 11.2 13.5 11.8 4.5M6.8 7L6.8 11M9.2 7L9.2 11";
    Reset "M4 3L4 6.5 7.5 6.5M4.3 6.3C5.2 4.5 6.6 3.6 8.5 3.6C11 3.6 13 5.6 13 8.2C13 10.8 11 12.8 8.5 12.8C6.4 12.8 4.8 11.5 4.2 9.7";
    Gear "";
}

impl Icon {
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let scale = size / 16.0;
        let at = |x: f32, y: f32| center + vec2(x - 8.0, y - 8.0) * scale;
        let stroke = Stroke::new((1.15 * scale).max(1.0), color);
        if self == Self::Gear {
            let mut points = Vec::new();
            for tooth in 0..8 {
                for (turn, radius) in [(-0.32, 4.7), (-0.2, 6.3), (0.2, 6.3), (0.32, 4.7)] {
                    let (sin, cos) = ((tooth as f32 + turn) * std::f32::consts::TAU / 8.0).sin_cos();
                    points.push(at(8.0 + cos * radius, 8.0 + sin * radius));
                }
            }
            painter.add(Shape::closed_line(points, stroke));
            painter.circle_stroke(center, 2.1 * scale, stroke);
            return;
        }
        let filled = matches!(self, Self::Play | Self::Stop);
        let mut line: Vec<Pos2> = Vec::new();
        let finish = |line: &mut Vec<Pos2>, closed: bool| {
            let points = std::mem::take(line);
            if points.len() > 1 {
                painter.add(match closed {
                    true if filled => Shape::convex_polygon(points, color, Stroke::NONE),
                    true => Shape::closed_line(points, stroke),
                    false => Shape::line(points, stroke),
                });
            }
        };
        for (command, n) in parse(self.path()) {
            match command {
                'M' => {
                    finish(&mut line, false);
                    line.push(at(n[0], n[1]));
                }
                'L' => line.extend(n.as_chunks().0.iter().map(|[x, y]| at(*x, *y))),
                'C' => {
                    let Some(start) = line.last().copied() else { continue };
                    let (a, b, end) = (at(n[0], n[1]), at(n[2], n[3]), at(n[4], n[5]));
                    line.extend((1..=8).map(|i| {
                        let t = i as f32 / 8.0;
                        let u = 1.0 - t;
                        let sum = start.to_vec2() * (u * u * u)
                            + a.to_vec2() * (3.0 * u * u * t)
                            + b.to_vec2() * (3.0 * u * t * t)
                            + end.to_vec2() * (t * t * t);
                        sum.to_pos2()
                    }));
                }
                'Z' => finish(&mut line, true),
                'O' => _ = painter.circle_stroke(at(n[0], n[1]), n[2] * scale, stroke),
                _ => _ = painter.circle_filled(at(n[0], n[1]), n[2] * scale, color),
            }
        }
        finish(&mut line, false);
    }
}

fn parse(path: &str) -> Vec<(char, Vec<f32>)> {
    let mut out: Vec<(char, Vec<f32>)> = Vec::new();
    let mut rest = path;
    while let Some(command) = rest.chars().next() {
        let end = rest[1..].find(|c: char| c.is_ascii_uppercase()).map_or(rest.len(), |i| i + 1);
        out.push((command, rest[1..end].split_whitespace().filter_map(|n| n.parse().ok()).collect()));
        rest = &rest[end..];
    }
    out
}

pub const LOGO_TOP: Color32 = Color32::from_rgb(0xff, 0x9a, 0x3c);
pub const LOGO_BOTTOM: Color32 = Color32::from_rgb(0xe2, 0x4e, 0x1b);

/// The sign of TextForge: a letter T whose stem is a text cursor.
pub fn logo(painter: &Painter, rect: Rect) {
    let unit = rect.width() / 16.0;
    let bar = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(rect.min + vec2(x, y) * unit, vec2(w, h) * unit);
    let radius = CornerRadius::same((unit * 3.6).round() as u8);
    painter.rect_filled(rect, radius, LOGO_BOTTOM);
    let upper = Rect::from_min_max(rect.min, pos2(rect.right(), rect.center().y));
    painter.with_clip_rect(upper.intersect(painter.clip_rect())).rect_filled(
        rect,
        radius,
        LOGO_BOTTOM.lerp_to_gamma(LOGO_TOP, 0.75),
    );
    for part in [bar(3.6, 3.8, 8.8, 2.1), bar(7.0, 3.8, 2.0, 8.6), bar(5.4, 11.0, 5.2, 1.5)] {
        painter.rect(part, 0.0, Color32::WHITE, Stroke::NONE, StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_are_well_formed() {
        for icon in Icon::ALL {
            for (command, numbers) in parse(icon.path()) {
                let fits = match command {
                    'M' => numbers.len() == 2,
                    'L' => numbers.len() >= 2 && numbers.len() % 2 == 0,
                    'C' => numbers.len() == 6,
                    'O' | 'D' => numbers.len() == 3,
                    'Z' => numbers.is_empty(),
                    _ => false,
                };
                assert!(fits, "{icon:?}: {command}{numbers:?}");
                assert!(numbers.iter().all(|n| (0.0..=16.0).contains(n)), "{icon:?}");
            }
        }
    }
}
