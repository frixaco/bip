use super::{Context, answer, answer_with, swap_units, unformatted};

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
    check("1 second to microseconds", "1,000,000 µs");
    check("2ms 50us in nanoseconds", "2,050,000 ns");
    check("750μs in ms", "0.75 ms");
    check("convert 1 mile into meters", "1,609.344 m");
    check("12 in to ft", "1 ft");
    check("1 lb in kg", "0.45359237 kg");
    check("500 mL to L", "0.5 L");
    check("100 °C in °F", "212 °F");
    check("32F", "0 °C");
    check("260k to c", "-13.15 °C");
    check("36 km/h to m/s", "10 m/s");
    check("how many meters in a mile?", "1,609.344 m");
    check("100 km / 2 hours", "50 km/h");
    check("100 m / 10 s in km/h", "36 km/h");
    check("60 mph * 30 minutes in miles", "30 mi");
    check("2 m * 30 cm", "0.6 m²");
    check("1 ft² in cm2", "929.0304 cm²");
    check("3 m^2 in cm^2", "30,000 cm²");
    check("(4 m)^2 / 2 m", "8 m");
    check("1 hectare in square meters", "10,000 m²");
    check("800 sq ft to m2", "74.322432 m²");
    check("1 US gallon in millilitres", "3,785.411784 mL");
    check("86 degrees Fahrenheit to Celsius", "30 °C");
    check("1 nautical mile in meters", "1,852 m");
    check("1 micrometre to nanometers", "1,000 nm");
    check("2 μg to micrograms", "2 µg");
    check("1 stone 3 pounds in lb", "17 lb");
    check("1 cup in ml", "236.5882365 mL");
    check("2 cubic metres to liters", "2,000 L");
    check("1m^3 + 500 L to m3", "1.5 m³");
    check("(2 m)^3 in liters", "8,000 L");
    check("1 knot in km/h", "1.852 km/h");
    check("2 nautical miles per hour in knots", "2 kn");
    check("1 horsepower to watts", "745.6998716 W");
    check("3 kW * 30 min to kilowatt-hours", "1.5 kWh");
    check("6 kWh / 2 hours in W", "3,000 W");
    check("1 Wh / 500 mW in minutes", "120 min");
    check("1 psi to pascals", "6,894.757293 Pa");
    check("180 degrees in radians", "3.141592654 rad");
    check("1 Cal to calories", "1,000 cal");
}

#[test]
fn data_sizes_and_rates_distinguish_bits_bytes_and_binary_prefixes() {
    check("how many bits in a byte?", "8 b");
    check("1GB + 500 MB in megabytes", "1,500 MB");
    check("1 GiB to MB", "1,073.741824 MB");
    check("1 MiB/s to Mbps", "8.388608 Mbps");
    check("100 megabits per second to MB/s", "12.5 MB/s");
    check("8 Gbps in gigabytes per second", "1 GB/s");
    check("500 MB / 4 s in Mbps", "1,000 Mbps");
    check("1 GB / 100 Mbps to seconds", "80 s");
    check("2 min * 1 Mbps to MB", "15 MB");
    assert!(answer("1 GB to minutes").is_err());
    assert!(answer("1 MB + 1 Mbps").is_err());
}

#[test]
fn compound_measures_bind_before_signs_and_operators() {
    check("-5 ft 9 in to centimetres", "-175.26 cm");
    check("2 * 1 hr 30 min to seconds", "10,800 s");
    check("5ft2in in inches", "62 in");
    check("1 kg 500 g 20 mg to mg", "1,500,020 mg");
    for query in [
        "1 min 2 hours",
        "1 kg 3 cm",
        "2 3 kg",
        "1 h 2 min 3 h",
        "2 ft 3",
    ] {
        assert_eq!(answer(query), Ok(None), "{query}");
    }
}

