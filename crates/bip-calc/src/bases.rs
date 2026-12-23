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

pub fn answer(input: &str) -> Option<String> {
    let (source, target) = [" in ", " into ", " to "]
        .into_iter()
        .find_map(|sep| {
            input
                .rsplit_once(sep)
                .and_then(|(n, name)| Some((n, Some(radix(name)?))))
        })
        .unwrap_or((input, None));
    let unsigned = source.strip_prefix(['+', '-']).unwrap_or(source);
    let literal = unsigned
        .rsplit_once(' ')
        .and_then(|(digits, name)| Some((digits, radix(name)?)))
        .or_else(|| unsigned.strip_prefix("0b").map(|s| (s, 2)))
        .or_else(|| unsigned.strip_prefix("0o").map(|s| (s, 8)))
        .or_else(|| unsigned.strip_prefix("0x").map(|s| (s, 16)))
        .or_else(|| {
            (target.is_some() && unsigned.bytes().all(|b| b.is_ascii_digit()))
                .then_some((unsigned, 10))
        });
    // Don't round away a low bit on the way into or out of a non-decimal base.
    let n = if let Some((digits, base)) = literal {
        if digits.starts_with(['+', '-']) {
            return None;
        }
        let n = i64::from_str_radix(digits, base).ok()?;
        if !(0..=1 << 53).contains(&n) {
            return None;
        }
        if source.starts_with('-') { -n } else { n }
    } else {
        target?;
        let mut parser = Parser {
            rest: source,
            operation: false,
            context: None,
        };
        let (n, u) = parser.expr(0, 0)?.ok()?;
        if !parser.rest.is_empty()
            || u.kind != Scalar
            || n.fract() != 0.
            || n.abs() > (1_u64 << 53) as f64
        {
            return None;
        }
        n as i64
    };
    let sign = if n < 0 { "-" } else { "" };
    let magnitude = n.abs();
    Some(match target {
        Some(2) => format!("{sign}{magnitude:#b}"),
        Some(8) => format!("{sign}{magnitude:#o}"),
        Some(16) => format!("{sign}{magnitude:#x}"),
        _ => format_number(n as f64),
    })
}
