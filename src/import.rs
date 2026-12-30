//! Mass game import (#13, #17, #45). No egui here: the wizard lives in
//! `import_view.rs`.
//!
//! Two sources, both read from local files only (no network, no API keys, and
//! nothing watches other programs; see the "manual-first" decision):
//!
//! * **Steam**: reads Steam's own library files. `steamapps/libraryfolders.vdf`
//!   lists every library folder, and each one has an `appmanifest_<appid>.acf`
//!   per *installed* game with its name and install folder. Games you own but
//!   haven't installed aren't in those files (that needs the Steam Web API,
//!   left for later). Optionally the earlier playtime is read from
//!   `userdata/<account>/config/localconfig.vdf`, which Steam keeps for every
//!   game you've played on this PC.
//! * **Folder**: a folder the user picks. Either each subfolder is a game (a
//!   typical "Games" folder; the main `.exe` is guessed), or each file with
//!   given extensions is a game (ROMs/disc images for emulators, e.g. Dolphin
//!   `.rvz`/`.iso` or Switch `.nsp`/`.xci`, opened with their default program).
//!
//! Both produce [`Candidate`]s, which the user reviews before anything is saved.
//! A Steam game gets its app id stored as `STEAM_APP_ID` metadata (#34), and the
//! fields that follow from it are filled in automatically: a `steam://rungameid`
//! launch command and a store page link.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::game_listing::{GameId, GameListing, GameMetadata, WebLink};

/// Platform name given to games imported from Steam.
pub const STEAM_PLATFORM: &str = "Steam";
/// Default platform name for games found in a folder (the README's suggested name).
pub const LOCAL_PLATFORM: &str = "Installed locally";
/// Extensions offered by default in "each file is a game" mode.
pub const DEFAULT_ROM_EXTENSIONS: &str = "iso, rvz, wbfs, gcm, nsp, xci, nro";

/// Steam app ids that are tools or runtimes rather than games. Steam installs
/// these on its own, so they'd only clutter the import list.
const STEAM_NON_GAMES: &[u32] = &[
    228980,  // Steamworks Common Redistributables
    250820,  // SteamVR
    1070560, // Steam Linux Runtime
    1391110, // Steam Linux Runtime - Soldier
    1628350, // Steam Linux Runtime - Sniper
    1493710, // Proton Experimental
    1826330, // Proton EasyAntiCheat Runtime
    961940,  // Proton 3.16
    1054830, // Proton 5.0
    1245040, // Proton 5.13
    1420170, // Proton 6.3
    1887720, // Proton 7.0
    2348590, // Proton 8.0
    2805730, // Proton 9.0
];

// --------------------------------------------------------------------------
// Candidates
// --------------------------------------------------------------------------

/// One game found by a scan, as shown in the review list. Everything is
/// editable there before importing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Ticked in the review list. Off for games that look already imported.
    pub selected: bool,
    pub title: String,
    pub launch_command: String,
    pub platform: String,
    pub steam_app_id: Option<u32>,
    /// Minutes played according to the source (Steam only), used as the game's
    /// "earlier playtime" if the user opts in.
    pub playtime_minutes: Option<u64>,
    /// Where it was found, shown on hover.
    pub source_path: PathBuf,
    /// Why it's unticked, when it looks like a game already in the library.
    pub duplicate_of: Option<String>,
}

impl Candidate {
    fn new(title: String, launch_command: String, platform: &str, source_path: PathBuf) -> Self {
        Self {
            selected: true,
            title,
            launch_command,
            platform: platform.to_owned(),
            steam_app_id: None,
            playtime_minutes: None,
            source_path,
            duplicate_of: None,
        }
    }

