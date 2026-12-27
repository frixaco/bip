//! Synthetic, isolated release-mode benchmark harness for Bip's core performance budgets.
//!
//! Generates 100% synthetic catalogs, project trees, calculator expressions, and
//! isolated local-socket RPC traffic in temporary directories. Never reads `$HOME`
//! or prints private paths.

use bip_core::{Catalog, ipc};
use bip_platform::{Bundle, Desktop, Native};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    hint::black_box,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Instant,
};

const CATALOG_BUDGET_MS: f64 = 8.0;
const FILE_SEARCH_P95_BUDGET_MS: f64 = 30.0;
const REST_RSS_BUDGET_MB: f64 = 150.0;

const CATALOG_QUERIES: usize = 500;
const FILE_COUNT: usize = 20_000;
const FILE_QUERIES: usize = 200;
const CALC_QUERIES: usize = 500;
const IPC_CALLS: usize = 200;

struct BenchDesktop {
    bundles: Vec<Bundle>,
}

impl BenchDesktop {
    fn synthetic(app_count: usize, pane_count: usize) -> Self {
        let domains = [
            "Code", "Terminal", "Notes", "Mail", "Browser", "Music", "Design", "Calendar",
            "Monitor", "Archive", "Reader", "Tasks", "Chat", "Studio", "Canvas", "Docs",
            "Finder", "Preview", "Docker", "Database", "Profiler", "Diff", "Git", "Clock",
        ];
        let suffixes = [
            "Pro", "Studio", "Lite", "Core", "Cloud", "Next", "Desktop", "Desk", "Lab", "Box",
            "Flow", "Hub", "Suite", "Works", "Tool", "Kit", "View", "Sync",
        ];
        let mut bundles = Vec::with_capacity(app_count + pane_count);
        for i in 0..app_count {
            let domain = domains[i % domains.len()];
            let suffix = suffixes[(i / domains.len()) % suffixes.len()];
            let name = format!("{domain} {suffix} {i:03}");
            let id = format!("com.synthetic.app.{i:03}");
            bundles.push(Bundle {
                id,
                name,
                alternates: if i % 4 == 0 {
                    vec![format!("{domain}{i}")]
                } else {
                    vec![]
                },
                controls: vec![],
                path: PathBuf::from(format!("/Applications/Synthetic/{domain}{i:03}.app")),
                settings: false,
            });
        }
        let pane_names = [
            "General",
            "Appearance",
            "Accessibility",
            "Displays",
            "Sound",
            "Network",
            "Bluetooth",
            "Keyboard",
            "Trackpad",
            "Battery",
            "Lock Screen",
            "Privacy & Security",
            "Notifications",
            "Users & Groups",
            "Date & Time",
            "Sharing",
            "Storage",
            "Desktop & Dock",
            "Spotlight",
            "Wallpaper",
        ];
        for i in 0..pane_count {
            let base = pane_names[i % pane_names.len()];
            let name = if i < pane_names.len() {
                base.to_string()
            } else {
                format!("{base} {i}")
            };
            bundles.push(Bundle {
                id: format!("com.synthetic.settings.{i:02}"),
                name: name.clone(),
                alternates: vec![format!("{name} Preferences")],
                controls: vec![
                    format!("Enable {name} automatically"),
                    format!("Configure {name} shortcuts"),
                ],
                path: PathBuf::from(format!("/System/Synthetic/Panes/{i:02}.appex")),
                settings: true,
            });
        }
        Self { bundles }
    }
}

impl Desktop for BenchDesktop {
    fn bundles(&self) -> Vec<Bundle> {
        self.bundles.clone()
    }

    fn icon(&self, _path: &Path) -> Option<String> {
        None
    }

    fn open(&self, _target: &str, _reveal: bool) -> Result<(), String> {
        Ok(())
    }

    fn hostname(&self) -> String {
        "bench-host".into()
    }
}

