//! A report colour palette generated from one primary colour, shared by the
//! HTML report pages and the Excel export so both look the same.
//!
//! Every colour is chosen for legibility rather than taken as-is: text colours
//! are darkened or picked until they meet the WCAG 4.5:1 contrast ratio
//! against the background they're used on.

/// CSS hex colours (`#rrggbb`) derived from a scorecard's report colour.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Palette {
    /// The chosen colour: main headers, accents, primary buttons.
    pub primary:    String,
    /// Text on `primary`: white or near-black, whichever reads better.
    pub on_primary: String,
    /// `primary` darkened until it reads as text on white and on `tint`.
    pub strong:     String,
    /// A very light tint: secondary header backgrounds.
    pub tint:       String,
    /// A light tint: table borders.
    pub border:     String,
    /// The header column (row labels such as criterion and agent names): a
    /// lightened `primary` when it's dark, a darkened one when it's light, so
    /// it stands apart from both the header row and the white cells.
    pub column:     String,
    /// Text on `column`: `strong`, darkened until legible on it (or white or
    /// black where no shade of it is).
    pub on_column:  String,
    /// Cell borders in the Excel export: the lightest shade of `strong` that
    /// still shows against white, `tint` and `column` (unlike `border`, which
    /// all but vanishes on those fills).
    pub grid:       String,
}

/// Minimum contrast for normal-size text (WCAG AA).
const TEXT_CONTRAST: f64 = 4.5;
/// Minimum contrast for a thin border to stay visible against a cell fill.
const GRID_CONTRAST: f64 = 1.8;
const WHITE: Rgb = Rgb(255, 255, 255);
const NEAR_BLACK: Rgb = Rgb(17, 24, 39);
const BLACK: Rgb = Rgb(0, 0, 0);

impl Palette {
    /// Builds the palette for a `#rrggbb` colour; `None` if it isn't one.
    pub fn from_hex(hex: &str) -> Option<Palette> {
        let primary = Rgb::from_hex(hex)?;

        // Prefer white or a soft near-black; for mid-tones where neither is
        // legible enough, pure black always is.
        let on_primary = [WHITE, NEAR_BLACK, BLACK]
            .into_iter()
            .find(|&c| contrast(primary, c) >= TEXT_CONTRAST && c != BLACK)
            .unwrap_or(if contrast(primary, BLACK) >= contrast(primary, WHITE) { BLACK } else { WHITE });

        let tint   = primary.mix(WHITE, 0.90);
        let border = primary.mix(WHITE, 0.70);

        // Darken in small steps until it reads on both white and the tint.
        let mut strong = primary;
        let mut step = 0.0;
        while (contrast(strong, WHITE) < TEXT_CONTRAST || contrast(strong, tint) < TEXT_CONTRAST)
            && step < 1.0
        {
            step += 0.05;
            strong = primary.mix(BLACK, step);
        }

        // Dark primaries take white header text, so lighten them for the
        // column; light ones take dark text, so darken them instead.
        let column = if on_primary == WHITE {
            primary.mix(WHITE, 0.78)
        } else {
            primary.mix(BLACK, 0.18)
        };
        // Keep the primary's hue: darken `strong` until it reads on the column.
        let mut on_column = strong;
        let mut step = 0.0;
        while contrast(on_column, column) < TEXT_CONTRAST && step < 1.0 {
            step += 0.05;
            on_column = strong.mix(BLACK, step);
        }
        let on_column = legible_text(column, on_column);

        // Start light and darken towards `strong` until the border shows on
        // every fill it sits against.
        let visible = |c: Rgb| [WHITE, tint, column].iter().all(|&f| contrast(c, f) >= GRID_CONTRAST);
        let grid = (0..=7)
            .map(|i| strong.mix(WHITE, 0.35 - 0.05 * i as f64))
            .find(|&c| visible(c))
            .unwrap_or(on_column);

        Some(Palette {
            primary:    primary.to_hex(),
            on_primary: on_primary.to_hex(),
            strong:     strong.to_hex(),
            tint:       tint.to_hex(),
            border:     border.to_hex(),
            column:     column.to_hex(),
            on_column:  on_column.to_hex(),
            grid:       grid.to_hex(),
        })
    }

