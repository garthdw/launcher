mod describe;

use croner::parser::CronParser;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use launcher_core::{Action, Icon, Item, Plugin, Section};

use crate::describe::describe;

pub const NAME: &str = "Cron schedule";

const RUNS_SHOWN: usize = 5;

/// Says when a cron schedule runs, reading it in UTC, as AWS and most servers do.
pub struct Cron;

impl Plugin for Cron {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        schedule(query)
            .map(|schedule| {
                let description = describe(&schedule);
                Item {
                    title: description.clone(),
                    subtitle: "UTC".into(),
                    icon: Icon::Clock,
                    action: Action::Copy(description),
                    has_detail: true,
                    // Nothing else is written as five or six such fields.
                    relevance: 100,
                }
            })
            .into_iter()
            .collect()
    }

    /// The schedule again, as a long one doesn't fit its row, and its next runs. Only here are they
    /// searched for, as a schedule that never runs is searched for centuries.
    fn detail(&mut self, query: &str, _item: &Item) -> Vec<Section> {
        schedule(query)
            .map(|schedule| {
                vec![
                    Section::markdown("Schedule", describe(&schedule)),
                    next_runs(&schedule, Timestamp::now(), &TimeZone::system()),
                ]
            })
            .unwrap_or_default()
    }
}

/// The schedule in `query`, as `cron(…)` or bare: five fields as in a crontab, or AWS's six, which
/// end in a year.
fn schedule(query: &str) -> Option<croner::Cron> {
    let wrapped = query
        .strip_prefix("cron(")
        .and_then(|rest| rest.strip_suffix(')'));
    // One more than a schedule has, so a long paste isn't split to its end.
    let fields: Vec<&str> = wrapped
        .unwrap_or(query)
        .split_whitespace()
        .take(7)
        .collect();
    match fields.as_slice() {
        [minute, hour, day, month, weekday] => {
            if wrapped.is_none() && !is_bare_crontab([minute, hour, day, month, weekday]) {
                return None;
            }
            CronParser::new().parse(&fields.join(" ")).ok()
        }
        // AWS requires `?` for exactly one of the days, which tells its schedules from those that
        // start with seconds.
        [_, _, day, _, weekday, _] if (*day == "?") != (*weekday == "?") => CronParser::builder()
            .alternative_weekdays(true)
            .sloppy_ranges(true)
            .build()
            .parse(&format!("0 {}", fields.join(" ")))
            .ok(),
        _ => None,
    }
}

/// Whether five fields are a schedule without `cron(…)` to say so, rather than a list of numbers
/// or a product such as `2 * 3 * 4`.
fn is_bare_crontab(fields: [&str; 5]) -> bool {
    let [first, hour, second, month, third] = fields;
    let is_product = hour == "*"
        && month == "*"
        && [first, second, third]
            .iter()
            .all(|field| field.starts_with(|character: char| character.is_ascii_digit()));
    fields.iter().any(|field| field.contains('*')) && !is_product
}

fn next_runs(schedule: &croner::Cron, now: Timestamp, zone: &TimeZone) -> Section {
    const TITLE: &str = "Next runs";
    let runs: Vec<String> = schedule
        .iter_after(now.to_zoned_datetime(TimeZone::UTC))
        .take(RUNS_SHOWN)
        .map(|run| {
            let local = run.with_time_zone(zone.clone());
            format!(
                "| {} | {} |",
                run.strftime("%a %-d %b %Y, %H:%M"),
                local.strftime("%a %-d %b %Y, %H:%M %Z")
            )
        })
        .collect();
    if runs.is_empty() {
        return Section::markdown(TITLE, "No upcoming runs");
    }
    Section::markdown(
        TITLE,
        format!("| UTC | Local |\n|---|---|\n{}", runs.join("\n")),
    )
}

#[cfg(test)]
mod tests {
    use launcher_core::plain_text;

    use super::*;

    fn title(query: &str) -> Option<String> {
        Cron.query(query).pop().map(|item| item.title)
    }

    /// The next runs after Friday 4 December 2026, 12:00 UTC, with local times in New York.
    fn runs(query: &str) -> Result<String, Box<dyn std::error::Error>> {
        let schedule = schedule(query).ok_or("not a schedule")?;
        let now: Timestamp = "2026-12-04T12:00:00Z".parse()?;
        let section = next_runs(&schedule, now, &TimeZone::get("America/New_York")?);
        Ok(plain_text(&section.blocks()))
    }

