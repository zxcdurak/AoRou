# AuRou — Visual Audio Routing Desktop Application

**Platform**: Windows 11 x64
**Stack**: Tauri 2, React 19, TypeScript, Vite, React Flow (@xyflow/react)
**Backend**: Rust + Windows WASAPI (windows-rs)
**Status**: M0 completed; M2 frontend editor is partial; WASAPI engine pending

## Quick start

```powershell
# Install dependencies
npm install

# Build frontend
npm run build

# Start Tauri development (runs React dev server + Tauri window)
npm run tauri dev

# Run Rust formatter check
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check

# Run Rust tests (if any)
cargo test --manifest-path src-tauri/Cargo.toml
```

## Architecture

The application consists of three layers:

1. **React UI** — node editor (React Flow), inspector, device displays
   - `src/` — frontend source
   - `src/graph.ts` — typed graph model, node descriptors, validation
   - `src/AudioNode.tsx` — React Flow node component with ports
   - `src/Inspector.tsx` — per-node parameter inspector
   - `src/App.tsx` — workspace composition

2. **Tauri control plane** — Windows endpoint enumeration is implemented; graph commands and serialization are not
   - `src-tauri/` — Rust crate
   - `list_audio_devices` returns endpoint IDs, names, directions, and availability

3. **Real-time audio engine** — not implemented; WASAPI and buffer management remain future work

## Current state

| Milestone | Status | Notes |
|-----------|--------|-------|
| **M0** | ✅ Completed | Build confirmed, docs configured |
| **M1** | 🟡 Partial | Input/output endpoint enumeration and ID selection implemented; hardware check and audio capture pending |
| **M2** | 🟡 Partial | Frontend graph model and editor validation; Rust graph, DSP, and offline processing tests pending |
| **M3** | ⚪ Not started | Real-time engine pending |
| **M4** | 🟡 Partial | Interactive editor present; save/load and operational diagnostics pending |
| **M5** | ⚪ Not started | Windows integration and acceptance pending |

## Editor features

- 12 available node types across Sources, Processing, Routing, and Outputs
- Frontend mono/stereo connection validation (mono→stereo requires Channel Mapper)
- Undo/redo, zoom/pan, fit view, multi-selection, and node selection
- Right-click menus on the canvas and nodes
- Ctrl+A select all, Ctrl+D duplicate, Delete/Backspace remove, Escape clear selection
- Editable Gain and EQ settings in frontend state
- Connection validation with channel-specific error messages
- Demo workspace: Microphone → Channel Mapper → Gain → Parametric EQ → Audio Output
- Windows endpoint discovery and assignment work in the Tauri desktop app; assignment stays in memory
- No audio capture/rendering, live metering, or project persistence yet

## Project structure

```
src/
  graph.ts      # Graph model, descriptors, validation
  AudioNode.tsx # React Flow node component
  Inspector.tsx # Parameter inspector
  App.tsx       # Workspace composition
  App.css       # CSS variables and layout
docs/
  SPECIFICATION.md    # MVP features and status
  ARCHITECTURE.md     # System architecture
  UI_DESIGN.md        # UI/UX specification
  DESIGN_REFERENCE.md # PNG-referenced design tokens
TASKS.md              # Milestone roadmap
README.md             # This file
```

## Skills

Available Claude Code skills (`.claude/skills/`):
- `unslop` — visual polish and design system
- `design-to-react` — React + TypeScript UI conversion
- `frontend-design` — UI tokens, layout, accessibility
- `react-typescript` — React 19, TypeScript, Vite patterns
- `rust-engineering` — Rust modules, audio DSP, error handling
- `tauri-ipc-security` — Tauri IPC, command contracts
- `testing-quality` — unit/integration test planning
- `windows-wasapi` — WASAPI capture, render, loopback

## Development order

Complete milestones sequentially (see TASKS.md). Do not start a full WASAPI engine without first verifying the current milestone and checking that the graph editor is functional.

## License

Refer to `LICENSE` or repository metadata for terms.