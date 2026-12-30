use super::{EvalContext, format_number};
use chrono::{
    DateTime, Datelike, Days, Duration, LocalResult, Month, Months, NaiveDate, NaiveTime, TimeZone,
};
use chrono_tz::{TZ_VARIANTS, Tz};
use std::collections::HashMap;
use std::sync::OnceLock;

type Answer = Option<Result<String, &'static str>>;

pub fn answer(text: &str, ctx: EvalContext<'_>) -> Answer {
    let utc = DateTime::from_timestamp(ctx.unix_seconds, 0)?;
    if !(1..=9999).contains(&utc.year()) {
        return None;
    }
    let now = utc.with_timezone(&ctx.time_zone.parse::<Tz>().ok()?);
    let today = now.date_naive();
    match text {
        "today" | "tomorrow" | "yesterday" => {
            return Some(Ok(date(text, today, false)?.to_string()));
        }
        "now" => return Some(Ok(now.format("%F %H:%M").to_string())),
        "time" => return Some(Ok(now.format("%H:%M").to_string())),
        _ => (),
    }
    let question = text.strip_prefix("how many ").unwrap_or(text);
    if let Some((kind, period)) = question
        .split_once(" left in ")
        .or_else(|| question.split_once(" remaining in "))
    {
        let period = period
            .strip_prefix("this ")
            .or_else(|| period.strip_prefix("the "))
            .unwrap_or(period);
        // Exclude today, regardless of local time or a change of UTC offset.
        let days = match period {
            "year" => (NaiveDate::from_ymd_opt(today.year(), 12, 31)? - today).num_days(),
            "month" => {
                (today.with_day(1)?.checked_add_months(Months::new(1))? - today).num_days() - 1
            }
            "week" => 7 - i64::from(today.weekday().number_from_monday()),
            _ => return None,
        };
        return Some(Ok(match kind {
            "days" => count(days, "day"),
            "weeks" if period != "week" => count(days / 7, "week"),
            "months" if period == "year" => count(12 - i64::from(today.month()), "month"),
            _ => return None,
        }));
    }
    for fact in ["week number", "day of year", "day of the year", "age from"] {
        if let Some(rest) = text.strip_prefix(fact) {
            let d = if rest.is_empty() && fact != "age from" {
                today
            } else {
                let s = rest.strip_prefix(' ')?;
                date(
                    s.strip_prefix("of ")
                        .or_else(|| s.strip_prefix("for "))
                        .unwrap_or(s),
                    today,
                    false,
                )?
            };
            return Some(Ok(match fact {
                "week number" => d.iso_week().week().to_string(),
                "age from" => count(today.years_since(d)? as i64, "year"),
                _ => d.ordinal().to_string(),
            }));
        }
    }
    if let Some((kind, target)) = text
        .split_once(" till ")
        .or_else(|| text.split_once(" until "))
    {
        return until(kind.strip_prefix("how many ").unwrap_or(kind), target, now);
    }
    if let Some(result) = shifts(text, now) {
        return Some(result);
    }
    let (from, to) = text
        .rsplit_once(" in ")
        .or_else(|| text.rsplit_once(" into "))
        .or_else(|| text.rsplit_once(" to "))?;
    if matches!(from, "time" | "now" | "current time") {
        return Some(Ok(now
            .with_timezone(&zone(to)?)
            .format("%H:%M")
            .to_string()));
    }
    let (time, city) = clock(from)?;
    let origin = if city.is_empty() {
        now.timezone()
    } else {
        zone(city)?
    };
    let target = zone(to)?;
    let day = now.with_timezone(&origin).date_naive();
    Some(local(origin, day, time).map(|t| {
        let there = t.with_timezone(&target);
        let delta = (there.date_naive() - day).num_days();
        let mut result = there.format("%H:%M").to_string();
        if delta != 0 {
            result.push_str(&format!(
                " ({delta:+} day{})",
                if delta.abs() == 1 { "" } else { "s" }
            ));
        }
        result
    }))
}

fn count(n: i64, unit: &str) -> String {
    format!(
        "{} {unit}{}",
        format_number(n as f64),
        if n.abs() == 1 { "" } else { "s" }
    )
}

