use super::{Parser, render, unit, units::Kind::Frequency};

const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

// Twelve-tone equal temperament. Count semitones from C0, so A4 is 57.
pub fn answer(text: &str) -> Option<String> {
    let (source, target) = [" to ", " in ", " into "]
        .into_iter()
        .find_map(|s| text.split_once(s))?;
    match unit(target) {
        Some(u) if u.kind == Frequency => {
            let letter = source.get(..1)?.to_ascii_uppercase();
            let step = NOTES.iter().position(|&name| name == letter)? as i32;
            let rest = &source[1..];
            let (offset, octave) = if let Some(s) = rest.strip_prefix(['#', '♯']) {
                (1, s)
            } else if let Some(s) = rest.strip_prefix(['b', '♭']) {
                (-1, s)
            } else {
                (0, rest)
            };
            let semitones = i32::from(octave.parse::<i16>().ok()?) * 12 + step + offset - 57;
            let n = 440. * (f64::from(semitones) / 12.).exp2() / u.scale;
            (n.is_finite() && n > 0.).then(|| render(n, u))
        }
        _ if matches!(
            target,
            "note" | "notes" | "musical note" | "musical notes" | "pitch"
        ) =>
        {
            let mut p = Parser {
                rest: source,
                ..Default::default()
            };
            let (n, _) = p.number()?;
            let hz = n * unit(p.rest).filter(|u| u.kind == Frequency)?.scale;
            if !hz.is_finite() || hz <= 0. {
                return None;
            }
            let step = (57. + 12. * (hz.log2() - 440_f64.log2())).round() as i32;
            Some(format!(
                "{}{}",
                NOTES[step.rem_euclid(12) as usize],
                step.div_euclid(12)
            ))
        }
        _ => None,
    }
}