    /// The palette for an optional scorecard colour.
    pub fn for_scorecard(primary_color: Option<&str>) -> Option<Palette> {
        primary_color.and_then(Palette::from_hex)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgb(u8, u8, u8);

impl Rgb {
    fn from_hex(hex: &str) -> Option<Rgb> {
        let h = hex.strip_prefix('#')?;
        if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Rgb(byte(0)?, byte(2)?, byte(4)?))
    }

    fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// Moves `amount` (0.0–1.0) of the way from `self` towards `other`.
    fn mix(self, other: Rgb, amount: f64) -> Rgb {
        let ch = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * amount).round() as u8;
        Rgb(ch(self.0, other.0), ch(self.1, other.1), ch(self.2, other.2))
    }

    /// WCAG relative luminance.
    fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = c as f64 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }
}

/// `preferred` if it reads on `bg`, else the most legible of near-black,
/// white and black.
fn legible_text(bg: Rgb, preferred: Rgb) -> Rgb {
    if contrast(bg, preferred) >= TEXT_CONTRAST {
        return preferred;
    }
    [NEAR_BLACK, WHITE, BLACK]
        .into_iter()
        .find(|&c| contrast(bg, c) >= TEXT_CONTRAST)
        .unwrap_or(if contrast(bg, BLACK) >= contrast(bg, WHITE) { BLACK } else { WHITE })
}

/// WCAG contrast ratio between two colours (1.0–21.0).
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(hex: &str) -> Rgb { Rgb::from_hex(hex).unwrap() }

    #[test]
    fn rejects_invalid_hex() {
        assert_eq!(Palette::from_hex("red"), None);
        assert_eq!(Palette::from_hex("#12345"), None);
        assert_eq!(Palette::from_hex("#gggggg"), None);
        assert_eq!(Palette::from_hex("123456"), None);
    }

    #[test]
    fn keeps_primary_and_normalises_case() {
        assert_eq!(Palette::from_hex("#2563EB").unwrap().primary, "#2563eb");
    }

    #[test]
    fn on_primary_follows_lightness() {
        assert_eq!(Palette::from_hex("#1e3a8a").unwrap().on_primary, "#ffffff");
        assert_eq!(Palette::from_hex("#fde047").unwrap().on_primary, "#111827");
    }

    #[test]
    fn text_colours_are_legible_for_any_primary() {
        // #777777 is near the worst case for picking between light and dark text.
        for hex in ["#2563eb", "#fde047", "#ffffff", "#000000", "#16a34a", "#f97316", "#a855f7", "#e5e7eb", "#777777"] {
            let p = Palette::from_hex(hex).unwrap();
            assert!(contrast(rgb(&p.on_primary), rgb(&p.primary)) >= TEXT_CONTRAST, "{hex}: on_primary");
            assert!(contrast(rgb(&p.strong), WHITE) >= TEXT_CONTRAST, "{hex}: strong on white");
            assert!(contrast(rgb(&p.strong), rgb(&p.tint)) >= TEXT_CONTRAST, "{hex}: strong on tint");
            assert!(contrast(rgb(&p.on_column), rgb(&p.column)) >= TEXT_CONTRAST, "{hex}: on_column");
            for (fill, name) in [(WHITE.to_hex(), "white"), (p.tint.clone(), "tint"), (p.column.clone(), "column")] {
                assert!(contrast(rgb(&p.grid), rgb(&fill)) >= GRID_CONTRAST, "{hex}: grid on {name}");
            }
        }
    }

    #[test]
    fn column_lightens_dark_and_darkens_light_primaries() {
        let dark  = Palette::from_hex("#1e3a8a").unwrap();
        let light = Palette::from_hex("#fde047").unwrap();
        assert!(rgb(&dark.column).luminance() > rgb(&dark.primary).luminance());
        assert!(rgb(&light.column).luminance() < rgb(&light.primary).luminance());
        // Distinct from the header row and the sub-header tint.
        for p in [&dark, &light] {
            assert_ne!(p.column, p.primary);
            assert_ne!(p.column, p.tint);
        }
    }

    #[test]
    fn tints_are_light() {
        let p = Palette::from_hex("#1e3a8a").unwrap();
        assert!(rgb(&p.tint).luminance() > 0.75);
        assert!(rgb(&p.border).luminance() > rgb(&p.primary).luminance());
    }
}