fn date(s: &str, today: NaiveDate, upcoming: bool) -> Option<NaiveDate> {
    match s {
        "today" => return Some(today),
        "tomorrow" => return today.succ_opt(),
        "yesterday" => return today.pred_opt(),
        _ if s.len() == 10 && s.as_bytes()[4] == b'-' => return s.parse().ok(),
        _ => (),
    }
    let mut parts = s.split(' ');
    let (a, b) = (parts.next()?, parts.next()?);
    let (day, month) = if a.starts_with(|c: char| c.is_ascii_digit()) {
        (a, b)
    } else {
        (b, a)
    };
    let day = day.trim_end_matches(',').parse().ok()?;
    let month = month
        .trim_end_matches(',')
        .parse::<Month>()
        .ok()?
        .number_from_month();
    if let Some(year) = parts.next() {
        if year.len() != 4 || parts.next().is_some() {
            return None;
        }
        return NaiveDate::from_ymd_opt(year.parse().ok()?, month, day);
    }
    // A yearless countdown rolls forward, including past non-leap century years.
    let years = if upcoming { 8 } else { 0 };
    (today.year()..=today.year() + years)
        .filter_map(|y| NaiveDate::from_ymd_opt(y, month, day))
        .find(|d| !upcoming || *d >= today)
}

enum Moment {
    Date(NaiveDate),
    Zoned(DateTime<Tz>),
}

enum Span {
    Days(Days),
    Months(Months),
    Elapsed(Duration),
}

fn span(s: &str) -> Option<Span> {
    let digits = s.find(|c: char| !c.is_ascii_digit())?;
    let n: u32 = s[..digits].parse().ok()?;
    Some(match s[digits..].trim_start() {
        "d" | "day" | "days" => Span::Days(Days::new(n.into())),
        "week" | "weeks" => Span::Days(Days::new(u64::from(n) * 7)),
        "month" | "months" => Span::Months(Months::new(n)),
        "year" | "years" => Span::Months(Months::new(n.checked_mul(12)?)),
        "h" | "hour" | "hours" => Span::Elapsed(Duration::try_hours(n.into())?),
        "min" | "minute" | "minutes" => Span::Elapsed(Duration::try_minutes(n.into())?),
        _ => return None,
    })
}

fn shifts(text: &str, now: DateTime<Tz>) -> Answer {
    // Peel off complete spans from the right, stopping at the date (including
    // its hyphens). Don't report a DST error for a half-written expression.
    let mut ops = text.rmatch_indices(['+', '-', ' ']).filter_map(|(at, _)| {
        let op = ["+", "-", " plus ", " minus "]
            .into_iter()
            .find(|op| text[at..].starts_with(op))?;
        Some((at, op))
    });
    let mut spans = Vec::new();
    let mut rest = text;
    let mut value = loop {
        if let Some(s) = rest.strip_suffix(" from today") {
            spans.push((false, span(s)?));
            break Moment::Date(now.date_naive());
        }
        let (at, op) = ops.next()?;
        let amount = rest.get(at + op.len()..)?.trim_start();
        spans.push((matches!(op, "-" | " minus "), span(amount)?));
        rest = rest[..at].trim_end();
        if rest == "now" {
            break Moment::Zoned(now);
        }
        if let Some(day) = date(rest, now.date_naive(), false) {
            break Moment::Date(day);
        }
    };

    // Calendar shifts keep the current wall time. An elapsed shift promotes
    // a date to local midnight and keeps the resulting instant for later steps.
    for (subtract, span) in spans.into_iter().rev() {
        let day = match value {
            Moment::Date(d) => d,
            Moment::Zoned(t) => t.date_naive(),
        };
        let shifted = match span {
            Span::Days(d) if subtract => day.checked_sub_days(d)?,
            Span::Days(d) => day.checked_add_days(d)?,
            Span::Months(m) if subtract => day.checked_sub_months(m)?,
            Span::Months(m) => day.checked_add_months(m)?,
            Span::Elapsed(delta) => {
                let start = match value {
                    Moment::Date(d) => local(now.timezone(), d, NaiveTime::MIN).ok()?,
                    Moment::Zoned(t) => t,
                };
                let t = start.checked_add_signed(if subtract { -delta } else { delta })?;
                if !(1..=9999).contains(&t.naive_utc().year()) {
                    return None;
                }
                value = Moment::Zoned(t);
                continue;
            }
        };
        if !(1..=9999).contains(&shifted.year()) {
            return None;
        }
        value = match value {
            Moment::Date(_) => Moment::Date(shifted),
            Moment::Zoned(t) => match local(t.timezone(), shifted, t.time()) {
                Ok(t) => Moment::Zoned(t),
                Err(err) => return Some(Err(err)),
            },
        };
    }
    Some(Ok(match value {
        Moment::Date(d) => d.to_string(),
        Moment::Zoned(t) => t.format("%F %H:%M").to_string(),
    }))
}