    /// The game to save. `with_playtime` copies the source's playtime into the
    /// game's earlier playtime (`TIME_PLAYED`).
    pub fn to_listing(&self, with_playtime: bool) -> GameListing {
        let mut game = GameListing::from_title(self.title.clone());
        if !self.platform.trim().is_empty() {
            game.platforms.push(self.platform.clone());
        }
        if !self.launch_command.trim().is_empty() {
            game.metadata.push(GameMetadata::LaunchCommand(
                None,
                self.launch_command.clone(),
            ));
        }
        if let Some(app_id) = self.steam_app_id {
            game.metadata.push(GameMetadata::SteamAppId(None, app_id));
            game.metadata.push(GameMetadata::WebsiteLink(
                None,
                WebLink {
                    name: "Steam store".into(),
                    url: steam_store_url(app_id),
                },
            ));
        }
        if with_playtime && let Some(minutes) = self.playtime_minutes.filter(|m| *m > 0) {
            game.metadata.push(GameMetadata::TimePlayed(None, minutes));
        }
        game.tidy();
        game
    }
}

pub fn steam_launch_command(app_id: u32) -> String {
    format!("steam://rungameid/{app_id}")
}

pub fn steam_store_url(app_id: u32) -> String {
    format!("https://store.steampowered.com/app/{app_id}")
}

/// Unticks candidates that look like games already in the library: same Steam
/// app id, same launch command, or same title (ignoring case and spacing).
/// Also unticks repeats within the scan itself.
pub fn mark_duplicates(candidates: &mut [Candidate], games: &HashMap<GameId, GameListing>) {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let mut titles: HashMap<String, String> = HashMap::new();
    let mut commands: HashMap<String, String> = HashMap::new();
    let mut app_ids: HashMap<u32, String> = HashMap::new();
    for game in games.values() {
        titles.insert(norm(&game.title), game.title.clone());
        if let Some(c) = game.launch_command() {
            commands.insert(norm(c), game.title.clone());
        }
        if let Some(id) = game.steam_app_id() {
            app_ids.insert(id, game.title.clone());
        }
    }
    for c in candidates.iter_mut() {
        let found = c
            .steam_app_id
            .and_then(|id| app_ids.get(&id))
            .or_else(|| {
                (!c.launch_command.is_empty())
                    .then(|| commands.get(&norm(&c.launch_command)))
                    .flatten()
            })
            .or_else(|| titles.get(&norm(&c.title)))
            .cloned();
        if let Some(existing) = found {
            c.selected = false;
            c.duplicate_of = Some(existing);
        } else {
            // Later candidates with the same title count as repeats of this one.
            titles.insert(norm(&c.title), c.title.clone());
            if let Some(id) = c.steam_app_id {
                app_ids.insert(id, c.title.clone());
            }
        }
    }
}

// --------------------------------------------------------------------------
// Steam
// --------------------------------------------------------------------------

/// Where Steam is usually installed. The wizard tries these first; the user can
/// type another path.
pub fn default_steam_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(dir) = std::env::var_os(var) {
                paths.push(PathBuf::from(dir).join("Steam"));
            }
        }
    } else if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        paths.push(home.join(".steam/steam"));
        paths.push(home.join(".local/share/Steam"));
        paths.push(home.join("Library/Application Support/Steam"));
    }
    paths
}

/// The first default path that looks like a Steam install.
pub fn find_steam() -> Option<PathBuf> {
    default_steam_paths()
        .into_iter()
        .find(|p| p.join("steamapps").is_dir())
}

/// Every installed Steam game, sorted by title.
pub fn scan_steam(steam_root: &Path) -> Result<Vec<Candidate>, String> {
    let steamapps = steam_root.join("steamapps");
    if !steamapps.is_dir() {
        return Err(format!(
            "{} doesn't look like a Steam folder (no steamapps folder).",
            steam_root.display()
        ));
    }
    // The main folder is always a library, even if libraryfolders.vdf is missing.
    let mut libraries = vec![steamapps.clone()];
    if let Ok(text) = fs::read_to_string(steamapps.join("libraryfolders.vdf")) {
        let vdf = Vdf::parse(&text);
        if let Some(Vdf::Map(folders)) = vdf.get("libraryfolders") {
            for (_, folder) in folders {
                if let Some(path) = folder.get("path").and_then(Vdf::as_str) {
                    let lib = PathBuf::from(path).join("steamapps");
                    if !libraries.iter().any(|l| same_path(l, &lib)) {
                        libraries.push(lib);
                    }
                }
            }
        }
    }

    let playtimes = steam_playtimes(steam_root);
    let mut found: Vec<Candidate> = Vec::new();
    for lib in libraries {
        let Ok(entries) = fs::read_dir(&lib) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let Some(c) = parse_app_manifest(&text, &lib) else {
                continue;
            };
            if found.iter().any(|f| f.steam_app_id == c.steam_app_id) {
                continue;
            }
            found.push(Candidate {
                playtime_minutes: c.steam_app_id.and_then(|id| playtimes.get(&id).copied()),
                ..c
            });
        }
    }
    found.sort_by_key(|c| c.title.to_lowercase());
    Ok(found)
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase().replace('/', "\\")
        == b.to_string_lossy().to_lowercase().replace('/', "\\")
}

