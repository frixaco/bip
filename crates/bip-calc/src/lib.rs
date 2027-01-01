//! Pure, English-format calculator for the palette.

mod bases;
mod calendar;
mod pitch;
#[cfg(test)]
mod tests;
mod units;

use std::collections::HashMap;
use units::{Kind::*, NUMBER, PERCENT, Unit, unit};

/// One kernel snapshot. Numbers coming in and going out are in English format.
#[derive(Clone, Debug)]
pub struct Context {
    pub unix_seconds: i64,
    /// IANA identifier, e.g. `Asia/Tashkent`.
    pub time_zone: String,
    /// Preferred ISO 4217 currency for amounts without an explicit target.
    pub currency: String,
    /// Units of each currency (or coin) per USD. Use uppercase or lowercase
    /// codes and positive finite rates. USD itself is implicit.
    pub rates: HashMap<String, f64>,
}

// Keep math errors as values until we know the *whole* query is a calculation.
// For example, `1/0` is an error, but `1/0 notes` is just a search.
type Value<'a> = Result<(f64, Unit<'a>), &'static str>;

/// Use the same calendar day for file dates, quicklinks and calculations.
pub fn local_date(seconds: i64, zone: &str) -> Option<String> {
    let utc = chrono::DateTime::from_timestamp(seconds, 0)?;
    let zone = zone.parse::<chrono_tz::Tz>().ok()?;
    Some(utc.with_timezone(&zone).date_naive().to_string())
}

#[derive(Clone, Copy)]
pub(crate) struct EvalContext<'a> {
    pub unix_seconds: i64,
    pub time_zone: &'a str,
    pub currency: &'a str,
    pub rates: &'a HashMap<String, f64>,
}

impl Context {
    fn as_eval<'a>(&'a self, unix_seconds: i64, currency: Option<&'a str>) -> EvalContext<'a> {
        EvalContext {
            unix_seconds,
            time_zone: &self.time_zone,
            currency: currency.unwrap_or(&self.currency),
            rates: &self.rates,
        }
    }
}

/// Adds date, time zone and currency answers using only the supplied snapshot.
pub fn answer_with(input: &str, context: &Context) -> Result<Option<String>, String> {
    answer_at(input, context, context.unix_seconds, None)
}

/// Evaluate with overridden timestamp and preferred currency without cloning `Context::rates`.
pub fn answer_at(
    input: &str,
    context: &Context,
    unix_seconds: i64,
    currency: Option<&str>,
) -> Result<Option<String>, String> {
    Ok(solve(input, Some(context.as_eval(unix_seconds, currency)))?.map(|c| c.answer))
}

/// Returns no card for searches, incomplete expressions and overflow.
pub fn answer(query: &str) -> Result<Option<String>, String> {
    Ok(solve(query, None)?.map(|c| c.answer))
}

/// Copy the numeric part of a rendered English answer, without grouping or
/// units. Keep the displayed precision. Dates, clocks, bases and compound
/// durations have no single decimal amount, so leave them intact.
pub fn unformatted(answer: &str) -> String {
    let (amount, suffix) = answer
        .split_once(' ')
        .unwrap_or_else(|| (answer.strip_suffix('%').unwrap_or(answer), ""));
    let mut p = Parser {
        rest: amount.strip_prefix(['+', '-']).unwrap_or(amount),
        ..Default::default()
    };
    if p.number().is_some()
        && p.rest.is_empty()
        && (suffix.is_empty()
            || unit(&suffix.to_ascii_lowercase()).is_some()
            || matches!(suffix, "month" | "months" | "year" | "years")
            || (suffix.len() >= 2 && suffix.bytes().all(|c| c.is_ascii_uppercase())))
    {
        amount.replace(',', "")
    } else {
        answer.to_owned()
    }
}

/// Reverse a single quantity's conversion, including implicit counterparts.
/// Retain the input amount, not the rounded answer. Never rewrite arithmetic.
pub fn swap_units(input: &str, context: &Context) -> Option<String> {
    swap_units_at(input, context, context.unix_seconds, None)
}

