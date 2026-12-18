use crate::config::save_enabled;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{MenuItem, ToolTip, Tray};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct WatcherTray {
    pub enabled: Arc<AtomicBool>,
    pub state_file: PathBuf,
}

impl Tray for WatcherTray {
    // A single click opens the menu, making the Enabled toggle reachable from
    // Omarchy's tray as well as from a right click.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "nachoverdon-slp2svg-watcher".to_string()
    }

    fn title(&self) -> String {
        "SLP2SVG Watcher".to_string()
    }

    fn icon_name(&self) -> String {
        if self.enabled.load(Ordering::SeqCst) {
            "media-playback-start-symbolic".to_string()
        } else {
            "media-playback-pause-symbolic".to_string()
        }
    }

    fn tool_tip(&self) -> ToolTip {
        let enabled = self.enabled.load(Ordering::SeqCst);
        ToolTip {
            icon_name: self.icon_name(),
            title: "SLP2SVG Watcher".to_string(),
            description: if enabled {
                "Enabled · watching Slippi replays and updating last_match.svg".to_string()
            } else {
                "Disabled · click to open the menu and re-enable".to_string()
            },
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let enabled = self.enabled.load(Ordering::SeqCst);
        vec![
            CheckmarkItem {
                label: "Enabled".to_string(),
                checked: enabled,
                activate: Box::new(|this: &mut Self| {
                    let new_value = !this.enabled.load(Ordering::SeqCst);
                    this.enabled.store(new_value, Ordering::SeqCst);
                    if let Err(error) = save_enabled(&this.state_file, new_value) {
                        eprintln!("[watcher] Failed to save tray state: {error}");
                    }
                    println!(
                        "[watcher] {} via tray",
                        if new_value { "Enabled" } else { "Disabled" }
                    );
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".to_string(),
                icon_name: "application-exit".to_string(),
                activate: Box::new(|_| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn_tray(enabled: Arc<AtomicBool>, state_file: PathBuf) -> Option<Handle<WatcherTray>> {
    let tray = WatcherTray {
        enabled,
        state_file,
    };
    match tray.assume_sni_available(true).spawn() {
        Ok(handle) => Some(handle),
        Err(error) => {
            eprintln!("[watcher] Tray icon unavailable: {error}");
            None
        }
    }
}
