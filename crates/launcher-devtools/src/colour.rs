//! Colours written as CSS writes them: hex, `rgb()` and `hsl()`.

/// An sRGB colour: channels from 0 to 255 and alpha from 0 to 1, kept unrounded so a colour read
/// in one form is written in another as exactly as that form allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    red: f64,
    green: f64,
    blue: f64,
    alpha: f64,
}

impl Colour {
    /// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`; or `rgb()`, `rgba()`, `hsl()` or `hsla()`, with
    /// commas or spaces and `/ alpha`. Values out of range are mistakes, not clamped.
    pub fn parse(text: &str) -> Option<Self> {
        match text.strip_prefix('#') {
            Some(digits) => hex(digits),
            None => function(text),
        }
    }

    /// Red, green, blue and alpha, from 0 to 255.
    pub fn bytes(&self) -> [u8; 4] {
        [self.red, self.green, self.blue, self.alpha * 255.0].map(|value| value.round() as u8)
    }

    /// Such as `#ff8800`, with two more digits for alpha when it's not opaque.
    pub fn hex(&self) -> String {
        let [red, green, blue, alpha] = self.bytes();
        let alpha = if self.opaque() {
            String::new()
        } else {
            format!("{alpha:02x}")
        };
        format!("#{red:02x}{green:02x}{blue:02x}{alpha}")
    }

    /// Such as `rgb(255, 136, 0)` or `rgba(255, 136, 0, 0.5)`.
    pub fn rgb(&self) -> String {
        let [red, green, blue, _] = self.bytes();
        self.css(
            "rgb",
            &[red.to_string(), green.to_string(), blue.to_string()],
        )
    }

    /// Such as `hsl(32, 100%, 50%)` or `hsla(32, 100%, 50%, 0.5)`.
    pub fn hsl(&self) -> String {
        let [red, green, blue] = [self.red, self.green, self.blue].map(|value| value / 255.0);
        let max = red.max(green).max(blue);
        let min = red.min(green).min(blue);
        let lightness = (max + min) / 2.0;
        let range = max - min;
        let (hue, saturation) = if range == 0.0 {
            (0.0, 0.0)
        } else {
            let sector = if max == red {
                (green - blue) / range + if green < blue { 6.0 } else { 0.0 }
            } else if max == green {
                (blue - red) / range + 2.0
            } else {
                (red - green) / range + 4.0
            };
            (
                sector * 60.0,
                (max - lightness) / lightness.min(1.0 - lightness),
            )
        };
        // 359.96° rounds to 360°, which is 0°.
        let hue = (hue * 10.0).round() / 10.0 % 360.0;
        self.css(
            "hsl",
            &[
                decimal(hue, 1),
                format!("{}%", decimal(saturation * 100.0, 1)),
                format!("{}%", decimal(lightness * 100.0, 1)),
            ],
        )
    }

    fn opaque(&self) -> bool {
        self.bytes()[3] == 255
    }

    /// CSS's comma form, which every tool reads: `name(…)`, or `namea(…, alpha)`.
    fn css(&self, name: &str, values: &[String]) -> String {
        if self.opaque() {
            format!("{name}({})", values.join(", "))
        } else {
            format!("{name}a({}, {})", values.join(", "), decimal(self.alpha, 2))
        }
    }
}

/// `value` to at most `places` decimal places, without trailing zeros.
fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    }
}

/// Three or four hex digits, one for each channel, or six or eight, two for each.
fn hex(digits: &str) -> Option<Colour> {
    // `from_str_radix` would take a leading `+`.
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let width = match digits.len() {
        3 | 4 => 1,
        6 | 8 => 2,
        _ => return None,
    };
    let channels = (0..digits.len())
        .step_by(width)
        .map(|start| {
            let value = u8::from_str_radix(digits.get(start..start + width)?, 16).ok()?;
            Some(if width == 1 { value * 17 } else { value })
        })
        .collect::<Option<Vec<u8>>>()?;
    let (red, green, blue, alpha) = match channels[..] {
        [red, green, blue] => (red, green, blue, 255),
        [red, green, blue, alpha] => (red, green, blue, alpha),
        _ => return None,
    };
    Some(Colour {
        red: red.into(),
        green: green.into(),
        blue: blue.into(),
        alpha: f64::from(alpha) / 255.0,
    })
}

/// `rgb(…)`, `rgba(…)`, `hsl(…)` or `hsla(…)`, in any case.
fn function(text: &str) -> Option<Colour> {
    let (name, rest) = text.split_once('(')?;
    let ([first, second, third], alpha) = arguments(rest.strip_suffix(')')?)?;
    let alpha = alpha.map_or(Some(1.0), |alpha| fraction(alpha, 1.0))?;
    match name.to_ascii_lowercase().as_str() {
        "rgb" | "rgba" => Some(Colour {
            red: channel(first)?,
            green: channel(second)?,
            blue: channel(third)?,
            alpha,
        }),
        "hsl" | "hsla" => Some(from_hsl(
            hue(first)?,
            fraction(second, 100.0)?,
            fraction(third, 100.0)?,
            alpha,
        )),
        _ => None,
    }
}

