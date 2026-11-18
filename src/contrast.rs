//! WCAG 2.x colour maths: sRGB colours, alpha compositing, relative luminance, contrast ratio and
//! the AA/AAA verdicts. Pure functions, no host calls.

/// A colour in sRGB, straight (not premultiplied) alpha, every channel in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// Clamps a channel to 0..=1; anything that is not a finite number becomes 0.
fn unit(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl Rgba {
    pub const WHITE: Rgba = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// A colour with every channel clamped to 0..=1 (non-finite values become 0).
    pub fn new(r: f64, g: f64, b: f64, a: f64) -> Self {
        Rgba {
            r: unit(r),
            g: unit(g),
            b: unit(b),
            a: unit(a),
        }
    }

    /// Parses `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA` (the `#` is optional).
    pub fn from_hex(text: &str) -> Option<Self> {
        let s = text.trim();
        let s = s.strip_prefix('#').unwrap_or(s);
        if s.is_empty() || s.len() > 8 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let digits: Vec<u8> = s
            .chars()
            .filter_map(|c| c.to_digit(16))
            .filter_map(|d| u8::try_from(d).ok())
            .collect();
        let byte = |hi: u8, lo: u8| f64::from(hi * 16 + lo) / 255.0;
        let (r, g, b, a) = match digits.as_slice() {
            [r, g, b] => (byte(*r, *r), byte(*g, *g), byte(*b, *b), 1.0),
            [r, g, b, a] => (byte(*r, *r), byte(*g, *g), byte(*b, *b), byte(*a, *a)),
            [r1, r2, g1, g2, b1, b2] => (byte(*r1, *r2), byte(*g1, *g2), byte(*b1, *b2), 1.0),
            [r1, r2, g1, g2, b1, b2, a1, a2] => (
                byte(*r1, *r2),
                byte(*g1, *g2),
                byte(*b1, *b2),
                byte(*a1, *a2),
            ),
            _ => return None,
        };
        Some(Rgba::new(r, g, b, a))
    }

    /// The colour with its alpha multiplied by `factor` (clamped to 0..=1).
    pub fn fade(self, factor: f64) -> Self {
        Rgba::new(self.r, self.g, self.b, self.a * unit(factor))
    }

    /// `#RRGGBB`, ignoring alpha.
    pub fn hex(self) -> String {
        let to8 = |v: f64| (unit(v) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}", to8(self.r), to8(self.g), to8(self.b))
    }
}

/// Source-over compositing of `top` over `bottom`, both straight alpha, blended in sRGB space (as
/// design tools and browsers do by default).
pub fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let (ta, ba) = (unit(top.a), unit(bottom.a));
    let a = ta + ba * (1.0 - ta);
    if a <= 0.0 {
        return Rgba::TRANSPARENT;
    }
    let mix = |t: f64, b: f64| (unit(t) * ta + unit(b) * ba * (1.0 - ta)) / a;
    Rgba::new(
        mix(top.r, bottom.r),
        mix(top.g, bottom.g),
        mix(top.b, bottom.b),
        a,
    )
}

/// Makes a colour opaque by compositing it over `base` (an opaque colour, normally white).
pub fn flatten(c: Rgba, base: Rgba) -> Rgba {
    let mut out = over(c, Rgba { a: 1.0, ..base });
    out.a = 1.0;
    out
}

