import { useState, useCallback, useRef, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";

// ─── Types ────────────────────────────────────────────────────────────────────
interface Project {
  id: string;
  name: string;
  width: number;
  height: number;
  fps: number;
  duration: number;
}

interface Layer {
  id: string;
  name: string;
  type: string;
  inPoint: number;
  outPoint: number;
  blendMode: string;
  opacity: number;
}

interface CompSettings {
  width: number;
  height: number;
  fps: number;
  duration: number;
}

type Tool = "selection" | "hand" | "zoom" | "rotate" | "pen" | "text" | "brush";

// ─── Icons (inline SVG paths) ────────────────────────────────────────────────
const IconSelection = () => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor">
    <path d="M3 1l10 6-4 1 3 5-5-3-3 4z" />
  </svg>
);
const IconHand = () => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor">
    <path d="M7 1a1 1 0 0 0-1 1v3.586L4.293 4.29A1 1 0 0 0 2.88 5.71l3.5 3.5a1 1 0 0 0 .71.29H7V14a1 1 0 1 0 2 0V9.5h.29a1 1 0 0 0 .71-.29l3.5-3.5a1 1 0 1 0-1.42-1.42L9 6.586V2a1 1 0 0 0-1-1z" />
  </svg>
);
const IconZoom = () => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor">
    <path d="M11.742 10.344a6.5 6.5 0 1 0-1.397 1.398h-.001l3.85 3.85a1 1 0 0 0 1.415-1.414l-3.85-3.85zm-5.242.656a5 5 0 1 1 0-10 5 5 0 0 1 0 10z" />
    <path d="M6.5 1a1 1 0 0 0-1 1v2.5H3a1 1 0 1 0 0 2h2.5V8a1 1 0 1 0 2 0V5.5H9a1 1 0 1 0 0-2H6.5V2a1 1 0 0 0-1-1z" />
  </svg>
);
const IconPlay = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <path d="M4 2l10 6-10 6z" />
  </svg>
);
const IconPause = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <rect x="3" y="2" width="4" height="12" />
    <rect x="9" y="2" width="4" height="12" />
  </svg>
);
const IconStepBack = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <path d="M3 2l7 6-7 6zM12 2v12" stroke="currentColor" strokeWidth="1.5" fill="none" />
  </svg>
);
const IconStepFwd = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <path d="M13 2L6 8l7 6zM4 2v12" stroke="currentColor" strokeWidth="1.5" fill="none" />
  </svg>
);
const IconFrame = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <rect x="2" y="2" width="12" height="12" rx="1" stroke="currentColor" strokeWidth="1.5" fill="none" />
  </svg>
);
const IconLayer = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <path d="M2 4l6-3 6 3-6 3-6-3zm0 4l6 3 6-3-6 3-6-3zm0 4l6 3 6-3-6 3-6-3z" opacity="0.8" />
  </svg>
);
const IconFolder = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <path d="M1 3.5A1.5 1.5 0 0 1 2.5 2h3.086a1.5 1.5 0 0 1 1.06.44l1.59 1.59A1.5 1.5 0 0 0 9.086 5H13.5A1.5 1.5 0 0 1 15 6.5v7A1.5 1.5 0 0 1 13.5 15h-11A1.5 1.5 0 0 1 1 13.5v-10C1 2.672 1.672 2 2.5 2z" />
  </svg>
);
const IconSearch = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <path d="M11.742 10.344a6.5 6.5 0 1 0-1.397 1.398h-.001l3.85 3.85a1 1 0 0 0 1.415-1.414l-3.85-3.85zm-5.242.656a5 5 0 1 1 0-10 5 5 0 0 1 0 10z" />
  </svg>
);
const IconKeyframe = () => (
  <svg width="10" height="10" viewBox="0 0 16 16" fill="currentColor">
    <path d="M4 1l5 4-5 4-5-4z" />
  </svg>
);
const IconEye = () => (
  <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
    <path d="M8 3C4.5 3 1.5 6 1 8c.5 2 3.5 5 7 5s6.5-3 7-5c-.5-2-3.5-5-7-5zm0 8a3 3 0 1 1 0-6 3 3 0 0 1 0 6z" />
  </svg>
);
const IconLock = () => (
  <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
    <rect x="3" y="7" width="10" height="7" rx="1" />
    <path d="M5 7V4a3 3 0 0 1 6 0v3" stroke="currentColor" strokeWidth="1.5" fill="none" />
  </svg>
);
const IconSolo = () => (
  <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
    <circle cx="8" cy="8" r="6" stroke="currentColor" strokeWidth="1.5" fill="none" />
    <text x="8" y="11" textAnchor="middle" fontSize="7" fontWeight="bold" fill="currentColor">S</text>
  </svg>
);
const IconMute = () => (
  <svg width="11" height="11" viewBox="0 0 16 16" fill="currentColor">
    <circle cx="8" cy="8" r="6" stroke="currentColor" strokeWidth="1.5" fill="none" />
    <line x1="5" y1="5" x2="11" y2="11" stroke="currentColor" strokeWidth="1.5" />
  </svg>
);
const IconRec = () => (
  <svg width="10" height="10" viewBox="0 0 16 16" fill="#e74c3c">
    <circle cx="8" cy="8" r="5" />
  </svg>
);
const IconEffect = () => (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
    <circle cx="8" cy="8" r="2" />
    <path d="M8 1v3M8 12v3M1 8h3M12 8h3M2.5 2.5l2 2M11.5 11.5l2 2M2.5 13.5l2-2M11.5 4.5l2-2" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
  </svg>
);