#[test]
fn unit_round_trips() {
    // BIPM SI Brochure, tables 7 and 8, and NIST SP 811, appendix B.
    // The workday is the reference notes' fixed eight hours, not a calendar day.
    for (left, right) in [
        ("1 µm", "1,000 nm"),
        ("1 mm", "1,000 µm"),
        ("1 cm", "10 mm"),
        ("1 m", "100 cm"),
        ("1 km", "1,000 m"),
        ("1 in", "25.4 mm"),
        ("1 ft", "12 in"),
        ("1 yd", "3 ft"),
        ("1 mi", "1,760 yd"),
        ("1 cm²", "100 mm²"),
        ("1 m²", "10,000 cm²"),
        ("1 km²", "100 ha"),
        ("1 ft²", "144 in²"),
        ("1 yd²", "9 ft²"),
        ("1 mi²", "640 acre"),
        ("1 mg", "1,000 µg"),
        ("1 g", "1,000 mg"),
        ("1 kg", "1,000 g"),
        ("1 t", "1,000 kg"),
        ("1 lb", "16 oz"),
        ("1 ps", "1,000 fs"),
        ("1 ns", "1,000 ps"),
        ("1 µs", "1,000 ns"),
        ("1 s", "1,000 ms"),
        ("1 min", "60 s"),
        ("1 h", "60 min"),
        ("1 d", "24 h"),
        ("1 week", "7 d"),
        ("1 fortnight", "14 d"),
        ("1 workday", "8 h"),
        ("1 L", "1,000 mL"),
        ("1 m³", "1,000 L"),
        ("1 tbsp", "3 tsp"),
        ("1 cup", "16 tbsp"),
        ("1 pt", "2 cup"),
        ("1 qt", "2 pt"),
        ("1 gal", "3.785411784 L"),
        ("0 °C", "273.15 K"),
        ("32 °F", "0 °C"),
        ("1 m/s", "3.6 km/h"),
        ("1 mph", "1.609344 km/h"),
        ("1 ft/s", "0.3048 m/s"),
        ("1 KB", "1,000 B"),
        ("1 MB", "8 Mb"),
        ("1 TB", "1,000 GB"),
        ("1 KiB", "1,024 B"),
        ("1 MiB", "1,024 KiB"),
        ("1 GiB", "1,024 MiB"),
        ("1 kHz", "1,000 Hz"),
        ("1 MHz", "1,000 kHz"),
        ("1 GHz", "1,000 MHz"),
        ("1 cal", "4.184 J"),
        ("1 kcal", "4.184 kJ"),
        ("1 Wh", "3,600 J"),
        ("1 kWh", "3,600 kJ"),
        ("1 kW", "1,000 W"),
        ("1 MW", "1,000 kW"),
        ("1 bar", "100 kPa"),
        ("1 atm", "101,325 Pa"),
        ("1 turn", "360 °"),
    ] {
        let (_, from) = left.split_once(' ').unwrap();
        let (_, to) = right.split_once(' ').unwrap();
        check(&format!("{left} to {to}"), right);
        check(&format!("{right} to {from}"), left);
    }
}

#[test]
fn integer_bases() {
    // Python int, bin, oct, hex, inclusive of the exact binary64 boundary.
    check("0 to binary", "0b0");
    check("42 in hex", "0x2a");
    check("0xFF to decimal", "255");
    check("101010 binary to octal", "0o52");
    check("0o52 in bin", "0b101010");
    check("-10 in hex", "-0xa");
    check("0B101 in decimal", "5");
    check("2^53 in hex", "0x20000000000000");
    check("0x20000000000000", "9,007,199,254,740,992");
    check("0x10 + 0b11 * 2 to decimal", "22");
    check("(0xff hex - 1) / 0b10", "127");
    check("9,007,199,254,740,992 to hex", "0x20000000000000");
    check("2^53 - 1 to hex", "0x1fffffffffffff");
    for q in [
        "0b102",
        "0xff oct to decimal",
        "2.5 in hex",
        "0x",
        "0x20000000000001",
        "9007199254740993 to hex",
        "9,007,199,254,740,993 to hex",
        "9007199254740993 - 0x1",
        "2^53 + 1 to hex",
        "-2^53 - 1 to hex",
        "3 in he",
    ] {
        assert_eq!(answer(q), Ok(None), "{q}");
    }
}

