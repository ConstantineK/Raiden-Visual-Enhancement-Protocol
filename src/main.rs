use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use eframe::egui;
use serde::{Deserialize, Serialize};

// ── Constants ─────────────────────────────────────────────────────────────────

const GAME_EXE: &str = "METAL GEAR RISING REVENGEANCE.exe";
const STEAM_SUBDIR: &str = r"steamapps\common\METAL GEAR RISING REVENGEANCE";
const DERIVED_HEIGHT_SCALE: f32 = -0.009_722_22_f32;
const ORIGINAL_SLOT_WIDTH: i32 = 800;
const ORIGINAL_SLOT_HEIGHT: i32 = 600;

#[derive(Clone)]
enum StartupNotice {
    None,
    DownloadMarkerRemoved,
    DownloadMarkerRemoveFailed(String),
}

impl StartupNotice {
    fn status(&self) -> (String, bool) {
        match self {
            StartupNotice::None => ("Ready.".into(), true),
            StartupNotice::DownloadMarkerRemoved => (
                "Removed Windows download marker for future launches.".into(),
                true,
            ),
            StartupNotice::DownloadMarkerRemoveFailed(e) => (
                format!("Could not remove Windows download marker: {e}"),
                false,
            ),
        }
    }
}

fn remove_download_marker_from(path: &Path) -> Result<bool, String> {
    let zone = format!("{}:Zone.Identifier", path.display());
    match fs::remove_file(&zone) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

fn remove_own_download_marker() -> StartupNotice {
    match std::env::current_exe() {
        Ok(exe) => match remove_download_marker_from(&exe) {
            Ok(true) => StartupNotice::DownloadMarkerRemoved,
            Ok(false) => StartupNotice::None,
            Err(e) => StartupNotice::DownloadMarkerRemoveFailed(e),
        },
        Err(e) => StartupNotice::DownloadMarkerRemoveFailed(e.to_string()),
    }
}

// ── Patch offsets ─────────────────────────────────────────────────────────────

struct Patch {
    offset: u64,
    kind: PatchKind,
}

enum PatchKind {
    I32(i32),
    F32(f32),
}

fn build_patches(width: i32, height: i32) -> Vec<Patch> {
    let derived = height as f32 * DERIVED_HEIGHT_SCALE;
    vec![
        Patch {
            offset: 0x0061_CA82,
            kind: PatchKind::I32(width),
        },
        Patch {
            offset: 0x0061_CA87,
            kind: PatchKind::I32(height),
        },
        Patch {
            offset: 0x0063_0240,
            kind: PatchKind::I32(width),
        },
        Patch {
            offset: 0x0063_024F,
            kind: PatchKind::I32(height),
        },
        Patch {
            offset: 0x0123_C5B0,
            kind: PatchKind::F32(height as f32),
        },
        Patch {
            offset: 0x0123_CABC,
            kind: PatchKind::F32(width as f32),
        },
        Patch {
            offset: 0x012B_5A38,
            kind: PatchKind::F32(derived),
        },
    ]
}

/// Write patches to any seekable+writable sink. Separated for testability.
fn apply_patches<W: Write + Seek>(w: &mut W, width: i32, height: i32) -> Result<(), String> {
    for patch in build_patches(width, height) {
        w.seek(SeekFrom::Start(patch.offset))
            .map_err(|e| format!("Seek error at 0x{:X}: {e}", patch.offset))?;
        let bytes: [u8; 4] = match patch.kind {
            PatchKind::I32(v) => v.to_le_bytes(),
            PatchKind::F32(v) => v.to_le_bytes(),
        };
        w.write_all(&bytes)
            .map_err(|e| format!("Write error at 0x{:X}: {e}", patch.offset))?;
    }
    Ok(())
}

// ── Patch / restore ───────────────────────────────────────────────────────────

fn patch_game(exe_path: &str, width: i32, height: i32) -> Result<(), String> {
    let exe = PathBuf::from(exe_path);
    validate_game_exe(&exe)?;

    // Create backup only if one doesn't already exist
    let backup = backup_path(&exe);
    if !backup.exists() {
        fs::copy(&exe, &backup).map_err(|e| format!("Cannot create backup: {e}"))?;
    }

    let mut f = fs::OpenOptions::new()
        .write(true)
        .open(&exe)
        .map_err(|e| format!("Cannot open exe for writing: {e}"))?;

    apply_patches(&mut f, width, height)?;
    drop(f);

    verify_patch_bytes(exe_path, width, height)
}

fn restore_backup(exe_path: &str) -> Result<(), String> {
    let exe = PathBuf::from(exe_path);
    let backup = backup_path(&exe);
    if !backup.exists() {
        return Err("No backup file found.".into());
    }
    fs::copy(&backup, &exe).map_err(|e| format!("Restore failed: {e}"))?;
    Ok(())
}

fn validate_game_exe(exe: &Path) -> Result<(), String> {
    if !exe.exists() {
        return Err("Executable not found.".into());
    }
    if !exe.is_file() {
        return Err("Selected path is not a file.".into());
    }
    if exe.file_name().and_then(|name| name.to_str()) != Some(GAME_EXE) {
        return Err(format!("Select {GAME_EXE}."));
    }

    let min_len = build_patches(ORIGINAL_SLOT_WIDTH, ORIGINAL_SLOT_HEIGHT)
        .iter()
        .map(|patch| patch.offset + 4)
        .max()
        .unwrap_or(0);
    let len = fs::metadata(exe)
        .map_err(|e| format!("Cannot inspect executable: {e}"))?
        .len();
    if len < min_len {
        return Err(format!(
            "Executable is too small for this patch table: {len} bytes."
        ));
    }

    Ok(())
}

fn backup_path(exe: &Path) -> PathBuf {
    let mut p = exe.to_path_buf();
    let mut name = p.file_name().unwrap_or_default().to_os_string();
    name.push(".backup");
    p.set_file_name(name);
    p
}

fn backup_exists(exe_path: &str) -> bool {
    backup_path(&PathBuf::from(exe_path)).exists()
}

fn default_browse_dir(game_path: &str) -> Option<PathBuf> {
    let game_path = game_path.trim();
    if !game_path.is_empty() {
        let normalized = game_path.replace('/', "\\");
        let path = PathBuf::from(normalized);
        if path.is_dir() {
            return Some(canonical_or_self(path));
        }
        if let Some(parent) = path.parent()
            && parent.exists()
        {
            return Some(canonical_or_self(parent.to_owned()));
        }
    }

    find_steam_game()
        .and_then(|p| PathBuf::from(p).parent().map(PathBuf::from))
        .map(canonical_or_self)
        .or_else(known_steam_game_dir)
}

fn canonical_or_self(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or(path)
}

fn known_steam_game_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(program_files_x86) = std::env::var_os("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(program_files_x86).join(STEAM_SUBDIR));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(program_files).join(STEAM_SUBDIR));
    }

    candidates
        .into_iter()
        .find(|dir| dir.join(GAME_EXE).exists())
}