/// The three values and the alpha, if any, of a colour function: `a, b, c` or `a, b, c, alpha`
/// with commas, or `a b c` or `a b c / alpha` without.
fn arguments(text: &str) -> Option<([&str; 3], Option<&str>)> {
    let (values, alpha) = if text.contains(',') {
        let mut values: Vec<&str> = text.split(',').map(str::trim).collect();
        let alpha = if values.len() == 4 {
            values.pop()
        } else {
            None
        };
        (values, alpha)
    } else {
        let (values, alpha) = match text.split_once('/') {
            Some((values, alpha)) => (values, Some(alpha.trim())),
            None => (text, None),
        };
        (values.split_whitespace().collect(), alpha)
    };
    Some((values.try_into().ok()?, alpha))
}

fn number(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|number| number.is_finite())
}

/// A red, green or blue channel: 0 to 255, or 0% to 100%.
fn channel(text: &str) -> Option<f64> {
    fraction(text, 255.0).map(|fraction| fraction * 255.0)
}

/// A fraction from 0 to 1 written as a percentage, or as a number from 0 to `whole`.
fn fraction(text: &str, whole: f64) -> Option<f64> {
    let (value, whole) = match text.strip_suffix('%') {
        Some(percent) => (number(percent)?, 100.0),
        None => (number(text)?, whole),
    };
    (0.0..=whole).contains(&value).then_some(value / whole)
}

/// Degrees, with or without `deg`, around the circle from red.
fn hue(text: &str) -> Option<f64> {
    number(text.strip_suffix("deg").unwrap_or(text)).map(|degrees| degrees.rem_euclid(360.0))
}

/// CSS's conversion: hue in degrees, saturation and lightness from 0 to 1.
fn from_hsl(hue: f64, saturation: f64, lightness: f64, alpha: f64) -> Colour {
    let amount = saturation * lightness.min(1.0 - lightness);
    let channel = |offset: f64| {
        let sector = (offset + hue / 30.0) % 12.0;
        255.0 * (lightness - amount * (sector - 3.0).min(9.0 - sector).clamp(-1.0, 1.0))
    };
    Colour {
        red: channel(0.0),
        green: channel(8.0),
        blue: channel(4.0),
        alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour's bytes and its hex, RGB and HSL forms.
    fn forms(text: &str) -> Option<([u8; 4], String, String, String)> {
        let colour = Colour::parse(text)?;
        Some((colour.bytes(), colour.hex(), colour.rgb(), colour.hsl()))
    }

    fn orange() -> Option<([u8; 4], String, String, String)> {
        Some((
            [255, 136, 0, 255],
            "#ff8800".into(),
            "rgb(255, 136, 0)".into(),
            "hsl(32, 100%, 50%)".into(),
        ))
    }

    #[test]
    fn reads_each_form_of_a_colour() {
        for text in [
            "#ff8800",
            "#FF8800",
            "#f80",
            "#ff8800ff",
            "#f80f",
            "rgb(255, 136, 0)",
            "rgb(255 136 0)",
            "RGBA(255,136,0,1)",
            "rgb(100% 53.33% 0%)",
            "rgb( 255 136 0 / 100% )",
            "hsl(32, 100%, 50%)",
            "hsla(32deg 100% 50% / 1)",
            "hsl(392 100 50)",
            "hsl(-328, 100%, 50%)",
        ] {
            assert_eq!(forms(text), orange(), "{text}");
        }
    }

    #[test]
    fn writes_alpha_when_not_opaque() {
        let half = Some((
            [255, 136, 0, 128],
            "#ff880080".into(),
            "rgba(255, 136, 0, 0.5)".into(),
            "hsla(32, 100%, 50%, 0.5)".into(),
        ));
        for text in [
            "#ff880080",
            "rgba(255, 136, 0, 0.5)",
            "rgb(255 136 0 / 50%)",
            "hsl(32 100% 50% / 0.5)",
        ] {
            assert_eq!(forms(text), half, "{text}");
        }
    }

    #[test]
    fn hsl_keeps_a_decimal_place() {
        assert_eq!(
            forms("#123456").map(|forms| forms.3),
            Some("hsl(210, 65.4%, 20.4%)".into())
        );
        assert_eq!(
            forms("#808080").map(|forms| forms.3),
            Some("hsl(0, 0%, 50.2%)".into()),
            "grey has no hue"
        );
        assert_eq!(
            forms("#ff0001").map(|forms| forms.3),
            Some("hsl(359.8, 100%, 50%)".into())
        );
    }

    #[test]
    fn leaves_what_isnt_a_colour() {
        for text in [
            "#",
            "#ff880",
            "#ggg",
            "#+f8",
            "# f80",
            "#hashtag",
            "ff8800",
            "rgb(256, 0, 0)",
            "rgb(-1, 0, 0)",
            "rgb(1, 2)",
            "rgb(1 2 3 4)",
            "rgb(1, 2, 3 / 0.5)",
            "rgb(1, 2, 3",
            "rgb(a, b, c)",
            "rgb(1, 2, 3, 2)",
            "rgb(1 2 3 /)",
            "rgb(inf 0 0)",
            "rgb(101% 0% 0%)",
            "hsl(32, 101%, 50%)",
            "hsl(32turn 100% 50%)",
            "xrgb(1, 2, 3)",
            "rgb",
        ] {
            assert_eq!(Colour::parse(text), None, "{text}");
        }
    }
}
