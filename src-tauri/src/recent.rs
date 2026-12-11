//! Recent-project workbench.
//!
//! The splash screen shows a list of saved `.ofproj` files with a rendered
//! thumbnail and an editable name. This module owns the small JSON index in the
//! app data directory, generates thumbnails through the compositor, and keeps
//! names in sync with the project files on disk.

use openflow_core::Project;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// How many projects the workbench remembers.
const MAX_RECENTS: usize = 12;

/// Serializes read-modify-write cycles on the index. Thumbnail generation runs
/// on a worker thread, so two writers can otherwise race.
static INDEX_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProject {
    pub path: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    /// Unix seconds. Used to keep the newest project first.
    pub updated_at: u64,
    /// Rendered PNG data URL, filled in lazily by the frontend.
    #[serde(default)]
    pub thumbnail: Option<String>,
}

fn index_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("recent-projects.json"))
}

/// Whether the index file exists yet. Used to seed the demo only on a truly
/// fresh install, not when the user has emptied the workbench.
fn index_exists(app: &AppHandle) -> bool {
    index_file(app).map(|path| path.exists()).unwrap_or(false)
}

fn normalize(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_index(app: &AppHandle) -> Vec<RecentProject> {
    let Ok(path) = index_file(app) else {
        return Vec::new();
    };
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    serde_json::from_str(&raw).unwrap_or_default()
}

fn write_index(app: &AppHandle, entries: &[RecentProject]) -> Result<(), String> {
    let path = index_file(app)?;
    let json = serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn entry_from_project(project: &Project, path: &str, thumbnail: Option<String>) -> RecentProject {
    RecentProject {
        path: path.to_string(),
        name: project.name.clone(),
        width: project.composition.width,
        height: project.composition.height,
        fps: project.composition.fps,
        duration: project.composition.duration,
        updated_at: now_secs(),
        thumbnail,
    }
}

/// Insert or refresh a project in the index, preserving an existing thumbnail
/// when the new call does not have one yet.
pub fn record(app: &AppHandle, project: &Project, path: &str, thumbnail: Option<String>) {
    let _guard = match INDEX_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut entries = read_index(app);
    let key = normalize(path);
    let existing_thumb = entries
        .iter()
        .find(|entry| normalize(&entry.path) == key)
        .and_then(|entry| entry.thumbnail.clone());
    entries.retain(|entry| normalize(&entry.path) != key);
    entries.insert(
        0,
        entry_from_project(project, path, thumbnail.or(existing_thumb)),
    );
    entries.truncate(MAX_RECENTS);
    let _ = write_index(app, &entries);
}

/// Record a project that was just saved and always refresh its thumbnail.
pub fn record_saved(app: &AppHandle, project: &Project, path: &str) {
    record(app, project, path, None);
    spawn_thumbnail(app.clone(), project.clone(), path.to_string());
}

/// Record a project that was just saved/opened and refresh its thumbnail in
/// the background.
pub fn record_and_thumb(app: &AppHandle, project: &Project, path: &str) {
    let needs_thumb = {
        let _guard = match INDEX_LOCK.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entries = read_index(app);
        let key = normalize(path);
        entries
            .iter()
            .find(|entry| normalize(&entry.path) == key)
            .and_then(|entry| entry.thumbnail.as_ref())
            .is_none()
    };
    record(app, project, path, None);
    if needs_thumb {
        spawn_thumbnail(app.clone(), project.clone(), path.to_string());
    }
}

/// Render a thumbnail on a worker thread and store it in the index.
pub fn spawn_thumbnail(app: AppHandle, project: Project, path: String) {
    std::thread::spawn(move || {
        if let Some(data) = render_thumbnail(&project) {
            record(&app, &project, &path, Some(data));
        }
    });
}

fn render_thumbnail(project: &Project) -> Option<String> {
    let duration = project.composition.duration;
    let time = if duration.is_finite() && duration > 0.0 {
        (duration * 0.25).min(2.0)
    } else {
        0.0
    };
    openflow_gpu::compositor::render_comp_frame_scaled(project, None, time, Some(480)).ok()
}

/// The demo project created on first launch so the workbench is never empty.
fn demo_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("OPENFLOW Demo.ofproj"))
}

