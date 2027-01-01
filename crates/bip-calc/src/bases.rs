use super::{Parser, format_number, units::Kind::Scalar};

fn radix(name: &str) -> Option<u32> {
    match name {
        "bin" | "binary" => Some(2),
        "oct" | "octal" => Some(8),
        "dec" | "decimal" => Some(10),
        "hex" | "hexadecimal" => Some(16),
        _ => None,
    }
}

pub fn target(input: &str) -> Option<(&str, u32)> {
    [" in ", " into ", " to "].into_iter().find_map(|sep| {
        let (source, name) = input.rsplit_once(sep)?;
        Some((source, radix(name)?))
    })
}

// A radix belongs to one atom, not the entire expression. The expression
// parser still owns signs, parentheses and precedence.
pub fn literal(input: &str) -> Option<(f64, &str)> {
    let end = input.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    let token = &input[..input.len() - end.len()];
    let (digits, prefix) = match token.get(..2) {
        Some("0b" | "0B") => (&token[2..], Some(2)),
        Some("0o") => (&token[2..], Some(8)),
        Some("0x") => (&token[2..], Some(16)),
        _ => (token, None),
    };
    let after = end.trim_start();
    let rest = after.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let label = radix(&after[..after.len() - rest.len()]);
    let base = prefix.or(label)?;
    if label.is_some_and(|b| b != base) {
        return None;
    }
    let n = u64::from_str_radix(digits, base).ok()?;
    (n <= LIMIT).then_some((
        n as f64,
        if label.is_some() {
            rest.trim_start()
        } else {
            after
        },
    ))
}

const LIMIT: u64 = 1 << 53;

// 2^53 + 1 rounds *down* to 2^53. Check the spelling and the operands at
// the boundary, before trusting an apparently in-range floating-point result.
pub fn fits_literal(n: f64, decimal: &str) -> bool {
    if n != LIMIT as f64 {
        return n < LIMIT as f64;
    }
    let mantissa = decimal.split_once('e').map_or(decimal, |(m, _)| m);
    mantissa.replace('.', "").trim_matches('0').parse::<u64>() == Ok(LIMIT)
}

pub fn fits_step(a: f64, op: &str, b: f64, result: f64) -> bool {
    if result.abs() != LIMIT as f64 {
        return result.abs() < LIMIT as f64;
    }
    match op {
        "+" => result - a == b && result - b == a,
        "-" => a - result == b && result + b == a,
        "*" => a.mul_add(b, -result) == 0.,
        _ => true,
    }
}

pub fn answer(source: &str, target: u32) -> Option<String> {
    let mut parser = Parser {
        rest: source,
        ..Default::default()
    };
    let (n, u) = parser.expr(0, 0)?.ok()?;
    if !parser.rest.is_empty() || u.kind != Scalar || n.fract() != 0. || parser.outside_base_range {
        return None;
    }
    let n = n as i64;
    let sign = if n < 0 { "-" } else { "" };
    let magnitude = n.abs();
    Some(match target {
        2 => format!("{sign}{magnitude:#b}"),
        8 => format!("{sign}{magnitude:#o}"),
        16 => format!("{sign}{magnitude:#x}"),
        _ => format_number(n as f64),
    })
}