// ─── Sample Data ──────────────────────────────────────────────────────────────
const SAMPLE_LAYERS: Layer[] = [
  { id: "l1", name: "Background Render", type: "comp", inPoint: 0, outPoint: 300, blendMode: "normal", opacity: 100 },
  { id: "l2", name: "Title Card", type: "null", inPoint: 0, outPoint: 120, blendMode: "normal", opacity: 100 },
  { id: "l3", name: "Camera Shake", type: "adjustment", inPoint: 50, outPoint: 200, blendMode: "normal", opacity: 80 },
  { id: "l4", name: "Particule Glow", type: "pixel", inPoint: 100, outPoint: 300, blendMode: "screen", opacity: 90 },
  { id: "l5", name: "Depth Map", type: "effect", inPoint: 0, outPoint: 300, blendMode: "normal", opacity: 100 },
];

const EFFECT_PRESETS = [
  "Gaussian Blur", "Chromatic Aberration", "Color Balance", "Levels",
  "Curves", "Noise", "Sharpen", "Distort",
  "Depth of Field", "Lens Flare", "Glow", "Bloom",
  "Pixelate", "Tilt Shift", "Fish Eye", "Warp",
];

// ─── Helpers ───────────────────────────────────────────────────────────────────
function frameToTimecode(frames: number, fps: number): string {
  const totalSeconds = frames / fps;
  const hrs = Math.floor(totalSeconds / 3600);
  const mins = Math.floor((totalSeconds % 3600) / 60);
  const secs = Math.floor(totalSeconds % 60);
  const fr = frames % fps;
  if (hrs > 0) return `${hrs}:${String(mins).padStart(2,"0")}:${String(secs).padStart(2,"0")}:${String(fr).padStart(2,"0")}`;
  return `${mins}:${String(secs).padStart(2,"0")}:${String(fr).padStart(2,"0")}`;
}

