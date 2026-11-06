//! ADR-001 spike (P0-06): Tauri 2 backend. Throwaway code.
//!
//! spike-tauri <dev-data dir> [--bench]

use std::io::BufRead;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Patient {
    patient_no: u32,
    surname: String,
    given_names: String,
    birth_date: String,
    city: String,
}

#[derive(Deserialize)]
struct RawEntry {
    kind: String,
    created_at: String,
    body: String,
}

#[derive(Serialize, Clone)]
struct Row {
    no: u32,
    name: String,
    birth: String,
    city: String,
}

#[derive(Serialize, Clone)]
struct Entry {
    kind: String,
    date: String,
    body: String,
}

#[derive(Serialize)]
struct SearchResult {
    rows: Vec<Row>,
    total: usize,
}

struct Data {
    index: Vec<(String, Row)>,
    entries: Vec<Entry>,
    bench: bool,
    load_ms: f64,
}

static DATA: OnceLock<Data> = OnceLock::new();

fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &std::path::Path, limit: usize) -> Vec<T> {
    let f = std::fs::File::open(path).expect("open data file (run cargo xtask fake-data)");
    std::io::BufReader::new(f).lines().take(limit).map(|l| serde_json::from_str(&l.unwrap()).unwrap()).collect()
}

fn german_date(iso: &str) -> String {
    format!("{}.{}.{}", &iso[8..10], &iso[5..7], &iso[..4])
}

fn fold(s: &str) -> String {
    s.to_lowercase().replace('ä', "a").replace('ö', "o").replace('ü', "u").replace('ß', "ss")
}

#[tauri::command]
fn search(q: &str) -> SearchResult {
    let d = DATA.get().unwrap();
    let needle = fold(q.trim());
    if needle.is_empty() {
        return SearchResult { rows: d.index.iter().take(200).map(|(_, r)| r.clone()).collect(), total: d.index.len() };
    }
    let terms: Vec<&str> = needle.split_whitespace().collect();
    let hits: Vec<&Row> = d.index.iter().filter(|(k, _)| terms.iter().all(|t| k.contains(t))).map(|(_, r)| r).collect();
    SearchResult { total: hits.len(), rows: hits.into_iter().take(200).cloned().collect() }
}

#[tauri::command]
fn entries() -> Vec<Entry> {
    DATA.get().unwrap().entries.clone()
}

#[tauri::command]
fn is_bench() -> bool {
    DATA.get().unwrap().bench
}

/// RSS of this process plus all descendants (WebKit runs in child processes).
fn tree_rss_mib() -> f64 {
    let me = std::process::id();
    let mut procs = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        let after = &stat[stat.rfind(')').unwrap() + 2..];
        let ppid: u32 = after.split_whitespace().nth(1).unwrap().parse().unwrap();
        let rss_kb = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
            .ok()
            .and_then(|s| s.lines().find(|l| l.starts_with("Pss:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()))
            .unwrap_or(0.0);
        procs.push((pid, ppid, rss_kb));
    }
    let mut tree = vec![me];
    let mut i = 0;
    while i < tree.len() {
        let p = tree[i];
        tree.extend(procs.iter().filter(|(_, pp, _)| *pp == p).map(|(c, _, _)| *c));
        i += 1;
    }
    procs.iter().filter(|(p, _, _)| tree.contains(p)).map(|(_, _, r)| r).sum::<f64>() / 1024.0
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn report(
    app: tauri::AppHandle,
    latency_p50: f64, latency_p95: f64, latency_max: f64,
    frame_p50: f64, frame_p95: f64, frame_max: f64,
    slow_frames: u32, frames: u32, keystrokes: u32,
) {
    let d = DATA.get().unwrap();
    println!("tauri spike results");
    println!("  data load + index:           {:.0} ms", d.load_ms);
    println!("  keystrokes measured:         {keystrokes}");
    println!("  keypress -> frame (rAF):     p50 {latency_p50:.1} ms, p95 {latency_p95:.1} ms, max {latency_max:.1} ms");
    println!("  scroll frame interval (rAF): p50 {frame_p50:.1} ms, p95 {frame_p95:.1} ms, max {frame_max:.1} ms, >20 ms: {slow_frames}/{frames}");
    println!("  PSS (incl. WebKit procs):    {:.0} MiB", tree_rss_mib());
    app.exit(0);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(args.get(1).map_or("../../../dev-data", String::as_str));
    let t = std::time::Instant::now();
    let patients: Vec<Patient> = read_jsonl(&dir.join("patients.jsonl"), usize::MAX);
    let raw: Vec<RawEntry> = read_jsonl(&dir.join("entries.jsonl"), 2_000);
    let index = patients
        .iter()
        .map(|p| {
            let row = Row {
                no: p.patient_no,
                name: format!("{}, {}", p.surname, p.given_names),
                birth: german_date(&p.birth_date),
                city: p.city.clone(),
            };
            (fold(&format!("{} {} {} {}", p.surname, p.given_names, row.birth, p.patient_no)), row)
        })
        .collect();
    let entry_rows = raw
        .into_iter()
        .map(|e| Entry { kind: e.kind, date: german_date(&e.created_at), body: e.body })
        .collect();
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    DATA.set(Data { index, entries: entry_rows, bench: args.iter().any(|a| a == "--bench"), load_ms }).ok();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![search, entries, is_bench, report])
        .run(tauri::generate_context!())
        .expect("tauri run");
}