fn launch_game(exe_path: &str) -> Result<(), String> {
    std::process::Command::new(exe_path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Launch failed: {e}"))
}

/// Read back patch bytes and return (offset, decoded_value) pairs for display.
pub fn validate_patches(exe_path: &str) -> Result<Vec<PatchRead>, String> {
    let mut f = fs::File::open(exe_path).map_err(|e| format!("Cannot open: {e}"))?;
    let mut results = Vec::new();
    for patch in build_patches(0, 0) {
        f.seek(SeekFrom::Start(patch.offset))
            .map_err(|e| format!("Seek error: {e}"))?;
        let mut buf = [0u8; 4];
        f.read_exact(&mut buf)
            .map_err(|e| format!("Read error: {e}"))?;
        let val = match patch.kind {
            PatchKind::I32(_) => PatchValue::I32(i32::from_le_bytes(buf)),
            PatchKind::F32(_) => PatchValue::F32(f32::from_le_bytes(buf)),
        };
        results.push(PatchRead {
            offset: patch.offset,
            value: val,
            raw: buf,
        });
    }
    Ok(results)
}

pub struct PatchRead {
    offset: u64,
    value: PatchValue,
    raw: [u8; 4],
}

pub enum PatchValue {
    I32(i32),
    F32(f32),
}

fn validate_status(rows: &[PatchRead]) -> String {
    let i32_at = |offset| {
        rows.iter().find_map(|row| match row {
            PatchRead {
                offset: o,
                value: PatchValue::I32(v),
                ..
            } if *o == offset => Some(*v),
            _ => None,
        })
    };
    let f32_at = |offset| {
        rows.iter().find_map(|row| match row {
            PatchRead {
                offset: o,
                value: PatchValue::F32(v),
                ..
            } if *o == offset => Some(*v),
            _ => None,
        })
    };

    let Some(width) = i32_at(0x0061_CA82) else {
        return "unknown".into();
    };
    let Some(height) = i32_at(0x0061_CA87) else {
        return "unknown".into();
    };

    let expected = [
        i32_at(0x0063_0240) == Some(width),
        i32_at(0x0063_024F) == Some(height),
        f32_at(0x0123_CABC).is_some_and(|v| approx_eq(v, width as f32)),
        f32_at(0x0123_C5B0).is_some_and(|v| approx_eq(v, height as f32)),
        f32_at(0x012B_5A38).is_some_and(|v| approx_eq(v, height as f32 * DERIVED_HEIGHT_SCALE)),
    ];

    if width == ORIGINAL_SLOT_WIDTH && height == ORIGINAL_SLOT_HEIGHT && expected.iter().all(|v| *v)
    {
        "unpatched/default 800x600".into()
    } else if width > 0 && height > 0 && expected.iter().all(|v| *v) {
        format!("patched/recognizable {width}x{height}")
    } else {
        "unknown/inconsistent".into()
    }
}

fn verify_patch_bytes(exe_path: &str, width: i32, height: i32) -> Result<(), String> {
    let actual = validate_patches(exe_path)?;
    for expected in build_patches(width, height) {
        let expected_bytes = match expected.kind {
            PatchKind::I32(v) => v.to_le_bytes(),
            PatchKind::F32(v) => v.to_le_bytes(),
        };
        let Some(actual_row) = actual.iter().find(|row| row.offset == expected.offset) else {
            return Err(format!(
                "Verification failed: missing 0x{:08X}.",
                expected.offset
            ));
        };
        if actual_row.raw != expected_bytes {
            return Err(format!(
                "Verification failed at 0x{:08X}: expected {}, found {}.",
                expected.offset,
                format_bytes(&expected_bytes),
                format_bytes(&actual_row.raw)
            ));
        }
    }
    Ok(())
}

fn format_bytes(bytes: &[u8; 4]) -> String {
    format!(
        "{:02X} {:02X} {:02X} {:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    )
}

fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn print_validation(exe_path: &str) -> Result<(), String> {
    let rows = validate_patches(exe_path)?;
    println!("Offset      Type   Raw bytes    Decoded");
    for row in &rows {
        let (kind, decoded) = match row.value {
            PatchValue::I32(v) => ("i32", v.to_string()),
            PatchValue::F32(v) => ("f32", format!("{v:.6}")),
        };
        println!(
            "0x{offset:08X}  {kind:<4}   {raw}  {decoded}",
            offset = row.offset,
            raw = format_bytes(&row.raw)
        );
    }
    println!("Status: {}", validate_status(&rows));
    Ok(())
}

// ── Config ────────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct Config {
    game_path: String,
    width: i32,
    height: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_path: String::new(),
            width: 1920,
            height: 1080,
        }
    }
}