/// Reverse a single quantity's conversion without cloning `Context::rates`.
pub fn swap_units_at(
    input: &str,
    context: &Context,
    unix_seconds: i64,
    currency: Option<&str>,
) -> Option<String> {
    calculation_at(input, context, unix_seconds, currency)
        .ok()??
        .swap
}

pub struct Calculation {
    pub answer: String,
    pub swap: Option<String>,
}

/// Build the palette answer and its actions from the same reading of the query.
pub fn calculation_at(
    input: &str,
    context: &Context,
    unix_seconds: i64,
    currency: Option<&str>,
) -> Result<Option<Calculation>, String> {
    let ctx = Some(context.as_eval(unix_seconds, currency));
    let mut result = solve(input, ctx)?;
    if let Some(calc) = &mut result {
        // The reverse may overflow, or be read as e.g. a clock rather than money.
        calc.swap = calc
            .swap
            .take()
            .filter(|s| matches!(solve(s, ctx), Ok(Some(Calculation { swap: Some(_), .. }))));
    }
    Ok(result)
}

fn normalized(query: &str) -> Option<String> {
    if query.len() > 1024 {
        return None;
    }
    let query = query.trim_end();
    let query = query.strip_suffix('?').unwrap_or(query);
    let mut text = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-");
    // Keep exact unit spellings (5MB vs 5Mb, mW vs MW) and the Cuban peso.
    // Everything else, including unit names, stays case-insensitive.
    let mut rest = text.as_mut_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic()) {
        let tail = &mut rest[start..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(tail.len());
        let (word, next) = tail.split_at_mut(end);
        if word != "CUP" && word.bytes().any(|c| c.is_ascii_uppercase()) && unit(word).is_none() {
            word.make_ascii_lowercase();
        }
        rest = next;
    }
    for prefix in ["what is ", "how much is ", "calculate ", "convert "] {
        if text.starts_with(prefix) {
            text.drain(..prefix.len());
            break;
        }
    }
    Some(text)
}

fn worded_conversion(text: &str) -> Option<String> {
    let (target, source) = text.strip_prefix("how many ")?.split_once(" in ")?;
    Some(
        match source
            .strip_prefix("a ")
            .or_else(|| source.strip_prefix("an "))
        {
            Some(name) => format!("1 {name} to {target}"),
            None => format!("{source} to {target}"),
        },
    )
}

fn solve(query: &str, context: Option<EvalContext<'_>>) -> Result<Option<Calculation>, String> {
    let Some(text) = normalized(query) else {
        return Ok(None);
    };
    // A YYYY-MM- prefix commits to the date grammar, even if the final dash
    // looks like a trailing operator or the day isn't valid for this month.
    let iso = text.as_bytes().get(..8).is_some_and(|s| {
        s[4] == b'-' && s[7] == b'-' && s[..4].iter().chain(&s[5..7]).all(u8::is_ascii_digit)
    });
    let partial = text.strip_suffix(['+', '-', '*', '/', '^']);
    let text = partial.unwrap_or(&text).trim_end();
    let plain = |answer| Calculation { answer, swap: None };
    if let Some(ctx) = context
        && let Some(result) = calendar::answer(text, ctx)
    {
        return result.map(|s| Some(plain(s))).map_err(String::from);
    }
    if iso {
        return Ok(None);
    }
    if let Some((source, radix)) = bases::target(text) {
        return Ok(bases::answer(source, radix).map(plain));
    }
    let rewritten = worded_conversion(text);
    let text = rewritten.as_deref().unwrap_or(text);
    if let Some(result) = pitch::answer(text) {
        return Ok(Some(plain(result)));
    }
    let mut p = Parser {
        rest: text,
        context,
        ..Default::default()
    };
    let Some((n, u)) = evaluate(&mut p).transpose()? else {
        return Ok(None);
    };
    let swap = if partial.is_none() && !p.operation {
        p.reverse(text, u)
    } else {
        None
    };
    Ok(Some(Calculation {
        answer: render(n, u),
        swap,
    }))
}

