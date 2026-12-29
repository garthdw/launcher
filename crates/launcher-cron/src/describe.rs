//! Puts a schedule into words, short enough for a row: `Every 5 minutes, 09:00-17:59, Monday to
//! Friday`.

use croner::{Cron, YEAR_UPPER_LIMIT};

/// The flag croner sets on the plain values of a field, whose constant it keeps private.
const SET: u8 = 1;

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub(crate) fn describe(schedule: &Cron) -> String {
    let written = schedule.as_str();
    // Days such as the last Friday are rare enough to leave to croner's wording. Names of months
    // and weekdays are numbers by now, so the letters can only be these.
    if written.contains(['L', 'W', '#', '+']) {
        return schedule.describe().trim_end_matches('.').to_owned();
    }
    let pattern = &schedule.pattern;
    let days = days(schedule);
    let mut parts = vec![time(
        &pattern.minutes.get_set_values(SET),
        &pattern.hours.get_set_values(SET),
        days.is_none(),
    )];
    parts.extend(days);
    let months = pattern.months.get_set_values(SET);
    if months.len() < MONTHS.len() {
        parts.push(format!(
            "in {}",
            list(&named(&months, |month| name(&MONTHS, month)))
        ));
    }
    // Seconds come first, so only a schedule with a year has a seventh field.
    if written
        .split_whitespace()
        .nth(6)
        .is_some_and(|year| year != "*")
    {
        parts.push(years(&pattern.years.get_set_values(SET)));
    }
    parts.join(", ")
}

fn time(minutes: &[u16], hours: &[u16], every_day: bool) -> String {
    let past_the_hour = || match minutes {
        [0] => String::new(),
        _ => {
            let minutes: Vec<String> = minutes
                .iter()
                .map(|minute| format!(":{minute:02}"))
                .collect();
            format!(" at {}", list(&minutes))
        }
    };
    if let Some(step) = interval(minutes, 60) {
        let every = every(step, "minute");
        return if hours.len() == 24 {
            every
        } else {
            format!("{every}, {}", list(&windows(hours)))
        };
    }
    // Twice a day is clearer as two times.
    if hours.len() > 2 {
        if let Some(step) = interval(hours, 24) {
            return every(step, "hour") + &past_the_hour();
        }
        if let [window] = windows(hours).as_slice() {
            return format!("Every hour{}, {window}", past_the_hour());
        }
    }
    let times: Vec<String> = hours
        .iter()
        .flat_map(|hour| {
            minutes
                .iter()
                .map(move |minute| format!("{hour:02}:{minute:02}"))
        })
        .collect();
    format!(
        "{} {}",
        if every_day { "Every day at" } else { "At" },
        list(&times)
    )
}

/// The days it's limited to, if any. With both days of the month and weekdays, it runs on either.
fn days(schedule: &Cron) -> Option<String> {
    let pattern = &schedule.pattern;
    let of_month = (!pattern.is_dom_wildcard()).then(|| {
        let days = pattern.days.get_set_values(SET);
        let plural = if days.len() == 1 { "" } else { "s" };
        let days = list(&named(&days, |day| day.to_string()));
        format!("day{plural} {days} of the month")
    });
    let of_week = (!pattern.is_dow_wildcard()).then(|| {
        // Sunday comes as 0, but reads better after Saturday.
        let mut days: Vec<u16> = pattern
            .days_of_week
            .get_set_values(SET)
            .into_iter()
            .map(|day| if day == 0 { 7 } else { day })
            .collect();
        days.sort_unstable();
        days.dedup();
        let every = if days.len() == 1 { "every " } else { "" };
        format!("{every}{}", list(&named(&days, |day| name(&WEEKDAYS, day))))
    });
    let days: Vec<String> = of_month.into_iter().chain(of_week).collect();
    (!days.is_empty()).then(|| days.join(" or "))
}

/// Steps without an end go on to croner's last year, so they're told by the step.
fn years(years: &[u16]) -> String {
    if let [first, second, ..] = *years {
        let step = second - first;
        let stepped = (i32::from(first)..=YEAR_UPPER_LIMIT).step_by(usize::from(step));
        if step > 1 && years.iter().copied().map(i32::from).eq(stepped) {
            // `*/2` counts from year 0.
            return if first == step {
                format!("every {step} years")
            } else {
                format!("every {step} years from {first}")
            };
        }
    }
    format!("in {}", list(&named(years, |year| year.to_string())))
}