#[derive(Clone, Copy)]
struct Stats {
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn summarize(mut samples_ms: Vec<f64>) -> Stats {
    samples_ms.sort_by(|a, b| a.total_cmp(b));
    Stats {
        p50_ms: percentile(&samples_ms, 0.50),
        p95_ms: percentile(&samples_ms, 0.95),
        max_ms: *samples_ms.last().unwrap_or(&0.0),
    }
}

fn current_rss_mb() -> Option<f64> {
    let pid = std::process::id().to_string();
    #[cfg(target_os = "windows")]
    {
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).WorkingSet64"),
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let bytes: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        Some(bytes / (1024.0 * 1024.0))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let out = Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let kib: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        Some(kib / 1024.0)
    }
}

fn bench_catalog() -> Result<(Stats, usize), String> {
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let config_dir = temp.path().join("config");
    let data_dir = temp.path().join("data");
    fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;

    let mut config = String::from("[calculator]\nenabled = true\n\n[quicklinks]\n");
    for i in 0..40 {
        config.push_str(&format!(
            "q{i:02} = \"https://example.invalid/search/{i}?q={{query}}\"\n"
        ));
    }
    config.push_str("\n[aliases]\n");
    for i in 0..30 {
        config.push_str(&format!("\"com.synthetic.app.{i:03}\" = \"app{i}\"\n"));
    }
    fs::write(config_dir.join("config.toml"), config).map_err(|e| e.to_string())?;

    // 400 synthetic apps + 40 settings panes + ~22 built-in tools + 40 quicklinks + 40 extensions = >500 items.
    let desktop = BenchDesktop::synthetic(400, 40);
    let mut catalog = Catalog::load(&desktop, data_dir, config_dir.join("config.toml"))?;
    let ext_cmds: Vec<(String, String, bool)> = (0..40)
        .map(|i| {
            (
                format!("ext:demo/cmd_{i:02}"),
                format!("Extension Action {i:02}"),
                i % 2 == 0,
            )
        })
        .collect();
    catalog.set_extensions(ext_cmds);
    let total_items = 400 + 40 + 22 + 40 + 40;

    let query_pool = [
        "Code Pro",
        "term",
        "Browser",
        "Termnal", // typo
        "lock screen settings",
        "app12",
        "Extension Action",
        "Notes Studio",
        "Privacy",
        "Database",
        "Profiler",
        "Music Core",
        "keep awake",
        "clipboard",
        "q07 rust",
        "Studio 01",
        "Dock",
        "Calendar",
        "Bluetooth",
        "Archive",
    ];

    // Warm up matcher caches.
    for q in &query_pool {
        black_box(catalog.search(q));
    }

    let mut samples = Vec::with_capacity(CATALOG_QUERIES);
    let mut non_empty = 0usize;
    for i in 0..CATALOG_QUERIES {
        let query = query_pool[i % query_pool.len()];
        let t0 = Instant::now();
        let rows = black_box(catalog.search(query));
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if !rows.is_empty() {
            non_empty += 1;
        }
        samples.push(dt_ms);
    }
    if non_empty < CATALOG_QUERIES / 2 {
        return Err("Catalog benchmark sanity check failed: too few matches".into());
    }
    Ok((summarize(samples), total_items))
}

