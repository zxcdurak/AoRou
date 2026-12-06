# AuRou — Development Roadmap

## M0 — Project Foundation

- [ ] Verify Rust MSVC toolchain
- [ ] Verify Node.js and npm
- [ ] Verify C++ Build Tools
- [ ] Run Tauri desktop starter
- [ ] Confirm React + TypeScript build
- [ ] Add project documentation
- [ ] Configure Claude Code instructions
- [ ] Configure formatting and linting
- [ ] Add basic tests
- [ ] Create initial Git commit

Exit criterion:
Tauri starts on Windows, project structure is documented, and
basic checks run successfully.

## M1 — WASAPI Audio Proof of Concept

- [ ] Enumerate input devices
- [ ] Enumerate output devices
- [ ] Select endpoints by stable ID
- [ ] Capture microphone audio
- [ ] Render audio to an output
- [ ] Investigate WASAPI loopback
- [ ] Handle endpoint format negotiation
- [ ] Handle device disconnection
- [ ] Test independent endpoint clocks
- [ ] Investigate bounded resampling
- [ ] Verify routing through an installed virtual cable

Exit criterion:
Basic audio routing is demonstrated on real Windows hardware.

Do not develop a custom driver in M1.

## M2 — Graph Model and DSP

- [ ] Define typed ports and node descriptors
- [ ] Implement graph validation
- [ ] Detect forbidden cycles
- [ ] Compile topological processing order
- [ ] Implement Gain, Mute and Mixer
- [ ] Implement Channel Mapper
- [ ] Implement EQ, Meter and Limiter
- [ ] Build deterministic offline tests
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

- [ ] Build React Flow workspace
- [ ] Implement node library
- [ ] Add ports and edge validation
- [ ] Build Inspector
- [ ] Build device picker
- [ ] Add meters and signal activity
- [ ] Implement keyboard shortcuts
- [ ] Add project actions
- [ ] Add diagnostics panel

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
