//! Prices as the web screen shows them through `Intl.NumberFormat` (`en-GB` / `ru-RU`, the
//! narrow currency symbol): 54900 RUB → "549 ₽" in Russian, "₽549" in English; 1390 EUR →
//! "13,90 €" / "€13.90"; 980 JPY → "980 ¥" / "¥980".

use clockmanage_core::i18n::{self, Lang};

/// No-break space: between groups of digits and before a symbol in Russian.
const NBSP: char = '\u{a0}';

/// A price in minor units of its currency (ISO 4217: cents, kopecks; yen have none) in the
/// interface language.
pub fn money(minor: i64, currency: &str) -> String {
    money_in(minor, currency, i18n::get() == Lang::Ru)
}

pub fn money_in(minor: i64, currency: &str, ru: bool) -> String {
    let code = currency.trim().to_ascii_uppercase();
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        // No currency, or not a code Intl knows: "13.90 X" as the web's fallback.
        let plain = format!("{:.2}", minor as f64 / 100.0);
        let plain = if ru { plain.replace('.', ",") } else { plain };
        return if code.is_empty() { plain } else { format!("{plain} {}", currency.trim()) };
    }
    let digits = minor_digits(&code);
    let scale = 10_i64.pow(digits);
    // Whole amounts without decimals, as the web does.
    let shown = if minor % scale == 0 { 0 } else { digits };
    let number = number(minor.unsigned_abs(), scale.unsigned_abs(), shown, ru);
    let sign = if minor < 0 { "-" } else { "" };
    let symbol = symbol(&code);
    if ru {
        format!("{sign}{number}{NBSP}{symbol}")
    } else if symbol.chars().last().is_some_and(char::is_alphabetic) {
        // "kr 100", "CHF 12.50": a space between letters and digits.
        format!("{sign}{symbol}{NBSP}{number}")
    } else {
        format!("{sign}{symbol}{number}")
    }
}

/// "1,234.50" / "1 234,50".
fn number(abs: u64, scale: u64, shown: u32, ru: bool) -> String {
    let whole = (abs / scale).to_string();
    let (group, point) = if ru { (NBSP, ',') } else { (',', '.') };
    let mut out = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(group);
        }
        out.push(ch);
    }
    if shown > 0 {
        let frac = abs % scale;
        out.push(point);
        out.push_str(&format!("{frac:0width$}", width = shown as usize));
    }
    out
}

/// The minor unit of an ISO 4217 currency (what `Intl` reports as its fraction digits).
fn minor_digits(code: &str) -> u32 {
    match code {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX" | "UYI" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        "CLF" | "UYW" => 4,
        _ => 2,
    }
}

/// The narrow symbol (`currencyDisplay: 'narrowSymbol'`); the code where there is none.
fn symbol(code: &str) -> &str {
    match code {
        "RUB" => "₽",
        "EUR" => "€",
        "USD" | "CAD" | "AUD" | "NZD" | "HKD" | "SGD" | "MXN" | "TWD" | "ARS" | "COP" | "CLP" => "$",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "SEK" | "NOK" | "DKK" | "ISK" => "kr",
        "PLN" => "zł",
        "CZK" => "Kč",
        "HUF" => "Ft",
        "GEL" => "₾",
        "KZT" => "₸",
        "AZN" => "₼",
        "ILS" => "₪",
        "TRY" => "₺",
        "UAH" => "₴",
        "KRW" => "₩",
        "INR" => "₹",
        "VND" => "₫",
        "PHP" => "₱",
        "NGN" => "₦",
        "THB" => "฿",
        "BRL" => "R$",
        "ZAR" => "R",
        "RON" => "lei",
        "BYN" => "Br",
        _ => code,
    }
}

#[cfg(test)]
mod tests {
    use super::money_in;

    #[test]
    fn like_intl() {
        assert_eq!(money_in(54900, "RUB", true), "549\u{a0}₽");
        assert_eq!(money_in(54900, "RUB", false), "₽549");
        assert_eq!(money_in(123_400, "RUB", true), "1\u{a0}234\u{a0}₽");
        assert_eq!(money_in(123_400, "RUB", false), "₽1,234");
        assert_eq!(money_in(1390, "EUR", true), "13,90\u{a0}€");
        assert_eq!(money_in(1390, "EUR", false), "€13.90");
        assert_eq!(money_in(980, "JPY", false), "¥980");
        assert_eq!(money_in(10000, "SEK", false), "kr\u{a0}100");
        assert_eq!(money_in(1250, "CHF", false), "CHF\u{a0}12.50");
        assert_eq!(money_in(1390, "", true), "13,90");
    }
}
