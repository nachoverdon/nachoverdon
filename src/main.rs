mod config;
mod tray;
mod watcher;

use config::{load_enabled, Config};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tray::spawn_tray;
use watcher::Watcher;

fn main() {
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("[watcher] Configuration error: {error}");
            std::process::exit(1);
        }
    };
    let enabled = Arc::new(AtomicBool::new(load_enabled(&config.state_file)));
    println!(
        "[watcher] Watching {} for Slippi replays",
        config.replays_dir.display()
    );
    println!(
        "[watcher] Profile repo: {} · output: {} · status: {}",
        config.repo_path.display(),
        config.svg_file.display(),
        if enabled.load(std::sync::atomic::Ordering::SeqCst) {
            "enabled"
        } else {
            "disabled (toggle it in the tray menu)"
        }
    );
    if config.git_enabled {
        println!(
            "[watcher] Git updates: {}",
            if config.git_push {
                "commit + push"
            } else {
                "commit only"
            }
        );
    } else {
        println!("[watcher] Git updates disabled");
    }

    let _tray = if config.tray_enabled {
        spawn_tray(enabled.clone(), config.state_file.clone())
    } else {
        None
    };

    Watcher::new(config, enabled).run_forever();
}
