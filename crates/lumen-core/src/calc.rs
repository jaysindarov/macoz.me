//! Spotlight's calculator and unit / currency conversion. Pure; no I/O.
//!
//! `2*(3+4)` → `14`; `5 km in miles` → `3.10686 mi`; `72 f to c` → `22.2222 °C`;
//! `100 usd to eur` needs exchange rates, which the caller supplies (they come from the network
//! and are opt-in, `knowledge.md` #39).

use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------------
// Calculator
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    Pow,
    LParen,
    RParen,
    Comma,
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            // Scientific notation: 1e3, 2.5e-4 (an `e` that is followed by digits).
            if i < chars.len()
                && (chars[i] == 'e' || chars[i] == 'E')
                && chars.get(i + 1).is_some_and(|n| {
                    n.is_ascii_digit()
                        || ((*n == '-' || *n == '+')
                            && chars.get(i + 2).is_some_and(|d| d.is_ascii_digit()))
                })
            {
                i += 2;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            out.push(Tok::Num(text.parse().ok()?));
        } else if c.is_alphabetic() || c == 'π' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == 'π') {
                i += 1;
            }
            out.push(Tok::Ident(
                chars[start..i].iter().collect::<String>().to_lowercase(),
            ));
        } else {
            match c {
                '+' | '-' | '/' | '%' => out.push(Tok::Op(c)),
                '×' | '·' => out.push(Tok::Op('*')),
                '÷' => out.push(Tok::Op('/')),
                '*' => {
                    if chars.get(i + 1) == Some(&'*') {
                        i += 1;
                        out.push(Tok::Pow);
                    } else {
                        out.push(Tok::Op('*'));
                    }
                }
                '^' => out.push(Tok::Pow),
                '(' => out.push(Tok::LParen),
                ')' => out.push(Tok::RParen),
                ',' => out.push(Tok::Comma),
                _ => return None,
            }
            i += 1;
        }
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.at).cloned();
        self.at += 1;
        t
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(Tok::Op(c @ ('+' | '-'))) = self.peek().cloned() {
            self.at += 1;
            let r = self.term()?;
            v = if c == '+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            match self.peek().cloned() {
                Some(Tok::Op(c @ ('*' | '/' | '%'))) => {
                    self.at += 1;
                    let r = self.unary()?;
                    v = match c {
                        '*' => v * r,
                        '/' => v / r,
                        _ => v % r,
                    };
                }
                // `2(3+4)` and `2pi`: juxtaposition multiplies.
                Some(Tok::LParen | Tok::Ident(_) | Tok::Num(_)) => {
                    let r = self.unary()?;
                    v *= r;
                }
                _ => return Some(v),
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.at += 1;
                Some(-self.unary()?)
            }
            Some(Tok::Op('+')) => {
                self.at += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.peek() == Some(&Tok::Pow) {
            self.at += 1;
            let exp = self.unary()?; // right-associative
            return Some(base.powf(exp));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::LParen => {
                let v = self.expr()?;
                (self.next()? == Tok::RParen).then_some(v)
            }
            Tok::Ident(name) => match name.as_str() {
                "pi" | "π" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                _ => {
                    if self.next()? != Tok::LParen {
                        return None;
                    }
                    let mut args = vec![self.expr()?];
                    while self.peek() == Some(&Tok::Comma) {
                        self.at += 1;
                        args.push(self.expr()?);
                    }
                    if self.next()? != Tok::RParen {
                        return None;
                    }
                    function(&name, &args)
                }
            },
            _ => None,
        }
    }
}

fn function(name: &str, a: &[f64]) -> Option<f64> {
    let one = |f: fn(f64) -> f64| (a.len() == 1).then(|| f(a[0]));
    match name {
        "sqrt" => one(f64::sqrt),
        "cbrt" => one(f64::cbrt),
        "sin" => one(f64::sin),
        "cos" => one(f64::cos),
        "tan" => one(f64::tan),
        "asin" => one(f64::asin),
        "acos" => one(f64::acos),
        "atan" => one(f64::atan),
        "ln" => one(f64::ln),
        "log" | "log10" => one(f64::log10),
        "log2" => one(f64::log2),
        "exp" => one(f64::exp),
        "abs" => one(f64::abs),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "round" => one(f64::round),
        "pow" => (a.len() == 2).then(|| a[0].powf(a[1])),
        "min" => a.iter().copied().reduce(f64::min),
        "max" => a.iter().copied().reduce(f64::max),
        _ => None,
    }
}