fn config_path() -> PathBuf {
    let mut p = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    p.push("MGRPatcher");
    p.push("config.json");
    p
}

fn load_config() -> Config {
    fs::read_to_string(config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config(cfg: &Config) {
    let path = config_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(&path, json);
    }
}

// ── Steam detection ───────────────────────────────────────────────────────────

fn find_steam_game() -> Option<String> {
    let roots = read_steam_registry()
        .map(|steam_root| collect_library_roots(&steam_root))
        .unwrap_or_default();

    for root in roots {
        let candidate = PathBuf::from(root).join(STEAM_SUBDIR).join(GAME_EXE);
        if candidate.exists() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }

    if let Some(dir) = known_steam_game_dir() {
        return Some(dir.join(GAME_EXE).to_string_lossy().into_owned());
    }

    None
}

fn read_steam_registry() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::*;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu.open_subkey(r"Software\Valve\Steam").ok()?;
    key.get_value("SteamPath").ok()
}

fn collect_library_roots(steam_root: &str) -> Vec<String> {
    let mut roots = vec![steam_root.to_owned()];
    let vdf = PathBuf::from(steam_root).join(r"steamapps\libraryfolders.vdf");
    if let Ok(text) = fs::read_to_string(&vdf) {
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('"') {
                let parts: Vec<&str> = line.splitn(4, '"').collect();
                if parts.len() >= 4 {
                    let key = parts[1];
                    let val = parts[3];
                    if (key == "path" || key.parse::<u32>().is_ok())
                        && !val.is_empty()
                        && val != steam_root
                    {
                        roots.push(val.replace("\\\\", "\\"));
                    }
                }
            }
        }
    }
    roots
}

