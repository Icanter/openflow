import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";

function App() {
  const [project, setProject] = useState<any>(null);
  const [theme, setTheme] = useState("dark");

  const createProject = async () => {
    const p = await invoke("new_project", { name: "Untitled" });
    setProject(p);
  };

  const saveProject = async () => {
    if (project) {
      await invoke("save_project", { path: "project.kfproj" });
    }
  };

  return (
    <div className={`app ${theme}`}>
      <header className="titlebar">
        <span className="logo">OPENFLOW</span>
        <div className="titlebar-controls">
          <button onClick={() => setTheme(theme === "dark" ? "light" : "dark")}>
            {theme === "dark" ? "☀️" : "🌙"}
          </button>
        </div>
      </header>
      <main className="workspace">
        {!project ? (
          <div className="welcome">
            <h1>OPENFLOW</h1>
            <p>Layer-based video editor</p>
            <button onClick={createProject}>New Project</button>
          </div>
        ) : (
          <div className="editor">
            <aside className="panel layers">Layers</aside>
            <section className="viewer">Preview</section>
            <aside className="panel properties">Properties</aside>
            <footer className="timeline">Timeline</footer>
          </div>
        )}
      </main>
    </div>
  );
}

export default App;