/// Evaluate `input` as arithmetic. `None` when it is not an expression (so Spotlight does not
/// show a result for every word the user types) or the answer is not a finite number.
pub fn evaluate(input: &str) -> Option<f64> {
    let toks = tokenize(input)?;
    // Only treat input as math when it has a number and something to compute, or a bare
    // constant/function call: "4", "pi" alone are not offered as calculations.
    let has_number = toks.iter().any(|t| matches!(t, Tok::Num(_)));
    let has_work = toks
        .iter()
        .any(|t| matches!(t, Tok::Op(_) | Tok::Pow | Tok::LParen))
        || toks.len() > 1;
    if !(has_number && has_work) && !toks.iter().any(|t| matches!(t, Tok::LParen)) {
        return None;
    }
    let mut p = Parser { toks, at: 0 };
    let v = p.expr()?;
    (p.at == p.toks.len() && v.is_finite()).then_some(v)
}

/// A number as Spotlight shows it: up to 10 significant digits, no trailing zeros, and an
/// exponent when very large or small.
pub fn format_number(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let abs = v.abs();
    if !(1e-6..1e15).contains(&abs) {
        let s = format!("{v:.9e}");
        let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let mant = trim_zeros(mant);
        return format!("{mant}e{exp}");
    }
    let digits_before = abs.log10().floor() as i32 + 1;
    let decimals = (10 - digits_before).clamp(0, 12) as usize;
    trim_zeros(&format!("{v:.decimals$}"))
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Units
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dim {
    Length,
    Mass,
    Volume,
    Time,
    Data,
    Speed,
    Area,
    Temperature,
}

struct Unit {
    names: &'static [&'static str],
    label: &'static str,
    dim: Dim,
    /// Multiply by this to get the base unit (metre, gram, litre, second, byte, m/s, m²).
    factor: f64,
}