fn snapshot(unix_seconds: i64) -> Context {
    Context {
        unix_seconds,
        time_zone: "Asia/Tashkent".into(),
        currency: "UZS".into(),
        rates: [
            ("EUR".into(), 0.9),
            ("UZS".into(), 12500.),
            ("btc".into(), 0.00001),
        ]
        .into(),
    }
}

fn expect(ctx: &Context, query: &str, expected: &str) {
    assert_eq!(
        answer_with(query, ctx),
        Ok(Some(expected.into())),
        "{query}"
    );
}

#[test]
fn tips_and_tax() {
    // Raycast calculator guide and hand arithmetic. Included tax is gross * r/(100+r).
    let mut ctx = snapshot(0);
    ctx.rates.clear();
    expect(&ctx, "15% tip on $8", "9.20 USD");
    expect(&ctx, "15% of $8", "1.20 USD");
    expect(&ctx, "€40 with 12.5% tip", "45.00 EUR");
    expect(&ctx, "8% sales tax on £25", "27.00 GBP");
    expect(&ctx, "20 percent VAT included in €120", "20.00 EUR");
    check("15% tip on $8", "9.20 USD");
    check("25% off €75 split 3", "18.75 EUR");
    check("15% on 42", "48.3");
    check("20% vat in 120", "20");
    check("10% tax in 110", "10");
    check("50 + 10% tax", "55");
    assert!(answer_with("15% tip on $8 in eur", &ctx).is_err());
}

#[test]
fn split_the_finished_bill_before_rounding() {
    // Raycast example, then hand calculations: 12.7765 / 4 = 3.194125, not 3.20.
    let mut ctx = snapshot(0);
    expect(&ctx, "25% off $75 split 3", "18.75 USD");
    expect(
        &ctx,
        "15% tip on $11.11 split between 4 friends",
        "3.19 USD",
    );
    expect(&ctx, "$10 + $20 between 3 people", "10.00 USD");
    expect(&ctx, "20% VAT on ($50 + $10) split 2 in EUR", "32.40 EUR");
    ctx.rates.clear();
    expect(&ctx, "99 euro among 3", "33.00 EUR");
    expect(&ctx, "$80 plus 15% tip split 4 ways", "23.00 USD");
    check("30 split by 2", "15");
    assert!(answer_with("$12 split 0", &ctx).is_err());
}

#[test]
fn pace_and_speed() {
    // International mile (NIST SP 811) = 1.609344 km. Python Decimal:
    // 7 / 1.609344 = 4.349598345661337... before rounding to ten digits.
    check("7 min/mile to min/km", "4.349598346 min/km");
    check("4.5 minutes per kilometre in mins/mi", "7.242048 min/mile");
    check("13:24 min/mile in mph", "4.47761194 mph");
    check("7:30 min/mi to kilometres per hour", "12.874752 km/h");
    check("5:30/km in kph", "10.90909091 km/h");
    check("6 miles per hour to minutes per mile", "10 min/mile");
    check("12 km/hr to min/km", "5 min/km");
    check("2 m/s to min/km", "8.333333333 min/km");
    check("(4 min/km + 1 min/km) to km/h", "12 km/h");
    check("5 min/km + 30 s/km in km/h", "10.90909091 km/h");
    check("5:30/km * 10 km in min", "55 min");
    check("3 mi * 6 min/mile in seconds", "1,080 s");
    check("24 min / 5 km to min/km", "4.8 min/km");
    check("5:30 min/km in s/km", "330 s/km");
    assert!(answer("0 mph to min/mile").is_err());
}

#[test]
fn partial_unit_names_do_not_flash_incompatible_units() {
    for query in [
        "7 min/mile to min/km",
        "5 min/km * 10 km in min",
        "800 sq ft to m2",
        "5 ft 9 in to cm",
        "100 Mbps to MB/s",
        "2 bar to psi",
        "3 L to m³",
        "25 °C to °F",
    ] {
        for (end, _) in query.char_indices() {
            assert!(answer(&query[..end]).is_ok(), "{}", &query[..end]);
        }
    }
}

