//! Рисование букв: у некоторых игр шрифт это картинка, и русские буквы туда
//! нужно дорисовать.

use ttf_parser::{Face, GlyphId, OutlineBuilder, Rect};

/// Нарисованная буква. Яркость точек записана по строкам сверху вниз.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    /// Ширина вместе с промежутками по бокам.
    pub width: usize,
    pub height: usize,
    /// Насколько верх буквы выше строки, на которой она стоит.
    pub above: i32,
    pub pixels: Vec<u8>,
}

/// Шрифт, буквы которого рисуются одного размера.
pub struct Pen<'a> {
    face: Face<'a>,
    scale: f32,
}

/// На сколько частей делится точка по высоте.
const FINE: usize = 8;

impl<'a> Pen<'a> {
    /// `capital`: высота заглавной буквы в точках.
    #[must_use]
    pub fn new(font: &'a [u8], capital: usize) -> Option<Self> {
        let face = Face::parse(font, 0).ok()?;
        let height = outline(&face, face.glyph_index('Н')?)?.1.y_max;
        (height > 0).then(|| Self {
            face,
            scale: capital as f32 / f32::from(height),
        })
    }

    #[must_use]
    pub fn draw(&self, letter: char) -> Option<Letter> {
        let glyph = self.face.glyph_index(letter)?;
        let (lines, bounds) = outline(&self.face, glyph)?;
        let advance = f32::from(self.face.glyph_hor_advance(glyph)?) * self.scale;
        let width = advance.round().max(1.0) as usize;
        let above = (f32::from(bounds.y_max) * self.scale).ceil() as i32;
        let below = (f32::from(bounds.y_min) * self.scale).floor() as i32;
        let height = usize::try_from(above - below).ok()?.max(1);

        let mut light = vec![0.0_f32; width * height];
        for step in 0..height * FINE {
            let y = (above as f32 - (step as f32 + 0.5) / FINE as f32) / self.scale;
            let mut crossings: Vec<(f32, i32)> = lines
                .iter()
                .filter_map(|&[(x1, y1), (x2, y2)]| {
                    let turn = match (y1 <= y, y2 <= y) {
                        (true, false) => 1,
                        (false, true) => -1,
                        _ => return None,
                    };
                    Some(((x1 + (y - y1) / (y2 - y1) * (x2 - x1)) * self.scale, turn))
                })
                .collect();
            crossings.sort_by(|left, right| left.0.total_cmp(&right.0));
            let row = &mut light[step / FINE * width..][..width];
            let mut turns = 0;
            for pair in crossings.windows(2) {
                turns += pair[0].1;
                if turns != 0 {
                    fill(row, pair[0].0, pair[1].0);
                }
            }
        }
        Some(Letter {
            width,
            height,
            above,
            pixels: light
                .into_iter()
                .map(|light| (light / FINE as f32 * 255.0).round().clamp(0.0, 255.0) as u8)
                .collect(),
        })
    }
}

fn fill(row: &mut [f32], from: f32, to: f32) {
    for (index, light) in row.iter_mut().enumerate() {
        let left = index as f32;
        *light += (to.min(left + 1.0) - from.max(left)).max(0.0);
    }
}

type Point = (f32, f32);

fn outline(face: &Face<'_>, glyph: GlyphId) -> Option<(Vec<[Point; 2]>, Rect)> {
    let mut outline = Outline::default();
    let bounds = face.outline_glyph(glyph, &mut outline)?;
    Some((outline.lines, bounds))
}

/// Контур буквы из прямых отрезков.
#[derive(Default)]
struct Outline {
    lines: Vec<[Point; 2]>,
    start: Point,
    at: Point,
}

const PIECES: usize = 8;

impl Outline {
    fn curve(&mut self, point: impl Fn(f32) -> Point) {
        for piece in 1..=PIECES {
            let (x, y) = point(piece as f32 / PIECES as f32);
            self.line_to(x, y);
        }
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = (x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.lines.push([self.at, (x, y)]);
        self.at = (x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let from = self.at;
        self.curve(|t| {
            let mix = |a: f32, b: f32, c: f32| {
                a * (1.0 - t).powi(2) + 2.0 * b * t * (1.0 - t) + c * t * t
            };
            (mix(from.0, x1, x), mix(from.1, y1, y))
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let from = self.at;
        self.curve(|t| {
            let rest = 1.0 - t;
            let mix = |a: f32, b: f32, c: f32, d: f32| {
                a * rest.powi(3)
                    + 3.0 * b * t * rest * rest
                    + 3.0 * c * t * t * rest
                    + d * t.powi(3)
            };
            (mix(from.0, x1, x2, x), mix(from.1, y1, y2, y))
        });
    }

    fn close(&mut self) {
        let (x, y) = self.start;
        self.line_to(x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BUNDLED, RUSSIAN};

    #[test]
    fn every_bundled_font_draws_russian_letters() {
        for (name, font) in BUNDLED {
            let pen = Pen::new(font, 20).expect("шрифт читается");
            for letter in RUSSIAN.chars() {
                let drawn = pen
                    .draw(letter)
                    .unwrap_or_else(|| panic!("{name}: {letter}"));
                assert_eq!(drawn.pixels.len(), drawn.width * drawn.height);
                assert!(
                    drawn.pixels.iter().any(|light| *light > 200),
                    "{name} {letter}"
                );
            }
        }
    }

    #[test]
    fn letter_looks_like_itself() {
        let (_, font) = BUNDLED[1];
        let letter = Pen::new(font, 20).and_then(|pen| pen.draw('П')).expect("П");
        assert_eq!((letter.height, letter.above), (20, 20));
        let row = |y: usize| &letter.pixels[y * letter.width..][..letter.width];
        let lit = |y| row(y).iter().filter(|light| **light > 127).count();
        assert!(lit(0) > lit(10), "сверху перекладина, ниже две ножки");
        assert_eq!(row(10)[letter.width / 2], 0, "между ножками пусто");
    }
}