// ─── Main App ─────────────────────────────────────────────────────────────────
function App() {
  const [project, setProject] = useState<any>(null);
  const [activeTool, setActiveTool] = useState<Tool>("selection");
  const [playState, setPlayState] = useState<"stopped" | "playing" | "paused">("stopped");
  const [currentTime, setCurrentTime] = useState(0);
  const [fps] = useState(30);
  const [selectedLayer, setSelectedLayer] = useState<string | null>(null);
  const [projectFilter, setProjectFilter] = useState("");
  const [treeOpen, setTreeOpen] = useState<Record<string, boolean>>({ comp: true, folder1: true });
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const animRef = useRef<number>();

  // ── Animation loop for preview canvas ──
  const drawCanvas = useCallback(() => {
    const c = canvasRef.current;
    if (!c) return;
    const ctx = c.getContext("2d");
    if (!ctx) return;
    const w = c.width, h = c.height;
    ctx.fillStyle = "#0a0a0a";
    ctx.fillRect(0, 0, w, h);
    // Draw a simple simulated timeline/waveform
    const t = performance.now() / 1000;
    ctx.strokeStyle = "#00d4aa";
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    for (let x = 0; x < w; x++) {
      const y = h / 2 + Math.sin(x * 0.02 + t * 3) * 20 * Math.sin(x * 0.005)
        + Math.sin(x * 0.05 + t * 5) * 8;
      x === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y);
    }
    ctx.stroke();
    // Horizontal center line
    ctx.strokeStyle = "#333";
    ctx.lineWidth = 1;
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(0, h / 2);
    ctx.lineTo(w, h / 2);
    ctx.stroke();
    ctx.setLineDash([]);
    // Time indicator
    const tcX = ((currentTime / 10) * w) % w;
    ctx.strokeStyle = "#ff4444";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(tcX, 0);
    ctx.lineTo(tcX, h);
    ctx.stroke();
  }, [currentTime]);

  // Animation frame loop
  useEffect(() => {
    const animate = () => {
      drawCanvas();
      if (playState === "playing") {
        setCurrentTime(ct => (ct + 1) % (fps * 10));
      }
      animRef.current = requestAnimationFrame(animate);
    };
    animate();
    return () => {
      if (animRef.current) cancelAnimationFrame(animRef.current);
    };
  }, [drawCanvas, playState, fps]);

  // ── Create project ──
  const createProject = useCallback(async () => {
    try {
      const p = await invoke<Project>("new_project", { name: "Untitled" });
      setProject(p);
    } catch (e) {
      console.error(e);
    }
  }, []);

  // ── Save project ──
  const saveProject = useCallback(async () => {
    if (project) await invoke("save_project", { path: "project.ofproj" }).catch(console.error);
  }, [project]);

  // ── Transport controls ──
  const togglePlay = useCallback(() => {
    setPlayState(s => s === "playing" ? "paused" : "playing");
  }, []);
  const stepFrame = useCallback((dir: -1 | 1) => {
    setCurrentTime(t => Math.max(0, t + dir));
  }, []);
  const goToFrame = useCallback(() => {
    setCurrentTime(0);
    setPlayState("stopped");
  }, []);

  // ── Project tree items ──
  const [compItems] = useState([
    { id: "comp", label: "Comp 1", icon: "🎞️", children: ["asset1", "asset2", "asset3"] },
    { id: "folder1", label: "Footage", icon: "📁", children: [] },
    { id: "folder2", label: "Precomps", icon: "📂", children: ["pre1", "pre2"] },
  ]);
  const [footageItems] = useState([
    { id: "asset1", label: "bg_gradient.mp4", type: "video" },
    { id: "asset2", label: "title_card.png", type: "image" },
    { id: "asset3", label: "audio_track.wav", type: "audio" },
    { id: "pre1", label: "glow_effect.kpef", type: "preset" },
    { id: "pre2", label: "depth_map.onnx", type: "model" },
  ]);

  const filteredFootage = footageItems.filter(a =>
    a.label.toLowerCase().includes(projectFilter.toLowerCase())
  );

  // ── Toolbar button helper ──
  const toolBtn = (tool: Tool, label: string, icon: React.ReactNode) => (
    <button
      key={tool}
      className={`tool-btn ${activeTool === tool ? "active" : ""}`}
      title={label}
      onClick={() => setActiveTool(tool)}
    >
      {icon}
    </button>
  );

  if (!project) {
    return (
      <div className="app dark">
        <div className="splash-screen">
          <div className="splash-logo">
            <span className="splash-icon">◆</span>
            <span className="splash-title">OPENFLOW</span>
          </div>
          <p className="splash-sub">Professional Motion Compositing & VFX Editor</p>
          <div className="splash-actions">
            <button className="btn-primary" onClick={createProject}>
              ✦ New Project
            </button>
            <button className="btn-secondary">Open Existing…</button>
            <button className="btn-ghost">Templates</button>
          </div>
          <div className="splash-meta">
            <span>v0.1.0</span>
            <span>•</span>
            <span>Tauri 2.0 · React · wgpu</span>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="app dark">
      {/* ── Title Bar (non-drag area for window controls) ── */}
      <header className="titlebar">
        <div className="titlebar-left">
          <span className="logo">OPENFLOW</span>
          <span className="proj-name">— Untitled</span>
        </div>
        <div className="titlebar-center">
          <span className="title-status">{playState === "playing" ? "▶ PLAYING" : playState === "paused" ? "❚❚ PAUSED" : "■ STOPPED"} &nbsp;·&nbsp; {frameToTimecode(currentTime, fps)} / {frameToTimecode(fps * 10, fps)}</span>
        </div>
        <div className="titlebar-controls">
          <button className="tb-btn" title="Save (Ctrl+S)" onClick={saveProject}>💾</button>
          <button className="tb-btn" title="Undo">↩</button>
          <button className="tb-btn" title="Redo">↪</button>
        </div>
      </header>

      {/* ── Menu Bar ── */}
      <nav className="menubar">
        {["File", "Edit", "Composition", "Layer", "Animation", "Effects", "View", "Help"].map(m => (
          <button key={m} className="menu-item">{m}</button>
        ))}
      </nav>

      {/* ── Main Workspace ── */}
      <div className="workspace">

        {/* ═══ LEFT PANEL: Project ═══ */}
        <aside className="panel panel-project">
          <div className="panel-header">
            <span>Project</span>
            <div className="panel-actions">
              <button className="panel-btn" title="Import">+</button>
              <button className="panel-btn" title="New Folder">📁</button>
            </div>
          </div>
          <div className="search-bar">
            <IconSearch />
            <input
              placeholder="Filter…"
              value={projectFilter}
              onChange={e => setProjectFilter(e.target.value)}
            />
          </div>
          <div className="project-tree">
            {compItems.map(item => (
              <div key={item.id} className="tree-folder">
                <button
                  className="folder-row"
                  onClick={() => setTreeOpen(p => ({ ...p, [item.id]: !p[item.id] }))}
                >
                  <span className="chevron">{treeOpen[item.id] ? "▾" : "▸"}</span>
                  <span className="folder-icon">{item.icon}</span>
                  <span>{item.label}</span>
                </button>
                {treeOpen[item.id] && item.children.map(cid => {
                  const child = footageItems.find(a => a.id === cid);
                  if (!child) return null;
                  return (
                    <div key={cid} className="tree-item">
                      <span className="file-ext">{child.type === "video" ? "MP4" : child.type === "image" ? "PNG" : child.type === "audio" ? "WAV" : "KPE"}</span>
                      <span>{child.label}</span>
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
          <div className="panel-divider" />
          <div className="panel-header"><span>Footage</span></div>
          <div className="footage-list">
            {filteredFootage.map(a => (
              <div key={a.id} className="footage-item">
                <span className="ftype-icon">
                  {a.type === "video" ? "🎬" : a.type === "image" ? "🖼" : a.type === "audio" ? "🔊" : "⚙"}
                </span>
                <span className="ft-label">{a.label}</span>
              </div>
            ))}
          </div>
        </aside>

        {/* ═══ CENTER TOP: Viewer ═══ */}
        <section className="viewer-area">
          {/* Viewer toolbar */}
          <div className="viewer-toolbar">
            <div className="tools-group">
              {toolBtn("selection", "Selection (V)", <IconSelection />)}
              {toolBtn("hand", "Hand (H)", <IconHand />)}
              {toolBtn("zoom", "Zoom (Z)", <IconZoom />)}
            </div>
            <div className="tools-group tools-group-right">
              <select className="view-select" defaultValue="fullscreen">
                <option>Fit</option>
                <option>Half</option>
                <option>Full</option>
                <option>Actual Size</option>
              </select>
            </div>
          </div>

          {/* Canvas */}
          <div className="canvas-area">
            <canvas
              ref={canvasRef}
              width={800}
              height={450}
              className="preview-canvas"
            />
            {/* Overlay HUD */}
            <div className="hud-overlay">
              <span className="hud-label">RGB</span>
              <span className="hud-res">1920×1080</span>
              <span className="hud-fps">{fps} fps</span>
            </div>
          </div>

          {/* Playback controls */}
          <div className="transport-bar">
            <div className="tc-display">
              <span className="tc-main">{frameToTimecode(currentTime, fps)}</span>
              <span className="tc-info">{frameToTimecode(currentTime, fps)} / {frameToTimecode(fps * 10, fps)}</span>
            </div>
            <div className="transport-buttons">
              <button className="trans-btn" title="Go to start" onClick={goToFrame}><IconStepBack /></button>
              <button className="trans-btn" title="Previous frame" onClick={() => stepFrame(-1)}><IconFrame /></button>
              <button
                className="trans-btn trans-play"
                title={playState === "playing" ? "Pause" : "Play"}
                onClick={togglePlay}
              >
                {playState === "playing" ? <IconPause /> : <IconPlay />}
              </button>
              <button className="trans-btn" title="Next frame" onClick={() => stepFrame(1)}><IconFrame /></button>
              <button className="trans-btn" title="Loop"><IconRec /></button>
            </div>
            <div className="transport-extra">
              <select className="tiny-select">
                <option>Normal</option>
                <option>0.25x</option>
                <option>0.5x</option>
                <option>1x</option>
                <option>2x</option>
              </select>
              <span className="zoom-mini">100%</span>
            </div>
          </div>
        </section>

        {/* ═══ CENTER BOTTOM: Timeline ═══ */}
        <section className="timeline-area">
          <div className="timeline-toolbar">
            <button className="tl-tool active">Layers</button>
            <button className="tl-tool">Graph Editor</button>
            <button className="tl-tool">Audio</button>
            <div className="tl-spacer" />
            <button className="tl-tool">+ Add Layer</button>
            <button className="tl-tool">⚙</button>
          </div>
          <div className="timeline-body">
            {/* Ruler */}
            <div className="timeline-ruler">
              {Array.from({ length: 11 }, (_, i) => (
                <span key={i} className="ruler-mark">{frameToTimecode(i * fps * 2, fps).split(":").pop()}</span>
              ))}
              <div className="playhead" style={{ left: `${(currentTime / (fps * 10)) * 100}%` }} />
            </div>
            {/* Layer tracks */}
            <div className="layer-tracks">
              {[...SAMPLE_LAYERS].reverse().map(layer => (
                <div
                  key={layer.id}
                  className={`layer-track ${selectedLayer === layer.id ? "selected" : ""}`}
                  onClick={() => setSelectedLayer(layer.id)}
                >
                  <div className="track-header">
                    <span className="track-icon"><IconEye /></span>
                    <span className="track-mute"><IconMute /></span>
                    <span className="track-solo"><IconSolo /></span>
                    <span className="track-lock"><IconLock /></span>
                    <span className="track-label">{layer.name}</span>
                    <span className="track-type-tag">{layer.type}</span>
                  </div>
                  <div className="track-body">
                    {/* Keyframes */}
                    <div className="keyframe-line">
                      {layer.id === "l3" && <span className="kf-marker" style={{ left: "20%" }}>◆</span>}
                      {layer.id === "l3" && <span className="kf-marker" style={{ left: "60%" }}>◆</span>}
                      {layer.id === "l4" && <span className="kf-marker" style={{ left: "35%" }}>◆</span>}
                    </div>
                    {/* Clip bar */}
                    <div
                      className={`clip-bar ${layer.blendMode !== "normal" ? "blend-special" : ""}`}
                      style={{
                        left: `${(layer.inPoint / (fps * 10)) * 100}%`,
                        width: `${((layer.outPoint - layer.inPoint) / (fps * 10)) * 100}%`,
                      }}
                    >
                      <span className="clip-label">{layer.name.slice(0, 16)}</span>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          </div>
        </section>

        {/* ═══ RIGHT PANEL: Properties + Effects ═══ */}
        <aside className="panel-right">
          {/* Effect Controls */}
          <div className="prop-panel">
            <div className="panel-header">
              <span>Effect Controls</span>
              <div className="panel-actions">
                <button className="panel-btn">⚙</button>
              </div>
            </div>
            {selectedLayer ? (
              <div className="props-content">
                <div className="prop-section">
                  <div className="prop-section-title">Transform</div>
                  <PropertyRow label="Position" value="960, 540, 0" />
                  <PropertyRow label="Anchor Point" value="960, 540" />
                  <PropertyRow label="Scale" value="100%, 100%" />
                  <PropertyRow label="Rotation" value="0°" hasKeyframe />
                  <PropertyRow label="Opacity" value="100%" hasKeyframe />
                </div>
                <div className="prop-section">
                  <div className="prop-section-title">Motion</div>
                  <PropertyRow label="Blend Mode" value={SAMPLE_LAYERS.find(l=>l.id===selectedLayer)?.blendMode ?? "normal"} />
                  <PropertyRow label="Track Mattes" value="None" />
                </div>
                <div className="prop-section">
                  <div className="prop-section-title">Applied Effects</div>
                  <AppliedEffect name="Gaussian Blur" enabled />
                  <AppliedEffect name="Chromatic Aberration" enabled={false} />
                  <button className="add-effect-btn">+ Add Effect</button>
                </div>
              </div>
            ) : (
              <div className="empty-state">
                <p>Select a layer to edit properties</p>
              </div>
            )}
          </div>

          {/* Effects & Presets */}
          <div className="effects-panel">
            <div className="panel-header">
              <span>Effects &amp; Presets</span>
              <div className="panel-actions">
                <button className="panel-btn">+</button>
              </div>
            </div>
            <div className="search-bar small">
              <IconSearch />
              <input placeholder="Browse effects…" />
            </div>
            <div className="effects-grid">
              {EFFECT_PRESETS.map(effect => (
                <button key={effect} className="effect-chip">
                  <IconEffect />
                  <span>{effect}</span>
                </button>
              ))}
            </div>
          </div>
        </aside>
      </div>
    </div>
  );
}

// ─── Sub-components ────────────────────────────────────────────────────────────
function PropertyRow({ label, value, hasKeyframe }: { label: string; value: string; hasKeyframe?: boolean }) {
  return (
    <div className="prop-row">
      <span className="prop-label">{label}</span>
      <span className="prop-value">{value}</span>
      {hasKeyframe && <span className="kf-dot" title="Has keyframe" />}
    </div>
  );
}

function AppliedEffect({ name, enabled = true }: { name: string; enabled?: boolean }) {
  return (
    <div className={`applied-effect ${enabled ? "" : "disabled"}`}>
      <span className="ae-toggle">{enabled ? "●" : "○"}</span>
      <span className="ae-name">{name}</span>
      <button className="ae-remove">×</button>
    </div>
  );
}

export default App;
