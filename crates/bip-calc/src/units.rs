use super::Parser;
use Kind::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Scalar,
    Percent,
    Currency,
    Length,
    Area,
    Mass,
    Time,
    Volume,
    Temperature,
    Speed,
    Pace,
    Storage,
    DataRate,
    Frequency,
    Energy,
    Power,
    Pressure,
    Angle,
}

#[derive(Clone, Copy)]
pub struct Unit<'a> {
    pub kind: Kind,
    pub symbol: &'a str,
    pub counterpart: &'static str,
    pub scale: f64,
}

pub const NUMBER: Unit<'static> = Unit {
    kind: Scalar,
    symbol: "",
    counterpart: "",
    scale: 1.0,
};
pub const PERCENT: Unit<'static> = Unit {
    kind: Percent,
    symbol: "%",
    ..NUMBER
};

impl Unit<'_> {
    fn zero(self) -> f64 {
        match self.symbol {
            "°F" => 32.0,
            "K" => 273.15,
            _ => 0.0,
        }
    }

    pub fn convert(self, amount: f64, target: Unit) -> f64 {
        (amount - self.zero()) * (self.scale / target.scale) + target.zero()
    }

    pub fn squared(self) -> Option<Unit<'static>> {
        let (symbol, counterpart) = match self.symbol {
            "nm" => ("nm²", "µm²"),
            "µm" => ("µm²", "mm²"),
            "mm" => ("mm²", "in²"),
            "cm" => ("cm²", "in²"),
            "m" => ("m²", "ft²"),
            "km" => ("km²", "mi²"),
            "in" => ("in²", "cm²"),
            "ft" => ("ft²", "m²"),
            "yd" => ("yd²", "m²"),
            "mi" => ("mi²", "km²"),
            "nmi" => ("nmi²", "km²"),
            _ => return None,
        };
        Some(Unit {
            kind: Area,
            symbol,
            counterpart,
            scale: self.scale * self.scale,
        })
    }
}

// SIX ISO 4217 List One (2026-09-17), Ccy column, excluding test and non-currency codes.
// This lets us report missing rates offline without claiming arbitrary searches like `1 pdf`.
const ISO_CODES: &str = "AED AFN ALL AMD AOA ARS AUD AWG AZN BAM BBD BDT BHD BIF BMD BND BOB BOV
BRL BSD BTN BWP BYN BZD CAD CDF CHE CHF CHW CLF CLP CNY COP COU CRC CUP CVE CZK DJF DKK DOP DZD
EGP ERN ETB EUR FJD FKP GBP GEL GHS GIP GMD GNF GTQ GYD HKD HNL HTG HUF IDR ILS INR IQD IRR ISK
JMD JOD JPY KES KGS KHR KMF KPW KRW KWD KYD KZT LAK LBP LKR LRD LSL LYD MAD MDL MGA MKD MMK MNT
MOP MRU MUR MVR MWK MXN MXV MYR MZN NAD NGN NIO NOK NPR NZD OMR PAB PEN PGK PHP PKR PLN PYG QAR
RON RSD RUB RWF SAR SBD SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SVC SYP SZL THB TJS TMT TND TOP
TRY TTD TWD TZS UAH UGX USD USN UYI UYU UYW UZS VED VES VND VUV WST XAD XAF XAG XAU XBA XBB XBC
XBD XCD XCG XDR XOF XPD XPF XPT XSU XUA YER ZAR ZMW ZWG";