const UNITS: &[Unit] = &[
    Unit {
        names: &[
            "mm",
            "millimeter",
            "millimeters",
            "millimetre",
            "millimetres",
        ],
        label: "mm",
        dim: Dim::Length,
        factor: 0.001,
    },
    Unit {
        names: &[
            "cm",
            "centimeter",
            "centimeters",
            "centimetre",
            "centimetres",
        ],
        label: "cm",
        dim: Dim::Length,
        factor: 0.01,
    },
    Unit {
        names: &["m", "meter", "meters", "metre", "metres"],
        label: "m",
        dim: Dim::Length,
        factor: 1.0,
    },
    Unit {
        names: &["km", "kilometer", "kilometers", "kilometre", "kilometres"],
        label: "km",
        dim: Dim::Length,
        factor: 1000.0,
    },
    Unit {
        names: &["in", "inch", "inches", "\""],
        label: "in",
        dim: Dim::Length,
        factor: 0.0254,
    },
    Unit {
        names: &["ft", "foot", "feet", "'"],
        label: "ft",
        dim: Dim::Length,
        factor: 0.3048,
    },
    Unit {
        names: &["yd", "yard", "yards"],
        label: "yd",
        dim: Dim::Length,
        factor: 0.9144,
    },
    Unit {
        names: &["mi", "mile", "miles"],
        label: "mi",
        dim: Dim::Length,
        factor: 1609.344,
    },
    Unit {
        names: &["nmi", "nauticalmile", "nauticalmiles"],
        label: "nmi",
        dim: Dim::Length,
        factor: 1852.0,
    },
    Unit {
        names: &["mg", "milligram", "milligrams"],
        label: "mg",
        dim: Dim::Mass,
        factor: 0.001,
    },
    Unit {
        names: &["g", "gram", "grams"],
        label: "g",
        dim: Dim::Mass,
        factor: 1.0,
    },
    Unit {
        names: &["kg", "kilogram", "kilograms", "kilo", "kilos"],
        label: "kg",
        dim: Dim::Mass,
        factor: 1000.0,
    },
    Unit {
        names: &["t", "tonne", "tonnes", "metricton"],
        label: "t",
        dim: Dim::Mass,
        factor: 1_000_000.0,
    },
    Unit {
        names: &["oz", "ounce", "ounces"],
        label: "oz",
        dim: Dim::Mass,
        factor: 28.349523125,
    },
    Unit {
        names: &["lb", "lbs", "pound", "pounds"],
        label: "lb",
        dim: Dim::Mass,
        factor: 453.59237,
    },
    Unit {
        names: &["st", "stone"],
        label: "st",
        dim: Dim::Mass,
        factor: 6350.29318,
    },
    Unit {
        names: &[
            "ml",
            "milliliter",
            "milliliters",
            "millilitre",
            "millilitres",
        ],
        label: "mL",
        dim: Dim::Volume,
        factor: 0.001,
    },
    Unit {
        names: &["l", "liter", "liters", "litre", "litres"],
        label: "L",
        dim: Dim::Volume,
        factor: 1.0,
    },
    Unit {
        names: &["tsp", "teaspoon", "teaspoons"],
        label: "tsp",
        dim: Dim::Volume,
        factor: 0.004_928_921_593_75,
    },
    Unit {
        names: &["tbsp", "tablespoon", "tablespoons"],
        label: "tbsp",
        dim: Dim::Volume,
        factor: 0.014_786_764_781_25,
    },
    Unit {
        names: &["floz", "fluidounce", "fluidounces"],
        label: "fl oz",
        dim: Dim::Volume,
        factor: 0.029_573_529_562_5,
    },
    Unit {
        names: &["cup", "cups"],
        label: "cup",
        dim: Dim::Volume,
        factor: 0.236_588_236_5,
    },
    Unit {
        names: &["pt", "pint", "pints"],
        label: "pt",
        dim: Dim::Volume,
        factor: 0.473_176_473,
    },
    Unit {
        names: &["qt", "quart", "quarts"],
        label: "qt",
        dim: Dim::Volume,
        factor: 0.946_352_946,
    },
    Unit {
        names: &["gal", "gallon", "gallons"],
        label: "gal",
        dim: Dim::Volume,
        factor: 3.785_411_784,
    },
    Unit {
        names: &["ms", "millisecond", "milliseconds"],
        label: "ms",
        dim: Dim::Time,
        factor: 0.001,
    },
    Unit {
        names: &["s", "sec", "secs", "second", "seconds"],
        label: "s",
        dim: Dim::Time,
        factor: 1.0,
    },
    Unit {
        names: &["min", "mins", "minute", "minutes"],
        label: "min",
        dim: Dim::Time,
        factor: 60.0,
    },
    Unit {
        names: &["h", "hr", "hrs", "hour", "hours"],
        label: "h",
        dim: Dim::Time,
        factor: 3600.0,
    },
    Unit {
        names: &["d", "day", "days"],
        label: "d",
        dim: Dim::Time,
        factor: 86_400.0,
    },
    Unit {
        names: &["wk", "week", "weeks"],
        label: "wk",
        dim: Dim::Time,
        factor: 604_800.0,
    },
    Unit {
        names: &["b", "byte", "bytes"],
        label: "B",
        dim: Dim::Data,
        factor: 1.0,
    },
    Unit {
        names: &["kb", "kilobyte", "kilobytes"],
        label: "KB",
        dim: Dim::Data,
        factor: 1e3,
    },
    Unit {
        names: &["mb", "megabyte", "megabytes"],
        label: "MB",
        dim: Dim::Data,
        factor: 1e6,
    },
    Unit {
        names: &["gb", "gigabyte", "gigabytes"],
        label: "GB",
        dim: Dim::Data,
        factor: 1e9,
    },
    Unit {
        names: &["tb", "terabyte", "terabytes"],
        label: "TB",
        dim: Dim::Data,
        factor: 1e12,
    },
    Unit {
        names: &["kib", "kibibyte", "kibibytes"],
        label: "KiB",
        dim: Dim::Data,
        factor: 1024.0,
    },
    Unit {
        names: &["mib", "mebibyte", "mebibytes"],
        label: "MiB",
        dim: Dim::Data,
        factor: 1_048_576.0,
    },
    Unit {
        names: &["gib", "gibibyte", "gibibytes"],
        label: "GiB",
        dim: Dim::Data,
        factor: 1_073_741_824.0,
    },
    Unit {
        names: &["tib", "tebibyte", "tebibytes"],
        label: "TiB",
        dim: Dim::Data,
        factor: 1_099_511_627_776.0,
    },
    Unit {
        names: &["bit", "bits"],
        label: "bit",
        dim: Dim::Data,
        factor: 0.125,
    },
    Unit {
        names: &["m/s", "mps"],
        label: "m/s",
        dim: Dim::Speed,
        factor: 1.0,
    },
    Unit {
        names: &["km/h", "kmh", "kph", "kmph"],
        label: "km/h",
        dim: Dim::Speed,
        factor: 1.0 / 3.6,
    },
    Unit {
        names: &["mph", "mi/h"],
        label: "mph",
        dim: Dim::Speed,
        factor: 0.447_04,
    },
    Unit {
        names: &["kn", "knot", "knots", "kt"],
        label: "kn",
        dim: Dim::Speed,
        factor: 0.514_444,
    },
    Unit {
        names: &["ft/s", "fps"],
        label: "ft/s",
        dim: Dim::Speed,
        factor: 0.3048,
    },
    Unit {
        names: &["m2", "m²", "sqm", "squaremeter", "squaremeters"],
        label: "m²",
        dim: Dim::Area,
        factor: 1.0,
    },
    Unit {
        names: &["km2", "km²", "sqkm"],
        label: "km²",
        dim: Dim::Area,
        factor: 1e6,
    },
    Unit {
        names: &["ft2", "ft²", "sqft"],
        label: "ft²",
        dim: Dim::Area,
        factor: 0.092_903_04,
    },
    Unit {
        names: &["acre", "acres", "ac"],
        label: "acre",
        dim: Dim::Area,
        factor: 4_046.856_422_4,
    },
    Unit {
        names: &["ha", "hectare", "hectares"],
        label: "ha",
        dim: Dim::Area,
        factor: 10_000.0,
    },
    Unit {
        names: &["c", "°c", "celsius", "degc"],
        label: "°C",
        dim: Dim::Temperature,
        factor: 1.0,
    },
    Unit {
        names: &["f", "°f", "fahrenheit", "degf"],
        label: "°F",
        dim: Dim::Temperature,
        factor: 1.0,
    },
    Unit {
        names: &["k", "kelvin"],
        label: "K",
        dim: Dim::Temperature,
        factor: 1.0,
    },
];

