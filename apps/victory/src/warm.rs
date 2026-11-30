//! `victory warm`: host pipelines made ahead of a run (`known_pipelines`), in
//! processes of their own: a compiler that crashes or hangs costs one pipeline.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use victory_hle::known_pipelines as known;

/// Pipelines a process makes before another takes its place: the compiler's
/// and the translations' memory goes with it.
const AT_ONCE: usize = 40;
/// A pipeline that takes longer is taken for one the compiler hangs on.
const LONGEST: Duration = Duration::from_secs(180);

/// As the runs count one that takes long.
const SLOW_MS: f64 = 1000.0;
const STARTUP_LIMIT: usize = 48;

fn folder() -> Result<PathBuf> {
    let cfg = victory_core::Config::load()?;
    Ok(cfg.cache_subdir("shaders")?.with_file_name("pipelines"))
}

pub fn run(
    jobs: Option<usize>, limit: Option<usize>, again: bool, used: bool, library: bool,
    these: Option<String>, startup: bool,
) -> Result<()> {
    let dir = folder()?;
    if let Some(these) = these {
        return make(&dir, &these);
    }
    let began = Instant::now();
    std::fs::create_dir_all(&dir)?;
    let _exclusive = std::fs::OpenOptions::new()
        .read(true).write(true).create(true).truncate(false).open(dir.join("warm.lock"))?;
    _exclusive.try_lock().context("another warm-up is using this cache")?;
    victory_hle::known_pipelines::use_translations(dir.with_file_name("shaders"));
    if library {
        return make_library(&dir, limit.unwrap_or(64));
    }
    let done_file = dir.join("warm-done.txt");
    let bad_file = dir.join("warm-bad.txt");
    let keys = known::keys(&dir);
    let early = std::fs::read_to_string(dir.join("early-pipelines.txt")).unwrap_or_default();
    let mut priority = HashMap::new();
    for (rank, key) in early.lines().enumerate() {
        priority.entry(key.trim()).or_insert(rank);
    }
    let mut candidates: Vec<_> = keys.iter().enumerate()
        .filter_map(|(n, key)| (!key.is_empty() && (!used || priority.contains_key(key.as_str()))).then_some(n))
        .collect();
    candidates.sort_unstable_by_key(|&n| (priority.get(keys[n].as_str()).copied().unwrap_or(usize::MAX), n));
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let jobs = jobs.unwrap_or(if startup { 2 } else { cores * 2 / 3 }).max(1);
    if candidates.is_empty() {
        println!("{} pipelines known; 0 to make (no matching recipes)", keys.len());
        return Ok(());
    }
    let limit = limit.unwrap_or(if startup { STARTUP_LIMIT } else { usize::MAX });
    let naming_budget = if startup { limit.saturating_mul(4).clamp(64, 1024) } else { usize::MAX };
    let (names, unplanned) = plan(&dir, &candidates, &keys, jobs, naming_budget, again)?;
    let (scope, library_scope) = known::warm_cache_scopes(&dir);
    let translation = known::fingerprint();
    let quarantine = scope.as_ref().map(|scope| format!("{scope}-{translation}"));
    let listed = std::fs::read_to_string(&done_file).unwrap_or_default();
    let bad = std::fs::read_to_string(&bad_file).unwrap_or_default();
    let mut done = marks(&listed, scope.as_deref(), again);
    done.extend(marks(&listed, library_scope.as_deref(), again));
    let bad = marks(&bad, quarantine.as_deref(), again);
    let (mut all, reused, twins, quarantined) = select(&candidates, &keys, &names, &done, &bad);
    let missing = candidates.len() - names.len() - unplanned;
    let pending = all.len();
    all.truncate(limit);
    println!(
        "{} pipelines known, {} selected, {reused} reused, {twins} duplicates, {missing} without host recipes, {quarantined} quarantined; {} to make, {} deferred ({unplanned} unplanned), {jobs} processes",
        keys.len(), candidates.len(), all.len(), pending - all.len() + unplanned,
    );
    if all.is_empty() { return Ok(()); }
    let chunks: Vec<&[usize]> = all.chunks(AT_ONCE).collect();
    let next = AtomicUsize::new(0);
    let state = Mutex::new((Vec::<f64>::new(), 0usize, 0usize, 0usize, 0usize));
    let done_out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&done_file)?);
    // (Read back by the runs: these are made beside the others, not before.)
    let slow_out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(dir.join("slow-pipelines.txt"))?);
    let bad_out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&bad_file)?);
    std::thread::scope(|s| {
        for _ in 0..jobs.min(chunks.len()) {
            s.spawn(|| {
                while let Some(&chunk) = chunks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut rest = chunk;
                    while !rest.is_empty() {
                        let (made, ended) = child(rest, |n, ms, result| {
                            if ms >= SLOW_MS {
                                let _ = writeln!(lock(&slow_out), "\n{} {ms:.0}", keys[n]);
                            }
                            let mut state = lock(&state);
                            state.0.push(ms);
                            state.1 += usize::from(result == 0);
                            state.4 += usize::from(result == 2);
                            let count = state.0.len();
                            if count == 1 || count % 8 == 0 || count == all.len() {
                                println!("{count} of {}, {:.0} s", all.len(), began.elapsed().as_secs_f64());
                            }
                            drop(state);
                            let mark = match result {
                                1 => &scope,
                                2 => &library_scope,
                                _ => &None,
                            };
                            if let Some(mark) = mark {
                                let _ = writeln!(lock(&done_out), "\n{mark} {}", names[&n]);
                            } else if result == 0 && let Some(scope) = &quarantine {
                                let _ = writeln!(lock(&bad_out), "\n{scope} {} refused", keys[n]);
                            }
                        });
                        rest = &rest[made.min(rest.len())..];
                        match (ended, rest.split_first()) {
                            (Some((Some(active), why)), Some((&n, after))) if active == n => {
                                println!("pipeline {n} {}: {why}", keys[n]);
                                if let Some(scope) = &quarantine {
                                    let _ = writeln!(lock(&bad_out), "\n{scope} {} {why}", keys[n]);
                                }
                                lock(&state).2 += 1;
                                rest = after;
                            }
                            (Some((_, why)), _) => {
                                println!("warm worker ended before answering for {} recipes: {why}", rest.len());
                                lock(&state).3 += rest.len();
                                break;
                            }
                            _ => break,
                        }
                    }
                }
            });
        }
    });
    let (mut times, refused, crashed, unanswered, loaded) = state.into_inner().unwrap_or_else(|e| e.into_inner());
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times.get((times.len() as f64 * q) as usize).copied().unwrap_or(0.0);
    println!(
        "{} made in {:.0} s ({refused} have no host pipeline, {crashed} ended their process); ms each: median {:.1}, p90 {:.1}, p99 {:.1}, most {:.0}, sum {:.0} s",
        times.len(),
        began.elapsed().as_secs_f64(),
        at(0.5),
        at(0.9),
        at(0.99),
        times.last().copied().unwrap_or(0.0),
        times.iter().sum::<f64>() / 1e3
    );
    println!("{loaded} loaded from the compatible D3D12 library");
    anyhow::ensure!(unanswered == 0, "{unanswered} pipeline recipes left for the next warm-up");
    Ok(())
}

