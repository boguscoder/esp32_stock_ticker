//! Yahoo Finance `v8/finance/chart` rows: `meta` carries the live quote.
//! The day's price is `regularMarketPrice` and the change is measured
//! against `chartPreviousClose` — the baseline every quote display (and
//! `regularMarketChangePercent`) uses. `fulldayPrice` tracks the latest
//! trade *including* the extended session (it matches the newest 5-minute
//! bar close to the tick), so its divergence from the regular price is the
//! after-hours move; the sibling `fulldayChange*` fields ride an
//! inconsistent baseline and stay unused. Money arrives as floats and is
//! converted to ×100 integer cents; percentages arrive as percents and are
//! stored in hundredths of a percent.

use serde::Deserialize;

use alloc::vec::Vec;

pub struct Symbol {
    pub label: &'static str,
    pub name: &'static str,
}

#[rustfmt::skip]
pub const SYMBOLS: &[Symbol] = &[
    Symbol { label: "VOO",  name: "Vanguard S&P 500 ETF" },
    Symbol { label: "META", name: "Meta Platforms" },
    Symbol { label: "MSFT", name: "Microsoft" },
    Symbol { label: "VXUS", name: "Vanguard Intl Stock ETF" },
    Symbol { label: "NATO", name: "Transatlantic Defense ETF" },
    Symbol { label: "AMD",  name: "Advanced Micro Devices" },
    Symbol { label: "FDLO", name: "Fidelity Low Volatility ETF" },
];

pub const SYMBOL_COUNT: usize = SYMBOLS.len();

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct QuoteValue {
    pub price: i32,
    pub change: i32,
    pub change_pct: i32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    pub day: QuoteValue,
    pub ah: Option<QuoteValue>,
}

#[derive(Deserialize)]
struct ChartResponse {
    chart: ChartData,
}

#[derive(Deserialize)]
struct ChartData {
    /// Null for an unknown symbol. Despite the array shape, the endpoint
    /// 404s on multi-symbol requests: one symbol per call.
    result: Option<Vec<ChartResult>>,
}

#[derive(Deserialize)]
struct ChartResult {
    meta: ChartMeta,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChartMeta {
    regular_market_price: Option<f64>,
    regular_market_change_percent: Option<f64>,
    chart_previous_close: Option<f64>,
    fullday_price: Option<f64>,
    #[serde(default)]
    has_pre_post_market_data: bool,
}

pub fn parse_chart(body: &[u8]) -> Option<Quote> {
    let chart: ChartResponse = serde_json::from_slice(body).ok()?;
    let result = chart.chart.result.as_ref()?;
    let meta = &result.first()?.meta;

    let price = meta.regular_market_price?;
    let prev = meta.chart_previous_close.filter(|&p| p > 0.0);

    // Day change against the previous close; prefer the feed's own percent
    // and fall back to computing one from the same two numbers.
    let change = prev.map(|p| cents(price - p)).unwrap_or(0);
    let change_pct = meta
        .regular_market_change_percent
        .map(cents)
        .or_else(|| prev.map(|p| pct_of(price - p, p)))
        .unwrap_or(0);

    // `fulldayPrice` tracks the latest trade including extended hours; the
    // gap from the regular price is the after-hours move vs the close.
    let ah = meta
        .fullday_price
        .filter(|&fp| meta.has_pre_post_market_data && (fp - price).abs() >= 0.005)
        .map(|fp| {
            let ah_change = fp - price;
            QuoteValue {
                price: cents(fp),
                change: cents(ah_change),
                change_pct: pct_of(ah_change, price),
            }
        });

    Some(Quote {
        day: QuoteValue {
            price: cents(price),
            change,
            change_pct,
        },
        ah,
    })
}

fn cents(value: f64) -> i32 {
    round_to_i32(value * 100.0)
}

fn pct_of(change: f64, base: f64) -> i32 {
    if base == 0.0 {
        0
    } else {
        round_to_i32(change / base * 10_000.0)
    }
}

fn round_to_i32(value: f64) -> i32 {
    if value >= 0.0 {
        (value + 0.5) as i32
    } else {
        (value - 0.5) as i32
    }
}

pub fn fmt_money(value: i32, with_sign: bool) -> heapless::String<24> {
    let mut s = heapless::String::<24>::new();
    if value != 0 && (with_sign || value < 0) {
        s.push(if value > 0 { '+' } else { '-' }).ok();
    }

    let abs = value.abs();
    let whole = (abs / 100) as u32;
    let frac = abs % 100;

    // Build least-significant-first digit buffer
    let mut digits = [0u8; 11];
    let mut nd = 0usize;
    if whole == 0 {
        digits[0] = b'0';
        nd = 1;
    } else {
        let mut w = whole;
        while w > 0 {
            digits[nd] = b'0' + (w % 10) as u8;
            nd += 1;
            w /= 10;
        }
    }

    // Emit most-significant-first, comma every 3 digits
    for i in 0..nd {
        let remaining = nd - 1 - i;
        s.push(digits[remaining] as char).ok();
        if remaining > 0 && remaining.is_multiple_of(3) {
            s.push(',').ok();
        }
    }

    core::fmt::Write::write_fmt(&mut s, format_args!(".{:02}", frac)).ok();
    s
}

pub fn fmt_pct(hundredths: i32) -> heapless::String<16> {
    let mut s = heapless::String::<16>::new();
    if hundredths > 0 {
        s.push('+').ok();
    } else if hundredths < 0 {
        s.push('-').ok();
    }
    let abs = hundredths.abs();
    core::fmt::Write::write_fmt(&mut s, format_args!("{}.{:02}%", abs / 100, abs % 100)).ok();
    s
}
