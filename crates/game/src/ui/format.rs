//! Number and money formatting for the interface.

/// Thousands separators: 1234567 -> "1,234,567".
pub fn group(v: u64) -> String {
    let digits = v.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// "$1,234" / "−$1,234" (true minus sign).
pub fn money(v: i64) -> String {
    let s = group(v.unsigned_abs());
    if v < 0 {
        format!("\u{2212}${s}")
    } else {
        format!("${s}")
    }
}

/// Cents as "$1.50".
pub fn cents(c: i64) -> String {
    let sign = if c < 0 { "\u{2212}" } else { "" };
    let c = c.unsigned_abs();
    format!("{sign}${}.{:02}", group(c / 100), c % 100)
}

/// "+$1,234" / "−$1,234" / "$0".
pub fn signed_money(v: i64) -> String {
    match v {
        0 => "$0".to_string(),
        v if v > 0 => format!("+{}", money(v)),
        v => money(v),
    }
}

/// Short figures for narrow places: "950", "6k", "2.5k".
pub fn group_short(v: u64) -> String {
    if v < 1_000 {
        group(v)
    } else if v.is_multiple_of(1_000) || v >= 100_000 {
        format!("{}k", group((v as f64 / 1_000.0).round() as u64))
    } else {
        format!("{:.1}k", v as f64 / 1_000.0)
    }
}

/// Money for narrow places: "$9,000" below ten thousand, else "$28k", "$12.5k".
pub fn money_short(v: i64) -> String {
    if v.unsigned_abs() < 10_000 {
        money(v)
    } else {
        let s = format!("${}", group_short(v.unsigned_abs()));
        if v < 0 { format!("\u{2212}{s}") } else { s }
    }
}

pub fn percent(fraction: f32) -> String {
    let p = fraction * 100.0;
    if p.fract().abs() < 0.05 {
        format!("{p:.0}%")
    } else {
        format!("{p:.1}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_formatting() {
        assert_eq!(money(0), "$0");
        assert_eq!(money(999), "$999");
        assert_eq!(money(50_000), "$50,000");
        assert_eq!(money(1_234_567), "$1,234,567");
        assert_eq!(money(-4_200), "\u{2212}$4,200");
        assert_eq!(signed_money(1_240), "+$1,240");
        assert_eq!(signed_money(-3), "\u{2212}$3");
    }

    #[test]
    fn short_figures() {
        assert_eq!(group_short(950), "950");
        assert_eq!(group_short(6_000), "6k");
        assert_eq!(group_short(2_500), "2.5k");
        assert_eq!(money_short(9_000), "$9,000");
        assert_eq!(money_short(28_000), "$28k");
        assert_eq!(money_short(12_500), "$12.5k");
    }

    #[test]
    fn percent_formatting() {
        assert_eq!(percent(0.09), "9%");
        assert_eq!(percent(0.095), "9.5%");
    }
}