#[test]
fn equal_temperament() {
    // Python 440 * 2**(semitones/12), with C4 nine semitones below A4.
    check("c4 to hz", "261.6255653 Hz");
    check("A4 in hertz", "440 Hz");
    check("A4 in kHz", "0.44 kHz");
    check("0.88 kHz to note", "A5");
    check("C5 to Hz", "523.2511306 Hz");
    check("C#4 to hz", "277.182631 Hz");
    check("D♭4 to Hz", "277.182631 Hz");
    check("Bb3 to Hz", "233.0818808 Hz");
    check("A♯3 to Hz", "233.0818808 Hz");
    check("C-1 to Hz", "8.175798916 Hz");
    check("263 hz to note", "C4");
    check("278Hz in musical notes", "C#4");
    check("440 hertz to note", "A4");
}

#[test]
fn calendar_periods_exclude_today() {
    // Python datetime/zoneinfo: Thursday Nov 12 2026 23:59:59 in Tashkent.
    let mut ctx = snapshot(1_794_509_999);
    expect(&ctx, "weeks left in this year", "7 weeks");
    expect(&ctx, "days left in the year", "49 days");
    expect(&ctx, "how many months left in this year?", "1 month");
    expect(&ctx, "days left in week", "3 days");
    expect(&ctx, "weeks remaining in this month", "2 weeks");
    ctx.unix_seconds += 1;
    expect(&ctx, "weeks left in year", "6 weeks");
    ctx.time_zone = "UTC".into();
    expect(&ctx, "weeks left in year", "7 weeks");
    expect(&snapshot(1_709_146_799), "days left in this month", "1 day");
    expect(&snapshot(1_709_146_800), "days left in month", "0 days");
    expect(&snapshot(1_735_671_599), "weeks left in year", "0 weeks");
}

#[test]
fn incomplete_phrases_and_searches_stay_quiet() {
    let ctx = snapshot(0);
    for query in [
        "tip calculator",
        "15% tip on",
        "15% tip on $8 menu",
        "15% taxon 8",
        "8 tip on 10",
        "$8 split",
        "$8 split 2.5",
        "$8 split -2",
        "1/0 split 3 files",
        "git split 3",
        "7 min/mile to min/",
        "7:60 min/mile to mph",
        "7:3 min/km",
        "7:30 mph to km/h",
        "7:30 s/km to mph",
        "$1,000 EUR to USD",
        "€2k USD to EUR",
        "260krmb in usd notes",
        "2024-02-",
        "2024-02-3",
        "2024-02-30",
        "c4",
        "c4 photos",
        "c4 to h",
        "H4 to Hz",
        "C99999 to hz",
        "0 Hz to note",
        "440 Hz to notebook",
        "weeks left in this",
        "days left in this year plan",
        "今は今 in english",
    ] {
        assert_eq!(answer_with(query, &ctx), Ok(None), "{query}");
        assert_eq!(swap_units(query, &ctx), None, "{query}");
    }
}

#[test]
fn copy_only_a_single_decimal_amount() {
    // M2-24, Python arithmetic, SI factors and the fixed USD snapshot.
    let ctx = snapshot(1_709_146_800);
    for (query, plain) in [
        ("2^32", "4294967296"),
        ("-2^54", "-1.801439851e16"),
        ("10kg + 500g in g", "10500"),
        ("1 hectare in square meters", "10000"),
        ("36 km/h to m/s", "10"),
        ("10 Gbps to MB/s", "1250"),
        ("15% tip on $8", "9.20"),
        ("7:30 min/km in min/mile", "12.07008"),
        ("C4 to hz", "261.6255653"),
        ("440 hz to note", "A4"),
        ("months left in year", "10"),
        ("80 to 60 in %", "-25"),
        ("100 usd", "1250000.00"),
        ("1 usd to btc", "0.00001000"),
        ("days till 9 april", "40"),
        ("today", "2024-02-29"),
        ("now", "2024-02-29 00:00"),
        ("time until 01:30", "1 hour 30 minutes"),
        ("42 in hex", "0x2a"),
    ] {
        let rendered = answer_with(query, &ctx).unwrap().unwrap();
        assert_eq!(unformatted(&rendered), plain, "{query}");
    }
    for other in [
        "01:00 (+1 day)",
        "1,200 kg + 5 g",
        "1 = 1",
        "1,25 kg",
        "1,000/2",
    ] {
        assert_eq!(unformatted(other), other);
    }
}