fn plan(
    dir: &Path, candidates: &[usize], keys: &[String], jobs: usize, budget: usize, again: bool,
) -> Result<(HashMap<usize, String>, usize)> {
    let path = dir.join("warm-names.txt");
    let scope = known::warm_plan_scope(dir);
    let unavailable = scope.as_ref().map(|(_, len)| format!("-{len}"));
    let listed = std::fs::read_to_string(&path).unwrap_or_default();
    let mut cached = HashMap::new();
    if let Some((scope, _)) = &scope {
        for line in listed.lines() {
            let mut fields = line.split_whitespace();
            if fields.next() == Some(scope.as_str()) && let (Some(key), Some(name)) = (fields.next(), fields.next()) {
                cached.insert(key, name);
            }
        }
    }
    let mut names = HashMap::new();
    let mut unknown = Vec::new();
    for &n in candidates {
        match cached.get(keys[n].as_str()).copied() {
            Some(name) if name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()) => {
                names.insert(n, name.to_owned());
            }
            Some(name) if !again && unavailable.as_deref() == Some(name) => {}
            _ => unknown.push(n),
        }
    }
    let unplanned = unknown.len().saturating_sub(budget);
    unknown.truncate(budget);
    if unknown.is_empty() {
        return Ok((names, unplanned));
    }
    println!("Planning {} recorded recipes by native pipeline identity", unknown.len());
    let planned = known::names(dir, &unknown, jobs);
    if let (Some((scope, _)), Some(unavailable)) = (scope, unavailable) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file)?;
        for n in unknown {
            writeln!(file, "{scope} {} {}", keys[n], planned.get(&n).unwrap_or(&unavailable))?;
        }
    }
    names.extend(planned);
    Ok((names, unplanned))
}

fn marks<'a>(text: &'a str, scope: Option<&str>, again: bool) -> HashSet<&'a str> {
    if again || scope.is_none() {
        return HashSet::new();
    }
    text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == scope).then(|| words.next()).flatten()
    }).collect()
}

fn select(
    candidates: &[usize], keys: &[String], names: &HashMap<usize, String>,
    done: &HashSet<&str>, bad: &HashSet<&str>,
) -> (Vec<usize>, usize, usize, usize) {
    let (mut all, mut seen) = (Vec::new(), HashSet::new());
    let (mut reused, mut twins, mut quarantined) = (0, 0, 0);
    for &n in candidates {
        let Some(name) = names.get(&n).map(String::as_str) else { continue };
        if done.contains(name) {
            reused += 1;
        } else if bad.contains(keys[n].as_str()) {
            quarantined += 1;
        } else if seen.insert(name) {
            all.push(n);
        } else {
            twins += 1;
        }
    }
    (all, reused, twins, quarantined)
}

