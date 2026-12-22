mod expression;
mod rates;
mod units;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use launcher_core::{
    Action, Former, Icon, Item, Plugin, ResultsChanged, Section, Setting, SettingKind, log,
    short_duration,
};

use expression::{Answer, Environment, Reading};
use units::{Error, Money, Quantity, Rates};

pub const NAME: &str = "Calculator";

/// The canonical ISO 4217 code for a supported currency, matched ignoring case.
pub fn currency_code(code: &str) -> Option<&'static str> {
    units::currency_code(code)
}

/// Every currency the calculator supports, as ISO 4217 codes.
pub fn currency_codes() -> impl Iterator<Item = &'static str> {
    units::CURRENCIES.iter().map(|currency| currency.code)
}

/// The system locale's currency, when it's one of the supported ECB currencies.
pub fn system_currency() -> Option<&'static str> {
    let code = os_currency()?;
    currency_code(&code)
}

#[cfg(target_os = "macos")]
fn os_currency() -> Option<String> {
    use objc2_core_foundation::{CFLocale, CFString, kCFLocaleCurrencyCode};

    let locale = CFLocale::current()?;
    // SAFETY: `kCFLocaleCurrencyCode` is CoreFoundation's own key.
    let value = unsafe { CFLocale::value(&locale, kCFLocaleCurrencyCode) }?;
    value
        .downcast::<CFString>()
        .ok()
        .map(|code| code.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn os_currency() -> Option<String> {
    // SAFETY: `newlocale` and `uselocale` only affect this thread, and `previous` is restored
    // before `freelocale` frees `locale`.
    unsafe {
        let locale = libc::newlocale(libc::LC_MONETARY_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return None;
        }
        let previous = libc::uselocale(locale);
        let code = libc::localeconv()
            .as_ref()
            .filter(|conv| !conv.int_curr_symbol.is_null())
            .and_then(|conv| std::ffi::CStr::from_ptr(conv.int_curr_symbol).to_str().ok())
            .map(|code| code.trim().to_owned())
            .filter(|code| !code.is_empty());
        libc::uselocale(previous);
        libc::freelocale(locale);
        code
    }
}

#[cfg(not(unix))]
fn os_currency() -> Option<String> {
    None
}
/// How often to check whether the cached rates are a day old. Hourly rather than sleeping a
/// day, since a sleeping Mac doesn't advance a thread's sleep.
const RATES_CHECK: Duration = Duration::from_secs(60 * 60);
/// How soon to try again while no rates have loaded, as at login before the network is up.
const RATES_RETRY: Duration = Duration::from_secs(60);
/// A query with a number is almost surely a calculation. Only an app whose name starts with it,
/// as "1Password" does with "1pass", ranks higher.
const CALCULATION: u8 = 90;
/// A word such as `pi` may as well be the start of an app's name: below an app with a word
/// starting with it (Pixelmator), above looser matches (Preview).
const CONSTANT: u8 = 80;
const SIGNIFICANT_DIGITS: i32 = 6;
const DATE_FORMAT: &str = "%A, %-d %B %Y";
/// A narrow no-break space, as SI writes `2 000 000`: narrower than the space before a unit, and
/// never wrapped.
const DIGIT_SEPARATOR: char = '\u{202f}';

pub struct Calc {
    rates: Arc<Mutex<ExchangeRates>>,
    currency: Option<&'static str>,
}

/// What the calculator has of exchange rates.
enum ExchangeRates {
    Loading,
    Unavailable,
    /// The rates, and when the ECB fixed them.
    Loaded(Box<Rates>, Timestamp),
}

/// Only the thread keeping rates current writes them, assigning whole values, so a panic while
/// they're locked can't leave them half-written: they're used even poisoned.
fn lock(rates: &Mutex<ExchangeRates>) -> MutexGuard<'_, ExchangeRates> {
    rates.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for Calc {
    fn default() -> Self {
        Self::new()
    }
}

impl Calc {
    /// A calculator without exchange rates or a default currency: currencies say rates are loading.
    pub fn new() -> Self {
        Self {
            rates: Arc::new(Mutex::new(ExchangeRates::Loading)),
            currency: None,
        }
    }

    /// Loads exchange rates in the background, from the cache in `directory` or the ECB, and
    /// keeps them a day old at most. Calls `changed` whenever the answers change.
    pub fn start(
        directory: PathBuf,
        currency: Option<&'static str>,
        changed: ResultsChanged,
    ) -> Self {
        let mut calc = Self::new();
        calc.currency = currency;
        let rates = Arc::downgrade(&calc.rates);
        thread::spawn(move || keep_rates_current(&directory, &rates, &*changed));
        calc
    }
}

/// Assigns `update` and says the answers changed; false once the calculator is gone.
fn deliver(rates: &Weak<Mutex<ExchangeRates>>, changed: &dyn Fn(), update: ExchangeRates) -> bool {
    let Some(rates) = rates.upgrade() else {
        return false;
    };
    *lock(&rates) = update;
    changed();
    true
}

/// Runs until the calculator, which holds `rates`, is gone.
fn keep_rates_current(directory: &Path, rates: &Weak<Mutex<ExchangeRates>>, changed: &dyn Fn()) {
    let mut loaded = None;
    let mut told_unavailable = false;
    loop {
        // The calculator may have gone while fetching, as when settings turn it off.
        if rates.strong_count() == 0 {
            return;
        }
        let delivered = match rates::current(directory) {
            Some((current, date)) if loaded != Some(date) => {
                log!("exchange rates of {date} loaded");
                loaded = Some(date);
                deliver(
                    rates,
                    changed,
                    ExchangeRates::Loaded(Box::new(current), rates::fixed_at(date)),
                )
            }
            // Only before any loaded: older rates beat none.
            None if loaded.is_none() && !told_unavailable => {
                told_unavailable = true;
                deliver(rates, changed, ExchangeRates::Unavailable)
            }
            _ => true,
        };
        if !delivered {
            return;
        }
        thread::sleep(if loaded.is_some() {
            RATES_CHECK
        } else {
            RATES_RETRY
        });
    }
}

/// A muted row saying why a calculation has no answer.
fn notice(title: &str) -> Item {
    Item::notice(title, "", Icon::Calculator, CALCULATION)
}

/// The answer to `query` and how it was read, with its relevance; `Err` with the row to show
/// instead, if there is one.
fn calculate<'query>(
    exchange_rates: &ExchangeRates,
    currency: Option<&'static str>,
    query: &'query str,
) -> Result<(Reading<'query>, Answer, u8), Option<Item>> {
    let has_number = query.chars().any(|character| character.is_ascii_digit());
    // A lone letter such as `e` is more likely the start of an app's name than a constant.
    if !has_number && query.chars().nth(1).is_none() {
        return Err(None);
    }
    let rates = match exchange_rates {
        ExchangeRates::Loaded(rates, _) => Some(&**rates),
        ExchangeRates::Loading | ExchangeRates::Unavailable => None,
    };
    let environment = Environment::new(rates, currency);
    let (reading, answer) = match expression::resolve(query, &environment) {
        Ok(answer) => answer,
        Err(Error::RatesMissing) if has_number => {
            return Err(Some(notice(match exchange_rates {
                ExchangeRates::Unavailable => "Exchange rates unavailable",
                _ => "Loading exchange rates…",
            })));
        }
        Err(_) => return Err(None),
    };
    // Bare words such as an app name are often units ("m", "day"), but echoing them back as
    // "1 m" is noise in a launcher. Only a plain number, as `pi` is, says something.
    let relevance = match &answer {
        _ if has_number => CALCULATION,
        // Only a conversion such as `now to unix` answers in text, and no app's name has one.
        Answer::Text(_) => CALCULATION,
        Answer::Quantity(quantity) if quantity.is_plain() => CONSTANT,
        _ => return Err(None),
    };
    Ok((reading, answer, relevance))
}

impl Plugin for Calc {
    fn name(&self) -> &str {
        NAME
    }

    fn settings() -> Vec<Setting> {
        let choices = ["auto", "none"]
            .into_iter()
            .chain(currency_codes())
            .map(String::from)
            .collect();
        vec![Setting {
            key: "currency".into(),
            title: "Currency".into(),
            description: "Currency that bare foreign amounts (such as \"$50\") and trailing \
                conversions (\"$50 in\") convert to. \"auto\" uses the system region's currency, \
                \"none\" turns auto-conversion off, or use an ECB currency code such as \"EUR\"."
                .into(),
            kind: SettingKind::Choice {
                default: "auto".into(),
                choices,
            },
            former: Former::default(),
        }]
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        // Held for the query; the thread keeping rates current writes them once a day.
        let exchange_rates = lock(&self.rates);
        let (reading, answer, relevance) = match calculate(&exchange_rates, self.currency, query) {
            Ok(calculated) => calculated,
            Err(notice) => return notice.into_iter().collect(),
        };
        let subtitle = match (&*exchange_rates, &answer) {
            (ExchangeRates::Loaded(_, fixed), Answer::Quantity(quantity))
                if quantity.is_money() =>
            {
                rates_age(*fixed, Timestamp::now())
            }
            (_, Answer::Quantity(quantity)) => expression::unix_time(quantity)
                .map(|time| format!("Unix time · {}", time.strftime("%a %-d %b %Y, %H:%M:%S %Z")))
                .unwrap_or_default(),
            _ => String::new(),
        };
        let icon = match &answer {
            Answer::Date(_) | Answer::Time(_) => Icon::Clock,
            _ if reading.is_conversion() => Icon::Conversion,
            Answer::Quantity(_) | Answer::Text(_) => Icon::Calculator,
        };
        let (title, copied) = shown(&answer);
        vec![Item {
            title,
            subtitle,
            icon,
            action: Action::Copy(copied),
            has_detail: true,
            relevance,
        }]
    }

    /// How the query was read, the answer to full precision if that says more than what's copied,
    /// and a time, or a number that reads as a Unix time, in local time and UTC. Worked out
    /// again, as most answers are never opened.
    fn detail(&mut self, query: &str, _item: &Item) -> Vec<Section> {
        let exchange_rates = lock(&self.rates);
        let Ok((reading, answer, _)) = calculate(&exchange_rates, self.currency, query) else {
            return Vec::new();
        };
        let mut detail = vec![Section::mono("Input", reading.to_string())];
        match &answer {
            Answer::Quantity(quantity) => {
                let precise = in_full(quantity);
                if precise != shown(&answer).1 {
                    detail.push(Section::mono("Full precision", precise));
                }
                if let ExchangeRates::Loaded(_, fixed) = &*exchange_rates
                    && quantity.is_money()
                {
                    let local = fixed.to_zoned_datetime(TimeZone::system());
                    detail.push(Section::mono(
                        "Exchange rates",
                        format!(
                            "ECB reference rates, fixed {}",
                            local.strftime("%a %-d %b %Y, %H:%M %Z")
                        ),
                    ));
                }
                if let Some(time) = expression::unix_time(quantity) {
                    detail.push(Section::mono("As a Unix time", local_and_utc(&time)));
                }
            }
            Answer::Time(time) => detail.push(Section::mono("Local and UTC", local_and_utc(time))),
            Answer::Text(_) | Answer::Date(_) => {}
        }
        detail
    }

    /// Other forms of the answer to copy: a quantity's number without its unit and to full
    /// precision, a Unix time as a time and a time as a Unix time, and a date as it's shown.
    fn actions(&mut self, query: &str, _item: &Item) -> Vec<Action> {
        let exchange_rates = lock(&self.rates);
        let Ok((_, answer, _)) = calculate(&exchange_rates, self.currency, query) else {
            return Vec::new();
        };
        let forms = match &answer {
            Answer::Quantity(quantity) => {
                let number = match quantity.as_money() {
                    Some(money) => {
                        let sign = sign(quantity.magnitude, &money);
                        format!("{sign}{}", fixed(quantity.magnitude, &money))
                    }
                    None => rounded(quantity.magnitude).replace(DIGIT_SEPARATOR, ""),
                };
                let time = expression::unix_time(quantity).map(|time| iso(&time));
                [number, in_full(quantity)]
                    .into_iter()
                    .chain(time)
                    .collect()
            }
            Answer::Time(time) => vec![time.timestamp().as_second().to_string()],
            Answer::Date(_) => vec![shown(&answer).0],
            Answer::Text(_) => Vec::new(),
        };
        forms.into_iter().map(Action::Copy).collect()
    }
}

/// How long ago the ECB fixed the rates. A clock behind the ECB's counts as no time.
fn rates_age(fixed: Timestamp, now: Timestamp) -> String {
    let age = now.duration_since(fixed).max(SignedDuration::ZERO);
    format!("ECB rates from {} ago", short_duration(age.unsigned_abs()))
}

/// An answer as shown and as copied.
fn shown(answer: &Answer) -> (String, String) {
    match answer {
        Answer::Text(text) => (text.clone(), text.clone()),
        Answer::Date(date) => (date.strftime(DATE_FORMAT).to_string(), date.to_string()),
        Answer::Time(time) => (
            time.strftime(&format!("{DATE_FORMAT}, %H:%M")).to_string(),
            iso(time),
        ),
        Answer::Quantity(quantity) => {
            if let Some(money) = quantity.as_money() {
                return amounts(quantity.magnitude, &money);
            }
            let unit = unit_suffix(quantity);
            let shown = rounded(quantity.magnitude);
            (
                format!("{shown}{unit}"),
                // Digit separators read well but break pasting into most other apps.
                format!("{}{unit}", shown.replace(DIGIT_SEPARATOR, "")),
            )
        }
    }
}

/// `time` to the second, and the millisecond when it has any, with `between` its date and time.
/// Times from `now` carry nanoseconds, which say nothing.
fn to_the_millisecond(time: &ZonedDateTime, between: char) -> String {
    let milliseconds = match time.millisecond() {
        0 => String::new(),
        milliseconds => format!(".{milliseconds:03}"),
    };
    let format = format!("%Y-%m-%d{between}%H:%M:%S");
    format!("{}{milliseconds}", time.strftime(&format))
}

/// `time` in ISO 8601 with its offset, as a time is copied.
fn iso(time: &ZonedDateTime) -> String {
    format!("{}{}", to_the_millisecond(time, 'T'), time.strftime("%:z"))
}

/// `time` on one line and in UTC on the next.
fn local_and_utc(time: &ZonedDateTime) -> String {
    let utc = time.with_time_zone(TimeZone::UTC);
    format!(
        "{} {}\n{} UTC",
        to_the_millisecond(time, ' '),
        time.strftime("%Z (%:z)"),
        to_the_millisecond(&utc, ' ')
    )
}

/// A quantity to full precision.
fn in_full(quantity: &Quantity) -> String {
    match quantity.as_money() {
        Some(money) => money_text(
            &money,
            sign(quantity.magnitude, &money),
            &precise(quantity.magnitude.abs()),
        ),
        None => format!("{}{}", precise(quantity.magnitude), unit_suffix(quantity)),
    }
}

fn unit_suffix(quantity: &Quantity) -> String {
    if quantity.is_plain() {
        String::new()
    } else {
        format!(" {}", quantity.unit_name())
    }
}

/// `value` to the currency's smallest unit, halves away from zero.
fn to_smallest_unit(value: f64, money: &Money) -> f64 {
    let scale = 10f64.powi(money.decimals as i32);
    (value * scale).round() / scale
}

/// The minus sign of an amount, unless it rounds to nothing, which isn't `-€0.00`.
fn sign(value: f64, money: &Money) -> &'static str {
    if to_smallest_unit(value, money) < 0.0 {
        "-"
    } else {
        ""
    }
}