/// A candidate from one `appmanifest_*.acf`, or `None` for tools/runtimes and
/// unreadable files.
fn parse_app_manifest(text: &str, library: &Path) -> Option<Candidate> {
    let vdf = Vdf::parse(text);
    let state = vdf.get("AppState")?;
    let app_id: u32 = state.get("appid")?.as_str()?.parse().ok()?;
    if STEAM_NON_GAMES.contains(&app_id) {
        return None;
    }
    let name = state.get("name")?.as_str()?.trim();
    // Some redistributables have no proper name, or are named like this.
    if name.is_empty() || name.to_lowercase().contains("redistributable") {
        return None;
    }
    let install_dir = state
        .get("installdir")
        .and_then(Vdf::as_str)
        .unwrap_or_default();
    let mut c = Candidate::new(
        name.to_owned(),
        steam_launch_command(app_id),
        STEAM_PLATFORM,
        library.join("common").join(install_dir),
    );
    c.steam_app_id = Some(app_id);
    // Soundtracks are installed like games; listed, but unticked.
    let lower = name.to_lowercase();
    if lower.contains("soundtrack") || lower.ends_with(" ost") {
        c.selected = false;
    }
    Some(c)
}

/// Minutes played per app id, from every account's `localconfig.vdf`. Empty if
/// none can be read (it's optional information).
pub fn steam_playtimes(steam_root: &Path) -> HashMap<u32, u64> {
    let mut playtimes = HashMap::new();
    let Ok(users) = fs::read_dir(steam_root.join("userdata")) else {
        return playtimes;
    };
    for user in users.flatten() {
        let path = user.path().join("config").join("localconfig.vdf");
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for (app_id, minutes) in parse_localconfig_playtimes(&text) {
            // Several accounts on one PC: keep the largest.
            let entry = playtimes.entry(app_id).or_insert(0);
            *entry = (*entry).max(minutes);
        }
    }
    playtimes
}

/// `UserLocalConfigStore > Software > Valve > Steam > apps > <appid> > Playtime`
/// (minutes). Key case varies between Steam versions, so lookups ignore case.
fn parse_localconfig_playtimes(text: &str) -> Vec<(u32, u64)> {
    let vdf = Vdf::parse(text);
    let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
        .iter()
        .try_fold(&vdf, |node, key| node.get(key));
    let Some(Vdf::Map(apps)) = apps else {
        return Vec::new();
    };
    apps.iter()
        .filter_map(|(id, app)| {
            let minutes = app.get("Playtime")?.as_str()?.parse().ok()?;
            Some((id.parse().ok()?, minutes))
        })
        .collect()
}

/// A parsed Valve KeyValues ("VDF") text file: quoted keys whose values are
/// either quoted strings or `{ … }` blocks. Comments (`//`) are skipped and
/// `[$WIN32]`-style conditions are ignored. Malformed input never panics; it
/// just yields whatever could be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Vdf {
    Str(String),
    Map(Vec<(String, Vdf)>),
}

impl Vdf {
    pub fn parse(text: &str) -> Vdf {
        let mut tokens = tokenize(text).into_iter().peekable();
        Vdf::Map(parse_block(&mut tokens))
    }