fn render(n: f64, u: Unit<'_>) -> String {
    if u.kind == Currency {
        let amount = if n != 0. && (n.abs() < 1e-9 || n.abs() >= 1e15) {
            format_scientific(n)
        } else {
            let places = if n == 0. || n.abs() >= 0.01 {
                2
            } else {
                (3. - n.abs().log10().floor()) as usize
            };
            grouped(format!("{:.*}", places, n.abs()), n < 0.)
        };
        return format!("{amount} {}", u.symbol.to_ascii_uppercase());
    }
    let mut result = format_number(n);
    if !matches!(u.kind, Scalar | Percent) {
        result.push(' ');
    }
    result.push_str(u.symbol);
    result
}

fn evaluate<'a>(p: &mut Parser<'a>) -> Option<Value<'a>> {
    let mut left = p.expr(0, 0)?;
    if p.has_base_literal && p.outside_base_range {
        return None;
    }
    // Split the whole expression, before converting or displaying the share.
    let split = p.take("split ");
    if split || p.label(&["between", "among"]) {
        if split {
            p.label(&["between", "among", "by"]);
        }
        let (people, digits) = p.number()?;
        if !digits.bytes().all(|b| b.is_ascii_digit())
            || left.is_ok_and(|(_, u)| !matches!(u.kind, Scalar | Currency))
        {
            return None;
        }
        p.label(&["people", "friends", "person", "ways"]);
        left = combine(left, "/", Ok((people, NUMBER)))?;
        p.operation = true;
    }
    let result = if p.take("is what ") {
        if p.suffix()?.kind != Percent || !p.take("of ") {
            return None;
        }
        combine(left, "ratio", p.expr(0, 0)?)?
    } else if let Some(rhs) = p.rest.strip_prefix("to ").and_then(|s| {
        s.strip_suffix(" in %")
            .or_else(|| s.strip_suffix(" in percent"))
    }) {
        p.rest = rhs;
        combine(left, "change", p.expr(0, 0)?)?
    } else if (p.operation || p.has_base_literal) && p.rest.is_empty() {
        left
    } else {
        p.conversion(left)?
    };
    p.rest.is_empty().then_some(result)
}

#[derive(Default)]
struct Parser<'a> {
    rest: &'a str,
    operation: bool,
    context: Option<EvalContext<'a>>,
    single: Option<(f64, Unit<'a>, &'a str)>,
    // A radix can first appear on the right, after a decimal or a whole
    // subexpression. Remember loss of precision even before seeing it.
    has_base_literal: bool,
    outside_base_range: bool,
}

impl<'a> Parser<'a> {
    fn reverse(&self, text: &str, to: Unit<'_>) -> Option<String> {
        let (n, from, digits) = self.single?;
        if from.symbol == to.symbol
            || from.kind == Currency && from.symbol.eq_ignore_ascii_case(to.symbol)
            || matches!(to.kind, Scalar | Percent)
        {
            return None;
        }
        let sign = if text.starts_with(['+', '-']) {
            &text[..1]
        } else {
            ""
        };
        Some(if from.kind == Currency {
            format!(
                "{sign}{digits} {} to {}",
                to.symbol.to_ascii_uppercase(),
                from.symbol.to_ascii_uppercase()
            )
        } else if digits.contains(':') && to.kind == Speed {
            // A speed can't be written as minutes:seconds. Keep decimal minutes.
            format!("{sign}{n} {} to {}", to.symbol, from.symbol)
        } else {
            format!("{sign}{digits} {} to {}", to.symbol, from.symbol)
        })
    }

    fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest.trim_start();
            return true;
        }
        false
    }

    fn label(&mut self, labels: &[&str]) -> bool {
        labels.iter().any(|&label| {
            self.rest
                .strip_prefix(label)
                .is_some_and(|s| s.is_empty() || s.starts_with([' ', ')']))
                && self.take(label)
        })
    }

    fn conversion(&mut self, left: Value<'a>) -> Option<Value<'a>> {
        if self.take("into ") || self.take("in ") || self.take("to ") {
            // Don't report a mismatch midway through a compatible target:
            // e.g. metres can still become m², minutes or metres per second.
            let name = self.rest;
            let target = self.suffix()?;
            if left.is_ok_and(|(_, u)| match u.kind {
                Area => target.kind == Length,
                Length => matches!(name, "c" | "k"),
                Mass => matches!(name, "k" | "m" | "mi" | "s"),
                Time => matches!(name, "m" | "mi" | "f" | "w"),
                Volume => matches!(name, "m" | "c" | "t" | "us"),
                Temperature => matches!(name, "d" | "deg" | "degree" | "degrees" | "°"),
                Speed | Pace => {
                    matches!(
                        target.symbol,
                        "m" | "mi" | "km" | "ft" | "nmi" | "min" | "s"
                    ) || matches!(name, "k" | "f" | "nm")
                }
                Storage | DataRate => {
                    matches!(name, "k" | "m" | "mi" | "g" | "t")
                        || u.kind == DataRate && (target.kind == Storage || name == "gbp")
                }
                Frequency => matches!(name, "h" | "k" | "m" | "g"),
                Energy => matches!(name, "c" | "k" | "w" | "kw" | "watt" | "kilowatt"),
                Power => matches!(name, "k" | "m" | "h"),
                Pressure => matches!(name, "k" | "ps" | "b"),
                Angle => matches!(name, "d" | "t"),
                _ => false,
            }) {
                return None;
            }
            return convert(left, target);
        }
        if !self.rest.is_empty() {
            return None;
        }
        let (_, u) = left.ok()?;
        let target = if u.kind == Currency {
            let ctx = self.context?;
            let code = if !ctx.currency.eq_ignore_ascii_case(u.symbol) {
                ctx.currency
            } else if u.symbol.eq_ignore_ascii_case("USD") {
                "EUR"
            } else {
                "USD"
            };
            self.money(code)?
        } else {
            unit(u.counterpart)?
        };
        convert(left, target)
    }

    fn number(&mut self) -> Option<(f64, &'a str)> {
        let integer = self
            .rest
            .split(|c: char| !c.is_ascii_digit() && c != ',')
            .next()?;
        if let Some((first, groups)) = integer.split_once(',')
            && (!(1..=3).contains(&first.len()) || groups.split(',').any(|s| s.len() != 3))
        {
            return None;
        }
        let mut rest = &self.rest[integer.len()..];
        if let Some(fraction) = rest.strip_prefix('.') {
            rest = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest == fraction {
                return None;
            }
        }
        if let Some(exponent) = rest.strip_prefix('e') {
            let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            // `9eur` is an amount, not the start of an exponent.
            if digits.starts_with(|c: char| c.is_ascii_digit()) {
                rest = digits.trim_start_matches(|c: char| c.is_ascii_digit());
            }
        }
        let digits = &self.rest[..self.rest.len() - rest.len()];
        let decimal = digits.replace(',', "");
        let n = decimal.parse::<f64>().ok()?;
        self.outside_base_range |= !bases::fits_literal(n, &decimal);
        self.rest = rest.trim_start();
        n.is_finite().then_some((n, digits))
    }

    fn literal(&mut self) -> Option<(f64, Unit<'a>, &'a str)> {
        let prefix = if self
            .rest
            .starts_with(|c: char| !c.is_ascii_digit() && c != '.')
        {
            Some(self.suffix().filter(|u| u.kind == Currency)?)
        } else {
            None
        };
        let source = self.rest;
        let (mut n, mut digits) = self.number()?;
        if prefix.is_none()
            && let Some(rest) = source[digits.len()..].strip_prefix(':')
        {
            let seconds = rest.get(..2)?;
            if !digits
                .bytes()
                .chain(seconds.bytes())
                .all(|b| b.is_ascii_digit())
                || seconds >= "60"
            {
                return None;
            }
            self.rest = rest[2..].trim_start();
            let u = self.rate("min", self.rest).or_else(|| self.suffix())?;
            let minutes = n + seconds.parse::<f64>().ok()? / 60.;
            return (u.kind == Pace && u.symbol.starts_with("min/")).then_some((
                minutes,
                u,
                &source[..digits.len() + 3],
            ));
        }
        // Prefer whole units and tickers (kg, KZT) to splitting off a k.
        // Only an explicit currency can turn a bare Kelvin into thousands.
        let tail = self.rest;
        let mut suffix = self.suffix();
        if let Some(after_k) = tail.strip_prefix('k')
            && suffix.is_none_or(|u| u.symbol == "K")
        {
            let saved = self.rest;
            self.rest = after_k.trim_start();
            let marker = self.suffix();
            if marker.or(prefix).is_some_and(|u| u.kind == Currency) {
                n *= 1_000.;
                digits = &source[..source.len() - after_k.len()];
                suffix = marker;
            } else {
                self.rest = saved;
            }
        }
        if let (Some(a), Some(b)) = (prefix, suffix)
            && (b.kind != Currency || !a.symbol.eq_ignore_ascii_case(b.symbol))
        {
            return None;
        }
        n.is_finite()
            .then_some((n, prefix.or(suffix).unwrap_or(NUMBER), digits))
    }

    fn measure(&self, name: &'a str) -> Option<Unit<'a>> {
        unit(name).or_else(|| self.money(name))
    }

    fn rate(&mut self, top: &str, after: &'a str) -> Option<Unit<'a>> {
        let bottom = after
            .trim_start()
            .strip_prefix('/')
            .or_else(|| after.trim_start().strip_prefix("per "))?
            .trim_start();
        let end = bottom.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let u = units::rate(top, &bottom[..bottom.len() - end.len()])?;
        self.rest = end.trim_start();
        Some(u)
    }

    fn suffix(&mut self) -> Option<Unit<'a>> {
        // In `10kg * 2 in g`, `in` introduces the target, not an inch suffix.
        if self
            .rest
            .strip_prefix("in ")
            .and_then(|name| self.measure(name))
            .is_some()
        {
            return None;
        }
        let after = self
            .rest
            .trim_start_matches(|c: char| c.is_ascii_alphabetic() || "°'ʻµμ".contains(c));
        let first = &self.rest[..self.rest.len() - after.len()];
        if let Some(u) = self.rate(first, after) {
            return Some(u);
        }
        // Longest match for measures such as `nautical miles per hour` and `watt-hours`.
        if let Some(second) = after.strip_prefix([' ', '-']) {
            let end = second.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            let name = &self.rest[..self.rest.len() - end.len()];
            if let Some(u) = self.rate(name, end) {
                return Some(u);
            }
            if let Some(u) = self.measure(name) {
                self.take(name);
                return Some(u);
            }
        }
        let name = ["%", "$", "€", "£", "¥", "₽", "₸", "₿", "₹"]
            .into_iter()
            .find(|s| self.rest.starts_with(s))
            .unwrap_or(first);
        let u = self.measure(name)?;
        self.take(name);
        if u.kind == Length
            && let Some(power) = ["^2", "2", "²", "^3", "3", "³"]
                .into_iter()
                .find(|s| after.starts_with(s))
            && !(matches!(power, "2" | "3")
                && after[1..].starts_with(|c: char| c.is_ascii_alphanumeric()))
        {
            self.take(power);
            if matches!(power, "^3" | "3" | "³") {
                return if u.symbol == "m" { unit("m³") } else { None };
            }
            return u.squared();
        }
        Some(u)
    }

    // Precedence climbing: only exponentiation associates to the right. Its
    // precedence also puts the sign outside the power in `-2^2`.
    fn expr(&mut self, minimum: u8, depth: u8) -> Option<Value<'a>> {
        if depth >= 48 {
            return None;
        }
        let mut left = if self.take("-") {
            self.expr(3, depth + 1)?.map(|(n, u)| (-n, u))
        } else if self.take("+") {
            self.expr(3, depth + 1)?
        } else if self.take("(") {
            let inner = self.expr(0, depth + 1)?;
            self.single = None;
            self.take(")").then_some(inner)?
        } else if let Some((n, rest)) = bases::literal(self.rest) {
            self.rest = rest;
            self.has_base_literal = true;
            Ok((n, NUMBER))
        } else {
            let (mut n, u, digits) = self.literal()?;
            self.single = (depth <= 1).then_some((n, u, digits));
            // Bind the whole measure before applying a sign or multiplication.
            let mut scale = u.scale;
            while matches!(u.kind, Length | Mass | Time | Volume | Storage | Energy)
                && self
                    .rest
                    .starts_with(|c: char| c.is_ascii_digit() || c == '.')
            {
                let (part, smaller, _) = self.literal()?;
                if smaller.kind != u.kind || smaller.scale >= scale {
                    return None;
                }
                n += smaller.convert(part, u);
                if !n.is_finite() {
                    return None;
                }
                scale = smaller.scale;
                self.single = None;
            }
            Ok((n, u))
        };
        loop {
            let (op, level) = match self.rest.get(..1) {
                Some(op @ ("+" | "-")) => (op, 1),
                Some(op @ ("*" | "/")) => (op, 2),
                Some("^") => ("^", 3),
                _ if self.rest.starts_with("plus ") => ("plus", 1),
                _ if self.rest.starts_with("with ") => ("with", 1),
                _ if self.rest.starts_with("of ") => ("of", 2),
                _ if self.rest.starts_with("off ") => ("off", 2),
                _ if minimum <= 2 && left.is_ok_and(|(_, u)| u.kind == Percent) => {
                    let saved = self.rest;
                    let tax = self.label(&["tax", "sales tax", "vat"]);
                    if tax {
                        self.take("included ");
                    } else {
                        self.label(&["tip"]);
                    }
                    if self.rest.starts_with("on ") {
                        ("on", 2)
                    } else if tax
                        && self.rest.starts_with("in ")
                        && self.measure(&self.rest[3..]).is_none()
                    {
                        ("in", 2)
                    } else {
                        self.rest = saved;
                        break;
                    }
                }
                _ => break,
            };
            if level < minimum {
                break;
            }
            self.take(op);
            let op = if op == "plus" { "+" } else { op };
            self.operation = true;
            let right = self.expr(level + u8::from(op != "^"), depth + 1)?;
            if matches!(op, "+" | "-" | "with")
                && left.is_ok_and(|(_, u)| u.kind != Percent)
                && right.is_ok_and(|(_, v)| v.kind == Percent)
            {
                self.label(&["tax", "sales tax", "vat", "tip"]);
            }
            let result = combine(left, op, right)?;
            if let (Ok((a, _)), Ok((b, _)), Ok((n, _))) = (left, right, result) {
                self.outside_base_range |= !bases::fits_step(a, op, b, n);
            }
            left = result;
        }
        Some(left)
    }
}

