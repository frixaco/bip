use crate::Row;
use bip_platform::rates::Rates;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::HashMap, fs, io, path::Path, sync::Mutex, time::SystemTime};
use chrono::{DateTime, Datelike, NaiveDate, Utc};

const CACHE: &str = "currency-rates.json";
const HISTORY: &str = "calculator-history.json";
const DAY: i64 = 86_400;

// Both feeds mix fiat and digital assets. Use only the dated feed for these
// coins and never substitute its fiat quotes for Frankfurter's blended rates.
const COINS: &[&str] = &[
    "BTC", "ETH", "USDT", "USDC", "BNB", "SOL", "XRP", "ADA", "DOGE", "LTC", "BCH", "DOT", "LINK",
    "AVAX", "XLM", "AAVE", "ALGO", "APT", "ARB", "ATOM", "AXS", "CHZ", "CRV", "ENA", "ETC", "FIL",
    "HBAR", "ICP", "MANA", "NEAR", "ONDO", "POL", "SNX", "SUI", "UNI", "XTZ", "ZEC", "TRX", "XMR",
    "DAI", "SHIB", "TON", "WBTC", "WETH",
];

type Table = HashMap<String, f64>;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    fetched_at: i64,
    rates: Table,
}

/// Per-kernel synchronization for currency rate refreshes and calculator history writes.
#[derive(Default)]
pub struct CalculatorService {
    refresh: Mutex<()>,
    writer: Mutex<()>,
}

impl CalculatorService {
    /// Blocking. Call on the refresh worker, never on the keystroke path.
    pub fn rates(
        &self,
        source: &impl Rates,
        data: &Path,
        force: bool,
    ) -> Result<HashMap<String, f64>, String> {
        self.rates_with_sources(source, data, force, None, None)
    }

    /// Blocking. Uses optional custom HTTPS fiat/crypto endpoints when configured.
    pub fn rates_with_sources(
        &self,
        source: &impl Rates,
        data: &Path,
        force: bool,
        fiat_url: Option<&str>,
        crypto_url: Option<&str>,
    ) -> Result<HashMap<String, f64>, String> {
        let _guard = self
            .refresh
            .lock()
            .map_err(|_| "Currency refresh interrupted")?;
        rates_at_with_sources(
            data,
            force,
            DateTime::<Utc>::from(SystemTime::now()),
            source,
            fiat_url,
            crypto_url,
        )
    }

    pub fn record(&self, data: &Path, query: &str, answer: &str) -> Result<(), String> {
        let _guard = self
            .writer
            .lock()
            .map_err(|_| "Calculator history interrupted")?;
        record_unlocked(data, query, answer)
    }

    pub fn history(&self, data: &Path, query: &str) -> Result<Vec<Row>, String> {
        history(data, query)
    }
}

#[cfg(test)]
fn rates_at(
    data: &Path,
    force: bool,
    now: DateTime<Utc>,
    source: &impl Rates,
) -> Result<Table, String> {
    rates_at_with_sources(data, force, now, source, None, None)
}

fn rates_at_with_sources(
    data: &Path,
    force: bool,
    now: DateTime<Utc>,
    source: &impl Rates,
    fiat_url: Option<&str>,
    crypto_url: Option<&str>,
) -> Result<Table, String> {
    let fetched_at = now.timestamp();
    let cached = match read::<Snapshot>(&data.join(CACHE)) {
        Ok(Some(s)) if s.rates.contains_key("BTC") && valid_table(&s.rates) => {
            let age = fetched_at.saturating_sub(s.fetched_at);
            if !force && (0..DAY).contains(&age) {
                return Ok(s.rates);
            }
            Some(s.rates)
        }
        _ => None,
    };

    let mut rates = match source.fiat_from(fiat_url).and_then(|bytes| fiat(&bytes)) {
        Ok(table) => table,
        Err(error) => return cached.ok_or(error),
    };
    let Some(coins) = published_coins(source, now.date_naive(), crypto_url) else {
        // A partial first download can answer fiat for this session, but must
        // not displace or renew the last complete offline snapshot.
        return Ok(cached.unwrap_or(rates));
    };
    rates.extend(coins);
    let snapshot = Snapshot { fetched_at, rates };
    save(data, CACHE, &snapshot)?;
    Ok(snapshot.rates)
}

