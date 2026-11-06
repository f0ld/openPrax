//! ADR-001 spike (P0-05): Slint. Throwaway code — measures, then gets deleted.
//!
//! cargo run --release -- <dev-data dir> [--bench]

use std::cell::RefCell;
use std::io::BufRead;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

slint::include_modules!();

#[derive(Deserialize)]
struct Patient {
    patient_no: i32,
    surname: String,
    given_names: String,
    birth_date: String,
    city: String,
}

#[derive(Deserialize)]
struct Entry {
    kind: String,
    created_at: String,
    body: String,
}

fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &std::path::Path, limit: usize) -> Vec<T> {
    let f = std::fs::File::open(path).expect("open data file (run cargo xtask fake-data)");
    std::io::BufReader::new(f)
        .lines()
        .take(limit)
        .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
        .collect()
}

fn german_date(iso: &str) -> String {
    let d = &iso[..10];
    format!("{}.{}.{}", &d[8..10], &d[5..7], &d[..4])
}

fn rss_mib() -> f64 {
    let s = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with("Pss:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|kb| kb.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

/// Search key: lowercase with umlauts folded.
fn fold(s: &str) -> String {
    s.to_lowercase().replace('ä', "a").replace('ö', "o").replace('ü', "u").replace('ß', "ss")
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return 0.0;
    }
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(args.get(1).map_or("../../dev-data", String::as_str));
    let bench = args.iter().any(|a| a == "--bench");

    let t_load = Instant::now();
    let patients: Vec<Patient> = read_jsonl(&dir.join("patients.jsonl"), usize::MAX);
    let entries: Vec<Entry> = read_jsonl(&dir.join("entries.jsonl"), 2_000);
    let index: Vec<(String, PatientRow)> = patients
        .iter()
        .map(|p| {
            let row = PatientRow {
                no: p.patient_no,
                name: format!("{}, {}", p.surname, p.given_names).into(),
                birth: german_date(&p.birth_date).into(),
                city: p.city.clone().into(),
            };
            let key = fold(&format!("{} {} {} {}", p.surname, p.given_names, row.birth, p.patient_no));
            (key, row)
        })
        .collect();
    let load_ms = t_load.elapsed().as_secs_f64() * 1e3;

    let ui = AppWindow::new().unwrap();
    let rows = Rc::new(VecModel::from(index.iter().take(200).map(|(_, r)| r.clone()).collect::<Vec<_>>()));
    ui.set_patients(ModelRc::from(rows.clone()));
    ui.set_entries(ModelRc::new(VecModel::from(
        entries
            .iter()
            .map(|e| EntryRow {
                kind: e.kind.clone().into(),
                date: german_date(&e.created_at).into(),
                body: e.body.clone().into(),
            })
            .collect::<Vec<_>>(),
    )));
    ui.set_status(format!("{} Patienten geladen", index.len()).into());

    let index = Rc::new(index);
    let last_filter_ms = Rc::new(RefCell::new(0.0f64));
    {
        let (rows, index, ui_weak, lf) = (rows.clone(), index.clone(), ui.as_weak(), last_filter_ms.clone());
        ui.on_search_changed(move |text| {
            let t = Instant::now();
            let needle = fold(text.trim());
            let hits: Vec<PatientRow> = if needle.is_empty() {
                index.iter().take(200).map(|(_, r)| r.clone()).collect()
            } else {
                let terms: Vec<&str> = needle.split_whitespace().collect();
                let all: Vec<&PatientRow> =
                    index.iter().filter(|(k, _)| terms.iter().all(|t| k.contains(t))).map(|(_, r)| r).collect();
                let n = all.len();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status(format!("{n} Treffer").into());
                }
                all.into_iter().take(200).cloned().collect()
            };
            rows.set_vec(hits);
            *lf.borrow_mut() = t.elapsed().as_secs_f64() * 1e3;
        });
    }

    // Frame timing via the rendering notifier.
    let frames: Rc<RefCell<Vec<Instant>>> = Rc::default();
    let render_ms: Rc<RefCell<Vec<f64>>> = Rc::default();
    {
        let frames = frames.clone();
        let render_ms = render_ms.clone();
        let started = Rc::new(RefCell::new(None::<Instant>));
        ui.window()
            .set_rendering_notifier(move |state, _| match state {
                slint::RenderingState::BeforeRendering => *started.borrow_mut() = Some(Instant::now()),
                slint::RenderingState::AfterRendering => {
                    let now = Instant::now();
                    frames.borrow_mut().push(now);
                    if let Some(t) = started.borrow_mut().take() {
                        render_ms.borrow_mut().push((now - t).as_secs_f64() * 1e3);
                    }
                }
                _ => {}
            })
            .expect("rendering notifier (needs femtovg or skia renderer)");
    }
    ui.invoke_focus_search();

    if bench {
        let ui_weak = ui.as_weak();
        let frames = frames.clone();
        let lf = last_filter_ms.clone();
        let typed: Vec<char> = "müller anna".chars().collect();
        let state = Rc::new(RefCell::new((0usize, Vec::<f64>::new(), Vec::<f64>::new(), None::<(Instant, usize)>)));
        let timer = slint::Timer::default();
        let st = state.clone();
        let fr = frames.clone();
        let rm = render_ms.clone();
        let scroll_from = Rc::new(RefCell::new(None::<usize>));
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(30), move || {
            let ui = ui_weak.upgrade().unwrap();
            let mut guard = st.borrow_mut();
            let s = &mut *guard;
            // Complete the previous measurement: first frame after dispatch.
            if let Some((t0, nframes)) = s.3 {
                let f = fr.borrow();
                if f.len() > nframes {
                    let lat = (f[nframes] - t0).as_secs_f64() * 1e3;
                    s.1.push(lat);
                    s.2.push(*lf.borrow());
                    s.3 = None;
                } else {
                    return; // frame not yet rendered
                }
            }
            let phase = s.0;
            let keys: Vec<SharedString> = if phase < typed.len() {
                vec![typed[phase].to_string().into()]
            } else if phase < typed.len() * 2 {
                vec![SharedString::from(Key::Backspace)]
            } else {
                Vec::new()
            };
            if keys.is_empty() {
                // Typing done: scroll the timeline one step per tick.
                let from = *scroll_from.borrow_mut().get_or_insert(rm.borrow().len());
                let total = -(ui.get_timeline_height() / 1.0) as f32;
                let y = ui.get_timeline_y() - 40.0;
                if y < total || phase > typed.len() * 2 + 400 {
                    let mut scroll: Vec<f64> = rm.borrow()[from..].to_vec();
                    finish(&ui, &mut s.1, &mut s.2, &mut scroll, load_ms);
                    return;
                }
                ui.set_timeline_y(y);
                s.0 += 1;
                return;
            }
            let n = fr.borrow().len();
            s.3 = Some((Instant::now(), n));
            for k in keys {
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: k.clone() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: k });
            }
            s.0 += 1;
        });
        ui.run().unwrap();
        drop(timer);
    } else {
        ui.run().unwrap();
    }
}