/// The step between `values` when they repeat evenly, as 0, 15, 30 and 45 do in the 60 minutes of
/// an hour. `*/45` doesn't: it runs at 0 and 45, then 15 minutes later.
fn interval(values: &[u16], length: u16) -> Option<u16> {
    let step = length.checked_div(u16::try_from(values.len()).ok()?)?;
    let evenly = (0..length).step_by(usize::from(step.max(1)));
    (values.len() > 1 && values.iter().copied().eq(evenly)).then_some(step)
}

fn every(step: u16, unit: &str) -> String {
    match step {
        1 => format!("Every {unit}"),
        _ => format!("Every {step} {unit}s"),
    }
}

fn windows(hours: &[u16]) -> Vec<String> {
    runs(hours)
        .into_iter()
        .map(|(first, last)| format!("{first:02}:00-{last:02}:59"))
        .collect()
}

/// The first and last of each run of consecutive values.
fn runs(values: &[u16]) -> Vec<(u16, u16)> {
    values
        .chunk_by(|value, next| value + 1 == *next)
        .filter_map(|run| Some((*run.first()?, *run.last()?)))
        .collect()
}

/// `values` by name, with three or more in a row as a range.
fn named(values: &[u16], name: impl Fn(u16) -> String) -> Vec<String> {
    runs(values)
        .into_iter()
        .flat_map(|(first, last)| {
            if last - first >= 2 {
                vec![format!("{} to {}", name(first), name(last))]
            } else {
                (first..=last).map(&name).collect()
            }
        })
        .collect()
}

/// The name of a month or weekday, counted from 1.
fn name(names: &[&str], number: u16) -> String {
    names
        .get(usize::from(number).wrapping_sub(1))
        .map_or_else(|| number.to_string(), |name| (*name).to_owned())
}

fn list(parts: &[String]) -> String {
    match parts {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => parts.concat(),
    }
}

#[cfg(test)]
mod tests {
    use crate::schedule;

    #[test]
    fn schedules_in_words() {
        for (query, words) in [
            ("* * * * *", "Every minute"),
            ("*/5 * * * *", "Every 5 minutes"),
            ("cron(0/15 * * * ? *)", "Every 15 minutes"),
            (
                "*/5 9-17 * * 1-5",
                "Every 5 minutes, 09:00-17:59, Monday to Friday",
            ),
            ("* 3 * * *", "Every minute, 03:00-03:59"),
            ("*/45 * * * *", "Every hour at :00 and :45"),
            ("0 * * * *", "Every hour"),
            ("15 * * * *", "Every hour at :15"),
            ("0 */6 * * *", "Every 6 hours"),
            ("30 9-17 * * *", "Every hour at :30, 09:00-17:59"),
            ("0 0,12 * * *", "Every day at 00:00 and 12:00"),
            ("0 10 * * *", "Every day at 10:00"),
            ("0 10 * * 1", "At 10:00, every Monday"),
            ("0 10 * * 0,6", "At 10:00, Saturday and Sunday"),
            ("0 10 * * sat-sun", "At 10:00, Saturday and Sunday"),
            ("0 10 1 * *", "At 10:00, day 1 of the month"),
            (
                "30 4 1,15 * 5",
                "At 04:30, days 1 and 15 of the month or every Friday",
            ),
            ("0 10 * jul *", "Every day at 10:00, in July"),
            (
                "0 10 1 */3 *",
                "At 10:00, day 1 of the month, in January, April, July and October",
            ),
            ("cron(0 10 * * ? 2027)", "Every day at 10:00, in 2027"),
            ("cron(0 10 * * ? */2)", "Every day at 10:00, every 2 years"),
            (
                "cron(0 10 * * ? 2027/2)",
                "Every day at 10:00, every 2 years from 2027",
            ),
            (
                "cron(0 10 * * ? 2026-2030/2)",
                "Every day at 10:00, in 2026, 2028 and 2030",
            ),
            (
                "cron(0 10 L * ? *)",
                "At 10:00, on the last day of the month",
            ),
            ("0 10 * * 5#2", "At 10:00, on the 2nd Friday of the month"),
        ] {
            assert_eq!(
                schedule(query).map(|schedule| super::describe(&schedule)),
                Some(words.into()),
                "{query}"
            );
        }
    }
}