// ── Monitor detection ─────────────────────────────────────────────────────────

fn primary_monitor_resolution() -> Option<(i32, i32)> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(n_index: i32) -> i32;
    }
    let w = unsafe { GetSystemMetrics(0) }; // SM_CXSCREEN
    let h = unsafe { GetSystemMetrics(1) }; // SM_CYSCREEN
    if w > 0 && h > 0 { Some((w, h)) } else { None }
}

// ── UI ────────────────────────────────────────────────────────────────────────

const PRESETS: &[(&str, i32, i32)] = &[
    ("800 × 600  (original slot)", 800, 600),
    ("1280 × 720", 1280, 720),
    ("1920 × 1080", 1920, 1080),
    ("2560 × 1080  (ultrawide)", 2560, 1080),
    ("2560 × 1440", 2560, 1440),
    ("3440 × 1440  (ultrawide)", 3440, 1440),
    ("3840 × 2160", 3840, 2160),
    ("5120 × 2160  (ultrawide)", 5120, 2160),
    ("Custom", 0, 0),
];

fn preset_idx_for(width: i32, height: i32) -> usize {
    PRESETS
        .iter()
        .position(|&(_, w, h)| w == width && h == height)
        .unwrap_or(PRESETS.len() - 1)
}

fn changes_original_aspect_ratio(width: i32, height: i32) -> bool {
    width > 0
        && height > 0
        && i64::from(width) * i64::from(ORIGINAL_SLOT_HEIGHT)
            != i64::from(height) * i64::from(ORIGINAL_SLOT_WIDTH)
}

fn patch_success_message(width: i32, height: i32) -> String {
    if width == ORIGINAL_SLOT_WIDTH && height == ORIGINAL_SLOT_HEIGHT {
        "The 800x600 slot was restored to its original default bytes.".into()
    } else {
        format!("Patched and verified: the game's 800x600 slot now launches as {width}x{height}.")
    }
}

struct App {
    game_path: String,
    width_str: String,
    height_str: String,
    preset_idx: usize,
    status: String,
    status_ok: bool,
}

impl App {
    fn new(cfg: Config, startup_notice: StartupNotice) -> Self {
        let (status, status_ok) = startup_notice.status();
        Self {
            preset_idx: preset_idx_for(cfg.width, cfg.height),
            width_str: cfg.width.to_string(),
            height_str: cfg.height.to_string(),
            game_path: cfg.game_path,
            status,
            status_ok,
        }
    }

    fn current_resolution(&self) -> Option<(i32, i32)> {
        let w = self.width_str.parse::<i32>().ok()?;
        let h = self.height_str.parse::<i32>().ok()?;
        if w > 0 && h > 0 { Some((w, h)) } else { None }
    }

    fn set_status(&mut self, msg: impl Into<String>, ok: bool) {
        self.status = msg.into();
        self.status_ok = ok;
    }