impl<'a> Parser<'a> {
    // Common English CLDR names and symbols. Other codes come from the rate table.
    pub(super) fn money(&self, name: &'a str) -> Option<Unit<'a>> {
        let symbol = match name {
            "$" | "dollar" | "dollars" | "us dollar" | "us dollars" => "usd",
            "€" | "euro" | "euros" => "eur",
            "£" | "sterling" | "british pound" | "british pounds" => "gbp",
            "¥" | "yen" | "japanese yen" => "jpy",
            "₹" | "rupee" | "rupees" | "indian rupee" | "indian rupees" => "inr",
            "yuan" | "chinese yuan" | "rmb" | "renminbi" => "cny",
            "₽" | "ruble" | "rubles" | "russian ruble" | "russian rubles" => "rub",
            "₸" | "tenge" | "kazakhstani tenge" => "kzt",
            "som" | "sum" | "so'm" | "soʻm" | "uzbekistani som" => "uzs",
            "₿" | "bitcoin" | "bitcoins" => "btc",
            "ether" | "ethereum" => "eth",
            _ if name.len() >= 2 && name.bytes().all(|b| b.is_ascii_alphabetic()) => name,
            _ => return None,
        };
        let code = symbol.to_ascii_uppercase();
        let rate = self.context.and_then(|ctx| {
            ctx.rates
                .get(&code)
                .or_else(|| ctx.rates.get(&symbol.to_ascii_lowercase()))
        });
        let scale = match rate {
            _ if code == "USD" => 1.,
            Some(&r) if r.is_finite() && r > 0. => r,
            // A known code without a usable rate. Only a complete conversion needs a rate.
            Some(_) => 0.,
            None if self
                .context
                .is_some_and(|ctx| ctx.currency.eq_ignore_ascii_case(symbol))
                || matches!(code.as_str(), "BTC" | "ETH")
                || (code.len() == 3 && ISO_CODES.split_ascii_whitespace().any(|s| s == code)) =>
            {
                0.
            }
            None => return None,
        };
        Some(Unit {
            kind: Currency,
            symbol,
            scale,
            ..NUMBER
        })
    }
}

pub fn unit(name: &str) -> Option<Unit<'static>> {
    if let Some(length) = name
        .strip_prefix("square ")
        .or_else(|| name.strip_prefix("sq "))
        .or_else(|| name.strip_suffix("^2"))
        .or_else(|| name.strip_suffix(['2', '²']))
    {
        return simple_unit(length)?.squared();
    }
    if let Some((top, bottom)) = name.split_once('/').or_else(|| name.split_once(" per ")) {
        return rate(top.trim_end(), bottom.trim_start());
    }
    simple_unit(name)
}

// Read either half through the normal alias table. Speeds are in m/s; paces in s/m.
pub fn rate(top: &str, bottom: &str) -> Option<Unit<'static>> {
    let (a, b) = (simple_unit(top)?, simple_unit(bottom)?);
    if a.kind == Storage && b.symbol == "s" {
        return data(top, true);
    }
    let (kind, symbol, counterpart) = match (a.symbol, b.symbol) {
        ("m", "s") => (Speed, "m/s", "km/h"),
        ("ft", "s") => (Speed, "ft/s", "m/s"),
        ("km", "h") => (Speed, "km/h", "mph"),
        ("mi", "h") => (Speed, "mph", "km/h"),
        ("nmi", "h") => (Speed, "kn", "km/h"),
        ("min", "mi") => (Pace, "min/mile", "min/km"),
        ("min", "km") => (Pace, "min/km", "min/mile"),
        ("s", "mi") => (Pace, "s/mile", "min/mile"),
        ("s", "km") => (Pace, "s/km", "min/km"),
        _ => return None,
    };
    Some(Unit {
        kind,
        symbol,
        counterpart,
        scale: a.scale / b.scale,
    })
}

// SI prefixes count thousands, IEC prefixes count 1024s. Scale in bits or bits/s.
fn data(name: &str, per_second: bool) -> Option<Unit<'static>> {
    let (prefix, is_byte) = if let Some(prefix) = name.strip_suffix('B') {
        (prefix, true)
    } else if let Some(prefix) = name.strip_suffix('b') {
        (prefix, false)
    } else {
        let word = name.strip_suffix('s').unwrap_or(name);
        if let Some(prefix) = word.strip_suffix("byte") {
            (prefix, true)
        } else {
            (word.strip_suffix("bit")?, false)
        }
    };
    let (scale, bits, bytes) = match prefix {
        "" => (1., ["b", "bps"], ["B", "B/s"]),
        "k" | "K" | "kilo" => (1e3, ["kb", "kbps"], ["KB", "KB/s"]),
        "m" | "M" | "mega" => (1e6, ["Mb", "Mbps"], ["MB", "MB/s"]),
        "g" | "G" | "giga" => (1e9, ["Gb", "Gbps"], ["GB", "GB/s"]),
        "t" | "T" | "tera" => (1e12, ["Tb", "Tbps"], ["TB", "TB/s"]),
        "ki" | "Ki" | "kibi" => (1024., ["Kib", "Kibps"], ["KiB", "KiB/s"]),
        "mi" | "Mi" | "mebi" => (1_048_576., ["Mib", "Mibps"], ["MiB", "MiB/s"]),
        "gi" | "Gi" | "gibi" => (1_073_741_824., ["Gib", "Gibps"], ["GiB", "GiB/s"]),
        _ => return None,
    };
    let i = usize::from(per_second);
    Some(Unit {
        kind: if per_second { DataRate } else { Storage },
        symbol: if is_byte { bytes[i] } else { bits[i] },
        counterpart: if is_byte { bits[i] } else { bytes[i] },
        scale: if is_byte { scale * 8. } else { scale },
    })
}