    /// The value under `key` (ignoring case), if this is a block.
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Vdf::Str(_) => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Vdf::Str(s) => Some(s),
            Vdf::Map(_) => None,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open,
    Close,
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => {}
                        },
                        c => s.push(c),
                    }
                }
                tokens.push(Token::Text(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '[' => {
                // A platform condition such as [$WIN32]: skipped.
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                // Unquoted token.
                let mut s = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                tokens.push(Token::Text(s));
            }
        }
    }
    tokens
}

fn parse_block(tokens: &mut std::iter::Peekable<std::vec::IntoIter<Token>>) -> Vec<(String, Vdf)> {
    let mut items = Vec::new();
    while let Some(token) = tokens.next() {
        match token {
            Token::Close => break,
            Token::Open => {
                // A block without a key: skip it.
                parse_block(tokens);
            }
            Token::Text(key) => match tokens.next() {
                Some(Token::Text(value)) => items.push((key, Vdf::Str(value))),
                Some(Token::Open) => items.push((key, Vdf::Map(parse_block(tokens)))),
                Some(Token::Close) | None => break,
            },
        }
    }
    items
}

// --------------------------------------------------------------------------
// Folder scan
// --------------------------------------------------------------------------

/// How a folder scan turns what it finds into games.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FolderMode {
    /// Each subfolder is one game; its main `.exe` becomes the launch command.
    #[default]
    Subfolders,
    /// Each file with one of the given extensions is one game (e.g. ROMs).
    Files,
}

/// Scans `folder` (not recursively, except that subfolders are searched for
/// their `.exe`). `extensions` is a comma/space separated list, used in
/// [`FolderMode::Files`] mode. Results are sorted by title.
pub fn scan_folder(
    folder: &Path,
    mode: FolderMode,
    extensions: &str,
    platform: &str,
) -> Result<Vec<Candidate>, String> {
    let entries =
        fs::read_dir(folder).map_err(|e| format!("Could not open {}: {e}", folder.display()))?;
    let wanted: Vec<String> = extensions
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        match mode {
            FolderMode::Subfolders if path.is_dir() => {
                if name.starts_with('.') || name.starts_with('$') {
                    continue;
                }
                let exe = main_executable(&path, &name);
                let command = exe
                    .map(|e| e.to_string_lossy().into_owned())
                    .unwrap_or_default();
                found.push(Candidate::new(clean_title(&name), command, platform, path));
            }
            FolderMode::Files if path.is_file() => {
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if !wanted.contains(&ext) {
                    continue;
                }
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or(name);
                let command = path.to_string_lossy().into_owned();
                found.push(Candidate::new(clean_title(&stem), command, platform, path));
            }
            _ => {}
        }
    }
    found.sort_by_key(|c| c.title.to_lowercase());
    Ok(found)
}

/// Names of executables that are never the game itself.
fn is_helper_exe(file_name: &str) -> bool {
    const HELPERS: &[&str] = &[
        "unins",
        "uninstall",
        "setup",
        "install",
        "crash",
        "report",
        "launcherhelper",
        "redist",
        "vcredist",
        "dxsetup",
        "dotnet",
        "update",
        "patch",
        "config",
        "settings",
        "unitycrashhandler",
        "ue4prereq",
        "easyanticheat",
        "notification_helper",
        "cefprocess",
        "helper",
    ];
    let lower = file_name.to_lowercase();
    HELPERS.iter().any(|h| lower.contains(h))
}

/// Guesses a game folder's main `.exe`: searched up to two levels deep,
/// skipping installers and helpers. Prefers one whose name resembles the
/// folder's, then the shallowest, then the largest.
pub fn main_executable(folder: &Path, folder_name: &str) -> Option<PathBuf> {
    let mut exes: Vec<(PathBuf, usize, u64)> = Vec::new();
    collect_exes(folder, 0, &mut exes);
    let key = simplify(folder_name);
    exes.into_iter()
        .filter(|(p, _, _)| {
            p.file_name()
                .is_some_and(|n| !is_helper_exe(&n.to_string_lossy()))
        })
        .max_by_key(|(p, depth, size)| {
            let stem = p
                .file_stem()
                .map(|s| simplify(&s.to_string_lossy()))
                .unwrap_or_default();
            let resembles =
                !stem.is_empty() && !key.is_empty() && (key.contains(&stem) || stem.contains(&key));
            (resembles, std::cmp::Reverse(*depth), *size)
        })
        .map(|(p, _, _)| p)
}

