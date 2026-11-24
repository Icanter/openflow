#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use openflow_core::Project;
use std::sync::Mutex;
use tauri::State;

struct AppState {
    project: Mutex<Option<Project>>,
}

#[tauri::command]
fn new_project(name: String, state: State<AppState>) -> Result<Project, String> {
    let project = Project::new(&name);
    *state.project.lock().unwrap() = Some(project.clone());
    Ok(project)
}

#[tauri::command]
fn get_project(state: State<AppState>) -> Result<Option<Project>, String> {
    Ok(state.project.lock().unwrap().clone())
}

#[tauri::command]
fn save_project(path: String, state: State<AppState>) -> Result<(), String> {
    let project = state.project.lock().unwrap();
    if let Some(p) = project.as_ref() {
        let json = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(AppState { project: Mutex::new(None) })
        .invoke_handler(tauri::generate_handler![new_project, get_project, save_project])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}