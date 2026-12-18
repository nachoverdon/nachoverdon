use crate::config::Config;
use slp2svg::model::ModelOptions;
use slp2svg::replay::read_replay;
use slp2svg::svg::{render_match_svg, RenderOptions};
use slp2svg::util::find_slp_files;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct PendingFile {
    fingerprint: String,
    since: Instant,
}

struct ScannedFile {
    path: PathBuf,
    fingerprint: String,
    modified_ms: u128,
}

pub struct Watcher {
    config: Config,
    enabled: Arc<AtomicBool>,
    pending: HashMap<PathBuf, PendingFile>,
    handled: HashMap<PathBuf, String>,
    initialized: bool,
}

impl Watcher {
    pub fn new(config: Config, enabled: Arc<AtomicBool>) -> Self {
        Self {
            config,
            enabled,
            pending: HashMap::new(),
            handled: HashMap::new(),
            initialized: false,
        }
    }

    pub fn run_forever(mut self) {
        loop {
            if !self.enabled.load(Ordering::SeqCst) {
                sleep_ms(self.config.poll_ms);
                continue;
            }
            if let Err(error) = self.poll_once() {
                eprintln!("[watcher] Poll failed: {error}");
            }
            sleep_ms(self.config.poll_ms);
        }
    }

    pub fn poll_once(&mut self) -> Result<(), String> {
        let files = find_slp_files(&self.config.replays_dir, true)?;
        let present: HashSet<PathBuf> = files.iter().cloned().collect();
        self.pending.retain(|path, _| present.contains(path));
        self.handled.retain(|path, _| present.contains(path));

        let now = Instant::now();
        let mut scanned = Vec::with_capacity(files.len());
        for path in files {
            let metadata = match fs::metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            let size = metadata.len();
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let modified_ms = modified
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0);
            let fingerprint = format!("{size}:{modified_ms}");
            let pending = self
                .pending
                .entry(path.clone())
                .or_insert_with(|| PendingFile {
                    fingerprint: fingerprint.clone(),
                    since: now,
                });
            if pending.fingerprint != fingerprint {
                pending.fingerprint = fingerprint.clone();
                pending.since = now;
            }
            scanned.push(ScannedFile {
                path,
                fingerprint,
                modified_ms,
            });
        }
        scanned.sort_by(|a, b| {
            b.modified_ms
                .cmp(&a.modified_ms)
                .then_with(|| a.path.cmp(&b.path))
        });

        if !self.initialized {
            self.initialized = true;
            // On startup, mark the existing backlog handled and render the
            // newest complete replay that matches the account filter (skipping
            // e.g. a newer CPU/unmatched replay).
            if !scanned.is_empty() {
                for file in &scanned {
                    self.handled
                        .insert(file.path.clone(), file.fingerprint.clone());
                }
                println!(
                    "[watcher] Startup scan: {} existing replay file(s)",
                    scanned.len()
                );
                for file in &scanned {
                    match self.process_candidate(&file.path) {
                        Ok(true) => break,
                        Ok(false) => {}
                        Err(error) => {
                            eprintln!(
                                "[watcher] Failed to process {}: {error}",
                                file.path.display()
                            );
                        }
                    }
                }
            }
            return Ok(());
        }