fn collect_exes(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, usize, u64)>) {
    const MAX_DEPTH: usize = 2;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                collect_exes(&path, depth + 1, out);
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            out.push((path, depth, meta.len()));
        }
    }
}

/// Lowercase letters and digits only, for loose name comparisons.
fn simplify(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase()
}

/// Turns a folder or file name into a readable title: `_` and `.` become spaces,
/// bracketed tags like `(USA)` or `[v1.0]` and trailing version numbers are
/// removed. Falls back to the original name if nothing is left.
pub fn clean_title(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in name.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '_' | '.' if depth == 0 => out.push(' '),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let mut words: Vec<&str> = out.split_whitespace().collect();
    // Drop trailing version-like words: v1, v1 2 3, 1.0 (already split on '.').
    while let Some(last) = words.last() {
        let is_version = last
            .strip_prefix(['v', 'V'])
            .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
            || (words.len() > 1
                && last.chars().all(|c| c.is_ascii_digit())
                && words.iter().any(|w| w.starts_with(['v', 'V'])));
        if is_version && words.len() > 1 {
            words.pop();
        } else {
            break;
        }
    }
    let title = words
        .join(" ")
        .trim_matches(|c: char| c == '-' || c.is_whitespace())
        .to_owned();
    if title.is_empty() {
        name.trim().to_owned()
    } else {
        title
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vdf() {
        let text = r#"
            "libraryfolders"
            {
                // a comment
                "0"
                {
                    "path"   "C:\\Program Files (x86)\\Steam"
                    "apps" { "620" "123" }
                }
                "1" { "path" "D:\\SteamLibrary" }
            }"#;
        let vdf = Vdf::parse(text);
        let folders = vdf.get("libraryfolders").unwrap();
        assert_eq!(
            folders.get("0").unwrap().get("PATH").unwrap().as_str(),
            Some(r"C:\Program Files (x86)\Steam")
        );
        assert_eq!(
            folders.get("1").unwrap().get("path").unwrap().as_str(),
            Some(r"D:\SteamLibrary")
        );
        assert_eq!(
            folders
                .get("0")
                .unwrap()
                .get("apps")
                .unwrap()
                .get("620")
                .unwrap()
                .as_str(),
            Some("123")
        );
    }

    #[test]
    fn malformed_vdf_does_not_panic() {
        for text in [
            "",
            "{",
            "}",
            "\"a\"",
            "\"a\" {",
            "\"unterminated",
            "\"a\" \"b\" } } \"c\"",
        ] {
            let _ = Vdf::parse(text);
        }
    }

    #[test]
    fn reads_app_manifest_and_skips_tools() {
        let manifest = r#""AppState" { "appid" "620" "name" "Portal 2" "installdir" "Portal 2" }"#;
        let c = parse_app_manifest(manifest, Path::new("D:/lib/steamapps")).unwrap();
        assert_eq!(c.title, "Portal 2");
        assert_eq!(c.steam_app_id, Some(620));
        assert_eq!(c.launch_command, "steam://rungameid/620");
        assert_eq!(c.platform, STEAM_PLATFORM);

        let tool = r#""AppState" { "appid" "228980" "name" "Steamworks Common Redistributables" }"#;
        assert_eq!(parse_app_manifest(tool, Path::new("x")), None);
    }

    #[test]
    fn reads_localconfig_playtime() {
        let text = r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" {
            "620" { "LastPlayed" "1700000000" "Playtime" "125" }
            "730" { "LastPlayed" "1700000000" }
        } } } } }"#;
        assert_eq!(parse_localconfig_playtimes(text), vec![(620, 125)]);
    }

    #[test]
    fn steam_candidate_fills_fields_from_app_id() {
        let mut c = Candidate::new(
            "Portal 2".into(),
            steam_launch_command(620),
            STEAM_PLATFORM,
            PathBuf::new(),
        );
        c.steam_app_id = Some(620);
        c.playtime_minutes = Some(90);
        let game = c.to_listing(true);
        assert_eq!(game.steam_app_id(), Some(620));
        assert_eq!(game.launch_command(), Some("steam://rungameid/620"));
        assert_eq!(game.playtime_minutes(), Some(90));
        assert_eq!(game.platforms, vec!["Steam"]);
        assert!(game.metadata.iter().any(
            |m| matches!(m, GameMetadata::WebsiteLink(_, l) if l.url == steam_store_url(620))
        ));
        assert_eq!(
            c.to_listing(false).playtime_minutes(),
            None,
            "playtime is opt-in"
        );
    }

    #[test]
    fn cleans_titles() {
        assert_eq!(clean_title("Hollow_Knight"), "Hollow Knight");
        assert_eq!(
            clean_title("Super Mario Sunshine (USA)"),
            "Super Mario Sunshine"
        );
        assert_eq!(clean_title("Celeste [GOG] v1.4.0.0"), "Celeste");
        assert_eq!(clean_title("Outer.Wilds"), "Outer Wilds");
        assert_eq!(
            clean_title("Portal 2"),
            "Portal 2",
            "a number that's part of the title stays"
        );
        assert_eq!(clean_title("(odd)"), "(odd)");
    }

    #[test]
    fn marks_duplicates() {
        let mut games = HashMap::new();
        let mut owned = GameListing::from_title("Portal 2".into());
        owned.metadata.push(GameMetadata::SteamAppId(Some(1), 620));
        games.insert(1, owned);
        games.insert(2, GameListing::from_title("Celeste".into()));
        let mut steam = Candidate::new(
            "Portal 2 (renamed)".into(),
            String::new(),
            STEAM_PLATFORM,
            PathBuf::new(),
        );
        steam.steam_app_id = Some(620);
        let mut list = vec![
            steam,
            Candidate::new(
                "celeste".into(),
                String::new(),
                LOCAL_PLATFORM,
                PathBuf::new(),
            ),
            Candidate::new(
                "Hades".into(),
                String::new(),
                LOCAL_PLATFORM,
                PathBuf::new(),
            ),
            Candidate::new(
                "HADES".into(),
                String::new(),
                LOCAL_PLATFORM,
                PathBuf::new(),
            ),
        ];
        mark_duplicates(&mut list, &games);
        let selected: Vec<bool> = list.iter().map(|c| c.selected).collect();
        assert_eq!(selected, vec![false, false, true, false]);
        assert_eq!(list[0].duplicate_of.as_deref(), Some("Portal 2"));
    }

    /// Reads the real Steam install on this PC (read-only). Run by hand with
    /// `cargo test scans_this_pcs_steam -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn scans_this_pcs_steam() {
        let root = find_steam().expect("no Steam install found");
        for c in scan_steam(&root).unwrap() {
            println!(
                "{:>8?}  {:<40} {:?} min  {}",
                c.steam_app_id,
                c.title,
                c.playtime_minutes,
                c.source_path.display()
            );
        }
    }

    #[test]
    fn scans_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Hollow_Knight");
        fs::create_dir_all(game.join("bin")).unwrap();
        fs::write(game.join("unins000.exe"), vec![0; 50]).unwrap();
        fs::write(game.join("bin").join("hollow_knight.exe"), vec![0; 10]).unwrap();
        fs::write(game.join("big_tool.exe"), vec![0; 100]).unwrap();
        fs::write(dir.path().join("Mario Kart (USA).iso"), b"x").unwrap();
        fs::write(dir.path().join("readme.txt"), b"x").unwrap();

        let games = scan_folder(dir.path(), FolderMode::Subfolders, "", LOCAL_PLATFORM).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Hollow Knight");
        assert!(
            games[0].launch_command.ends_with("hollow_knight.exe"),
            "the exe named like the folder wins"
        );

        let roms = scan_folder(dir.path(), FolderMode::Files, ".ISO, rvz", "Dolphin").unwrap();
        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].title, "Mario Kart");
        assert_eq!(roms[0].platform, "Dolphin");
    }
}
