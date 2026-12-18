use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Config {
    pub replays_dir: PathBuf,
    pub repo_path: PathBuf,
    pub svg_file: PathBuf,
    pub accounts: Vec<String>,
    pub poll_ms: u64,
    pub stability_ms: u64,
    pub git_enabled: bool,
    pub git_push: bool,
    pub state_file: PathBuf,
    pub tray_enabled: bool,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        // Load .env from the working directory first, then fall back to the
        // repository checkout this binary was built from (useful for
        // autostart launchers that do not set a working directory).
        let mut dotenv = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".env"))
            .map(|contents| parse_dotenv(&contents))
            .unwrap_or_default();
        if let Ok(contents) = fs::read_to_string(".env") {
            dotenv.extend(parse_dotenv(&contents));
        }
        let get = |key: &str| {
            env::var(key)
                .ok()
                .filter(|value| !value.is_empty())
                .or_else(|| dotenv.get(key).cloned().filter(|value| !value.is_empty()))
        };

        let replays = get("SLIPPI_REPLAYS").ok_or_else(|| {
            "SLIPPI_REPLAYS is not set (set it in .env or the environment)".to_string()
        })?;
        let cwd =
            env::current_dir().map_err(|err| format!("Unable to read current directory: {err}"))?;
        let replays_dir = resolve_path(&cwd, &replays);
        if !replays_dir.is_dir() {
            return Err(format!(
                "SLIPPI_REPLAYS is not a directory: {}",
                replays_dir.display()
            ));
        }

        let repo_path = resolve_path(
            &cwd,
            &get("GH_REPO_PATH").unwrap_or_else(|| cwd.to_string_lossy().into_owned()),
        );
        if !repo_path.is_dir() {
            return Err(format!(
                "GH_REPO_PATH is not a directory: {}",
                repo_path.display()
            ));
        }

        let svg_file =
            PathBuf::from(get("SVG_FILE").unwrap_or_else(|| "last_match.svg".to_string()));
        if svg_file.is_absolute()
            || svg_file
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err("SVG_FILE must be a relative path inside GH_REPO_PATH".to_string());
        }

        let accounts = get("SLIPPI_ACCOUNTS")
            .map(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let poll_ms = parse_u64(&get, "POLL_MS", 1000, 50)?;
        let stability_ms = parse_u64(&get, "STABILITY_MS", 4000, 0)?;
        let git_enabled = parse_bool(&get, "WATCHER_GIT", true);
        let git_push = git_enabled && parse_bool(&get, "WATCHER_PUSH", true);
        let tray_enabled = parse_bool(&get, "WATCHER_TRAY", true);

        let state_file = if let Some(path) = get("WATCHER_STATE_FILE") {
            resolve_path(&cwd, &path)
        } else {
            let state_root = get("XDG_STATE_HOME")
                .map(|path| resolve_path(&cwd, &path))
                .or_else(|| {
                    get("HOME").map(|home| resolve_path(&cwd, &home).join(".local").join("state"))
                })
                .unwrap_or_else(|| cwd.clone());
            state_root.join("nachoverdon-watcher").join("enabled")
        };

        Ok(Self {
            replays_dir,
            repo_path,
            svg_file,
            accounts,
            poll_ms,
            stability_ms,
            git_enabled,
            git_push,
            state_file,
            tray_enabled,
        })
    }

    pub fn svg_path(&self) -> PathBuf {
        self.repo_path.join(&self.svg_file)
    }
}

fn resolve_path(cwd: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    }
}

fn parse_dotenv(contents: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let value = value.trim();
        let value = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        values.insert(key.to_string(), value.to_string());
    }
    values
}

fn parse_u64<F>(get: &F, key: &str, default: u64, min: u64) -> Result<u64, String>
where
    F: Fn(&str) -> Option<String>,
{
    let Some(raw) = get(key) else {
        return Ok(default);
    };
    let value: u64 = raw
        .trim()
        .parse()
        .map_err(|_| format!("{key} must be an integer, got \"{raw}\""))?;
    if value < min {
        return Err(format!("{key} must be >= {min}, got {value}"));
    }
    Ok(value)
}

fn parse_bool<F>(get: &F, key: &str, default: bool) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    match get(key).map(|value| value.trim().to_ascii_lowercase()) {
        Some(value) if matches!(value.as_str(), "1" | "true" | "yes" | "on") => true,
        Some(value) if matches!(value.as_str(), "0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

pub fn load_enabled(state_file: &Path) -> bool {
    match fs::read_to_string(state_file) {
        Ok(contents) => !contents.trim().eq_ignore_ascii_case("false"),
        Err(_) => true,
    }
}

pub fn save_enabled(state_file: &Path, enabled: bool) -> Result<(), String> {
    if let Some(parent) = state_file.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    fs::write(state_file, if enabled { "true\n" } else { "false\n" }).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dotenv_values() {
        let values = parse_dotenv(
            "# comment\nSLIPPI_REPLAYS=\"/tmp/replays\"\nexport WATCHER_GIT='0'\nPOLL_MS=50\n",
        );
        assert_eq!(values.get("SLIPPI_REPLAYS").unwrap(), "/tmp/replays");
        assert_eq!(values.get("WATCHER_GIT").unwrap(), "0");
        assert_eq!(values.get("POLL_MS").unwrap(), "50");
    }

    #[test]
    fn enabled_state_round_trips() {
        let dir =
            std::env::temp_dir().join(format!("nachoverdon-config-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let state = dir.join("enabled");
        assert!(load_enabled(&state));
        save_enabled(&state, false).unwrap();
        assert!(!load_enabled(&state));
        save_enabled(&state, true).unwrap();
        assert!(load_enabled(&state));
        let _ = fs::remove_dir_all(&dir);
    }
}