fn make_library(dir: &Path, limit: usize) -> Result<()> {
    anyhow::ensure!((1..=256).contains(&limit), "--library requires a limit from 1 through 256");
    let early = std::fs::read_to_string(dir.join("early-pipelines.txt")).context("reading the startup pipeline list")?;
    let mut priority = HashMap::new();
    for (rank, key) in early.lines().enumerate() {
        priority.entry(key.trim()).or_insert(rank);
    }
    let keys = known::keys(dir);
    let mut selected: Vec<_> = keys.iter().enumerate().filter_map(|(n, key)| {
        priority.get(key.as_str()).map(|&rank| (rank, n))
    }).collect();
    selected.sort_unstable();
    let selected: Vec<_> = selected.into_iter().take(limit).map(|(_, n)| n).collect();
    anyhow::ensure!(!selected.is_empty(), "no startup pipeline keys match the Pipeline Book");
    let (stored, loaded, ready, bytes) = known::make_library(dir, &selected).context("saving the D3D12 pipeline library")?;
    println!("startup pipeline library: requested={} ready={ready} stored={stored} loaded={loaded} bytes={bytes}", selected.len());
    anyhow::ensure!(stored + loaded > 0, "no selected pipelines could be kept in the D3D12 library");
    Ok(())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Has a process make `these`; how many it made, and how it ended if not well.
fn child(these: &[usize], mut each: impl FnMut(usize, f64, u8)) -> (usize, Option<(Option<usize>, String)>) {
    let list: Vec<String> = these.iter().map(usize::to_string).collect();
    let spawned = std::env::current_exe().and_then(|exe| {
        use std::os::windows::process::CommandExt;
        const IDLE_PRIORITY_CLASS: u32 = 0x40;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new(exe)
            .args(["warm", "--these", &list.join(",")])
            .env("VICTORY_WARM_PARENT", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(IDLE_PRIORITY_CLASS | CREATE_NO_WINDOW)
            .spawn()
    });
    let mut process = match spawned {
        Ok(process) => process,
        Err(e) => return (0, Some((None, e.to_string()))),
    };
    let out = process.stdout.take().expect("piped worker stdout");
    let process = Mutex::new(process);
    let (heard, over) = (Mutex::new(Instant::now()), AtomicBool::new(false));
    let hung = AtomicBool::new(false);
    let mut made = 0;
    let mut active = None;
    std::thread::scope(|s| {
        s.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                if lock(&heard).elapsed() > LONGEST {
                    hung.store(true, Ordering::Relaxed);
                    let _ = lock(&process).kill();
                    return;
                }
            }
        });
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            *lock(&heard) = Instant::now();
            let mut words = line.split(' ');
            let kind = words.next();
            if kind == Some("at") {
                active = words.next().and_then(|word| word.parse().ok());
            } else if kind == Some("made")
                && let (Some(n), Some(ms), Some(there)) = (words.next(), words.next(), words.next())
                && let (Ok(n), Ok(ms), Ok(result @ 0..=2)) = (n.parse(), ms.parse(), there.parse())
                && these.get(made) == Some(&n)
            {
                made += 1;
                active = None;
                each(n, ms, result);
            }
        }
        over.store(true, Ordering::Relaxed);
    });
    let status = lock(&process).wait();
    let well = status.as_ref().is_ok_and(|s| s.success());
    if made == these.len() {
        return (made, None);
    }
    let why = if hung.load(Ordering::Relaxed) {
        format!("hung for {} s", LONGEST.as_secs())
    } else if well {
        "worker did not report a result for every recipe".into()
    } else {
        status.map_or_else(|e| e.to_string(), |s| format!("{s}"))
    };
    (made, Some((active, why)))
}

/// What such a process does.
fn make(dir: &Path, these: &str) -> Result<()> {
    if std::env::var_os("VICTORY_WARM_PARENT").is_some_and(|v| v == "1") {
        // A stop or skip can terminate the warm coordinator during a driver
        // call. EOF on its pipe also stops a worker that cannot report back.
        std::thread::spawn(|| {
            let _ = std::io::stdin().read(&mut [0]);
            std::process::exit(1);
        });
    }
    let these: Vec<usize> = these.split(',').map(|n| n.parse().context("--these")).collect::<Result<_>>()?;
    let cfg = victory_core::Config::load()?;
    victory_hle::known_pipelines::use_translations(cfg.cache_subdir("shaders")?);
    known::use_library_for_warm(dir.to_path_buf());
    let mut previous_hits = 0;
    let mut out = std::io::stdout();
    known::make(dir, &these, |n, came| {
        let told = match came {
            None => writeln!(out, "at {n}"),
            Some((ms, there)) => {
                let hits = known::library_hits();
                let result = if hits > previous_hits { 2 } else { u8::from(there) };
                previous_hits = hits;
                writeln!(out, "made {n} {ms:.2} {result}")
            }
        };
        if told.and_then(|()| out.flush()).is_err() {
            // Whoever asked is gone.
            std::process::exit(1);
        }
    });
    // Without what a run's end does (nothing to save, the host's threads).
    let _ = out.flush();
    std::process::exit(0)
}
