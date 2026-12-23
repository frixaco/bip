use Kind::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Scalar,
    Percent,
    Length,
    Mass,
    Time,
    Volume,
    Temperature,
    Speed,
}

#[derive(Clone, Copy)]
pub struct Unit {
    pub kind: Kind,
    pub symbol: &'static str,
    pub counterpart: &'static str,
    scale: f64,
}

pub const NUMBER: Unit = Unit {
    kind: Scalar,
    symbol: "",
    counterpart: "",
    scale: 1.0,
};
pub const PERCENT: Unit = Unit {
    kind: Percent,
    symbol: "%",
    ..NUMBER
};

impl Unit {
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
}

// Scale relative to metres, kilograms, seconds, litres, Celsius or metres/second.
// International yard and pound: 0.9144 m and 0.45359237 kg exactly.
pub fn unit(name: &str) -> Option<Unit> {
    let (kind, symbol, scale, counterpart) = match name {
        "%" | "percent" | "percentage" => return Some(PERCENT),
        "mm" | "millimeter" | "millimeters" => (Length, "mm", 0.001, "in"),
        "cm" | "centimeter" | "centimeters" => (Length, "cm", 0.01, "in"),
        "m" | "meter" | "meters" | "metre" | "metres" => (Length, "m", 1.0, "ft"),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
            (Length, "km", 1000.0, "mi")
        }
        "in" | "inch" | "inches" => (Length, "in", 0.0254, "cm"),
        "ft" | "foot" | "feet" => (Length, "ft", 0.3048, "m"),
        "yd" | "yard" | "yards" => (Length, "yd", 0.9144, "m"),
        "mi" | "mile" | "miles" => (Length, "mi", 1609.344, "km"),
        "mg" | "milligram" | "milligrams" => (Mass, "mg", 0.000001, "g"),
        "g" | "gram" | "grams" => (Mass, "g", 0.001, "oz"),
        "kg" | "kilogram" | "kilograms" => (Mass, "kg", 1.0, "lb"),
        "lb" | "lbs" | "pound" | "pounds" => (Mass, "lb", 0.45359237, "kg"),
        "oz" | "ounce" | "ounces" => (Mass, "oz", 0.45359237 / 16.0, "g"),
        "ms" | "millisecond" | "milliseconds" => (Time, "ms", 0.001, "s"),
        "s" | "sec" | "second" | "seconds" => (Time, "s", 1.0, "min"),
        "min" | "minute" | "minutes" => (Time, "min", 60.0, "s"),
        "h" | "hr" | "hours" | "hour" => (Time, "h", 3600.0, "min"),
        "d" | "day" | "days" => (Time, "d", 86400.0, "h"),
        "ml" | "milliliter" | "milliliters" => (Volume, "mL", 0.001, "l"),
        "l" | "liter" | "liters" | "litre" | "litres" => (Volume, "L", 1.0, "ml"),
        "gal" | "gallon" | "gallons" => (Volume, "gal", 3.785411784, "l"),
        "c" | "°c" | "celsius" => (Temperature, "°C", 1.0, "f"),
        "f" | "°f" | "fahrenheit" => (Temperature, "°F", 5.0 / 9.0, "c"),
        "k" | "kelvin" => (Temperature, "K", 1.0, "c"),
        "m/s" => (Speed, "m/s", 1.0, "km/h"),
        "km/h" | "kph" | "kmh" => (Speed, "km/h", 1.0 / 3.6, "mph"),
        "mph" => (Speed, "mph", 1609.344 / 3600.0, "km/h"),
        _ => return None,
    };
    Some(Unit {
        kind,
        symbol,
        scale,
        counterpart,
    })
}