// NIST SP 811 Appendix B: US liquid measures, international pound and standard gravity.
const GALLON_L: f64 = 3.785411784;
const POUND_KG: f64 = 0.45359237;
const POUND_FORCE_N: f64 = POUND_KG * 9.80665;

fn simple_unit(name: &str) -> Option<Unit<'static>> {
    let (kind, symbol, scale, counterpart) = match name {
        "%" | "percent" | "percentage" => return Some(PERCENT),
        "nm" | "nanometer" | "nanometers" | "nanometre" | "nanometres" => {
            (Length, "nm", 1e-9, "µm")
        }
        "µm" | "μm" | "um" | "micrometer" | "micrometers" | "micrometre" | "micrometres"
        | "micron" | "microns" => (Length, "µm", 1e-6, "mm"),
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => {
            (Length, "mm", 0.001, "in")
        }
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => {
            (Length, "cm", 0.01, "in")
        }
        "m" | "meter" | "meters" | "metre" | "metres" => (Length, "m", 1.0, "ft"),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
            (Length, "km", 1000.0, "mi")
        }
        "in" | "inch" | "inches" => (Length, "in", 0.0254, "cm"),
        "ft" | "foot" | "feet" => (Length, "ft", 0.3048, "m"),
        "yd" | "yard" | "yards" => (Length, "yd", 0.9144, "m"),
        "mi" | "mile" | "miles" => (Length, "mi", 1609.344, "km"),
        "nmi" | "nautical mile" | "nautical miles" => (Length, "nmi", 1852., "km"),
        "ha" | "hectare" | "hectares" => (Area, "ha", 10_000., "acre"),
        "acre" | "acres" => (Area, "acre", 4046.8564224, "ha"),
        "µg" | "μg" | "ug" | "mcg" | "microgram" | "micrograms" => (Mass, "µg", 1e-9, "mg"),
        "mg" | "milligram" | "milligrams" => (Mass, "mg", 0.000001, "g"),
        "g" | "gram" | "grams" => (Mass, "g", 0.001, "oz"),
        "kg" | "kilogram" | "kilograms" => (Mass, "kg", 1.0, "lb"),
        "t" | "tonne" | "tonnes" | "metric ton" | "metric tons" => (Mass, "t", 1000., "kg"),
        "lb" | "lbs" | "pound" | "pounds" => (Mass, "lb", POUND_KG, "kg"),
        "oz" | "ounce" | "ounces" => (Mass, "oz", POUND_KG / 16., "g"),
        "st" | "stone" | "stones" => (Mass, "st", POUND_KG * 14., "kg"),
        "fs" | "femtosecond" | "femtoseconds" => (Time, "fs", 1e-15, "ps"),
        "ps" | "picosecond" | "picoseconds" => (Time, "ps", 1e-12, "ns"),
        "ns" | "nanosecond" | "nanoseconds" => (Time, "ns", 1e-9, "µs"),
        "µs" | "μs" | "us" | "microsecond" | "microseconds" => (Time, "µs", 1e-6, "ms"),
        "ms" | "millisecond" | "milliseconds" => (Time, "ms", 0.001, "s"),
        "s" | "sec" | "secs" | "second" | "seconds" => (Time, "s", 1.0, "min"),
        "min" | "mins" | "minute" | "minutes" => (Time, "min", 60.0, "s"),
        "h" | "hr" | "hrs" | "hours" | "hour" => (Time, "h", 3600.0, "min"),
        "d" | "day" | "days" => (Time, "d", 86400.0, "h"),
        "workday" | "workdays" => (Time, "workday", 28_800., "h"),
        "week" | "weeks" => (Time, "week", 604_800., "d"),
        "fortnight" | "fortnights" => (Time, "fortnight", 1_209_600., "d"),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => {
            (Volume, "mL", 0.001, "l")
        }
        "l" | "liter" | "liters" | "litre" | "litres" => (Volume, "L", 1.0, "ml"),
        "m³" | "m^3" | "m3" | "cubic meter" | "cubic meters" | "cubic metre" | "cubic metres" => {
            (Volume, "m³", 1000., "l")
        }
        "tsp" | "teaspoon" | "teaspoons" => (Volume, "tsp", GALLON_L / 768., "ml"),
        "tbsp" | "tablespoon" | "tablespoons" => (Volume, "tbsp", GALLON_L / 256., "ml"),
        "cup" | "cups" | "us cup" | "us cups" => (Volume, "cup", GALLON_L / 16., "ml"),
        "pt" | "pint" | "pints" | "us pint" | "us pints" => (Volume, "pt", GALLON_L / 8., "ml"),
        "qt" | "quart" | "quarts" | "us quart" | "us quarts" => (Volume, "qt", GALLON_L / 4., "l"),
        "gal" | "gallon" | "gallons" | "us gallon" | "us gallons" => (Volume, "gal", GALLON_L, "l"),
        "c" | "°c" | "celsius" | "degree celsius" | "degrees celsius" => {
            (Temperature, "°C", 1.0, "f")
        }
        "f" | "°f" | "fahrenheit" | "degree fahrenheit" | "degrees fahrenheit" => {
            (Temperature, "°F", 5.0 / 9.0, "c")
        }
        "k" | "kelvin" => (Temperature, "K", 1.0, "c"),
        "mps" => return rate("m", "s"),
        "kph" | "kmh" | "kmph" => return rate("km", "h"),
        "mph" => return rate("mi", "h"),
        "kn" | "kt" | "kts" | "knot" | "knots" => return rate("nmi", "h"),
        "mHz" | "millihertz" => (Frequency, "mHz", 1e-3, "hz"),
        "hz" | "hertz" => (Frequency, "Hz", 1., "khz"),
        "khz" | "kilohertz" => (Frequency, "kHz", 1e3, "hz"),
        "mhz" | "megahertz" => (Frequency, "MHz", 1e6, "hz"),
        "ghz" | "gigahertz" => (Frequency, "GHz", 1e9, "mhz"),
        "j" | "joule" | "joules" => (Energy, "J", 1., "kj"),
        "kj" | "kilojoule" | "kilojoules" => (Energy, "kJ", 1000., "kcal"),
        "cal" | "calorie" | "calories" => (Energy, "cal", 4.184, "j"),
        "kcal" | "Cal" | "Calorie" | "Calories" | "kilocalorie" | "kilocalories" => {
            (Energy, "kcal", 4184., "kj")
        }
        "wh" | "watt hour" | "watt hours" | "watt-hour" | "watt-hours" => {
            (Energy, "Wh", 3600., "j")
        }
        "kwh" | "kilowatt hour" | "kilowatt hours" | "kilowatt-hour" | "kilowatt-hours" => {
            (Energy, "kWh", 3.6e6, "kj")
        }
        "mW" | "milliwatt" | "milliwatts" => (Power, "mW", 1e-3, "w"),
        "w" | "watt" | "watts" => (Power, "W", 1., "kw"),
        "kw" | "kilowatt" | "kilowatts" => (Power, "kW", 1e3, "w"),
        "mw" | "megawatt" | "megawatts" => (Power, "MW", 1e6, "kw"),
        "hp" | "horsepower" => (Power, "hp", 550. * 0.3048 * POUND_FORCE_N, "w"),
        "pa" | "pascal" | "pascals" => (Pressure, "Pa", 1., "kpa"),
        "kpa" | "kilopascal" | "kilopascals" => (Pressure, "kPa", 1e3, "psi"),
        "bar" | "bars" => (Pressure, "bar", 1e5, "psi"),
        "psi" => (Pressure, "psi", POUND_FORCE_N / (0.0254 * 0.0254), "kpa"),
        "atm" | "atmosphere" | "atmospheres" => (Pressure, "atm", 101_325., "kpa"),
        "°" | "deg" | "degree" | "degrees" => (Angle, "°", std::f64::consts::PI / 180., "rad"),
        "rad" | "radian" | "radians" => (Angle, "rad", 1., "deg"),
        "turn" | "turns" => (Angle, "turn", std::f64::consts::TAU, "deg"),
        _ => {
            return match name.strip_suffix("ps") {
                Some(top) => data(top, true),
                None => data(name, false),
            };
        }
    };
    Some(Unit {
        kind,
        symbol,
        scale,
        counterpart,
    })
}
