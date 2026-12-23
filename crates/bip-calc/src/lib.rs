//! Pure, English-format calculator for the palette.

#[cfg(test)]
mod tests;
mod units;

use units::{Kind::*, NUMBER, PERCENT, Unit, unit};

// Keep math errors as values until we know the *whole* query is a calculation.
// For example, `1/0` is an error, but `1/0 notes` is just a search.
type Value = Result<(f64, Unit), &'static str>;

/// Returns no card for searches, incomplete expressions and overflow.
pub fn answer(query: &str) -> Result<Option<String>, String> {
    if query.len() > 1024 {
        return Ok(None);
    }
    let text = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text
        .to_ascii_lowercase()
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-");
    let text = text.strip_suffix('?').unwrap_or(&text).trim_end();
    let text = ["what is ", "how much is ", "calculate ", "convert "]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text);
    let text = text
        .strip_suffix(['+', '-', '*', '/', '^'])
        .unwrap_or(text)
        .trim_end();
    let Some((n, u)) = evaluate(text).transpose()? else {
        return Ok(None);
    };
    let mut result = format_number(n);
    if !matches!(u.kind, Scalar | Percent) {
        result.push(' ');
    }
    result.push_str(u.symbol);
    Ok(Some(result))
}

fn evaluate(input: &str) -> Option<Value> {
    let mut p = Parser {
        rest: input,
        operation: false,
    };
    let left = p.expr(0, 0)?;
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
    } else if p.take("into ") || p.take("in ") || p.take("to ") {
        convert(left, p.suffix()?)?
    } else if !p.operation {
        let (_, u) = left.ok()?;
        convert(left, unit(u.counterpart)?)?
    } else {
        left
    };
    p.rest.is_empty().then_some(result)
}

struct Parser<'a> {
    rest: &'a str,
    operation: bool,
}

impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest.trim_start();
            return true;
        }
        false
    }

    fn number(&mut self) -> Option<f64> {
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
            rest = digits.trim_start_matches(|c: char| c.is_ascii_digit());
        }
        let n = self.rest[..self.rest.len() - rest.len()]
            .replace(',', "")
            .parse::<f64>()
            .ok()?;
        self.rest = rest.trim_start();
        n.is_finite().then_some(n)
    }

    fn suffix(&mut self) -> Option<Unit> {
        // In `10kg * 2 in g`, `in` introduces the target, not an inch suffix.
        if self.rest.strip_prefix("in ").and_then(unit).is_some() {
            return None;
        }
        let mut words = self
            .rest
            .split(|c: char| !c.is_ascii_alphabetic() && c != '°');
        let name = ["%", "m/s", "km/h"]
            .into_iter()
            .find(|s| self.rest.starts_with(s))
            .or_else(|| words.next())?;
        let u = unit(name)?;
        self.take(name);
        Some(u)
    }

    // Precedence climbing: only exponentiation associates to the right. Its
    // precedence also puts the sign outside the power in `-2^2`.
    fn expr(&mut self, minimum: u8, depth: u8) -> Option<Value> {
        if depth >= 48 {
            return None;
        }
        let mut left = if self.take("-") {
            self.expr(3, depth + 1)?.map(|(n, u)| (-n, u))
        } else if self.take("+") {
            self.expr(3, depth + 1)?
        } else if self.take("(") {
            let inner = self.expr(0, depth + 1)?;
            self.take(")").then_some(inner)?
        } else {
            Ok((self.number()?, self.suffix().unwrap_or(NUMBER)))
        };
        loop {
            let (op, level) = match self.rest.get(..1) {
                Some(op @ ("+" | "-")) => (op, 1),
                Some(op @ ("*" | "/")) => (op, 2),
                Some("^") => ("^", 3),
                _ if self.rest.starts_with("of ") => ("of", 2),
                _ if self.rest.starts_with("off ") => ("off", 2),
                _ => break,
            };
            if level < minimum {
                break;
            }
            self.take(op);
            self.operation = true;
            let right = self.expr(level + u8::from(op != "^"), depth + 1)?;
            left = combine(left, op, right)?;
        }
        Some(left)
    }
}

fn convert(value: Value, target: Unit) -> Option<Value> {
    let Ok((n, u)) = value else {
        return Some(value);
    };
    if u.kind != target.kind {
        if matches!(u.kind, Scalar | Percent) || matches!(target.kind, Scalar | Percent) {
            return None;
        }
        return Some(Err("Incompatible units"));
    }
    let n = u.convert(n, target);
    n.is_finite().then_some(Ok((n, target)))
}

fn combine(left: Value, op: &str, right: Value) -> Option<Value> {
    let (Ok((a, u)), Ok((b, v))) = (left, right) else {
        return Some(left.and(right));
    };
    let (n, unit) = match op {
        "of" | "*" if u.kind == Percent => (a / 100.0 * b, v),
        "*" if v.kind == Percent => (a * (b / 100.0), u),
        "off" if u.kind == Percent => (b - a / 100.0 * b, v),
        "+" | "-" if v.kind == Percent && u.kind != Percent => {
            let delta = a * (b / 100.0);
            (if op == "+" { a + delta } else { a - delta }, u)
        }
        "*" if u.kind == Scalar => (a * b, v),
        "*" if v.kind == Scalar => (a * b, u),
        "/" if b == 0.0 => return Some(Err("Division by zero")),
        "/" if v.kind == Percent && u.kind != Percent => (a / (b / 100.0), u),
        "/" if v.kind == Scalar => (a / b, u),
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

fn format_number(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let mut text = if n.abs() > (1_u64 << 53) as f64 || n.abs() < 1e-9 {
        let scientific = format!("{n:.9e}");
        let (mantissa, exponent) = scientific.split_once('e').unwrap();
        return format!(
            "{}e{exponent}",
            mantissa.trim_end_matches('0').trim_end_matches('.')
        );
    } else if n.fract() == 0.0 {
        n.abs().to_string()
    } else {
        format!("{:.9e}", n.abs())
            .parse::<f64>()
            .unwrap()
            .to_string()
    };
    let mut end = text.find('.').unwrap_or(text.len());
    while end > 3 {
        end -= 3;
        text.insert(end, ',');
    }
    if n < 0.0 {
        text.insert(0, '-');
    }
    text
}
