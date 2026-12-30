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
            "mm" => ("mm²", "in²"),
            "cm" => ("cm²", "in²"),
            "m" => ("m²", "ft²"),
            "km" => ("km²", "mi²"),
            "in" => ("in²", "cm²"),
            "ft" => ("ft²", "m²"),
            "yd" => ("yd²", "m²"),
            "mi" => ("mi²", "km²"),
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
    let (kind, symbol, counterpart) = match (a.symbol, b.symbol) {
        ("m", "s") => (Speed, "m/s", "km/h"),
        ("km", "h") => (Speed, "km/h", "mph"),
        ("mi", "h") => (Speed, "mph", "km/h"),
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

// Scale relative to metres, kilograms, seconds, litres or Celsius.
// International yard and pound: 0.9144 m and 0.45359237 kg exactly.
fn simple_unit(name: &str) -> Option<Unit<'static>> {
    let (kind, symbol, scale, counterpart) = match name {
        "%" | "percent" | "percentage" => return Some(PERCENT),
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
        "ha" | "hectare" | "hectares" => (Area, "ha", 10_000., "acre"),
        "acre" | "acres" => (Area, "acre", 4046.8564224, "ha"),
        "mg" | "milligram" | "milligrams" => (Mass, "mg", 0.000001, "g"),
        "g" | "gram" | "grams" => (Mass, "g", 0.001, "oz"),
        "kg" | "kilogram" | "kilograms" => (Mass, "kg", 1.0, "lb"),
        "lb" | "lbs" | "pound" | "pounds" => (Mass, "lb", 0.45359237, "kg"),
        "oz" | "ounce" | "ounces" => (Mass, "oz", 0.45359237 / 16.0, "g"),
        "ms" | "millisecond" | "milliseconds" => (Time, "ms", 0.001, "s"),
        "s" | "sec" | "secs" | "second" | "seconds" => (Time, "s", 1.0, "min"),
        "min" | "mins" | "minute" | "minutes" => (Time, "min", 60.0, "s"),
        "h" | "hr" | "hrs" | "hours" | "hour" => (Time, "h", 3600.0, "min"),
        "d" | "day" | "days" => (Time, "d", 86400.0, "h"),
        "workday" | "workdays" => (Time, "workday", 28_800., "h"),
        "week" | "weeks" => (Time, "week", 604_800., "d"),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => {
            (Volume, "mL", 0.001, "l")
        }
        "l" | "liter" | "liters" | "litre" | "litres" => (Volume, "L", 1.0, "ml"),
        "gal" | "gallon" | "gallons" | "us gallon" | "us gallons" => {
            (Volume, "gal", 3.785411784, "l")
        }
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
        _ => return None,
    };
    Some(Unit {
        kind,
        symbol,
        scale,
        counterpart,
    })
}
