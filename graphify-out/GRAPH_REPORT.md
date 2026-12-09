# Graph Report - app  (2026-12-09)

## Corpus Check
- 50 files · ~36,871 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 7 file(s) not represented in the graph (top: (none) 2, .xml 2, .icns 1)

## Summary
- 393 nodes · 460 edges · 31 communities (24 shown, 7 thin omitted)
- Extraction: 99% EXTRACTED · 1% INFERRED · 0% AMBIGUOUS · INFERRED: 5 edges (avg confidence: 0.61)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `e9ad1e2a`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Design Helper Scripts
- React Audio Graph UI
- WASAPI Device Backend
- Package Dependencies
- AuRou Architecture Model
- TypeScript Build Config
- Tauri App Config
- Node Tooling Config
- Tauri Capabilities
- AI Skill Metadata
- Audio Device Library
- Signs of slop
- Unslop
- Tokens
- Right to left
- AuRou — Claude Code Project Rules
- Frontend Design
- Git Workflow
- Tauri IPC and Desktop Security
- Effects
- Design Reference to React
- React and TypeScript Engineering
- Testing and Quality Assurance
- Windows WASAPI Engineering
- Rust Engineering
- Architecture Review
- Audio Real-Time Engineering
- Node Editor Engineering

## God Nodes (most connected - your core abstractions)
1. `compilerOptions` - 16 edges
2. `Unslop` - 16 edges
3. `Signs of slop` - 12 edges
4. `Tokens` - 12 edges
5. `enumerate_flow()` - 9 edges
6. `Right to left` - 9 edges
7. `AuRou — Claude Code Project Rules` - 9 edges
8. `Inspector()` - 8 edges
9. `Frontend Design` - 7 edges
10. `Visuals` - 7 edges

## Surprising Connections (you probably didn't know these)
- `Project overview` --is complemented by--> `Getting started guide`  [INFERRED]
  README.md → docs/GETTING_STARTED.md
- `Understandable audio routing workspace` --is implemented as--> `React Flow graph editor`  [INFERRED]
  docs/UI_DESIGN.md → README.md
- `Project overview` --lists as the visual design reference--> `Design reference`  [EXTRACTED]
  README.md → docs/DESIGN_REFERENCE.md
- `Project overview` --lists as the MVP feature specification--> `Product specification`  [EXTRACTED]
  README.md → docs/SPECIFICATION.md
- `Project overview` --lists as the UI/UX specification--> `UI/UX design specification`  [EXTRACTED]
  README.md → docs/UI_DESIGN.md

## Import Cycles
- None detected.

## Communities (31 total, 7 thin omitted)

### Community 0 - "Design Helper Scripts"
Cohesion: 0.05
Nodes (29): args, chrome, onDisk, positionals, args, chrome, file, frame (+21 more)

### Community 1 - "React Audio Graph UI"
Cohesion: 0.10
Nodes (36): @xyflow/react@^13.0.3, @xyflow/react, App(), categories, copyGraph(), initial, nodeTypes, Workspace() (+28 more)

### Community 2 - "WASAPI Device Backend"
Cohesion: 0.08
Nodes (9): AudioDevice, ComApartment, endpoint_id(), endpoint_name(), enumerate_flow(), list_audio_devices(), OwnedPropVariant, state_name() (+1 more)

### Community 3 - "Package Dependencies"
Cohesion: 0.08
Nodes (31): dependencies, react@^19.1.0, react-dom@^19.1.0, @tauri-apps/api@^2, @tauri-apps/plugin-opener@^2, devDependencies, @tauri-apps/cli@^2, @types/react@^19.1.8 (+23 more)

### Community 4 - "AuRou Architecture Model"
Cohesion: 0.13
Nodes (20): Rust control plane, React Flow graph editor, Physical and virtual audio endpoints, Real-time audio engine, Directed acyclic audio graph, Explicit Mixer node, Visual audio routing and real-time processing desktop application, Tauri commands and events (+12 more)

### Community 5 - "TypeScript Build Config"
Cohesion: 0.11
Nodes (18): compilerOptions, allowImportingTsExtensions, isolatedModules, jsx, lib, module, moduleResolution, noEmit (+10 more)

### Community 6 - "Tauri App Config"
Cohesion: 0.11
Nodes (17): app, security, windows, build, beforeBuildCommand, beforeDevCommand, devUrl, frontendDist (+9 more)