fn money_text(money: &Money, sign: &str, number: &str) -> String {
    if money.symbol_first {
        format!("{sign}{}{number}", money.symbol)
    } else {
        format!("{sign}{number} {}", money.symbol)
    }
}

/// An amount to the currency's smallest unit, without its sign, symbol or digit separators:
/// `9.60`.
fn fixed(value: f64, money: &Money) -> String {
    format!(
        "{:.*}",
        money.decimals,
        to_smallest_unit(value, money).abs()
    )
}

/// An amount as shown and as copied: to the currency's smallest unit, as `€9.60`, `¥1600` or
/// `0.95 CHF`.
fn amounts(value: f64, money: &Money) -> (String, String) {
    let sign = sign(value, money);
    let fixed = fixed(value, money);
    let (integer, fraction) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let point = if fraction.is_empty() { "" } else { "." };
    let grouped = if integer.len() >= 5 {
        group_thousands(integer)
    } else {
        integer.to_owned()
    };
    (
        money_text(money, sign, &format!("{grouped}{point}{fraction}")),
        money_text(money, sign, &fixed),
    )
}

/// Integers below this show whole, as `2^40` does: f64 holds them exactly.
const WHOLE_BELOW: f64 = 1e15;

/// `value` to `SIGNIFICANT_DIGITS`, or whole if it's an integer, with `DIGIT_SEPARATOR` between
/// groups of thousands in numbers of five digits or more: `2 000 000`, `0.333333`, `9.46073e12`.
fn rounded(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let scientific = format!("{:.*e}", (SIGNIFICANT_DIGITS - 1) as usize, value);
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let Ok(exponent) = exponent.parse::<i32>() else {
        return scientific;
    };
    let whole = value.fract() == 0.0 && value.abs() < WHOLE_BELOW;
    if !whole && !(-5..SIGNIFICANT_DIGITS).contains(&exponent) {
        return format!("{}e{exponent}", trim_fraction(mantissa));
    }
    let decimals = (SIGNIFICANT_DIGITS - 1 - exponent).max(0) as usize;
    let fixed = format!("{value:.decimals$}");
    let fixed = trim_fraction(&fixed);
    let (sign, unsigned) = match fixed.strip_prefix('-') {
        Some(unsigned) => ("-", unsigned),
        None => ("", fixed),
    };
    let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let integer = if integer.len() >= 5 {
        group_thousands(integer)
    } else {
        integer.to_owned()
    };
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{sign}{integer}{point}{fraction}")
}