        let candidates: Vec<(PathBuf, String)> = scanned
            .iter()
            .filter(|file| {
                self.handled.get(&file.path) != Some(&file.fingerprint)
                    && self
                        .pending
                        .get(&file.path)
                        .map(|pending| {
                            pending.fingerprint == file.fingerprint
                                && pending.since.elapsed().as_millis() as u64
                                    >= self.config.stability_ms
                        })
                        .unwrap_or(false)
            })
            .map(|file| (file.path.clone(), file.fingerprint.clone()))
            .collect();
        if candidates.is_empty() {
            return Ok(());
        }
        for (path, fingerprint) in &candidates {
            self.handled.insert(path.clone(), fingerprint.clone());
        }
        for (path, _) in &candidates {
            match self.process_candidate(path) {
                Ok(true) => break,
                Ok(false) => {}
                Err(error) => eprintln!("[watcher] Failed to process {}: {error}", path.display()),
            }
        }
        Ok(())
    }

    fn process_candidate(&self, path: &Path) -> Result<bool, String> {
        let model = match read_replay(path, &ModelOptions::default()) {
            Ok(model) => model,
            Err(error) => {
                println!("[watcher] Skipping {}: {error}", path.display());
                return Ok(false);
            }
        };
        if model.game_end.is_none() {
            println!(
                "[watcher] Skipping {}: replay has no Game End event",
                path.display()
            );
            return Ok(false);
        }
        if !self.config.accounts.is_empty() {
            let matches = model.players.iter().any(|player| {
                player
                    .connect_code
                    .as_deref()
                    .map(|code| {
                        self.config
                            .accounts
                            .iter()
                            .any(|account| account.eq_ignore_ascii_case(code))
                    })
                    .unwrap_or(false)
            });
            if !matches {
                let available = model
                    .players
                    .iter()
                    .filter_map(|player| player.connect_code.as_deref())
                    .collect::<Vec<_>>()
                    .join(", ");
                println!(
                    "[watcher] Skipping {}: no player matches SLIPPI_ACCOUNTS ({}); found: {}",
                    path.display(),
                    self.config.accounts.join(", "),
                    if available.is_empty() {
                        "none".to_string()
                    } else {
                        available
                    }
                );
                return Ok(false);
            }
        }

        let svg = render_match_svg(&model, &RenderOptions::default());
        let output = self.config.svg_path();
        if fs::read(&output).ok().as_deref() == Some(svg.as_bytes()) {
            println!(
                "[watcher] {} is already up to date for {}",
                output.display(),
                path.display()
            );
            return Ok(true);
        }
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let file_name = output
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "last_match.svg".to_string());
        let temp = output.with_file_name(format!(".{file_name}.tmp-{}", std::process::id()));
        fs::write(&temp, svg.as_bytes()).map_err(|err| err.to_string())?;
        fs::rename(&temp, &output).map_err(|err| err.to_string())?;
        let matchup = model
            .players
            .iter()
            .map(|player| format!("{} ({})", player.name, player.character))
            .collect::<Vec<_>>()
            .join(" vs ");
        println!(
            "[watcher] Rendered {} -> {} | {} | {}",
            path.display(),
            output.display(),
            matchup,
            model.stage.name
        );

        if self.config.git_enabled {
            if let Err(error) = self.commit_and_push() {
                eprintln!("[watcher] Git update failed: {error}");
            }
        }
        Ok(true)
    }

    fn commit_and_push(&self) -> Result<(), String> {
        let repo = &self.config.repo_path;
        let svg_file = self.config.svg_file.to_string_lossy().into_owned();
        run_git(repo, &["add", "--", &svg_file])?;
        let staged = run_git(repo, &["diff", "--cached", "--name-only", "--", &svg_file])?;
        if staged.trim().is_empty() {
            return Ok(());
        }
        run_git(
            repo,
            &["commit", "-m", "Update latest match SVG", "--", &svg_file],
        )?;
        if self.config.git_push {
            if let Err(error) = run_git(repo, &["push"]) {
                eprintln!("[watcher] Warning: git push failed: {error}");
            } else {
                println!("[watcher] Committed and pushed {svg_file}");
            }
        } else {
            println!("[watcher] Committed {svg_file} (push disabled)");
        }
        Ok(())
    }
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output: Output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|err| format!("failed to run git: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            }
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn sleep_ms(ms: u64) {
    if ms > 0 {
        thread::sleep(Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_changes_when_output_matches() {
        let dir =
            std::env::temp_dir().join(format!("nachoverdon-watcher-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let state = dir.join("enabled");
        let config = Config {
            replays_dir: dir.clone(),
            repo_path: dir.clone(),
            svg_file: PathBuf::from("last_match.svg"),
            accounts: vec![],
            poll_ms: 50,
            stability_ms: 0,
            git_enabled: false,
            git_push: false,
            state_file: state,
            tray_enabled: false,
        };
        let replay = Path::new("../SLP2SVG/test/fod_drmario_fox.slp");
        if replay.exists() {
            let enabled = Arc::new(AtomicBool::new(true));
            let watcher = Watcher::new(config, enabled);
            assert!(watcher.process_candidate(replay).unwrap());
            let svg = fs::read_to_string(dir.join("last_match.svg")).unwrap();
            assert!(svg.contains("<svg "));
            assert!(watcher.process_candidate(replay).unwrap());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