fn convert<'a>(value: Value<'a>, target: Unit<'a>) -> Option<Value<'a>> {
    let Ok((n, u)) = value else {
        return Some(value);
    };
    if matches!((u.kind, target.kind), (Pace, Speed) | (Speed, Pace)) {
        if n == 0. {
            return Some(Err("Division by zero"));
        }
        let reciprocal = (u.scale * target.scale).recip() / n;
        return reciprocal.is_finite().then_some(Ok((reciprocal, target)));
    }
    if u.kind != target.kind {
        if matches!(u.kind, Scalar | Percent) || matches!(target.kind, Scalar | Percent) {
            return None;
        }
        return Some(Err("Incompatible units"));
    }
    let n = if u.kind != Currency {
        u.convert(n, target)
    } else if u.symbol.eq_ignore_ascii_case(target.symbol) {
        n
    } else if u.scale == 0. || target.scale == 0. {
        return Some(Err("Exchange rate unavailable"));
    } else {
        n / u.scale * target.scale
    };
    n.is_finite().then_some(Ok((n, target)))
}

fn combine<'a>(left: Value<'a>, op: &str, right: Value<'a>) -> Option<Value<'a>> {
    let (Ok((a, u)), Ok((b, v))) = (left, right) else {
        return Some(left.and(right));
    };
    let (n, unit) = match op {
        "of" | "*" if u.kind == Percent => (a / 100.0 * b, v),
        "*" if v.kind == Percent => (a * (b / 100.0), u),
        "off" if u.kind == Percent => (b - a / 100.0 * b, v),
        "on" if u.kind == Percent && matches!(v.kind, Scalar | Currency) => (b + a / 100. * b, v),
        "in" if u.kind == Percent && matches!(v.kind, Scalar | Currency) => {
            if a == -100. {
                return Some(Err("Division by zero"));
            }
            (b * (a / (100. + a)), v)
        }
        "+" | "-" | "with" if v.kind == Percent && u.kind != Percent => {
            let delta = a * (b / 100.0);
            (if op == "-" { a - delta } else { a + delta }, u)
        }
        "*" if u.kind == Scalar => (a * b, v),
        "*" if v.kind == Scalar => (a * b, u),
        "*" if u.kind == Length && v.kind == Length => (a * v.convert(b, u), u.squared()?),
        "^" if u.kind == Length && v.kind == Scalar && b == 2. => (a * a, u.squared()?),
        "^" if u.symbol == "m" && v.kind == Scalar && b == 3. => (a * a * a, unit("m³")?),
        "*" => {
            let product = match (u.kind, v.kind) {
                (Speed, Time) | (Time, Speed) => "m",
                (Pace, Length) | (Length, Pace) => "s",
                (DataRate, Time) | (Time, DataRate) => "b",
                (Power, Time) | (Time, Power) => "j",
                _ => return None,
            };
            (a * u.scale * b * v.scale, unit(product)?)
        }
        "/" if b == 0.0 => return Some(Err("Division by zero")),
        "/" if v.kind == Percent && u.kind != Percent => (a / (b / 100.0), u),
        "/" if v.kind == Scalar => (a / b, u),
        "/" if u.kind == Storage && v.kind == Time => (a / b * (u.scale / v.scale), unit("bps")?),
        "/" if u.kind == Energy && v.kind == Time => (a / b * (u.scale / v.scale), unit("w")?),
        "/" if u.kind == Length && v.kind == Time => {
            let speed = unit(match (u.symbol, v.symbol) {
                ("km", "h") => "km/h",
                ("mi", "h") => "mph",
                _ => "m/s",
            })?;
            (a / b * (u.scale / v.scale / speed.scale), speed)
        }
        "/" if u.kind == Area && v.kind == Length => (a / b * (u.scale / v.scale), unit("m")?),
        "/" if u.kind == Time && v.kind == Length => {
            let pace = unit(if v.symbol == "mi" {
                "min/mile"
            } else {
                "min/km"
            })?;
            (a / b * (u.scale / v.scale / pace.scale), pace)
        }
        "/" if matches!(
            (u.kind, v.kind),
            (Length, Speed) | (Storage, DataRate) | (Energy, Power)
        ) =>
        {
            (a / b * (u.scale / v.scale), unit("s")?)
        }
        "/" if u.kind != v.kind => return None,
        "^" if u.kind == Scalar && v.kind == Scalar => {
            if a == 0.0 && b < 0.0 {
                return Some(Err("Division by zero"));
            }
            let power = a.powf(b);
            if power.is_nan() {
                return Some(Err("No real result"));
            }
            (power, NUMBER)
        }
        "+" | "-" | "/" | "ratio" | "change" => {
            let converted = convert(right, u)?;
            let Ok((b, _)) = converted else {
                return Some(converted);
            };
            match op {
                "+" => (a + b, u),
                "-" => (a - b, u),
                "change" if a != 0.0 => ((b - a) / a * 100.0, PERCENT),
                "ratio" if b != 0.0 => (a / b * 100.0, PERCENT),
                "/" if b != 0.0 => (a / b, NUMBER),
                _ => return Some(Err("Division by zero")),
            }
        }
        _ => return None,
    };
    n.is_finite().then_some(Ok((n, unit)))
}

fn format_scientific(n: f64) -> String {
    let scientific = format!("{n:.9e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap();
    format!(
        "{}e{exponent}",
        mantissa.trim_end_matches('0').trim_end_matches('.')
    )
}

fn format_number(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let text = if n.abs() > (1_u64 << 53) as f64 || n.abs() < 1e-9 {
        return format_scientific(n);
    } else if n.fract() == 0.0 {
        n.abs().to_string()
    } else {
        format!("{:.9e}", n.abs())
            .parse::<f64>()
            .unwrap()
            .to_string()
    };
    grouped(text, n < 0.)
}

fn grouped(mut text: String, negative: bool) -> String {
    let mut end = text.find('.').unwrap_or(text.len());
    while end > 3 {
        end -= 3;
        text.insert(end, ',');
    }
    if negative {
        text.insert(0, '-');
    }
    text
}