### Community 7 - "Node Tooling Config"
Cohesion: 0.25
Nodes (7): compilerOptions, allowSyntheticDefaultImports, composite, module, moduleResolution, skipLibCheck, include

### Community 8 - "Tauri Capabilities"
Cohesion: 0.33
Nodes (5): description, identifier, permissions, $schema, windows

### Community 9 - "AI Skill Metadata"
Cohesion: 0.40
Nodes (4): interface, default_prompt, display_name, short_description

### Community 14 - "Signs of slop"
Cohesion: 0.07
Nodes (25): Copy, Fonts, Korean, Japanese and Chinese, Line breaking, Type, References, Components, Copy (+17 more)

### Community 15 - "Unslop"
Cohesion: 0.12
Nodes (16): 1. Spacing, 2. Color, 3. Icons, 4. Copy, 5. Type, 6. Layout, 7. Details, 8. Visuals (+8 more)

### Community 16 - "Tokens"
Cohesion: 0.14
Nodes (14): Accent, App layout, Buttons, Dark, Depth, Icons, Light, Motion (+6 more)

### Community 17 - "Right to left"
Cohesion: 0.15
Nodes (13): Copy, Copy, Direction, Hebrew, Icons, Mixed text, Numbers, Numbers and dates (+5 more)

### Community 18 - "AuRou — Claude Code Project Rules"
Cohesion: 0.20
Nodes (9): AuRou — Claude Code Project Rules, Claude Code and Magpie, Engineering rules, Mandatory reading, Mission, Output format after work, Security and device rules, Stack (+1 more)

### Community 19 - "Frontend Design"
Cohesion: 0.25
Nodes (7): Accessibility, Components, Design direction, Frontend Design, Performance, Visual principles, Windows desktop

### Community 20 - "Git Workflow"
Cohesion: 0.29
Nodes (6): Before changing code, Changes, Destructive operations, Git Workflow, GitHub, Review

### Community 21 - "Tauri IPC and Desktop Security"
Cohesion: 0.29
Nodes (6): Architecture, Commands, Events, Security, Tauri IPC and Desktop Security, Verification

### Community 22 - "Effects"
Cohesion: 0.29
Nodes (7): Dithering, Duotone, Effects, Glyphs, Halftone dots, Implementation, Performance

### Community 23 - "Design Reference to React"
Cohesion: 0.33
Nodes (5): Design Reference to React, Inputs, Rules, Verification, Workflow

### Community 24 - "React and TypeScript Engineering"
Cohesion: 0.33
Nodes (5): Checks, Performance, Principles, React and TypeScript Engineering, State

### Community 25 - "Testing and Quality Assurance"
Cohesion: 0.33
Nodes (5): Audio cases, Reporting, Required graph cases, Testing and Quality Assurance, Testing layers

### Community 26 - "Windows WASAPI Engineering"
Cohesion: 0.33
Nodes (5): Audio clocking, Responsibilities, Safety, Verification, Windows WASAPI Engineering

### Community 27 - "Rust Engineering"
Cohesion: 0.40
Nodes (4): Guidelines, Quality checks, Real-time concerns, Rust Engineering

## Knowledge Gaps
- **4 isolated node(s):** `audiograph`, `Physical and virtual audio endpoints`, `Explicit Mixer node`, `Project instructions`
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 252 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **7 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Unslop` connect `Unslop` to `Signs of slop`?**
  _High betweenness centrality (0.014) - this node is a cross-community bridge._
- **What connects `audiograph`, `Physical and virtual audio endpoints`, `Explicit Mixer node` to the rest of the system?**
  _4 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Design Helper Scripts` be split into smaller, more focused modules?**
  _Cohesion score 0.05314009661835749 - nodes in this community are weakly interconnected._
- **Why does `Tokens` connect `Tokens` to `Signs of slop`?**
  _High betweenness centrality (0.013) - this node is a cross-community bridge._
- **Should `React Audio Graph UI` be split into smaller, more focused modules?**
  _Cohesion score 0.0951219512195122 - nodes in this community are weakly interconnected._
- **Why does `Right to left` connect `Right to left` to `Signs of slop`?**
  _High betweenness centrality (0.012) - this node is a cross-community bridge._
- **Should `WASAPI Device Backend` be split into smaller, more focused modules?**
  _Cohesion score 0.08108108108108109 - nodes in this community are weakly interconnected._