fn find_unit(name: &str) -> Option<&'static Unit> {
    let n = name.trim().to_lowercase().replace(' ', "");
    UNITS.iter().find(|u| u.names.contains(&n.as_str()))
}

fn to_celsius(label: &str, v: f64) -> f64 {
    match label {
        "°F" => (v - 32.0) * 5.0 / 9.0,
        "K" => v - 273.15,
        _ => v,
    }
}

fn from_celsius(label: &str, c: f64) -> f64 {
    match label {
        "°F" => c * 9.0 / 5.0 + 32.0,
        "K" => c + 273.15,
        _ => c,
    }
}

// ---------------------------------------------------------------------------------------------
// Currency
// ---------------------------------------------------------------------------------------------

/// Exchange rates against one base currency (`rates["USD"]` = how many USD one base unit buys).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    pub base: String,
    pub rates: BTreeMap<String, f64>,
}

impl Rates {
    fn per_base(&self, code: &str) -> Option<f64> {
        if code.eq_ignore_ascii_case(&self.base) {
            Some(1.0)
        } else {
            self.rates.get(&code.to_ascii_uppercase()).copied()
        }
    }

    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        Some(amount / self.per_base(from)? * self.per_base(to)?)
    }
}

/// Words people use for currencies, mapped to ISO codes.
fn currency_code(word: &str) -> Option<String> {
    let w = word.trim().to_lowercase();
    let code = match w.as_str() {
        "$" | "dollar" | "dollars" | "usd" | "bucks" => "USD",
        "€" | "euro" | "euros" | "eur" => "EUR",
        "£" | "pound" | "pounds" | "gbp" | "sterling" => "GBP",
        "¥" | "yen" | "jpy" => "JPY",
        "yuan" | "rmb" | "cny" => "CNY",
        "cad" => "CAD",
        "aud" => "AUD",
        "chf" | "franc" | "francs" => "CHF",
        "inr" | "rupee" | "rupees" => "INR",
        "rub" | "ruble" | "rubles" => "RUB",
        "uzs" | "som" | "sum" => "UZS",
        "try" | "lira" => "TRY",
        "krw" | "won" => "KRW",
        "mxn" | "peso" | "pesos" => "MXN",
        "brl" | "real" | "reais" => "BRL",
        "sek" => "SEK",
        "nok" => "NOK",
        "dkk" => "DKK",
        "pln" | "zloty" => "PLN",
        "aed" | "dirham" => "AED",
        "sgd" => "SGD",
        "hkd" => "HKD",
        "nzd" => "NZD",
        "zar" | "rand" => "ZAR",
        other if other.len() == 3 && other.chars().all(|c| c.is_ascii_alphabetic()) => {
            return Some(other.to_ascii_uppercase())
        }
        _ => return None,
    };
    Some(code.to_string())
}