fn valid_table(rates: &Table) -> bool {
    rates.get("USD") == Some(&1.)
        && rates.contains_key("EUR")
        && rates.iter().all(|(code, n)| {
            (3..=8).contains(&code.len())
                && code.bytes().all(|b| b.is_ascii_uppercase())
                && n.is_finite()
                && *n > 0.
        })
}

fn fiat(bytes: &[u8]) -> Result<Table, String> {
    #[derive(Deserialize)]
    struct Quote {
        base: String,
        quote: String,
        rate: f64,
    }
    let rows: Vec<Quote> = serde_json::from_slice(bytes).map_err(|_| "Invalid fiat rates")?;
    let mut table = Table::new();
    for row in rows {
        if row.base != "USD" || table.insert(row.quote, row.rate).is_some() {
            return Err("Invalid USD quotes".into());
        }
    }
    table.entry("USD".into()).or_insert(1.);
    if !valid_table(&table) {
        return Err("Incomplete or invalid fiat rates".into());
    }
    table.retain(|code, _| !COINS.contains(&code.as_str()));
    Ok(table)
}

fn published_coins(source: &impl Rates, date: NaiveDate, crypto_url: Option<&str>) -> Option<Table> {
    // At UTC midnight both hosts can still be waiting for the daily release.
    // Do not treat an outage or a malformed response as a publication delay.
    let custom_url = crypto_url.filter(|&u| u != bip_platform::rates::DEFAULT_CRYPTO_URL);
    let primary = crypto(source, date, false, custom_url);
    if let Ok(Some(values)) = primary {
        return Some(values);
    }
    if let Some(custom) = custom_url {
        if matches!(primary, Ok(None)) && custom.contains("{date}") {
            let previous = date.pred_opt()?;
            return crypto(source, previous, false, Some(custom)).ok().flatten();
        }
        return None;
    }
    match crypto(source, date, true, None) {
        Ok(Some(values)) => Some(values),
        Ok(None) if matches!(primary, Ok(None)) => {
            let previous = date.pred_opt()?;
            [false, true]
                .into_iter()
                .find_map(|mirror| crypto(source, previous, mirror, None).ok().flatten())
        }
        _ => None,
    }
}

fn crypto(
    source: &impl Rates,
    date: NaiveDate,
    mirror: bool,
    crypto_url: Option<&str>,
) -> Result<Option<Table>, String> {
    #[derive(Deserialize)]
    struct Daily {
        date: String,
        usd: Table,
    }
    let Some(bytes) = source.crypto_from(
        (date.year(), date.month() as u8, date.day() as u8),
        mirror,
        crypto_url,
    )?
    else {
        return Ok(None);
    };
    let daily: Daily = serde_json::from_slice(&bytes).map_err(|_| "Invalid crypto rates")?;
    if daily.date != date.to_string() || daily.usd.get("usd") != Some(&1.) {
        return Err("Unexpected crypto snapshot".into());
    }
    let mut coins = Table::new();
    for &code in COINS {
        if let Some(&rate) = daily.usd.get(&code.to_ascii_lowercase()) {
            if !rate.is_finite() || rate <= 0. {
                return Err("Invalid crypto rate".into());
            }
            coins.insert(code.to_owned(), rate);
        }
    }
    if !coins.contains_key("BTC") {
        return Err("Incomplete crypto rates".into());
    }
    Ok(Some(coins))
}

#[derive(Serialize, Deserialize)]
struct Entry {
    id: u64,
    query: String,
    answer: String,
}