#[test]
fn swap_preserves_the_literal_and_reverses_the_conversion() {
    // NIST SP 811 Appendix B, SI definitions and hand-calculated snapshot rates.
    let ctx = snapshot(0);
    for (query, reversed, value) in [
        ("120 usd in eur", "120 EUR to USD", "133.33 USD"),
        ("$1.8K in eur", "1.8k EUR to USD", "2,000.00 USD"),
        ("$1,250.00", "1,250.00 UZS to USD", "0.10 USD"),
        ("1 ₿ in usd", "1 USD to BTC", "0.00001000 BTC"),
        ("Convert 9€ into US dollars?", "9 USD to EUR", "8.10 EUR"),
        ("12 in in ft", "12 ft to in", "144 in"),
        ("2MB to Mb", "2 Mb to MB", "0.25 MB"),
        ("36  km/h to m/s", "36 m/s to km/h", "129.6 km/h"),
        (
            "7 min/mi to min/km",
            "7 min/km to min/mile",
            "11.265408 min/mile",
        ),
        (
            "7:30 min/mi to min/km",
            "7:30 min/km to min/mile",
            "12.07008 min/mile",
        ),
        (
            "5:30 min/km to km/h",
            "5.5 km/h to min/km",
            "10.90909091 min/km",
        ),
        ("6 min/mile to mph", "6 mph to min/mile", "10 min/mile"),
        ("1 hectare to square meters", "1 m² to ha", "0.0001 ha"),
        ("3 m^2 in cm^2", "3 cm² to m²", "0.0003 m²"),
        ("−40 °C to °F", "-40 °F to °C", "-40 °C"),
        ("32F", "32 °C to °F", "89.6 °F"),
        (
            "how many meters in a mile?",
            "1 m to mi",
            "0.0006213711922 mi",
        ),
        ("1.20e-3L to mL", "1.20e-3 mL to L", "0.0000012 L"),
    ] {
        let swapped = swap_units(query, &ctx).unwrap_or_else(|| panic!("{query}"));
        assert_eq!(swapped, reversed, "{query}");
        expect(&ctx, &swapped, value);
    }
}

#[test]
fn no_swap_for_non_conversions_errors_or_ambiguous_input() {
    let mut ctx = snapshot(0);
    // A rate ticker must not override a higher-priority grammar.
    ctx.rates
        .extend([("HEX".into(), 2.), ("PM".into(), 3.), ("NY".into(), 4.)]);
    for query in [
        "",
        "42",
        "01/02/2024",
        "2024-12-31 + 1 day",
        "days till 9 april",
        "5 pm in ny",
        "5 ny to pm",
        "5pm london in sf",
        "12 hex",
        "42 in hex",
        "2^32",
        "10kg + 500g",
        "10kg + 500g in g",
        "1 hr 30 min to seconds",
        "5 ft 9 in to cm",
        "(1kg * 2) to lb",
        "120 to 150 in %",
        "10% of $90 in euros",
        "1 kg to kg",
        "1$ to usd",
        "1m to kg",
        "1 EUR to PLN",
        "1kg in",
        "1kg to g +",
        "1 kg to g notes",
        "1,2 kg to g",
        "1e308 g to kg",
    ] {
        assert_eq!(swap_units(query, &ctx), None, "{query}");
    }
    assert_eq!(
        swap_units(&format!("1kg to g{}", " ".repeat(1024)), &ctx),
        None
    );
}