// ---------------------------------------------------------------------------------------------
// Conversion queries
// ---------------------------------------------------------------------------------------------

/// A finished conversion: the value, and how to say it.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub value: f64,
    pub label: String,
}

impl Conversion {
    pub fn text(&self) -> String {
        format!("{} {}", format_number(self.value), self.label)
    }
}

/// Split `5 km in miles` into (`5`, `km`, `miles`). Understands `in`, `to`, `as`, `into`, `->`.
fn split_query(input: &str) -> Option<(f64, String, String)> {
    let lower = input.trim().to_lowercase();
    let (left, right) = ["->", " into ", " in ", " to ", " as "]
        .iter()
        .find_map(|sep| lower.split_once(sep))?;
    let left = left.trim();
    // The number is the leading numeric part; the unit is the rest of the left side.
    let split = left
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | ',')))
        .unwrap_or(left.len());
    let (num, unit) = left.split_at(split);
    let value: f64 = num.replace(',', "").trim().parse().ok()?;
    let (unit, right) = (unit.trim(), right.trim());
    (!unit.is_empty() && !right.is_empty()).then(|| (value, unit.to_string(), right.to_string()))
}

/// Convert a request like `5 km in miles`, `72 f to c`, `100 usd to eur`. `rates` is `None`
/// until the user has opted into currency rates.
pub fn convert_query(input: &str, rates: Option<&Rates>) -> Option<Conversion> {
    let (value, from, to) = split_query(input)?;
    if let (Some(a), Some(b)) = (find_unit(&from), find_unit(&to)) {
        if a.dim != b.dim {
            return None;
        }
        let out = if a.dim == Dim::Temperature {
            from_celsius(b.label, to_celsius(a.label, value))
        } else {
            value * a.factor / b.factor
        };
        return Some(Conversion {
            value: out,
            label: b.label.to_string(),
        });
    }
    let (a, b) = (currency_code(&from)?, currency_code(&to)?);
    let out = rates?.convert(value, &a, &b)?;
    Some(Conversion {
        value: out,
        label: b,
    })
}