fn read_history_entries_lenient(data: &Path) -> Result<Vec<Entry>, String> {
    let path = data.join(HISTORY);
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(entries) => Ok(entries),
            Err(e) => {
                eprintln!("Calculator: ignoring corrupt {HISTORY} ({e})");
                Ok(Vec::new())
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn record_unlocked(data: &Path, query: &str, answer: &str) -> Result<(), String> {
    // Refuse to overwrite a damaged history file silently on write; readers degrade cleanly.
    let mut entries: Vec<Entry> = read(&data.join(HISTORY))?.unwrap_or_default();
    if entries
        .first()
        .is_some_and(|e| e.query == query && e.answer == answer)
    {
        return Ok(());
    }
    let id = entries.first().map_or(1, |e| e.id.wrapping_add(1));
    entries.insert(
        0,
        Entry {
            id,
            query: query.into(),
            answer: answer.into(),
        },
    );
    entries.truncate(200);
    save(data, HISTORY, &entries)
}

#[cfg(test)]
pub fn record(data: &Path, query: &str, answer: &str) -> Result<(), String> {
    record_unlocked(data, query, answer)
}

pub fn history(data: &Path, query: &str) -> Result<Vec<Row>, String> {
    let entries = read_history_entries_lenient(data)?;
    let term = query.trim().to_lowercase();
    Ok(entries
        .into_iter()
        .filter_map(|e| {
            let label = format!("{} = {}", e.query, e.answer);
            label.to_lowercase().contains(&term).then(|| Row {
                id: format!("calc.history:{}", e.id),
                label,
                kind: "Answer",
                group: "Calculator History",
                actions: vec!["copy", "use"],
                target: e.answer,
                icon: None,
            })
        })
        .collect())
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

// Stage beside the destination so readers see either the old or the new JSON.
fn save(data: &Path, name: &str, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&data.join(name), &bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::Native;
    use chrono::Duration as ChronoDuration;
    use std::cell::RefCell;

    fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
            .and_utc()
    }
    const FIAT: &str = r#"[
        {"base":"USD","quote":"EUR","rate":0.9},
        {"base":"USD","quote":"UZS","rate":12500},
        {"base":"USD","quote":"BTC","rate":0.001}
    ]"#;
    const CRYPTO: &str = r#"{"date":"2024-02-29","usd":{"usd":1,"eur":1.1,"btc":0.00001}}"#;

    #[derive(Default)]
    struct Feeds {
        fiat: Option<&'static str>,
        primary: Option<&'static str>,
        mirror: Option<&'static str>,
        calls: RefCell<Vec<&'static str>>,
    }

    impl Rates for Feeds {
        fn fiat(&self) -> Result<Vec<u8>, String> {
            self.calls.borrow_mut().push("fiat");
            Ok(self.fiat.ok_or("offline")?.into())
        }

        fn crypto(&self, date: (i32, u8, u8), mirror: bool) -> Result<Option<Vec<u8>>, String> {
            assert_eq!(date, (2024, 2, 29));
            self.calls
                .borrow_mut()
                .push(if mirror { "mirror" } else { "primary" });
            Ok(Some(
                (if mirror { self.mirror } else { self.primary })
                    .ok_or("offline")?
                    .into(),
            ))
        }
    }

    #[test]
    fn both_hosts_must_report_an_unpublished_day_before_using_yesterday() {
        struct Publication {
            published: bool,
        }
        impl Rates for Publication {
            fn fiat(&self) -> Result<Vec<u8>, String> {
                Ok(FIAT.into())
            }
            fn crypto(&self, date: (i32, u8, u8), mirror: bool) -> Result<Option<Vec<u8>>, String> {
                match date {
                    (2024, 3, 1) if self.published && mirror => Ok(Some(
                        CRYPTO
                            .replace("02-29", "03-01")
                            .replace("0.00001", "0.00002")
                            .into(),
                    )),
                    (2024, 3, 1) => Ok(None),
                    (2024, 2, 29) if !self.published => Ok(Some(CRYPTO.into())),
                    _ => panic!("Unexpected request for {date:?}"),
                }
            }
        }
        let data = tempfile::tempdir().unwrap();
        let now = utc(2024, 3, 1, 0, 4);
        let first = rates_at(data.path(), false, now, &Publication { published: false }).unwrap();
        assert_eq!(first["BTC"], 0.00001);
        let latest = rates_at(data.path(), true, now, &Publication { published: true }).unwrap();
        assert_eq!(latest["BTC"], 0.00002);
    }

    #[test]
    fn daily_snapshot_and_forced_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let feeds = Feeds {
            fiat: Some(FIAT),
            primary: Some(CRYPTO),
            ..Feeds::default()
        };
        let now = utc(2024, 2, 29, 12, 0);
        let first = rates_at(data, false, now, &feeds).unwrap();
        assert_eq!(feeds.calls.take(), ["fiat", "primary"]);
        assert_eq!(
            (first["EUR"], first["UZS"], first["BTC"]),
            (0.9, 12500., 0.00001)
        );
        let later = now + ChronoDuration::seconds(DAY - 1);
        assert_eq!(rates_at(data, false, later, &feeds).unwrap(), first);
        assert!(feeds.calls.take().is_empty());
        let forced = now + ChronoDuration::seconds(1);
        rates_at(data, true, forced, &feeds).unwrap();
        assert_eq!(feeds.calls.take(), ["fiat", "primary"]);
        let cache = data.join(CACHE);
        assert_eq!(
            read::<Snapshot>(&cache).unwrap().unwrap().fetched_at,
            forced.timestamp()
        );
        let before = fs::read(&cache).unwrap();
        let offline = Feeds::default();
        assert_eq!(
            rates_at(data, false, forced + ChronoDuration::days(1), &offline).unwrap(),
            first
        );
        assert_eq!(offline.calls.take(), ["fiat"]);
        for bad in [
            "garbage",
            "[]",
            r#"[{"base":"EUR","quote":"EUR","rate":1}]"#,
            r#"[{"base":"USD","quote":"EUR","rate":-1}]"#,
        ] {
            let broken = Feeds {
                fiat: Some(bad),
                primary: Some(CRYPTO),
                ..Feeds::default()
            };
            assert_eq!(rates_at(data, true, now, &broken).unwrap(), first);
            assert_eq!(broken.calls.take(), ["fiat"]);
        }
        let partial = Feeds {
            fiat: Some(FIAT),
            ..Feeds::default()
        };
        assert_eq!(rates_at(data, true, now, &partial).unwrap(), first);
        assert_eq!(fs::read(&cache).unwrap(), before);
    }

    #[test]
    fn mirror_and_first_launch_without_crypto() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let now = utc(2024, 2, 29, 12, 0);
        let mut feeds = Feeds::default();
        assert!(rates_at(data, false, now, &feeds).is_err());
        feeds.fiat = Some(FIAT);
        let partial = rates_at(data, false, now, &feeds).unwrap();
        assert_eq!(partial["EUR"], 0.9);
        assert!(!partial.contains_key("BTC"));
        assert!(!data.join(CACHE).exists());
        feeds.calls.take();
        feeds.mirror = Some(CRYPTO);
        for bad in [
            None,
            Some("not JSON"),
            Some(r#"{"date":"2024-02-28","usd":{"usd":1,"btc":1}}"#),
            Some(r#"{"date":"2024-02-29","usd":{"usd":1,"btc":0}}"#),
        ] {
            feeds.primary = bad;
            assert_eq!(rates_at(data, true, now, &feeds).unwrap()["BTC"], 0.00001);
            assert_eq!(feeds.calls.take(), ["fiat", "primary", "mirror"]);
        }
    }

    #[test]
    fn history_is_searchable_and_only_skips_adjacent_repeats() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert!(history(data, "").unwrap().is_empty());
        for (query, answer) in [
            ("1+2", "3"),
            ("1 USD", "12,500.00 UZS"),
            ("1+2", "3"),
            ("1+2", "3"),
        ] {
            record(data, query, answer).unwrap();
        }
        let rows = history(data, "").unwrap();
        assert_eq!(rows.len(), 3);
        assert_ne!(rows[0].id, rows[2].id);
        assert_eq!(rows[0].label, "1+2 = 3");
        assert_eq!(rows[0].target, "3");
        assert_eq!(rows[0].actions, ["copy", "use"]);
        assert_eq!(history(data, " usd ").unwrap()[0].id, rows[1].id);
        assert_eq!(history(data, "uzs").unwrap()[0].target, "12,500.00 UZS");
        assert!(history(data, "missing").unwrap().is_empty());
        let path = data.join(HISTORY);
        fs::write(&path, b"damaged").unwrap();
        assert!(record(data, "2+2", "4").is_err());
        assert_eq!(fs::read(path).unwrap(), b"damaged");
    }

    #[test]
    fn history_evicts_the_oldest_answer() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..=200 {
            record(dir.path(), &format!("{n} + 1"), &(n + 1).to_string()).unwrap();
        }
        let rows = history(dir.path(), "").unwrap();
        assert_eq!(rows.len(), 200);
        assert_eq!(rows[0].label, "200 + 1 = 201");
        assert_eq!(rows[199].label, "1 + 1 = 2");
    }

    #[test]
    fn custom_rate_source_urls_are_forwarded_and_fallback_dated_templates() {
        type CryptoCall = ((i32, u8, u8), bool, Option<String>);
        #[derive(Default)]
        struct Recording {
            fiat_urls: RefCell<Vec<Option<String>>>,
            crypto_calls: RefCell<Vec<CryptoCall>>,
            miss_first_day: bool,
        }

        impl Rates for Recording {
            fn fiat(&self) -> Result<Vec<u8>, String> {
                unreachable!("expected fiat_from")
            }
            fn crypto(&self, _: (i32, u8, u8), _: bool) -> Result<Option<Vec<u8>>, String> {
                unreachable!("expected crypto_from")
            }
            fn fiat_from(&self, url: Option<&str>) -> Result<Vec<u8>, String> {
                self.fiat_urls.borrow_mut().push(url.map(str::to_owned));
                Ok(FIAT.into())
            }
            fn crypto_from(
                &self,
                date: (i32, u8, u8),
                mirror: bool,
                url: Option<&str>,
            ) -> Result<Option<Vec<u8>>, String> {
                self.crypto_calls
                    .borrow_mut()
                    .push((date, mirror, url.map(str::to_owned)));
                if self.miss_first_day && date == (2024, 3, 1) {
                    return Ok(None);
                }
                Ok(Some(CRYPTO.into()))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let rec = Recording {
            miss_first_day: true,
            ..Default::default()
        };
        let fiat_override = "https://rates.example.com/v2/rates?base=USD";
        let crypto_override = "https://crypto.example.com/{date}/usd.json";
        let table = rates_at_with_sources(
            dir.path(),
            true,
            utc(2024, 3, 1, 0, 5),
            &rec,
            Some(fiat_override),
            Some(crypto_override),
        )
        .unwrap();
        assert_eq!(table["EUR"], 0.9);
        assert_eq!(table["BTC"], 0.00001);
        assert_eq!(
            rec.fiat_urls.into_inner(),
            vec![Some(fiat_override.to_owned())]
        );
        // Custom URL does not hit built-in mirror; on 404 with {date} it retries previous UTC day.
        assert_eq!(
            rec.crypto_calls.into_inner(),
            vec![
                ((2024, 3, 1), false, Some(crypto_override.to_owned())),
                ((2024, 2, 29), false, Some(crypto_override.to_owned())),
            ]
        );
    }

    #[test]
    fn corrupt_calculator_history_recovers_to_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY);
        fs::write(&path, b"{not valid json").unwrap();
        // Reading corrupt history degrades cleanly to empty without erroring.
        assert!(history(dir.path(), "").unwrap().is_empty());
        // Writing refuses to clobber a damaged file silently.
        assert!(record(dir.path(), "2 + 2", "4").is_err());
    }

    #[test]
    #[ignore = "downloads today's public Frankfurter and currency-api snapshots"]
    fn public_rates() {
        let dir = tempfile::tempdir().unwrap();
        let table = CalculatorService::default()
            .rates(&Native, dir.path(), false)
            .unwrap();
        for code in ["EUR", "KZT", "RUB", "UZS", "BTC", "ETH"] {
            assert!(table[code] > 0.);
        }
        let today = DateTime::<Utc>::from(SystemTime::now()).date_naive();
        let mirror = crypto(&Native, today, true, None).unwrap().unwrap_or_else(|| {
            assert!(crypto(&Native, today, false, None).unwrap().is_none());
            crypto(&Native, today.pred_opt().unwrap(), true, None)
                .unwrap()
                .unwrap()
        });
        assert_eq!(table["BTC"], mirror["BTC"]);
        assert!(dir.path().join(CACHE).is_file());
        println!(
            "{} USD quotes, {} mirrored coins",
            table.len(),
            mirror.len()
        );
    }
}