fn trim_fraction(number: &str) -> &str {
    if number.contains('.') {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        number
    }
}

fn group_thousands(digits: &str) -> String {
    let mut grouped = String::with_capacity(digits.len() * 2);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(DIGIT_SEPARATOR);
        }
        grouped.push(digit);
    }
    grouped
}

/// `value` as precisely as an f64 holds it: the shortest text that reads back as it, in
/// scientific notation when very large or small.
fn precise(value: f64) -> String {
    let exponent = value.abs().log10().floor();
    if value != 0.0 && exponent.is_finite() && !(-5.0..15.0).contains(&exponent) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rates::RATES_FILE;
    use crate::rates::tests::ECB_XML;

    fn with_rates() -> Calc {
        let calc = Calc::new();
        if let Some((rates, date)) = rates::parse(ECB_XML) {
            *lock(&calc.rates) = ExchangeRates::Loaded(Box::new(rates), rates::fixed_at(date));
        }
        calc
    }

    fn titles(query: &str) -> Vec<String> {
        with_rates()
            .query(query)
            .into_iter()
            .map(|item| item.title)
            .collect()
    }

    /// The detail of each answer to `query`, as the shell would ask for it.
    fn sections(query: &str) -> Vec<Section> {
        let mut calc = with_rates();
        let items = calc.query(query);
        items
            .iter()
            .flat_map(|item| calc.detail(query, item))
            .collect()
    }

    /// How the calculator read `query`, from the detail.
    fn input(query: &str) -> Option<String> {
        sections(query)
            .into_iter()
            .find(|section| section.title == "Input")
            .map(|section| section.text)
    }

    fn title(query: &str) -> String {
        titles(query).join(" / ")
    }

    fn answers(queries: &[(&str, &str)]) {
        for (query, expected) in queries {
            assert_eq!(title(query), *expected, "{query}");
        }
    }

    fn shown(calc: &mut Calc, query: &str) -> Vec<(String, String)> {
        calc.query(query)
            .into_iter()
            .map(|item| (item.title, item.subtitle))
            .collect()
    }

    #[test]
    fn the_icon_says_what_kind_of_answer_it_is() {
        let icon = |query: &str| {
            with_rates()
                .query(query)
                .into_iter()
                .next()
                .map(|item| item.icon)
        };
        for (expected, queries) in [
            (Icon::Calculator, ["2 x 3", "5 ft + 11 in", "pi"].as_slice()),
            (
                Icon::Conversion,
                &[
                    "100 N to lbf",
                    "250 usd in eur",
                    "255 to hex",
                    "now to unix",
                ],
            ),
            (Icon::Clock, &["now + 90 days", "now + 2 h"]),
        ] {
            for query in queries {
                assert_eq!(icon(query).as_ref(), Some(&expected), "{query}");
            }
        }
        let mut calc = Calc {
            currency: Some("EUR"),
            ..with_rates()
        };
        let icons: Vec<Icon> = calc
            .query("$50")
            .into_iter()
            .map(|item| item.icon)
            .collect();
        assert_eq!(
            icons,
            [Icon::Conversion],
            "a bare foreign amount is converted without a target typed"
        );
    }

    #[test]
    fn the_rates_thread_ends_once_the_calculator_is_gone() -> std::io::Result<()> {
        // Fresh rates in the cache, so nothing is fetched.
        let cache = tempfile::tempdir()?;
        std::fs::write(cache.path().join(RATES_FILE), ECB_XML)?;
        let rates = Arc::downgrade(&Calc::new().rates);
        keep_rates_current(cache.path(), &rates, &|| {
            panic!("told the results changed with no calculator")
        });
        Ok(())
    }

    #[test]
    fn arithmetic() {
        answers(&[
            ("2 + 3 * 4", "14"),
            ("(1 + 2) x (3 + 4)", "21"),
            ("2 x 2", "4"),
            ("3x4", "12"),
            ("10 X 1.5", "15"),
            ("2x1000000", "2\u{202f}000\u{202f}000"),
            ("-2^2", "-4"),
            ("2^-1", "0.5"),
            ("2^3^2", "512"),
            ("1/3", "0.333333"),
            ("10!", "3\u{202f}628\u{202f}800"),
            ("50%", "0.5"),
            ("15% of 80", "12"),
            ("2^1000", "1.07151e301"),
            ("1e100", "1e100"),
            ("0.1 + 0.2", "0.3"),
            ("1/0", ""),
            ("6 ÷ 4", "1.5"),
            ("2 ** 10", "1024"),
        ]);
    }

    #[test]
    fn bases() {
        answers(&[
            ("0x10", "16"),
            ("0x10 x 2", "32"),
            ("0xff + 0b101", "260"),
            ("0o17", "15"),
            ("255 to hex", "0xff"),
            ("2^70 to binary", &format!("0b1{}", "0".repeat(70))),
            ("2^70 -> bin", &format!("0b1{}", "0".repeat(70))),
            ("1.5 to hex", ""),
        ]);
    }

    #[test]
    fn functions_and_constants() {
        answers(&[
            ("sqrt(2)*pi", "4.44288"),
            ("sqrt(16 m^2)", "4 m"),
            ("ln(2)", "0.693147"),
            ("log10(1000)", "3"),
            ("sin(30 deg)", "0.5"),
            ("cos(pi)", "-1"),
            ("2 pi", "6.28319"),
            ("2e", "5.43656"),
            ("e*e", "7.38906"),
            ("1 c to km/s", "299\u{202f}792 km/s"),
        ]);
    }

    #[test]
    fn units() {
        answers(&[
            ("5 km to m", "5000 m"),
            ("2 x 3 km", "6 km"),
            ("2 x 1000000 m", "2\u{202f}000\u{202f}000 m"),
            ("10 kg to lb", "22.0462 lb"),
            ("10 kg -> lb", "22.0462 lb"),
            ("100 km/h to mph", "62.1371 mph"),
            ("100 km / 2 h", "50 km/h"),
            ("3 m * 2 m", "6 m²"),
            ("1 km / 1 m", "1000"),
            ("1 lightyear to km", "9.46073e12 km"),
            ("5 feet 11 inches to cm", "180.34 cm"),
            ("3 hours 20 min to min", "200 min"),
            ("5 in to cm", "12.7 cm"),
            ("5 m in cm", "500 cm"),
            ("1 acre to m^2", "4046.86 m²"),
            ("1 m²", "1 m²"),
            ("3 m² to ft²", "32.2917 ft²"),
            ("6 m² / 2 m", "3 m"),
            ("(2 m)^0", "1"),
            ("(1 farad)^40", "1 farad⁴⁰"),
            ("5 in cm", "12.7 cm"),
            ("1 m in in", "39.3701 in"),
            ("1 gal to L", "3.78541 L"),
            ("1 atm to psi", "14.6959 psi"),
            ("1 kWh to J", "3\u{202f}600\u{202f}000 J"),
            ("2 lux", "2 lx"),
            ("30 deg to rad", "0.523599 rad"),
        ]);
    }

    #[test]
    fn force_power_and_torque() {
        answers(&[
            ("100 N to lbf", "22.4809 lbf"),
            ("1 lbf to N", "4.44822 N"),
            ("1 hp to kW", "0.7457 kW"),
            ("1 metric_hp to kW", "0.735499 kW"),
            ("1 hp to kw", "0.7457 kW"),
            ("5kw to W", "5000 W"),
            ("100 lbft to Nm", "135.582 N·m"),
            ("100 lb-ft to N m", "135.582 N·m"),
            ("1 Nm / 1 s to W", "1 W"),
        ]);
        for torque in [
            "100 Nm to ftlb",
            "100 nm to ftlb",
            "100 N m to ft-lb",
            "100Nm to ft lbf",
        ] {
            assert_eq!(title(torque), "73.7562 ft·lbf", "{torque}");
        }
    }

    #[test]
    fn a_conversion_picks_the_meaning_that_fits() {
        answers(&[
            ("10 hp to ps", "10.1387 PS"),
            ("10 ps to hp", "9.8632 hp"),
            ("1 ps to s", "1e-12 s"),
            ("10 nm to m", "1e-8 m"),
            ("10 nm to ft lbf", "7.37562 ft·lbf"),
            ("10 ft lbf to nm", "13.5582 N·m"),
            ("1 nm to m", "1e-9 m"),
            ("10 nm * 2", "20 nm"),
            ("1 nm to s", ""),
        ]);
        assert_eq!(input("10 nm to ft lbf"), Some("10 N·m ➞ ft lbf".into()));
        assert_eq!(input("10 hp to ps"), Some("10 hp ➞ PS".into()));
        assert_eq!(input("10 nm to m"), Some("10 nm ➞ m".into()));
    }

    #[test]
    fn a_unit_in_the_wrong_case_is_read_in_the_right_one() {
        answers(&[
            ("1000kb to mb", "1 MB"),
            ("2 GB to mb", "2000 MB"),
            ("1 mB to B", "1\u{202f}000\u{202f}000 B"),
            ("5 ms to S", ""),
            ("1 Km", "1 km"),
            ("1 KILOMETRE to m", "1000 m"),
            ("100 NM to ft lbf", "73.7562 ft·lbf"),
            ("100 NM to m", "1e-7 m"),
            ("1 Gb to MB", "125 MB"),
            ("8 Mb to MB", "1 MB"),
            ("100 Mb/s * 1 h to GB", "45 GB"),
            ("1 gb to MB", "1000 MB"),
            ("2 c to K", ""),
            ("1 KW to W", "1000 W"),
            ("1 Ps to s", "1e15 s"),
        ]);
        assert_eq!(input("5 Km to m"), Some("5 km ➞ m".into()));
        for word in ["Day", "SAFARI", "Terminal"] {
            assert_eq!(title(word), "", "{word}");
        }
    }

    #[test]
    fn a_unit_in_the_right_case_keeps_it() {
        answers(&[
            ("1 mW to W", "0.001 W"),
            ("1 MW to W", "1\u{202f}000\u{202f}000 W"),
            ("1 mW to MW", "1e-9 MW"),
            // Typed in a case that means something, a unit isn't swapped to make a query work.
            ("5 MS to s", ""),
            ("10 Nm to m", ""),
            ("1 S to ms", ""),
            ("1 T to kg", ""),
        ]);
        assert_eq!(input("10 NM ^ 2"), Some("10 (N·m) ^ 2".into()));
    }

    #[test]
    fn detail_shows_the_reading_and_full_precision() {
        let detail = |query| {
            sections(query)
                .into_iter()
                .map(|section| (section.title, section.text))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            detail("100 N to lbf"),
            [
                ("Input".into(), "100 N ➞ lbf".into()),
                ("Full precision".into(), "22.48089430997105 lbf".into()),
            ]
        );
        assert_eq!(
            detail("2x1000000"),
            [("Input".into(), "2 × 1000000".into())],
            "precision matching what ↵ copies adds nothing"
        );
    }

    #[test]
    fn temperature_and_data() {
        answers(&[
            ("20 °C to °F", "68 °F"),
            ("20 C to F", "68 °F"),
            ("-40 degF to degC", "-40 °C"),
            ("0 K to celsius", "-273.15 °C"),
            ("20 °C + 5 K", "25 °C"),
            ("1 GiB to MB", "1073.74 MB"),
            ("1 MB to KiB", "976.562 KiB"),
            ("8 bit to B", "1 B"),
            ("2 KB to B", "2000 B"),
            ("1 kbps * 1 min to KB", "7.5 kB"),
            ("100 Mbit/s * 1 h to GB", "45 GB"),
        ]);
    }

    #[test]
    fn dates() {
        let today = jiff::ZonedDateTime::now().date();
        let years = |years: i64| {
            today
                .checked_add(jiff::Span::new().years(years))
                .map(|date| date.strftime(DATE_FORMAT).to_string())
                .unwrap_or_default()
        };
        let day = |days: i64| {
            today
                .checked_add(jiff::Span::new().days(days))
                .map(|date| date.strftime(DATE_FORMAT).to_string())
                .unwrap_or_default()
        };
        answers(&[
            ("today + 3 days", &day(3)),
            ("today - 1 week", &day(-7)),
            ("2 days + today", &day(2)),
            ("tomorrow + 1 day", &day(2)),
            ("today + 1 decade", &years(10)),
            ("today - 2 centuries", &years(-200)),
            ("today + 36 hours", ""),
            ("today * 2", ""),
            ("today + 3 m", ""),
            ("today + 1 day to m", ""),
        ]);
        assert_eq!(
            with_rates()
                .query("today + 1 month")
                .into_iter()
                .map(|item| item.action)
                .collect::<Vec<_>>(),
            [Action::Copy(
                today
                    .checked_add(jiff::Span::new().months(1))
                    .map(|date| date.to_string())
                    .unwrap_or_default()
            )],
            "a calendar month, copied as ISO 8601"
        );
        for query in ["now + 3 hours", "now() + 2 days", "now - 1 year"] {
            assert_eq!(titles(query).len(), 1, "{query}");
        }
        for word in ["today", "now", "now()", "tomorrow"] {
            assert_eq!(title(word), "", "{word} is a word, not a calculation");
        }
    }

    fn local(timestamp: jiff::Timestamp) -> jiff::ZonedDateTime {
        timestamp.to_zoned_datetime(jiff::tz::TimeZone::system())
    }

    fn copied(query: &str) -> Vec<Action> {
        with_rates()
            .query(query)
            .into_iter()
            .map(|item| item.action)
            .collect()
    }

    fn section(query: &str, title: &str) -> Option<String> {
        sections(query)
            .into_iter()
            .find(|section| section.title == title)
            .map(|section| section.text)
    }

    #[test]
    fn a_number_beside_a_duration_is_a_unix_time() -> Result<(), jiff::Error> {
        let next_day = local(jiff::Timestamp::from_second(1_795_844_414)?);
        let title = next_day
            .strftime(&format!("{DATE_FORMAT}, %H:%M"))
            .to_string();
        answers(&[
            ("1795758014 + 1 day", &title),
            ("(1795758014) + 1 day", &title),
            ("1 day + 1795758014", &title),
            ("1795758014000 + 1 day", &title),
            ("1795930814 - 1 day", &title),
            ("2 + 1 day", ""),
            ("123456789 + 1 day", ""),
            ("1795758014.123 + 1 day", &title),
            ("1795758014123.5 + 1 day", ""),
        ]);
        assert_eq!(
            copied("1795758014 + 1 day"),
            [Action::Copy(
                next_day.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
            )],
            "whole seconds copy without a fraction"
        );
        let with_milliseconds = next_day.strftime("%Y-%m-%dT%H:%M:%S.123%:z").to_string();
        for query in ["1795758014123 + 1 day", "1795758014.123 + 1 day"] {
            assert_eq!(
                copied(query),
                [Action::Copy(with_milliseconds.clone())],
                "{query}"
            );
        }
        for action in copied("now + 1 hour") {
            let Action::Copy(text) = action else {
                panic!("copies");
            };
            let fraction = text
                .split_once('.')
                .and_then(|(_, rest)| rest.split(['+', '-']).next());
            assert!(fraction.is_none_or(|digits| digits.len() == 3), "{text}");
        }
        Ok(())
    }

    /// What the menu of each answer to `query` offers to copy, besides what ↵ copies.
    fn forms(query: &str) -> Vec<String> {
        let mut calc = with_rates();
        let items = calc.query(query);
        items
            .iter()
            .flat_map(|item| calc.actions(query, item))
            .map(|action| match action {
                Action::Copy(text) => text,
                other => panic!("{query} offers {other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_menu_copies_other_forms_of_the_answer() -> Result<(), jiff::Error> {
        let cases: [(&str, &[&str]); 6] = [
            ("1/3", &["0.333333", "0.3333333333333333"]),
            ("2 km to m", &["2000", "2000 m"]),
            ("12345 m", &["12345", "12345 m"]),
            ("10 eur", &["10.00", "€10"]),
            ("-5 eur", &["-5.00", "-€5"]),
            ("255 to hex", &[]),
        ];
        for (query, expected) in cases {
            assert_eq!(forms(query), expected, "{query}");
        }
        let time = local(jiff::Timestamp::from_second(1_795_758_014)?);
        assert_eq!(
            forms("1795758014"),
            [
                "1795758014".into(),
                "1795758014".into(),
                time.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
            ],
            "a Unix time as a time"
        );
        assert_eq!(
            forms("1795758014 + 1 day"),
            ["1795844414"],
            "a time as a Unix time"
        );
        assert_eq!(
            forms("today + 1 month"),
            [title("today + 1 month")],
            "a date as it's shown"
        );
        Ok(())
    }

    #[test]
    fn converts_to_a_unix_time() -> Result<(), jiff::Error> {
        answers(&[
            ("1795758014 + 1 day to unix", "1795844414"),
            ("1795758014 + 1 day to unix ms", "1795844414000"),
            ("1795758014000 to unix", "1795758014"),
            ("1795758014 to unix ms", "1795758014000"),
            ("5 to unix", ""),
            ("1 m to unix", ""),
        ]);
        let midnight = jiff::ZonedDateTime::now()
            .date()
            .to_zoned_datetime(jiff::tz::TimeZone::system())?;
        assert_eq!(
            copied("today to unix"),
            [Action::Copy(midnight.timestamp().as_second().to_string())]
        );
        assert_eq!(titles("now to unix").len(), 1);
        assert_eq!(input("now to unix ms"), Some("now ➞ unix ms".into()));
        Ok(())
    }

    #[test]
    fn a_unix_time_shows_in_local_time_and_utc() -> Result<(), jiff::Error> {
        let time = local(jiff::Timestamp::from_second(1_795_758_014)?);
        assert_eq!(
            shown(&mut with_rates(), "1795758014"),
            [(
                "1\u{202f}795\u{202f}758\u{202f}014".into(),
                format!("Unix time · {}", time.strftime("%a %-d %b %Y, %H:%M:%S %Z"))
            )]
        );
        assert_eq!(
            shown(&mut with_rates(), "12345"),
            [("12\u{202f}345".into(), String::new())]
        );
        let local_line = time.strftime("%Y-%m-%d %H:%M:%S %Z (%:z)");
        assert_eq!(
            section("1795758014", "As a Unix time"),
            Some(format!("{local_line}\n2026-11-27 05:40:14 UTC"))
        );
        assert!(
            section("1795758014123", "As a Unix time")
                .is_some_and(|text| text.ends_with("05:40:14.123 UTC"))
        );
        assert_eq!(
            section("1795758014 + 1 day", "Local and UTC").map(|text| text.lines().count()),
            Some(2)
        );
        assert_eq!(section("12345", "As a Unix time"), None);
        Ok(())
    }

    #[test]
    fn currencies() {
        answers(&[
            ("100 USD to EUR", "€80.00"),
            ("12 usd to eur", "€9.60"),
            ("£20 to EUR", "€25.00"),
            ("$5 to EUR", "€4.00"),
            ("100USD to EUR", "€80.00"),
            ("100 EUR + 5 €", "€105.00"),
            ("-5 €", "-€5.00"),
            ("1000000 USD to EUR", "€800\u{202f}000.00"),
            ("10 € to ¥", "¥1600"),
            ("0.01 EUR to JPY", "¥2"),
            ("1 GBP to KRW", "1875 KRW"),
            ("0.0333 EUR to ISK", "5 ISK"),
            ("5 €/kg", "5 €/kg"),
            ("1 EUR / 1 USD", "1.25"),
            ("100 CHF to EUR", ""),
        ]);
        assert_dated(&mut with_rates());
        let items = with_rates().query("1000000 USD / 3 to EUR");
        assert_eq!(
            items
                .iter()
                .map(|item| (&item.title, &item.action))
                .collect::<Vec<_>>(),
            [(
                &"€266\u{202f}666.67".to_owned(),
                &Action::Copy("€266666.67".into())
            )],
            "copied without separators"
        );
        assert_eq!(
            sections("1000000 USD / 3 to EUR")
                .into_iter()
                .find(|section| section.title == "Full precision")
                .map(|section| section.text),
            Some("€266666.6666666667".into())
        );
        assert_eq!(
            shown(&mut with_rates(), "2 m"),
            [("2 m".into(), String::new())],
            "only money is dated"
        );
    }

    #[test]
    fn currency_before_rates_load_says_so() {
        let mut calc = Calc::new();
        assert_eq!(
            calc.query("100 USD to EUR"),
            [notice("Loading exchange rates…")]
        );
        assert_eq!(
            calc.query("£20 to EUR"),
            [notice("Loading exchange rates…")]
        );
        assert_eq!(
            calc.query("100USD to EUR"),
            [notice("Loading exchange rates…")]
        );
        assert_eq!(
            shown(&mut calc, "100 EUR + 5 €"),
            [("€105.00".into(), String::new())]
        );
        assert_eq!(calc.query("100 parsecs + 2 usd2"), []);
        *lock(&calc.rates) = ExchangeRates::Unavailable;
        assert_eq!(
            calc.query("100 USD to EUR"),
            [notice("Exchange rates unavailable")]
        );
    }

    #[test]
    fn fresh_cached_rates_load_in_the_background() -> Result<(), Box<dyn std::error::Error>> {
        let cache = tempfile::tempdir()?;
        std::fs::write(cache.path().join(RATES_FILE), ECB_XML)?;
        let (loaded, wait) = std::sync::mpsc::channel();
        let mut calc = Calc::start(
            cache.path().to_path_buf(),
            None,
            Arc::new(move || {
                loaded.send(()).ok();
            }),
        );
        wait.recv_timeout(Duration::from_secs(10))?;
        assert_dated(&mut calc);
        Ok(())
    }

    #[test]
    fn a_panic_holding_the_rates_loses_none() {
        let mut calc = with_rates();
        let held = std::panic::catch_unwind(|| {
            let _held = calc.rates.lock();
            panic!("panicking with the rates locked");
        });
        assert!(held.is_err() && calc.rates.is_poisoned());
        assert_dated(&mut calc);
    }

    /// The test's rates answer in euros, saying how old they are, which depends on today.
    fn assert_dated(calc: &mut Calc) {
        let fixed = rates::fixed_at(jiff::civil::date(2026, 11, 21));
        assert_eq!(
            shown(calc, "100 USD to EUR"),
            [("€80.00".into(), rates_age(fixed, jiff::Timestamp::now()))]
        );
    }

    #[test]
    fn money_says_how_old_its_rates_are() -> Result<(), jiff::Error> {
        let fixed = rates::fixed_at(jiff::civil::date(2026, 11, 21));
        assert_eq!(
            fixed,
            "2026-11-21T13:10:00Z".parse()?,
            "14:10 in Frankfurt, in winter"
        );
        assert_eq!(
            rates::fixed_at(jiff::civil::date(2026, 7, 1)),
            "2026-07-01T12:10:00Z".parse()?,
            "and in summer"
        );
        let after = |hours| fixed + jiff::SignedDuration::from_hours(hours);
        assert_eq!(rates_age(fixed, after(18)), "ECB rates from 18 h ago");
        assert_eq!(rates_age(fixed, after(72)), "ECB rates from 3 d ago");
        assert_eq!(
            rates_age(fixed, after(-1)),
            "ECB rates from 0 s ago",
            "a clock behind the ECB's"
        );
        Ok(())
    }

    #[test]
    fn money_details_when_its_rates_were_fixed() {
        let section = |query| {
            sections(query)
                .into_iter()
                .find(|section| section.title == "Exchange rates")
                .map(|section| section.text)
        };
        let fixed = rates::fixed_at(jiff::civil::date(2026, 11, 21))
            .to_zoned_datetime(TimeZone::system())
            .strftime("%a %-d %b %Y, %H:%M %Z")
            .to_string();
        assert_eq!(
            section("100 USD to EUR"),
            Some(format!("ECB reference rates, fixed {fixed}"))
        );
        assert_eq!(section("2 m"), None);
    }

    #[test]
    fn bare_foreign_amounts_and_trailing_conversions_use_the_default_currency() {
        let mut calc = with_rates();
        calc.currency = Some("EUR");
        let answer = |calc: &mut Calc, query| {
            calc.query(query)
                .into_iter()
                .map(|item| item.title)
                .collect::<Vec<_>>()
        };
        let input = |calc: &mut Calc, query| {
            let item = calc.query(query).into_iter().next();
            item.and_then(|item| {
                calc.detail(query, &item)
                    .into_iter()
                    .find(|section| section.title == "Input")
                    .map(|section| section.text)
            })
        };

        // Bare foreign amounts convert to EUR.
        assert_eq!(answer(&mut calc, "$100"), ["€80.00"]);
        assert_eq!(input(&mut calc, "$100"), Some("$ 100 ➞ EUR".into()));
        assert_eq!(answer(&mut calc, "100 usd"), ["€80.00"]);
        assert_eq!(answer(&mut calc, "-$100"), ["-€80.00"]);
        assert_eq!(answer(&mut calc, "-100 usd"), ["-€80.00"]);

        // Bare amounts already in the default currency stay as they are.
        assert_eq!(answer(&mut calc, "€50"), ["€50.00"]);
        assert_eq!(input(&mut calc, "€50"), Some("€ 50".into()));

        // Arithmetic stays in the input currency unless converted.
        assert_eq!(answer(&mut calc, "$50 + $50"), ["$100.00"]);
        assert_eq!(answer(&mut calc, "2 * $50"), ["$100.00"]);

        // Trailing conversions convert any money expression to the default currency.
        assert_eq!(answer(&mut calc, "$100 in"), ["€80.00"]);
        assert_eq!(input(&mut calc, "$100 in"), Some("$ 100 ➞ EUR".into()));
        assert_eq!(answer(&mut calc, "100 usd to"), ["€80.00"]);
        assert_eq!(answer(&mut calc, "100 usd as"), ["€80.00"]);
        assert_eq!(answer(&mut calc, "100 usd ->"), ["€80.00"]);
        assert_eq!(answer(&mut calc, "$50 + $50 in"), ["€80.00"]);
        assert_eq!(
            input(&mut calc, "$50 + $50 in"),
            Some("$ 50 + $ 50 ➞ EUR".into())
        );
        assert_eq!(answer(&mut calc, "2 * $50 to"), ["€80.00"]);

        // Explicit targets still win, and inches still read as inches.
        assert_eq!(answer(&mut calc, "$100 in gbp"), ["£64.00"]);
        assert_eq!(answer(&mut calc, "5 in"), ["5 in"]);
        assert_eq!(answer(&mut calc, "5 ft 11 in"), ["5.91667 ft"]);
        assert_eq!(answer(&mut calc, "1 m in in"), ["39.3701 in"]);
        assert_eq!(answer(&mut calc, "100 km to"), Vec::<String>::new());

        // Without rates, a bare EUR amount needing conversion to USD says rates are loading.
        let mut loading = Calc::new();
        loading.currency = Some("USD");
        assert_eq!(loading.query("€50"), [notice("Loading exchange rates…")]);
        assert_eq!(loading.query("€50 in"), [notice("Loading exchange rates…")]);
    }

    #[test]
    fn copies_without_separators() {
        let items = with_rates().query("2 x 1000000 m");
        assert_eq!(items[0].action, Action::Copy("2000000 m".into()));
    }

    #[test]
    fn half_typed_queries_answer_nothing() {
        for query in [
            "(((",
            "2^^3",
            "0x",
            "$",
            "°",
            "sqrt(",
            "sqrt()",
            "now(",
            "1 to",
            "1 to unix",
            "1 m to",
            "5 m to 3 m",
            "171!",
            "(-1)!",
            "1.5!",
            "2 m ^ 0.5",
            "10^400",
            "0b2",
            "2 +",
            "3 m + 2 s",
            "m^64 * m^64",
            "192.168.1.1",
            "10.0.0.1",
            "1.2.3",
        ] {
            assert_eq!(title(query), "", "{query}");
        }
    }

    #[test]
    fn words_answer_only_with_a_plain_number() {
        let answer = |query| {
            with_rates()
                .query(query)
                .into_iter()
                .map(|item| (item.title, item.relevance))
                .collect::<Vec<_>>()
        };
        assert_eq!(answer("pi"), [("3.14159".into(), CONSTANT)]);
        assert_eq!(answer("e"), [], "a lone letter is the start of a word");
        assert_eq!(answer("e*e"), [("7.38906".into(), CONSTANT)]);
        assert_eq!(answer("e * 2"), [("5.43656".into(), CALCULATION)]);
        assert_eq!(answer("pi * e"), [("8.53973".into(), CONSTANT)]);
        for word in [
            "m",
            "day",
            "c",
            "kg to lb",
            "dollar",
            "true",
            "firefox",
            "safari",
            "terminal",
            "visual studio code",
            "1pass",
            "x + 1",
            "let x = 3",
            "use units::currencies; 1",
        ] {
            assert_eq!(answer(word), [], "{word}");
        }
    }
}