/// Is this plainly a currency conversion (so Spotlight can say "rates are off" instead of
/// showing nothing)?
pub fn is_currency_query(input: &str) -> bool {
    split_query(input).is_some_and(|(_, from, to)| {
        find_unit(&from).is_none() && currency_code(&from).is_some() && currency_code(&to).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(s: &str) -> Option<String> {
        evaluate(s).map(format_number)
    }

    #[test]
    fn arithmetic_follows_precedence() {
        assert_eq!(calc("2+3*4").as_deref(), Some("14"));
        assert_eq!(calc("(2+3)*4").as_deref(), Some("20"));
        assert_eq!(calc("2^3^2").as_deref(), Some("512"));
        assert_eq!(calc("-2^2").as_deref(), Some("-4"));
        assert_eq!(calc("10/4").as_deref(), Some("2.5"));
        assert_eq!(calc("7 % 4").as_deref(), Some("3"));
        assert_eq!(calc("2(3+4)").as_deref(), Some("14"));
    }

    #[test]
    fn functions_and_constants() {
        assert_eq!(calc("sqrt(16)").as_deref(), Some("4"));
        assert_eq!(calc("2*pi").as_deref(), Some("6.283185307"));
        assert_eq!(calc("max(3, 9, 4)").as_deref(), Some("9"));
        assert_eq!(calc("log(1000)").as_deref(), Some("3"));
        assert_eq!(calc("1e3 + 1").as_deref(), Some("1001"));
    }

    #[test]
    fn ordinary_words_and_lone_numbers_are_not_calculations() {
        assert_eq!(evaluate("firefox"), None);
        assert_eq!(evaluate("42"), None);
        assert_eq!(evaluate("pi"), None);
        assert_eq!(evaluate("2 +"), None);
        assert_eq!(evaluate("1/0"), None, "infinity is not an answer");
        assert_eq!(evaluate("(1"), None);
    }

    #[test]
    fn numbers_are_shown_compactly() {
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
        assert_eq!(format_number(1234567.0), "1234567");
        assert_eq!(format_number(1e20), "1e20");
        assert_eq!(format_number(0.0), "0");
    }

    #[test]
    fn length_mass_volume_and_time_convert() {
        let c = convert_query("5 km in miles", None).unwrap();
        assert!((c.value - 3.10686).abs() < 1e-4);
        assert_eq!(c.label, "mi");
        assert_eq!(convert_query("1 lb to oz", None).unwrap().text(), "16 oz");
        assert_eq!(convert_query("2 h to min", None).unwrap().text(), "120 min");
        assert_eq!(convert_query("1 gb to mb", None).unwrap().text(), "1000 MB");
        assert_eq!(
            convert_query("1 gib to mib", None).unwrap().text(),
            "1024 MiB"
        );
    }

    #[test]
    fn temperature_is_not_a_simple_factor() {
        assert_eq!(convert_query("212 f to c", None).unwrap().text(), "100 °C");
        assert_eq!(convert_query("0 c in k", None).unwrap().text(), "273.15 K");
        assert_eq!(convert_query("-40 c to f", None).unwrap().text(), "-40 °F");
    }

    #[test]
    fn mismatched_dimensions_do_not_convert() {
        assert_eq!(convert_query("5 km to kg", None), None);
        assert_eq!(convert_query("hello in world", None), None);
    }

    #[test]
    fn currency_needs_rates() {
        assert_eq!(convert_query("100 usd to eur", None), None);
        assert!(is_currency_query("100 usd to eur"));
        assert!(!is_currency_query("5 km to mi"));
        let rates = Rates {
            base: "EUR".into(),
            rates: [("USD".to_string(), 1.1), ("GBP".to_string(), 0.85)].into(),
        };
        let c = convert_query("110 usd to eur", Some(&rates)).unwrap();
        assert!((c.value - 100.0).abs() < 1e-9);
        assert_eq!(c.label, "EUR");
        let c = convert_query("10 euros in pounds", Some(&rates)).unwrap();
        assert!((c.value - 8.5).abs() < 1e-9);
    }

    #[test]
    fn thousands_separators_in_the_amount_are_accepted() {
        assert_eq!(convert_query("1,000 m in km", None).unwrap().text(), "1 km");
    }
}