fn bench_calculator() -> Result<Stats, String> {
    let mut rates = HashMap::new();
    for (code, rate) in [
        ("EUR", 0.92),
        ("GBP", 0.79),
        ("JPY", 155.2),
        ("UZS", 12850.0),
        ("KZT", 510.5),
        ("RUB", 96.4),
        ("BTC", 0.0000105),
        ("ETH", 0.00031),
    ] {
        rates.insert(code.into(), rate);
    }
    let ctx = bip_calc::Context {
        unix_seconds: 1_766_650_000,
        time_zone: "UTC".into(),
        currency: "USD".into(),
        rates,
    };
    let queries = [
        "2^32",
        "(1234.56 * 78.9) / 12.3",
        "10kg + 500g in lb",
        "120 usd in eur",
        "250000 uzs in usd",
        "0.25 btc in usd",
        "15% tip on $84.50 split 3",
        "20% off 199.99",
        "100 km/h in mph",
        "5:30 min/km in mph",
        "days till 2027-01-01",
        "5pm london in tokyo",
        "0xff in bin",
        "A4 in hz",
        "32 C in F",
        "3.5 hours + 45 minutes in minutes",
        "500 acres in ha",
        "25 is what % of 200",
        "weeks left in this year",
        "42 * (17 + 3.14159)",
    ];

    for q in &queries {
        let res = bip_calc::answer_with(q, &ctx)?;
        if res.is_none() {
            return Err(format!("Calculator benchmark query returned None: {q}"));
        }
    }

    let mut samples = Vec::with_capacity(CALC_QUERIES);
    for i in 0..CALC_QUERIES {
        let q = queries[i % queries.len()];
        let t0 = Instant::now();
        let ans = black_box(bip_calc::answer_with(q, &ctx)?);
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        debug_assert!(ans.is_some());
        samples.push(dt_ms);
    }
    Ok(summarize(samples))
}

fn bench_ipc() -> Result<Stats, String> {
    // Keep socket path short (< 104 bytes on macOS sockaddr_un); use system temp dir on Windows.
    let temp = if cfg!(target_os = "windows") {
        tempfile::Builder::new()
            .prefix("bipb-")
            .tempdir()
            .map_err(|e| e.to_string())?
    } else {
        tempfile::Builder::new()
            .prefix("bipb-")
            .tempdir_in("/tmp")
            .map_err(|e| e.to_string())?
    };
    let data = temp.path();

    let server = ipc::serve(&Native, data, |req| match req["method"].as_str() {
        Some("ping") => Ok(json!({"pong": true, "seq": req["seq"]})),
        Some("search") => Ok(json!([{"id": "app:demo", "label": "Demo"}])),
        Some("island.list") => Ok(json!([])),
        _ => Err("Unknown method".into()),
    })?;

    // Warm up handshake path.
    for seq in 0..5 {
        let _ = ipc::call(&Native, data, &json!({"method": "ping", "seq": seq}))?;
    }

    let mut samples = Vec::with_capacity(IPC_CALLS);
    for seq in 0..IPC_CALLS {
        let req = match seq % 3 {
            0 => json!({"method": "ping", "seq": seq}),
            1 => json!({"method": "search", "query": "demo"}),
            _ => json!({"method": "island.list"}),
        };
        let t0 = Instant::now();
        let reply: Value = black_box(ipc::call(&Native, data, &req)?);
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if reply.is_null() {
            return Err("IPC benchmark returned null".into());
        }
        samples.push(dt_ms);
    }

    drop(server);
    Ok(summarize(samples))
}