    fn apply_preset(&mut self, idx: usize) {
        self.preset_idx = idx;
        let (_, w, h) = PRESETS[idx];
        if w > 0 {
            self.width_str = w.to_string();
            self.height_str = h.to_string();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(8.0);

            ui.label(egui::RichText::new("Steps").strong());
            ui.label("• Use Auto-detect Steam or Browse to select the game executable.");
            ui.label("• Pick a resolution from the list, or type your own width and height.");
            ui.label("• Click Patch Game, then Launch Game.");
            ui.label("• In the game options, if you've changed the resolution choose 800x600. This patched \"slot\" will use your selected resolution.");

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // ── Game path ─────────────────────────────────────────────────────
            ui.label("Game executable:");
            ui.horizontal(|ui| {
                let text_width = (ui.available_width() - 86.0).max(180.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.game_path)
                        .desired_width(text_width)
                        .hint_text("Path to METAL GEAR RISING REVENGEANCE.exe"),
                );
                if ui.button("Browse").clicked() {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title("Select MGR executable")
                        .add_filter("Executable", &["exe"]);
                    if let Some(dir) = default_browse_dir(&self.game_path) {
                        dialog = dialog.set_directory(dir);
                    }
                    if let Some(path) = dialog.pick_file() {
                        self.game_path = path.to_string_lossy().into_owned();
                    }
                }
            });
            if ui.small_button("Auto-detect Steam").clicked() {
                match find_steam_game() {
                    Some(p) => {
                        self.game_path = p;
                        self.set_status("Found via Steam.", true);
                    }
                    None => self.set_status("Game not found in Steam libraries.", false),
                }
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // ── Resolution ────────────────────────────────────────────────────
            ui.label("Replace the game's 800x600 option with:");
            ui.horizontal(|ui| {
                let prev = self.preset_idx;
                ui.set_min_width(ui.available_width());
                egui::ComboBox::from_id_salt("preset")
                    .width((ui.available_width() * 0.62).max(220.0))
                    .selected_text(PRESETS[self.preset_idx].0)
                    .show_ui(ui, |ui| {
                        for (i, (label, _, _)) in PRESETS.iter().enumerate() {
                            ui.selectable_value(&mut self.preset_idx, i, *label);
                        }
                    });
                if self.preset_idx != prev {
                    self.apply_preset(self.preset_idx);
                }
            });

            ui.horizontal(|ui| {
                ui.label("W:");
                let wr =
                    ui.add(egui::TextEdit::singleline(&mut self.width_str).desired_width(74.0));
                ui.label("H:");
                let hr =
                    ui.add(egui::TextEdit::singleline(&mut self.height_str).desired_width(74.0));
                if wr.changed() || hr.changed() {
                    // Re-match preset or fall to Custom
                    if let Some((w, h)) = self.current_resolution() {
                        self.preset_idx = preset_idx_for(w, h);
                    } else {
                        self.preset_idx = PRESETS.len() - 1;
                    }
                }
            });
            if let Some((w, h)) = self.current_resolution()
                && changes_original_aspect_ratio(w, h)
            {
                ui.colored_label(
                    egui::Color32::from_rgb(230, 190, 80),
                    "Warning: this changes the aspect ratio of the original 800x600 slot. I do not know the consequences.",
                );
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // ── Buttons ───────────────────────────────────────────────────────
            let can_patch = !self.game_path.is_empty() && self.current_resolution().is_some();
            let can_restore = !self.game_path.is_empty() && backup_exists(&self.game_path);
            let can_check = can_patch;
            let can_launch = !self.game_path.is_empty();

            ui.horizontal(|ui| {
                let primary_width = ((ui.available_width() - 8.0) * 0.5).max(160.0);
                if ui
                    .add_enabled(
                        can_patch,
                        egui::Button::new("Patch Game").min_size([primary_width, 30.0].into()),
                    )
                    .clicked()
                {
                    let (w, h) = self.current_resolution().unwrap();
                    match patch_game(&self.game_path, w, h) {
                        Ok(()) => {
                            save_config(&Config {
                                game_path: self.game_path.clone(),
                                width: w,
                                height: h,
                            });
                            self.set_status(patch_success_message(w, h), true);
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }

                if ui
                    .add_enabled(
                        can_launch,
                        egui::Button::new("▶ Launch Game").min_size([primary_width, 30.0].into()),
                    )
                    .clicked()
                {
                    match launch_game(&self.game_path) {
                        Ok(()) => self.set_status("Game launched.", true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            });

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_check, egui::Button::new("Check Patch").small())
                    .clicked()
                {
                    let (w, h) = self.current_resolution().unwrap();
                    match verify_patch_bytes(&self.game_path, w, h) {
                        Ok(()) => self.set_status(patch_success_message(w, h), true),
                        Err(e) => self.set_status(e, false),
                    }
                }

                if ui
                    .add_enabled(can_restore, egui::Button::new("Restore Backup").small())
                    .clicked()
                {
                    match restore_backup(&self.game_path) {
                        Ok(()) => self.set_status("Restored original executable.", true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            });

            ui.add_space(8.0);

            // ── Status ────────────────────────────────────────────────────────
            let color = if self.status_ok {
                egui::Color32::from_rgb(100, 210, 100)
            } else {
                egui::Color32::from_rgb(220, 80, 80)
            };
            ui.colored_label(color, &self.status).on_hover_text(&self.status);
        });
    }
}

// ── Entry point ───────────────────────────────────────────────────────────────

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "--validate") {
        match args.get(2) {
            Some(path) => {
                if let Err(e) = print_validation(path) {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
            None => {
                eprintln!("Usage: mgr-patcher --validate <path-to-exe>");
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    let config_exists = config_path().exists();
    let mut cfg = load_config();
    let startup_notice = remove_own_download_marker();

    // Auto-detect game path if not saved
    if cfg.game_path.is_empty()
        && let Some(p) = find_steam_game()
    {
        cfg.game_path = p;
    }

    // On first launch (default resolution), pre-fill from monitor
    if !config_exists && let Some((w, h)) = primary_monitor_resolution() {
        cfg.width = w;
        cfg.height = h;
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MGR Resolution Patcher")
            .with_inner_size([640.0, 390.0])
            .with_min_inner_size([500.0, 340.0])
            .with_resizable(true),
        ..Default::default()
    };

    eframe::run_native(
        "MGR Resolution Patcher",
        options,
        Box::new(|_cc| Ok(Box::new(App::new(cfg, startup_notice)))),
    )
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom};

    fn read_offset(path: &PathBuf, offset: u64) -> [u8; 4] {
        let mut f = fs::File::open(path).unwrap();
        f.seek(SeekFrom::Start(offset)).unwrap();
        let mut buf = [0u8; 4];
        f.read_exact(&mut buf).unwrap();
        buf
    }

    fn make_sparse_exe(path: &PathBuf) {
        let f = fs::File::create(path).unwrap();
        // Sparse allocation — NTFS doesn't write zeroes to disk
        f.set_len(0x012B_5A38 + 8).unwrap();
    }

    fn cleanup_pair(path: &PathBuf) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(backup_path(path));
        if let Some(parent) = path.parent() {
            let _ = fs::remove_dir(parent);
        }
    }

    fn temp_game_exe(dir_name: &str) -> PathBuf {
        std::env::temp_dir().join(dir_name).join(GAME_EXE)
    }

    fn patch_i32(patches: &[Patch], offset: u64) -> i32 {
        patches
            .iter()
            .find_map(|patch| match patch {
                Patch {
                    offset: o,
                    kind: PatchKind::I32(v),
                } if *o == offset => Some(*v),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing i32 patch at 0x{offset:X}"))
    }

    fn patch_f32(patches: &[Patch], offset: u64) -> f32 {
        patches
            .iter()
            .find_map(|patch| match patch {
                Patch {
                    offset: o,
                    kind: PatchKind::F32(v),
                } if *o == offset => Some(*v),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing f32 patch at 0x{offset:X}"))
    }

    #[test]
    fn test_build_patches_known_bytes_for_original_slot_and_common_target() {
        let original = build_patches(ORIGINAL_SLOT_WIDTH, ORIGINAL_SLOT_HEIGHT);

        assert_eq!(
            patch_i32(&original, 0x0061_CA82).to_le_bytes(),
            [0x20, 0x03, 0x00, 0x00]
        );
        assert_eq!(
            patch_i32(&original, 0x0061_CA87).to_le_bytes(),
            [0x58, 0x02, 0x00, 0x00]
        );
        assert_eq!(
            patch_f32(&original, 0x0123_CABC).to_le_bytes(),
            [0x00, 0x00, 0x48, 0x44]
        );
        assert_eq!(
            patch_f32(&original, 0x0123_C5B0).to_le_bytes(),
            [0x00, 0x00, 0x16, 0x44]
        );
        assert_eq!(
            patch_f32(&original, 0x012B_5A38).to_le_bytes(),
            [0xA8, 0xAA, 0xBA, 0xC0]
        );

        let target = build_patches(1920, 1080);

        assert_eq!(
            patch_i32(&target, 0x0061_CA82).to_le_bytes(),
            [0x80, 0x07, 0x00, 0x00]
        );
        assert_eq!(
            patch_i32(&target, 0x0063_0240).to_le_bytes(),
            [0x80, 0x07, 0x00, 0x00]
        );
        assert_eq!(
            patch_i32(&target, 0x0061_CA87).to_le_bytes(),
            [0x38, 0x04, 0x00, 0x00]
        );
        assert_eq!(
            patch_i32(&target, 0x0063_024F).to_le_bytes(),
            [0x38, 0x04, 0x00, 0x00]
        );
        assert_eq!(
            patch_f32(&target, 0x0123_CABC).to_le_bytes(),
            [0x00, 0x00, 0xF0, 0x44]
        );
        assert_eq!(
            patch_f32(&target, 0x0123_C5B0).to_le_bytes(),
            [0x00, 0x00, 0x87, 0x44]
        );
        assert_eq!(
            patch_f32(&target, 0x012B_5A38).to_le_bytes(),
            [0xFD, 0xFF, 0x27, 0xC1]
        );
    }

    #[test]
    fn test_build_patches_preserves_math_across_representative_aspect_ratios() {
        let cases = [
            (800, 600),
            (1920, 1080),
            (1920, 1200),
            (3440, 1440),
            (5120, 1440),
        ];

        for (width, height) in cases {
            let patches = build_patches(width, height);

            assert_eq!(patches.len(), 7);
            assert_eq!(patch_i32(&patches, 0x0061_CA82), width);
            assert_eq!(patch_i32(&patches, 0x0063_0240), width);
            assert_eq!(patch_i32(&patches, 0x0061_CA87), height);
            assert_eq!(patch_i32(&patches, 0x0063_024F), height);
            assert_eq!(patch_f32(&patches, 0x0123_CABC), width as f32);
            assert_eq!(patch_f32(&patches, 0x0123_C5B0), height as f32);
            assert!(approx_eq(
                patch_f32(&patches, 0x012B_5A38),
                height as f32 * DERIVED_HEIGHT_SCALE
            ));
        }
    }

    #[test]
    fn test_patch_game_writes_bytes_creates_backup_and_validate_status_recognizes_patch() {
        let path = temp_game_exe("mgr_test_patch_game");
        let backup = backup_path(&path);
        cleanup_pair(&path);
        fs::create_dir(path.parent().unwrap()).unwrap();
        make_sparse_exe(&path);

        patch_game(path.to_str().unwrap(), 1920, 1080).unwrap();

        assert_eq!(read_offset(&path, 0x0061_CA82), 1920i32.to_le_bytes());
        assert_eq!(read_offset(&path, 0x0061_CA87), 1080i32.to_le_bytes());
        assert_eq!(read_offset(&path, 0x0063_0240), 1920i32.to_le_bytes());
        assert_eq!(read_offset(&path, 0x0063_024F), 1080i32.to_le_bytes());
        assert_eq!(read_offset(&path, 0x0123_CABC), (1920f32).to_le_bytes());
        assert_eq!(read_offset(&path, 0x0123_C5B0), (1080f32).to_le_bytes());
        assert_eq!(
            read_offset(&path, 0x012B_5A38),
            (1080f32 * DERIVED_HEIGHT_SCALE).to_le_bytes()
        );
        assert!(backup.exists());

        let rows = validate_patches(path.to_str().unwrap()).unwrap();
        assert_eq!(validate_status(&rows), "patched/recognizable 1920x1080");

        cleanup_pair(&path);
    }

    #[test]
    fn test_verify_patch_bytes_rejects_mismatched_resolution() {
        let path = temp_game_exe("mgr_test_verify_mismatch");
        cleanup_pair(&path);
        fs::create_dir(path.parent().unwrap()).unwrap();
        make_sparse_exe(&path);

        patch_game(path.to_str().unwrap(), 1920, 1080).unwrap();
        let err = verify_patch_bytes(path.to_str().unwrap(), 1280, 720).unwrap_err();

        assert!(err.contains("Verification failed at 0x0061CA82"));

        cleanup_pair(&path);
    }

    #[test]
    fn test_derived_constant_matches_original_tool_formula() {
        // -7/720 = -0.009722... verify the constant matches the original tool
        let expected = -7.0f32 / 720.0f32;
        let ours = DERIVED_HEIGHT_SCALE;
        assert!((expected - ours).abs() < 1e-7, "derived constant mismatch");
    }

    #[test]
    fn test_backup_path() {
        let exe = PathBuf::from(r"C:\foo\bar\METAL GEAR RISING REVENGEANCE.exe");
        let bak = backup_path(&exe);
        assert_eq!(
            bak,
            PathBuf::from(r"C:\foo\bar\METAL GEAR RISING REVENGEANCE.exe.backup")
        );
    }

    #[test]
    fn test_remove_download_marker_reports_absent_marker_as_noop() {
        let path = std::env::temp_dir().join("mgr_test_unblock.exe");
        let _ = fs::remove_file(&path);
        fs::write(&path, []).unwrap();

        assert_eq!(remove_download_marker_from(&path).unwrap(), false);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_startup_notice_status_messages() {
        assert_eq!(StartupNotice::None.status(), ("Ready.".into(), true));
        assert_eq!(
            StartupNotice::DownloadMarkerRemoved.status(),
            (
                "Removed Windows download marker for future launches.".into(),
                true
            )
        );
        assert_eq!(
            StartupNotice::DownloadMarkerRemoveFailed("denied".into()).status(),
            (
                "Could not remove Windows download marker: denied".into(),
                false
            )
        );
    }

    #[test]
    fn test_ui_resolution_helpers() {
        assert_eq!(preset_idx_for(800, 600), 0);
        assert_eq!(preset_idx_for(1920, 1080), 2);
        assert_eq!(preset_idx_for(3440, 1440), 5);
        assert_eq!(preset_idx_for(9999, 9999), PRESETS.len() - 1); // Custom

        assert!(!changes_original_aspect_ratio(800, 600));
        assert!(!changes_original_aspect_ratio(1600, 1200));
        assert!(changes_original_aspect_ratio(1920, 1080));
        assert!(changes_original_aspect_ratio(3440, 1440));

        assert_eq!(
            patch_success_message(800, 600),
            "The 800x600 slot was restored to its original default bytes."
        );
        assert_eq!(
            patch_success_message(1920, 1080),
            "Patched and verified: the game's 800x600 slot now launches as 1920x1080."
        );
    }

    #[test]
    fn test_default_browse_dir_uses_visible_path_parent() {
        let dir = std::env::temp_dir().join("mgr_test_browse_dir");
        let exe = dir.join(GAME_EXE);
        let _ = fs::remove_file(&exe);
        let _ = fs::remove_dir(&dir);
        fs::create_dir(&dir).unwrap();
        fs::write(&exe, []).unwrap();

        assert_eq!(
            default_browse_dir(exe.to_str().unwrap()),
            Some(canonical_or_self(dir.clone()))
        );
        assert_eq!(
            default_browse_dir(dir.to_str().unwrap()),
            Some(canonical_or_self(dir.clone()))
        );

        let _ = fs::remove_file(&exe);
        let _ = fs::remove_dir(&dir);
    }
}
