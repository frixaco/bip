use super::answer;

fn check(query: &str, expected: &str) {
    assert_eq!(answer(query), Ok(Some(expected.into())), "{query}");
}

#[test]
fn arithmetic_and_display() {
    // Python's arithmetic precedence and binary64; M2-12 and M2-14 display rules.
    check("What is (2 + 3) × 4 − 6 ÷ 3?", "18");
    check("-2^2 + (-2)^2", "0");
    check("2^3^2", "512");
    check("2^-3 + .5", "0.625");
    check("1,234.56 + 4.4e-1", "1,235");
    check("2/3", "0.6666666667");
    check("1/3*3", "1");
    check("2^53", "9,007,199,254,740,992");
    check("2^54", "1.801439851e16");
    for op in ["", "+", "-", "*", "/", "^"] {
        check(&format!("2^32 {op}"), "4,294,967,296");
    }
}

#[test]
fn percentages() {
    // M2-19 examples, plus hand-computed controls with other bases.
    check("20% of 50", "10");
    check("50 + 10%", "55");
    check("50 - 10%", "45");
    check("15 is what % of 60", "25%");
    check("120 to 150 in %", "25%");
    check("12.5 percent of 80", "10");
    check("20% off 80", "64");
    check("80 * 5%", "4");
    check("80 + 5%", "84");
    check("80 - 5%", "76");
    check("2 is what percent of 5", "40%");
    check("80 to 60 in %", "-25%");
}

#[test]
fn quantities() {
    // SI Brochure (BIPM), NIST SP 811 Appendix B conversion factors.
    check("10kg + 500g", "10.5 kg");
    check("1kg + 500g in g", "1,500 g");
    check("10kg * 2 in g", "20,000 g");
    check("10kg / 2 in g", "5,000 g");
    check("12 in in ft", "1 ft");
    check("2 hours - 30 min", "1.5 h");
    check("convert 1 mile into meters", "1,609.344 m");
    check("12 in to ft", "1 ft");
    check("1 lb in kg", "0.45359237 kg");
    check("500 mL to L", "0.5 L");
    check("100 °C in °F", "212 °F");
    check("32F", "0 °C");
    check("36 km/h to m/s", "10 m/s");
}

#[test]
fn only_complete_math_errors_reach_the_palette() {
    for q in ["1/0", "(-1)^.5", "10kg + 5m", "1 m to kg", "0 to 12 in %"] {
        assert!(answer(q).is_err(), "{q}");
    }
    for q in [
        "",
        "Safari",
        "1password",
        "42",
        "1/0 notes",
        "10kg + 5",
        "2+(3",
        "2+3.",
        "1e400+1",
        "(10^400)^0",
        "1kg in",
        "1+🍐",
        "2,,000+1",
        "5% of",
        "10kg + 2m + (",
    ] {
        assert_eq!(answer(q), Ok(None), "{q}");
    }
}

#[test]
fn bounded_even_for_valid_deep_expressions() {
    for (open, close) in [("(", ")"), ("-", ""), ("1^", "")] {
        let query = format!("{}1+2{}", open.repeat(128), close.repeat(128));
        assert_eq!(answer(&query), Ok(None));
    }
    assert_eq!(answer(&"1+".repeat(513)), Ok(None));
}
