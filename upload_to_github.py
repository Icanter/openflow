# KeyFlow Rust - GitHub Upload Script
# Usage: set GITHUB_TOKEN=your_token_here then: python upload_to_github.py <username>

import os
import sys
import base64
import json
import urllib.request
import urllib.error

USERNAME = sys.argv[1] if len(sys.argv) > 1 else None
# Token can be passed as 2nd arg, or via GITHUB_TOKEN env var
TOKEN = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("GITHUB_TOKEN")
REPO = "keyflow-rust"
ROOT = "D:/Opencode/keyflow-rust"

if not TOKEN:
    print("ERROR: Provide token as 2nd argument or set GITHUB_TOKEN")
    sys.exit(1)
if not USERNAME:
    print("ERROR: Provide your GitHub username: python upload_to_github.py <username>")
    sys.exit(1)

HEADERS = {
    "Authorization": f"Bearer {TOKEN}",
    "Accept": "application/vnd.github+json",
    "X-GitHub-Api-Version": "2022-11-28",
    "User-Agent": "KeyFlow-Uploader",
}

def api(method, path, data=None):
    url = f"https://api.github.com{path}"
    body = json.dumps(data).encode() if data else None
    req = urllib.request.Request(url, data=body, headers=HEADERS, method=method)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.loads(r.read())
    except urllib.error.HTTPError as e:
        print(f"  API error {method} {path}: {e.code} - {e.read().decode()[:300]}", flush=True)
        raise

def main():
    print(f"Ensuring PRIVATE repo {USERNAME}/{REPO} exists...")
    try:
        repo = api("POST", "/user/repos", {
            "name": REPO,
            "description": "KeyFlow - Layer-based video editor rebuilt in Rust + Tauri (TFLite ML effects, WGSL shaders)",
            "private": True,
            "auto_init": False,
        })
        print(f"  Created: {repo['html_url']}")
    except urllib.error.HTTPError:
        # Repo already exists - fetch it
        repo = api("GET", f"/repos/{USERNAME}/{REPO}")
        print(f"  Using existing: {repo['html_url']}")

    # Walk files, respecting .gitignore basics
    skip_dirs = {"target", "node_modules", "dist", ".git", "keyflow-extracted", "models", "__pycache__"}
    skip_ext = {".onnx", ".tflite"}
    files = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = [d for d in dirnames if d not in skip_dirs]
        for f in filenames:
            if os.path.splitext(f)[1] in skip_ext:
                continue
            full = os.path.join(dirpath, f)
            rel = os.path.relpath(full, ROOT).replace("\\", "/")
            files.append((rel, full))
    print(f"Uploading {len(files)} files...")

    for rel, full in files:
        with open(full, "rb") as fh:
            content = base64.b64encode(fh.read()).decode()
        payload = {
            "message": f"Add {rel}",
            "content": content,
            "branch": "main",
        }
        # If file exists, fetch its SHA (required to update)
        try:
            existing = api("GET", f"/repos/{USERNAME}/{REPO}/contents/{rel}")
            if isinstance(existing, dict) and "sha" in existing:
                payload["sha"] = existing["sha"]
        except urllib.error.HTTPError:
            pass  # 404 = new file, fine
        api("PUT", f"/repos/{USERNAME}/{REPO}/contents/{rel}", payload)
        print(f"  [OK] {rel}", flush=True)

    print(f"\nDone! Visit {repo['html_url']}")

if __name__ == "__main__":
    main()