fn until(kind: &str, target: &str, now: DateTime<Tz>) -> Answer {
    let today = now.date_naive();
    if let Some(d) = date(target, today, true) {
        let days = (d - today).num_days();
        return Some(Ok(match kind {
            "days" | "time" => count(days, "day"),
            "weeks" => count(days / 7, "week"),
            _ => return None,
        }));
    }
    let (time, rest) = clock(target)?;
    if !rest.is_empty() || !matches!(kind, "time" | "hours" | "minutes") {
        return None;
    }
    let day = if time < now.time() {
        today.succ_opt()?
    } else {
        today
    };
    Some(local(now.timezone(), day, time).map(|t| {
        let seconds = (t - now).num_seconds();
        let hours = seconds / 3600;
        let minutes = seconds / 60 % 60;
        match kind {
            "hours" => format!("{} h", format_number(seconds as f64 / 3600.)),
            "minutes" => format!("{} min", format_number(seconds as f64 / 60.)),
            _ if hours == 0 => count(minutes, "minute"),
            _ if minutes == 0 => count(hours, "hour"),
            _ => format!("{} {}", count(hours, "hour"), count(minutes, "minute")),
        }
    }))
}

fn clock(s: &str) -> Option<(NaiveTime, &str)> {
    let (first, rest) = s.split_once(' ').unwrap_or((s, ""));
    if first == "noon" {
        return Some((NaiveTime::from_hms_opt(12, 0, 0)?, rest));
    }
    let rest = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':');
    let digits = &s[..s.len() - rest.len()];
    let (hour, minute) = digits.split_once(':').unwrap_or((digits, "00"));
    if hour.len() > 2 || minute.len() != 2 {
        return None;
    }
    let mut hour: u32 = hour.parse().ok()?;
    let mut rest = rest.trim_start();
    let (marker, city) = rest.split_once(' ').unwrap_or((rest, ""));
    if matches!(marker, "am" | "pm") {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + if marker == "pm" { 12 } else { 0 };
        rest = city;
    } else if !digits.contains(':') {
        return None;
    }
    Some((
        NaiveTime::from_hms_opt(hour, minute.parse().ok()?, 0)?,
        rest,
    ))
}

fn local(zone: Tz, day: NaiveDate, time: NaiveTime) -> Result<DateTime<Tz>, &'static str> {
    match zone.from_local_datetime(&day.and_time(time)) {
        LocalResult::Single(t) => Ok(t),
        LocalResult::None => Err("That local time does not exist"),
        LocalResult::Ambiguous(..) => Err("That local time occurs twice"),
    }
}

struct TzIndex {
    full: HashMap<String, Tz>,
    city: HashMap<String, Tz>,
}

fn tz_index() -> &'static TzIndex {
    static INDEX: OnceLock<TzIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut full = HashMap::with_capacity(TZ_VARIANTS.len());
        let mut city = HashMap::with_capacity(TZ_VARIANTS.len());
        for tz in TZ_VARIANTS {
            let id = tz.name();
            full.entry(id.to_ascii_lowercase()).or_insert(tz);
            if let Some(leaf) = id.rsplit('/').next() {
                city.entry(leaf.to_ascii_lowercase()).or_insert(tz);
            }
        }
        TzIndex { full, city }
    })
}

fn zone(name: &str) -> Option<Tz> {
    let key = match name {
        "sf" | "san francisco" | "la" | "seattle" => "los_angeles".to_owned(),
        "ny" | "nyc" | "boston" | "washington dc" => "new_york".to_owned(),
        "delhi" | "mumbai" => "kolkata".to_owned(),
        "beijing" => "shanghai".to_owned(),
        _ => name.to_ascii_lowercase().replace(' ', "_"),
    };
    let index = tz_index();
    index
        .full
        .get(&key)
        .or_else(|| index.city.get(&key))
        .copied()
}