fn bench_file_search() -> Result<(f64, Stats, usize), String> {
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = temp.path().join("workspace");
    let config_dir = temp.path().join("config");
    let data_dir = temp.path().join("data");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;

    // Create 20,000 synthetic nested project files: 40 projects × 10 modules × 50 files.
    let stems = [
        "handler", "service", "model", "router", "schema", "widget", "client", "worker",
        "cache", "parser",
    ];
    let exts = ["rs", "tsx", "ts", "md", "toml"];
    let mut created = 0usize;
    for proj in 0..40 {
        for module in 0..10 {
            let dir = root.join(format!("proj_{proj:02}/mod_{module:02}"));
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            for idx in 0..50 {
                let stem = stems[idx % stems.len()];
                let ext = exts[(idx / stems.len()) % exts.len()];
                let file = dir.join(format!("{stem}_{idx:02}.{ext}"));
                fs::write(&file, b"").map_err(|e| e.to_string())?;
                created += 1;
            }
        }
    }
    debug_assert_eq!(created, FILE_COUNT);

    let escaped_root = serde_json::to_string(&root.to_string_lossy()).map_err(|e| e.to_string())?;
    let toml = format!(
        "[files]\nenabled = true\nroots = [{escaped_root}]\nhidden = false\nenter = \"reveal\"\n"
    );
    fs::write(config_dir.join("config.toml"), toml).map_err(|e| e.to_string())?;

    let desktop = BenchDesktop::synthetic(0, 0);
    let catalog = Catalog::load(&desktop, data_dir, config_dir.join("config.toml"))?;
    let files = catalog
        .files
        .as_ref()
        .ok_or("Benchmark FileSource failed to initialize")?;

    // Cold index build (triggered on first query).
    let build_start = Instant::now();
    let initial = black_box(files.search("handler_00.rs")?);
    let build_ms = build_start.elapsed().as_secs_f64() * 1000.0;
    if initial.is_empty() {
        return Err("File search cold query returned zero hits".into());
    }

    let queries = [
        "handler_00.rs",
        "proj_12/mod_04/schema",
        "widget_25.tsx",
        "parsr_09", // typo
        "*.toml",
        "service_11.ts",
        "mod_07/cache",
        "router_03.rs",
        "worker_37.md",
        "client_46.toml",
        "proj_39/mod_09/parser_49.toml",
        "model_02",
        "schema_14.ts",
        "handler_20",
        "cache_08.rs",
        "proj_05/mod_02/widget",
    ];

    // Warm up query path.
    for q in &queries {
        black_box(files.search(q)?);
    }

    let mut samples = Vec::with_capacity(FILE_QUERIES);
    let mut hits_total = 0usize;
    for i in 0..FILE_QUERIES {
        let q = queries[i % queries.len()];
        let t0 = Instant::now();
        let rows = if i % 4 == 0 {
            black_box(files.browse(q, false)?)
        } else {
            black_box(files.search(q)?)
        };
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        hits_total += rows.len();
        samples.push(dt_ms);
    }
    if hits_total == 0 {
        return Err("File search benchmark returned zero total hits".into());
    }
    Ok((build_ms, summarize(samples), created))
}