fn ensure_demo(app: &AppHandle) {
    let Ok(path) = demo_path(app) else {
        return;
    };
    if path.exists() {
        return;
    }
    let project = crate::starter_project("OPENFLOW Demo", 1920, 1080, 30.0, 10.0);
    let Ok(json) = serde_json::to_string_pretty(&project) else {
        return;
    };
    if std::fs::write(&path, json).is_ok() {
        record(app, &project, &path.to_string_lossy(), None);
    }
}

/// List the workbench, refreshing names/metadata from the files on disk and
/// dropping entries whose project file no longer exists.
pub fn list(app: &AppHandle) -> Vec<RecentProject> {
    let mut entries = read_index(app);
    // Seed the workbench only on a fresh install. Checking whether the index
    // file exists (rather than whether the parsed list is empty) keeps the demo
    // from coming back after the user removes the last entry.
    if !index_exists(app) {
        ensure_demo(app);
        entries = read_index(app);
    }
    entries.retain(|entry| Path::new(&entry.path).exists());
    for entry in &mut entries {
        if let Ok(project) = crate::read_project_file(&entry.path) {
            entry.name = project.name;
            entry.width = project.composition.width;
            entry.height = project.composition.height;
            entry.fps = project.composition.fps;
            entry.duration = project.composition.duration;
        }
    }
    entries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    entries.truncate(MAX_RECENTS);
    entries
}

/// Render (or return the cached) thumbnail for one workbench entry.
pub fn thumbnail(app: &AppHandle, path: &str) -> Result<String, String> {
    let key = normalize(path);
    let known = read_index(app)
        .into_iter()
        .find(|entry| normalize(&entry.path) == key)
        .ok_or_else(|| "Project is not in the workbench".to_string())?;
    if let Some(data) = known.thumbnail {
        return Ok(data);
    }
    let project = crate::read_project_file(path)?;
    let data = render_thumbnail(&project).ok_or_else(|| "Could not render thumbnail".to_string())?;
    record(app, &project, path, Some(data.clone()));
    Ok(data)
}

/// Rename a workbench project on disk and in the index.
pub fn rename(app: &AppHandle, path: &str, name: &str) -> Result<Vec<RecentProject>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Project name cannot be empty".to_string());
    }
    let name: String = name.chars().take(80).collect();
    let key = normalize(path);

    {
        let _guard = match INDEX_LOCK.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut entries = read_index(app);
        let entry = entries
            .iter_mut()
            .find(|entry| normalize(&entry.path) == key)
            .ok_or_else(|| "Project is not in the workbench".to_string())?;

        // Update the project file too, keeping relative media paths untouched.
        let raw = std::fs::read_to_string(&entry.path).map_err(|e| e.to_string())?;
        let mut project: Project = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        project.name = name.clone();
        project.touch();
        let json = serde_json::to_string_pretty(&project).map_err(|e| e.to_string())?;
        std::fs::write(&entry.path, json).map_err(|e| e.to_string())?;

        entry.name = name;
        entry.updated_at = now_secs();
        let _ = write_index(app, &entries);
    }

    Ok(list(app))
}

/// Remove one project from the index. The `.ofproj` file itself is left on
/// disk; this only forgets it on the workbench. Returns the remaining entries.
pub fn remove(app: &AppHandle, path: &str) -> Result<Vec<RecentProject>, String> {
    let key = normalize(path);
    let _guard = match INDEX_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut entries = read_index(app);
    entries.retain(|entry| normalize(&entry.path) != key);
    write_index(app, &entries)?;
    Ok(entries)
}