    #[test]
    fn aws_schedule() {
        let items = Cron.query("cron(0 10 * * ? *)");
        assert_eq!(
            items,
            [Item {
                title: "Every day at 10:00".into(),
                subtitle: "UTC".into(),
                icon: Icon::Clock,
                action: Action::Copy("Every day at 10:00".into()),
                has_detail: true,
                relevance: 100,
            }]
        );
        assert_eq!(Cron.query("0 10 * * ? *"), items);
    }

    #[test]
    fn crontab_schedule() {
        assert_eq!(title("0 10 * * *"), Some("Every day at 10:00".into()));
        assert_eq!(title("cron(0 10 * * *)"), Some("Every day at 10:00".into()));
        assert_eq!(title("*/5 * * * *"), Some("Every 5 minutes".into()));
        assert!(title("30 4 1,15 * 5").is_some());
    }

    #[test]
    fn the_detail_has_the_whole_schedule() {
        let query = "*/5 9-17 * * 1-5";
        let detail: Vec<(String, String)> = Cron
            .query(query)
            .iter()
            .flat_map(|item| Cron.detail(query, item))
            .map(|section| (section.title.clone(), plain_text(&section.blocks())))
            .collect();
        assert_eq!(
            detail.first(),
            Some(&(
                "Schedule".into(),
                "Every 5 minutes, 09:00-17:59, Monday to Friday".into()
            ))
        );
        assert_eq!(detail.len(), 2);
    }

    #[test]
    fn weekdays_count_from_sunday_as_0_in_a_crontab_and_1_in_aws() {
        assert_eq!(title("0 10 * * 1"), Some("At 10:00, every Monday".into()));
        assert_eq!(
            title("cron(0 10 ? * 1 *)"),
            Some("At 10:00, every Sunday".into())
        );
        assert_eq!(
            title("cron(0 10 ? * MON *)"),
            Some("At 10:00, every Monday".into())
        );
    }

    #[test]
    fn next_runs_in_utc_and_local_time() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            runs("cron(0 2 ? * MON-FRI *)")?,
            "UTC\tLocal\n\
             Mon 7 Dec 2026, 02:00\tSun 6 Dec 2026, 21:00 EST\n\
             Tue 8 Dec 2026, 02:00\tMon 7 Dec 2026, 21:00 EST\n\
             Wed 9 Dec 2026, 02:00\tTue 8 Dec 2026, 21:00 EST\n\
             Thu 10 Dec 2026, 02:00\tWed 9 Dec 2026, 21:00 EST\n\
             Fri 11 Dec 2026, 02:00\tThu 10 Dec 2026, 21:00 EST"
        );
        Ok(())
    }

    #[test]
    fn every_second_year_is_an_even_one_as_in_aws() -> Result<(), Box<dyn std::error::Error>> {
        assert!(runs("cron(0 10 1 1 ? */2)")?.starts_with(
            "UTC\tLocal\n\
             Sat 1 Jan 2028, 10:00\tSat 1 Jan 2028, 05:00 EST\n\
             Tue 1 Jan 2030, 10:00\t"
        ));
        Ok(())
    }

    #[test]
    fn schedules_that_never_run_again() -> Result<(), Box<dyn std::error::Error>> {
        for query in ["0 0 30 2 *", "cron(0 10 * * ? 2020)"] {
            assert_eq!(runs(query)?, "No upcoming runs", "{query}");
        }
        Ok(())
    }

    #[test]
    fn other_queries_show_nothing() {
        for query in [
            "",
            "firefox",
            "2 * 3 * 4",
            "1 2 3 4 5",
            "0 10 * *",
            "61 10 * * *",
            "0 */5 * * * *",
            "0 0 12 * * ?",
            "cron(0 10 * * * *)",
            "cron(0 10 ? * ? *)",
            "cron(0 10 * * ? *",
            "cron()",
            "visual studio code * insiders",
        ] {
            assert_eq!(title(query), None, "{query}");
        }
        assert!(title("cron(2 * 3 * 4)").is_some());
    }
}
