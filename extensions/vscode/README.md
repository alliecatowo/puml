# puml-vscode

VS Code extension for `puml` — live preview, export, inline diagnostics, and LSP-backed
language features for `.puml` / `.plantuml` / `.iuml` files.

## Requirements: install the puml binary

This extension does not bundle the renderer. Install the `puml` CLI (and `puml-lsp`) first:

- Homebrew (macOS and Linux): `brew install alliecatowo/tap/puml`
- Or download the archive for your platform from
  [GitHub Releases](https://github.com/alliecatowo/puml/releases) and put `puml` on your `PATH`
  (or set `puml.cli.path`).

## Commands

| Command | Title | Description |
|---|---|---|
| `puml.preview.open` | **PUML: Open Live Preview** | Opens a side-by-side webview panel that renders the active `.puml` file to SVG. Updates automatically on keystrokes (500 ms debounce) and immediately on save. Stale responses are silently discarded. |
| `puml.export.svg` | **PUML: Export as SVG** | Prompts for a save path and exports the diagram to an SVG file via the `puml` CLI. |
| `puml.export.png` | **PUML: Export as PNG** | Prompts for a save path and exports the diagram to a PNG file via the `puml` CLI. |
| `puml.check` | **PUML: Check / Run Diagnostics** | Renders the file, surfaces parser errors and warnings as VS Code diagnostics in the Problems panel, and updates the status bar. |
| `puml.lsp.restart` | **PUML: Restart Language Server** | Stops and restarts `puml-lsp`. |

Commands are also available from the **editor title bar icon** and **right-click context menu** when a `.puml` file is open.

## Live Preview

The preview panel:
- Opens beside the editor (Column 2) and **persists** across editor switches.
- **Debounces** text changes by 500 ms (configurable via `puml.preview.debounceMs`).
- **Immediately refreshes** on document save, cancelling any pending debounce.
- Uses a **monotonic sequence counter** to drop stale render responses — slow renders
  from previous keystrokes never overwrite a more recent result.
- Shows a loading indicator while rendering.
- Displays the diagram family badge (when the renderer reports it) and a diagnostic summary strip at the bottom.
- Follows VS Code theme colours.

## Rendering strategy

Rendering uses **LSP-first, CLI-fallback**:

1. If `puml-lsp` is running, the `puml.renderSvg` workspace command is used (low latency, LSP-managed process).
2. If the LSP is not running or returns an error, the `puml` CLI binary is invoked as a subprocess (writes current document text to a temp file, reads SVG from stdout).

Export commands (`puml.export.svg`, `puml.export.png`) always use the CLI path so they
produce real output files rather than in-memory SVG strings.

## Settings

| Key | Default | Description |
|---|---|---|
| `puml.lsp.enabled` | `true` | Auto-start `puml-lsp` on activation. |
| `puml.lsp.path` | `""` | Absolute path to `puml-lsp`. Empty: tries `bin/puml-lsp` bundled in the extension, then `puml-lsp` from PATH. |
| `puml.lsp.trace` | `"off"` | Language client trace level: `off`, `messages`, `verbose`. |
| `puml.cli.path` | `""` | Absolute path to the `puml` CLI binary. Empty: uses `puml` (or `puml.exe`) from PATH. |
| `puml.preview.debounceMs` | `500` | Debounce delay (ms) for live preview updates on keystroke. |

## Status bar

When a `.puml` file is active, a status bar item appears on the right showing:

- `$(graph) [family]` — the diagram family detected by the renderer.
- `$(check)` — no diagnostics.
- `$(error) N` — N errors / warnings from the last render or check.

Clicking the status bar item opens the live preview panel.

## Smoke checks

```bash
cd extensions/vscode
npm run smoke
```

## Tests

```bash
cd extensions/vscode
npm ci --ignore-scripts
npm run smoke
npm test
```

The smoke command builds the extension. The fast Node tests cover preview,
export, diagnostics, the status bar and the extension manifest.

To check activation, preview and repeated language-server restarts in VS Code,
run the following from the repository root. The test runner downloads stable
VS Code and needs a display. Use Xvfb on headless Linux.

```bash
cargo build --locked --bin puml --bin puml-lsp
export PATH="${CARGO_TARGET_DIR:-$PWD/target}/debug:$PATH"
cd extensions/vscode
npm run test:electron
```

## Planned next steps

- Add markdown fence preview integration.
- PDF export once #444 lands.
