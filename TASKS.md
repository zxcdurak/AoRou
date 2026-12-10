# AuRou — Development Roadmap

## M0 — Project Foundation

- [x] Verify Rust MSVC toolchain
- [x] Verify Node.js and npm
- [x] Verify C++ Build Tools
- [x] Run Tauri desktop starter
- [x] Confirm React + TypeScript build
- [x] Add project documentation
- [x] Configure Claude Code instructions
- [x] Configure formatting and linting
- [x] Add basic tests
- [x] Create initial Git commit

Exit criterion:
Tauri starts on Windows, project structure is documented, and
basic checks run successfully.

## M1 — WASAPI Audio Proof of Concept

- [x] Enumerate input devices through Windows Core Audio
- [x] Enumerate output devices through Windows Core Audio
- [x] Select endpoints by stable ID in the editor (in-memory graph state)
- [x] Verify endpoint enumeration on real Windows audio hardware (56 endpoints found; 3 returned fallback labels when friendly-name reads failed)
- [x] Query the selected microphone's actual shared-mode format with `GetMixFormat`
- [x] Implement an explicit three-second microphone packet-count diagnostic; discard sample contents in Rust
- [x] Verify the microphone diagnostic on Windows hardware (48 kHz, stereo, 32-bit IEEE float; 143,520 frames across 299 packets in 3 s; 0 silent packets; 1 discontinuity reported)
- [x] Implement an explicit three-second WASAPI output tone probe at −36 dBFS
- [x] Verify the output tone probe on Windows hardware (48 kHz, stereo, 32-bit IEEE float; 144,000 frames submitted at 440 Hz / −36 dBFS in 2,988 ms)
- [ ] Render processed graph audio to an output (graph integration)
- [x] Implement an explicit three-second WASAPI loopback packet diagnostic; discard sample contents in Rust
- [x] Verify loopback packets on Windows hardware while audio is playing through the selected output (48 kHz, stereo, 32-bit IEEE float; 143,520 frames across 299 packets in 3,001 ms; 0 silent packets; 1 discontinuity reported)
- [ ] Handle endpoint format negotiation across capture, render, and engine formats
  - [x] Share endpoint format metadata and parsing, preserving valid precision and optional channel layout
  - Follow-up probes reported three output runs (144,000 frames each in 2,975–2,991 ms) and one input run (143,503 frames across 299 packets in 3,004 ms; 1 discontinuity); all reported 48 kHz, stereo, 32-bit IEEE float. No differing format or conversion has been tested.
- [x] Verify endpoint enumeration after hardware disconnect/reconnect (endpoint disappeared after unplug and reappeared after reconnect and manual Refresh)
- [x] Verify active capture/render behavior and recovery after endpoint disconnection
  - [x] Microphone test returned device invalidation on unplug (`0x88890004`); retry succeeded after reconnect + Refresh (48 kHz, stereo, 32-bit IEEE float; 140,815 frames across 295 packets in 3,011 ms; 0 silent packets; 4 discontinuities)
  - [x] Output test returned device invalidation while querying buffer padding (`0x88890004`); application remained responsive and output testing worked again after reconnect
  - [x] Verify in-session output assignment survives unplug/reconnect: CMF Buds Pro 2 kept the same endpoint ID suffix while status changed Available → Not present → Available; output test played after reconnect
- [ ] Test independent endpoint clocks
- [ ] Investigate bounded resampling
- [ ] Verify routing through an installed virtual cable

Exit criterion:
Basic audio routing is demonstrated on real Windows hardware.

Do not develop a custom driver in M1.

## M2 — Graph Model and DSP

- [x] Define typed ports and node descriptors
- [x] Implement graph validation
- [x] Detect forbidden cycles
- [ ] Compile topological processing order
- [ ] Implement Gain, Mute and Mixer audio processing
- [x] Model Channel Mapper in the editor graph
- [ ] Implement Channel Mapper audio processing
- [ ] Implement EQ, Meter and Limiter audio processing
- [ ] Build deterministic offline DSP tests
- [ ] Define versioned project schema

## M3 — Real-Time Engine

- [ ] Implement preallocated audio buffers
- [ ] Add bounded control queues
- [ ] Separate control and real-time threads
- [ ] Implement revision-based graph activation
- [ ] Handle underruns and overruns
- [ ] Implement parameter smoothing
- [ ] Add bounded aggregated telemetry
- [ ] Stress-test graph replacement

## M4 — Graph Editor

- [x] Build React Flow workspace
- [x] Implement node library
- [x] Add ports and edge validation
- [x] Build Inspector
- [x] Build device picker backed by Windows endpoint discovery
- [x] Add searchable, direction-filtered device picker with explicit availability and duplicate-name labels
- [x] Add meters and signal activity (demo state)
- [x] Add right-click menus for canvas and nodes
- [x] Implement undo/redo, Ctrl+A, Ctrl+D, Delete/Backspace, and Escape shortcuts
- [ ] Add project save/load actions
- [ ] Add operational diagnostics panel

## M5 — Integrated MVP

- [ ] Integrate UI and Rust control plane
- [ ] Test physical device routing
- [ ] Test virtual cable routing
- [ ] Test microphone disconnect/reconnect
- [ ] Test graph editing while running
- [ ] Test start, stop and mute
- [ ] Test project save and load
- [ ] Perform Windows hardware acceptance tests
- [ ] Package a desktop build

## Later

- Nested graphs
- Presets and profiles
- Programmable DSP
- Per-application capture
- Custom signed virtual driver
- PipeWire/CoreAudio support
- Video processing

## Working agreement

Complete milestones sequentially.

Every completed task must include:
- Changed files
- Verification commands
- Results
- Known limitations

Never mark a task complete without evidence.