fn main() -> ExitCode {
    let json_mode = env::args().any(|a| a == "--json");
    match run(json_mode) {
        Ok(passed) => {
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(err) => {
            eprintln!("bench error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(json_mode: bool) -> Result<bool, String> {
    let (catalog_stats, catalog_items) = bench_catalog()?;
    let calc_stats = bench_calculator()?;
    let ipc_stats = bench_ipc()?;
    let rss_rest_mb = current_rss_mb();

    let (file_build_ms, file_stats, file_count) = bench_file_search()?;
    let rss_indexed_mb = current_rss_mb();

    let catalog_pass = catalog_stats.p95_ms <= CATALOG_BUDGET_MS;
    let file_pass = file_stats.p95_ms <= FILE_SEARCH_P95_BUDGET_MS;
    let rss_pass = rss_rest_mb.is_none_or(|mb| mb <= REST_RSS_BUDGET_MB);
    let all_pass = catalog_pass && file_pass && rss_pass;

    if json_mode {
        let report = json!({
            "catalog": {
                "items": catalog_items,
                "queries": CATALOG_QUERIES,
                "p50_ms": catalog_stats.p50_ms,
                "p95_ms": catalog_stats.p95_ms,
                "max_ms": catalog_stats.max_ms,
                "budget_ms": CATALOG_BUDGET_MS,
                "pass": catalog_pass,
            },
            "file_search": {
                "files": file_count,
                "queries": FILE_QUERIES,
                "index_build_ms": file_build_ms,
                "p50_ms": file_stats.p50_ms,
                "p95_ms": file_stats.p95_ms,
                "max_ms": file_stats.max_ms,
                "budget_p95_ms": FILE_SEARCH_P95_BUDGET_MS,
                "pass": file_pass,
            },
            "calculator": {
                "queries": CALC_QUERIES,
                "p50_ms": calc_stats.p50_ms,
                "p95_ms": calc_stats.p95_ms,
                "max_ms": calc_stats.max_ms,
            },
            "ipc_socket": {
                "calls": IPC_CALLS,
                "p50_ms": ipc_stats.p50_ms,
                "p95_ms": ipc_stats.p95_ms,
                "max_ms": ipc_stats.max_ms,
            },
            "memory": {
                "rss_without_file_index_mb": rss_rest_mb,
                "rss_with_file_index_mb": rss_indexed_mb,
                "budget_rest_mb": REST_RSS_BUDGET_MB,
                "pass": rss_pass,
            },
            "all_pass": all_pass,
        });
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return Ok(all_pass);
    }

    println!("Bip Core Release Benchmark Report (synthetic isolated fixtures)");
    println!("==========================================================================================");
    println!(
        "{:<34} {:>10} {:>10} {:>10} {:>14} {:>8}",
        "BENCHMARK", "P50", "P95", "MAX", "TARGET", "STATUS"
    );
    println!("------------------------------------------------------------------------------------------");
    println!(
        "{:<34} {:>8.3}ms {:>8.3}ms {:>8.3}ms {:>14} {:>8}",
        format!("Catalog fuzzy ({catalog_items} items, {CATALOG_QUERIES}q)"),
        catalog_stats.p50_ms,
        catalog_stats.p95_ms,
        catalog_stats.max_ms,
        format!("p95 <= {CATALOG_BUDGET_MS:.0}ms"),
        if catalog_pass { "PASS" } else { "FAIL" }
    );
    println!(
        "{:<34} {:>8.3}ms {:>8.3}ms {:>8.3}ms {:>14} {:>8}",
        format!("File search ({file_count} files, {FILE_QUERIES}q)"),
        file_stats.p50_ms,
        file_stats.p95_ms,
        file_stats.max_ms,
        format!("p95 <= {FILE_SEARCH_P95_BUDGET_MS:.0}ms"),
        if file_pass { "PASS" } else { "FAIL" }
    );
    println!(
        "{:<34} {:>8.3}ms {:>10} {:>10} {:>14} {:>8}",
        format!("File index build ({file_count} files)"),
        file_build_ms,
        "—",
        "—",
        "info",
        "INFO"
    );
    println!(
        "{:<34} {:>8.3}ms {:>8.3}ms {:>8.3}ms {:>14} {:>8}",
        format!("Calculator ({CALC_QUERIES} mixed queries)"),
        calc_stats.p50_ms,
        calc_stats.p95_ms,
        calc_stats.max_ms,
        "info",
        "INFO"
    );
    println!(
        "{:<34} {:>8.3}ms {:>8.3}ms {:>8.3}ms {:>14} {:>8}",
        format!("Local IPC ({IPC_CALLS} RPCs)"),
        ipc_stats.p50_ms,
        ipc_stats.p95_ms,
        ipc_stats.max_ms,
        "info",
        "INFO"
    );
    println!("------------------------------------------------------------------------------------------");
    match rss_rest_mb {
        Some(mb) => println!(
            "{:<34} {:>8.2}MB {:>10} {:>10} {:>14} {:>8}",
            "RSS (without file index)",
            mb,
            "—",
            "—",
            format!("<= {REST_RSS_BUDGET_MB:.0}MB"),
            if rss_pass { "PASS" } else { "FAIL" }
        ),
        None => println!(
            "{:<34} {:>10} {:>10} {:>10} {:>14} {:>8}",
            "RSS (without file index)", "n/a", "—", "—", "<= 150MB", "INFO"
        ),
    }
    if let Some(mb) = rss_indexed_mb {
        println!(
            "{:<34} {:>8.2}MB {:>10} {:>10} {:>14} {:>8}",
            format!("RSS (with {file_count}-file index)"),
            mb,
            "—",
            "—",
            "info",
            "INFO"
        );
    }
    println!("==========================================================================================");
    println!(
        "Overall budget check: {}",
        if all_pass { "PASS" } else { "FAIL" }
    );

    Ok(all_pass)
}