/// One sRGB channel (0..=1) to linear light, with the WCAG 2.x transfer function.
pub fn linear(channel: f64) -> f64 {
    let c = unit(channel);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.x relative luminance of an opaque colour (alpha is ignored).
pub fn luminance(c: Rgba) -> f64 {
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// WCAG contrast ratio between two opaque colours: (L1 + 0.05) / (L2 + 0.05), 1 to 21.
pub fn ratio(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    ((hi + 0.05) / (lo + 0.05)).clamp(1.0, 21.0)
}

/// The thresholds the verdicts use.
pub const AA_NORMAL: f64 = 4.5;
pub const AAA_NORMAL: f64 = 7.0;
pub const AA_LARGE: f64 = 3.0;
pub const AAA_LARGE: f64 = 4.5;

/// Pass or fail for each WCAG level and text size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdicts {
    pub aa_normal: bool,
    pub aaa_normal: bool,
    pub aa_large: bool,
    pub aaa_large: bool,
}

/// The verdicts for a ratio. WCAG compares the exact value; nothing is rounded first.
pub fn verdicts(ratio: f64) -> Verdicts {
    Verdicts {
        aa_normal: ratio >= AA_NORMAL,
        aaa_normal: ratio >= AAA_NORMAL,
        aa_large: ratio >= AA_LARGE,
        aaa_large: ratio >= AAA_LARGE,
    }
}

/// The ratio with two decimals. Rounding never shows a failing ratio at a threshold it misses
/// (4.496 shows as 4.49, not 4.50).
pub fn format_ratio(ratio: f64) -> String {
    let r = if ratio.is_finite() {
        ratio.clamp(1.0, 21.0)
    } else {
        1.0
    };
    let rounded = (r * 100.0).round() / 100.0;
    let shown = if [AA_LARGE, AA_NORMAL, AAA_NORMAL]
        .iter()
        .any(|t| r < *t && rounded >= *t)
    {
        (r * 100.0).floor() / 100.0
    } else {
        rounded
    };
    format!("{shown:.2}")
}

/// Whether text counts as large under WCAG 2.x: at least 24 px, or at least 18.66 px and bold
/// (weight 700 or more). `None` when it cannot be told from what is known.
pub fn is_large(size_px: Option<f64>, weight: Option<f64>) -> Option<bool> {
    let size = size_px.filter(|s| s.is_finite() && *s > 0.0)?;
    if size >= 24.0 {
        return Some(true);
    }
    if size < 18.66 {
        return Some(false);
    }
    weight.filter(|w| w.is_finite()).map(|w| w >= 700.0)
}

/// A numeric weight from a font style name such as "Bold", "Semi Bold Italic" or "Black".
pub fn weight_from_style(style: &str) -> Option<f64> {
    let s: String = style
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let s = s.replace("italic", "").replace("oblique", "");
    // Longest names first, so "semibold" is not read as "bold".
    const NAMES: [(&str, f64); 18] = [
        ("extrablack", 950.0),
        ("ultrablack", 950.0),
        ("extralight", 200.0),
        ("ultralight", 200.0),
        ("extrabold", 800.0),
        ("ultrabold", 800.0),
        ("hairline", 100.0),
        ("semibold", 600.0),
        ("demibold", 600.0),
        ("regular", 400.0),
        ("medium", 500.0),
        ("normal", 400.0),
        ("black", 900.0),
        ("heavy", 900.0),
        ("light", 300.0),
        ("thin", 100.0),
        ("bold", 700.0),
        ("book", 400.0),
    ];
    if let Some((_, w)) = NAMES.iter().find(|(name, _)| s.contains(name)) {
        return Some(*w);
    }
    if s.is_empty() { Some(400.0) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Rgba {
        Rgba::from_hex(s).unwrap()
    }

    #[test]
    fn transfer_function_uses_the_wcag_thresholds() {
        assert_eq!(linear(0.0), 0.0);
        assert!((linear(0.04045) - 0.04045 / 12.92).abs() < 1e-12);
        assert!((linear(1.0) - 1.0).abs() < 1e-12);
        assert!((linear(0.5) - 0.214_041).abs() < 1e-5);
        assert_eq!(linear(f64::NAN), 0.0);
        assert_eq!(linear(7.0), 1.0);
    }

    #[test]
    fn luminance_of_black_white_and_primaries() {
        assert_eq!(luminance(hex("#000000")), 0.0);
        assert!((luminance(hex("#FFFFFF")) - 1.0).abs() < 1e-12);
        assert!((luminance(hex("#FF0000")) - 0.2126).abs() < 1e-12);
        assert!((luminance(hex("#00FF00")) - 0.7152).abs() < 1e-12);
    }

    #[test]
    fn known_ratios() {
        assert_eq!(format_ratio(ratio(hex("#000"), hex("#fff"))), "21.00");
        assert_eq!(format_ratio(ratio(hex("#fff"), hex("#000"))), "21.00");
        assert_eq!(format_ratio(ratio(hex("#3380e6"), hex("#3380e6"))), "1.00");
        let grey = ratio(hex("#777777"), hex("#FFFFFF"));
        assert!((grey - 4.478).abs() < 0.005, "{grey}");
        assert_eq!(format_ratio(grey), "4.48");
        assert!(!verdicts(grey).aa_normal && verdicts(grey).aa_large);
        assert_eq!(format_ratio(ratio(hex("#767676"), hex("#FFFFFF"))), "4.54");
        assert!(verdicts(ratio(hex("#767676"), hex("#FFFFFF"))).aa_normal);
        assert_eq!(format_ratio(ratio(hex("#0000FF"), hex("#FFFFFF"))), "8.59");
    }

    #[test]
    fn rounding_never_shows_a_pass_that_fails() {
        assert_eq!(format_ratio(4.4999), "4.49");
        assert_eq!(format_ratio(6.996), "6.99");
        assert_eq!(format_ratio(2.999), "2.99");
        assert_eq!(format_ratio(4.505), "4.51");
        assert_eq!(format_ratio(f64::NAN), "1.00");
        assert_eq!(format_ratio(99.0), "21.00");
    }

    #[test]
    fn verdict_thresholds() {
        assert_eq!(
            verdicts(4.5),
            Verdicts {
                aa_normal: true,
                aaa_normal: false,
                aa_large: true,
                aaa_large: true
            }
        );
        assert_eq!(
            verdicts(7.0),
            Verdicts {
                aa_normal: true,
                aaa_normal: true,
                aa_large: true,
                aaa_large: true
            }
        );
        assert_eq!(
            verdicts(2.9),
            Verdicts {
                aa_normal: false,
                aaa_normal: false,
                aa_large: false,
                aaa_large: false
            }
        );
    }

    #[test]
    fn hex_parsing_is_strict() {
        assert_eq!(hex("abc"), hex("#AABBCC"));
        assert_eq!(hex("#11223380").a, f64::from(0x80u8) / 255.0);
        assert_eq!(hex("#fff").hex(), "#FFFFFF");
        for bad in [
            "",
            "#",
            "#12",
            "#12345",
            "#1234567",
            "#123456789",
            "#ggg",
            "#ff ff ff",
            "é",
        ] {
            assert!(Rgba::from_hex(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn alpha_compositing() {
        let half_black = Rgba::new(0.0, 0.0, 0.0, 0.5);
        let grey = flatten(half_black, Rgba::WHITE);
        assert!((grey.r - 0.5).abs() < 1e-12 && grey.a == 1.0);
        // Opaque on top hides what is below; transparent on top changes nothing.
        assert_eq!(over(hex("#123456"), hex("#FFFFFF")), hex("#123456"));
        assert_eq!(over(Rgba::TRANSPARENT, hex("#abcdef")), hex("#abcdef"));
        assert_eq!(
            over(Rgba::TRANSPARENT, Rgba::TRANSPARENT),
            Rgba::TRANSPARENT
        );
        // Two half layers make three quarters coverage.
        let two = over(half_black, half_black);
        assert!((two.a - 0.75).abs() < 1e-12 && two.r == 0.0);
        // Hostile channels are clamped.
        let wild = Rgba::new(f64::INFINITY, -3.0, 2.0, f64::NAN);
        assert_eq!(
            wild,
            Rgba {
                r: 0.0,
                g: 0.0,
                b: 1.0,
                a: 0.0
            }
        );
        assert_eq!(hex("#000").fade(0.25).a, 0.25);
        assert_eq!(hex("#000").fade(9.0).a, 1.0);
    }

    #[test]
    fn half_transparent_black_text_on_white_measures_as_grey() {
        let text = flatten(Rgba::new(0.0, 0.0, 0.0, 0.5), Rgba::WHITE);
        let r = ratio(text, Rgba::WHITE);
        assert_eq!(text.hex(), "#808080");
        assert_eq!(format_ratio(r), "3.98");
    }

    #[test]
    fn large_text_rule() {
        assert_eq!(is_large(Some(24.0), None), Some(true));
        assert_eq!(is_large(Some(23.9), Some(400.0)), Some(false));
        assert_eq!(is_large(Some(18.66), Some(700.0)), Some(true));
        assert_eq!(is_large(Some(18.65), Some(900.0)), Some(false));
        assert_eq!(is_large(Some(20.0), Some(600.0)), Some(false));
        assert_eq!(is_large(Some(20.0), None), None);
        assert_eq!(is_large(Some(16.0), None), Some(false));
        assert_eq!(is_large(None, Some(700.0)), None);
        assert_eq!(is_large(Some(f64::NAN), None), None);
        assert_eq!(is_large(Some(-30.0), None), None);
    }

    #[test]
    fn weights_from_style_names() {
        assert_eq!(weight_from_style("Bold"), Some(700.0));
        assert_eq!(weight_from_style("Bold Italic"), Some(700.0));
        assert_eq!(weight_from_style("Semi Bold"), Some(600.0));
        assert_eq!(weight_from_style("SemiBold"), Some(600.0));
        assert_eq!(weight_from_style("Extra-Bold"), Some(800.0));
        assert_eq!(weight_from_style("Black"), Some(900.0));
        assert_eq!(weight_from_style("Regular"), Some(400.0));
        assert_eq!(weight_from_style("Italic"), Some(400.0));
        assert_eq!(weight_from_style("Condensed"), None);
    }
}