fn finish(ui: &AppWindow, latency: &mut [f64], filter: &mut [f64], scroll: &mut [f64], load_ms: f64) {
    let n = latency.len();
    let (p50, p95, max) = (percentile(latency, 0.5), percentile(latency, 0.95), percentile(latency, 1.0));
    let (f50, f95) = (percentile(filter, 0.5), percentile(filter, 0.95));
    let over = scroll.iter().filter(|&&d| d > 16.0).count();
    let frames = scroll.len();
    let (r50, r95, rmax) = (percentile(scroll, 0.5), percentile(scroll, 0.95), percentile(scroll, 1.0));
    println!("slint spike results");
    println!("  data load + index:           {load_ms:.0} ms");
    println!("  keystrokes measured:         {n}");
    println!("  keypress -> frame rendered:  p50 {p50:.1} ms, p95 {p95:.1} ms, max {max:.1} ms");
    println!("  search filter (20k):         p50 {f50:.2} ms, p95 {f95:.2} ms");
    println!("  scroll render time/frame:    p50 {r50:.1} ms, p95 {r95:.1} ms, max {rmax:.1} ms, >16 ms: {over}/{frames}");
    println!("  PSS:                         {:.0} MiB", rss_mib());
    let _ = ui.hide();
    slint::quit_event_loop().unwrap();
}