#[test]
fn currency_snapshot() {
    // M2-23: hand calculations from the snapshot, not live exchange rates.
    let mut ctx = snapshot(0);
    ctx.rates.insert("CNY".into(), 6.5);
    ctx.rates.insert("KZT".into(), 500.);
    ctx.rates.insert("CUP".into(), 24.);
    expect(&ctx, "48 CUP in USD", "2.00 USD");
    expect(&ctx, "1 cup to teaspoons", "48 tsp");
    expect(&ctx, "260,000 RMB in usd", "40,000.00 USD");
    expect(&ctx, "260k rmb to usd", "40,000.00 USD");
    expect(&ctx, "260krmb to usd", "40,000.00 USD");
    expect(&ctx, "2 k USD to euros", "1,800.00 EUR");
    expect(&ctx, "$1,000 USD in EUR", "900.00 EUR");
    expect(&ctx, "500kzt to usd", "1.00 USD");
    expect(&ctx, "1 USD in rMb", "6.50 CNY");
    expect(&ctx, "2 usd in renminbi", "13.00 CNY");
    expect(&ctx, "120 usd in eur", "108.00 EUR");
    expect(&ctx, "1 btc in usd", "100,000.00 USD");
    expect(&ctx, "1 usd to btc", "0.00001000 BTC");
    expect(&ctx, "100 usd", "1,250,000.00 UZS");
    expect(&ctx, "25,000 uzs", "2.00 USD");
    expect(&ctx, "100 usd + 9eur", "110.00 USD");
    expect(&ctx, "20% of $10 in euros", "1.80 EUR");
    expect(&ctx, "USD20 in Uzbekistani som", "250,000.00 UZS");
    expect(&ctx, "convert 9€ into US dollars", "10.00 USD");
    ctx.currency = "eur".into();
    expect(&ctx, "100 usd", "90.00 EUR");
    ctx.currency = "USD".into();
    expect(&ctx, "$100", "90.00 EUR");
    ctx.rates.clear();
    for query in ["260,000 RMB in usd", "260k rmb to usd"] {
        assert_eq!(
            answer_with(query, &ctx),
            Err("Exchange rate unavailable".into()),
            "{query}"
        );
    }
    assert!(answer_with("120 usd in eur", &ctx).is_err());
    assert!(answer_with("120 usd in pln", &ctx).is_err());
    assert_eq!(answer_with("120 usd in eu", &ctx), Ok(None));
    assert_eq!(answer_with("1 eur in usd notes", &ctx), Ok(None));
    for invalid in [0., -1., f64::NAN, f64::INFINITY] {
        ctx.rates.insert("EUR".into(), invalid);
        assert!(answer_with("1 eur in usd", &ctx).is_err());
    }
}

#[test]
fn calendar_and_elapsed_time() {
    // Python datetime / zoneinfo, fromtimestamp in Asia/Tashkent and New York.
    let mut ctx = snapshot(1_709_146_799);
    expect(&ctx, "today", "2024-02-28");
    expect(&ctx, "tomorrow", "2024-02-29");
    expect(&ctx, "time", "23:59");
    expect(&ctx, "days till 9 april", "41 days");
    ctx.unix_seconds += 1;
    expect(&ctx, "now", "2024-02-29 00:00");
    assert_eq!(
        super::local_date(ctx.unix_seconds, "Asia/Tashkent").as_deref(),
        Some("2024-02-29")
    );
    assert_eq!(
        super::local_date(ctx.unix_seconds, "America/New_York").as_deref(),
        Some("2024-02-28")
    );
    expect(&ctx, "yesterday", "2024-02-28");
    expect(&ctx, "days till 9 april", "40 days");
    expect(&ctx, "day of the year", "60");
    expect(&ctx, "week number", "9");
    expect(&ctx, "today + 1 year", "2025-02-28");
    expect(&ctx, "March 1, 2024 - 1 day", "2024-02-29");
    expect(&ctx, "2024-12-31 + 1 day", "2025-01-01");
    expect(&ctx, "today+1d", "2024-03-01");
    expect(&ctx, "2024 - 02 - 30", "1,992");
    expect(&ctx, "2024-01-31 + 1 month + 1 month", "2024-03-29");
    expect(&ctx, "2 weeks from today", "2024-03-14");
    expect(&ctx, "weeks until 2024-02-20", "-1 week");
    ctx.unix_seconds = 1_735_671_599;
    expect(&ctx, "week number", "1");
    expect(&ctx, "day of year", "366");
    expect(&ctx, "days until april 9", "99 days");
    ctx.unix_seconds = 1_710_052_200;
    ctx.time_zone = "America/New_York".into();
    expect(&ctx, "now + 1 hour", "2024-03-10 03:30");
    expect(&ctx, "now + 1 day", "2024-03-11 01:30");
    expect(&ctx, "now + 1 day - 1 hour", "2024-03-11 00:30");
    expect(&ctx, "now + 24 hours - 1 hour", "2024-03-11 01:30");
    expect(&ctx, "time until 3:30 am", "1 hour");
    expect(&ctx, "days until 29 february", "1,451 days");
    for q in [
        "days till 31 april",
        "today + 1",
        "2024-12-31 + 1",
        "today - 5000000000000 weeks",
        "day",
        "london",
        "usd",
        "time in",
    ] {
        assert_eq!(answer_with(q, &ctx), Ok(None), "{q}");
    }
    assert_eq!(answer("today"), Ok(None));
}

#[test]
fn zones_follow_both_cities_clocks() {
    // zdump -V -c 2024,2025; Python zoneinfo for 17:00 on Jan/Jul 15.
    for (cities, winter, summer) in [
        ("london in sf", "09:00", "09:00"),
        ("nyc to london", "22:00", "22:00"),
        ("paris in tokyo", "01:00 (+1 day)", "00:00 (+1 day)"),
        ("sydney in tashkent", "11:00", "12:00"),
        ("tashkent to melbourne", "23:00", "22:00"),
        ("chicago to dubai", "03:00 (+1 day)", "02:00 (+1 day)"),
        ("toronto in auckland", "11:00 (+1 day)", "09:00 (+1 day)"),
        ("Europe/Berlin in Asia/Kolkata", "21:30", "20:30"),
        ("denver in paris", "01:00 (+1 day)", "01:00 (+1 day)"),
        ("tokyo in san francisco", "00:00", "01:00"),
    ] {
        let query = format!("5pm {cities}");
        expect(&snapshot(1_705_320_000), &query, winter);
        expect(&snapshot(1_721_044_800), &query, summer);
    }
    let march = snapshot(1_710_504_000);
    expect(&march, "17:00 London in SF", "10:00");
    expect(&march, "noon London into NYC", "08:00");
    expect(&march, "17:00 America/New_York to London", "21:00");
    expect(&march, "17:00 Amsterdam in London", "16:00");
    expect(&march, "00:30 in NY", "15:30 (-1 day)");
    expect(&march, "time in London", "12:00");
    assert!(answer_with("2:30am nyc to london", &snapshot(1_710_052_200)).is_err());
    assert!(answer_with("1:30am nyc to london", &snapshot(1_730_615_400)).is_err());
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

#[test]
fn trailing_tax_or_tip_without_target_is_not_swallowed() {
    assert_eq!(answer("5% + 5% tax"), Ok(None));
    assert_eq!(answer("5% + 5% tip"), Ok(None));
    assert_eq!(answer("10% vat"), Ok(None));
    assert_eq!(answer("5% tax on 100"), Ok(Some("105".into())));
    assert_eq!(answer("15% tip on 80"), Ok(Some("92".into())));
}

#[test]
fn extreme_currency_values_use_scientific_notation() {
    let ctx = snapshot(0);
    let tiny = answer_with("1e-300 USD to EUR", &ctx).unwrap().unwrap();
    assert!(tiny.contains("e-") && tiny.ends_with(" EUR"), "{tiny}");
    assert!(tiny.len() < 32, "too long: {tiny}");

    let huge = answer_with("1e300 USD to EUR", &ctx).unwrap().unwrap();
    assert!(huge.contains('e') && huge.ends_with(" EUR"), "{huge}");
    assert!(huge.len() < 32, "too long: {huge}");

    // Normal sub-cent currency values like BTC keep full fixed precision.
    expect(&ctx, "1 usd to btc", "0.00001000 BTC");
}
