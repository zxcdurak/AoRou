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
- [x] Define AuRou-owned virtual cable pairs as the MVP target; no third-party cable dependency

Exit criterion:
Basic audio routing is demonstrated on real Windows hardware.

Do not develop a custom driver in M1.

## M2 — Graph Model and DSP

- [x] Define typed ports and node descriptors
- [x] Implement graph validation
- [x] Detect forbidden cycles
- [x] Compile deterministic topological processing order with Rust structural and port validation
- [x] Implement Gain, Mute, Mixer, EQ and Channel Mapper DSP over caller-provided buffers
- [x] Execute compiled graph blocks with preallocated per-node buffers and caller-provided source/output blocks
  - Graph construction and buffer allocation stay outside processing; WASAPI and real-time activation remain M3/M6 work
  - Mixer sums without implicit normalization or clipping
- [x] Model Channel Mapper in the editor graph
- [x] Implement Channel Mapper mono-to-stereo audio processing
- [x] Implement three-band peaking EQ audio processing
- [x] Implement Meter block peak/RMS reporting and linked-channel sample-peak Limiter DSP
  - Meter readings are queried from the Rust block executor; UI telemetry remains a later integration task
  - Limiter uses instant attack and exponential release; true-peak oversampling is not implemented
- [x] Build deterministic graph validation and offline DSP unit tests
- [x] Define versioned project schema
  - Rust v1 JSON codec preserves typed node settings, layout, connections, viewport, and stable device endpoint references; local file actions and UI/backend transfer remain M4/M6 work

## M3 — Real-Time Engine

- [x] Implement preallocated per-node graph buffers in `GraphProcessor` (the initial WASAPI worker owns preallocated endpoint processing buffers)
- [x] Add bounded control queues
  - Lock-free SPSC queue carries revision-tagged, index-addressed parameter commands; enqueue/dequeue are nonblocking, and a full queue returns the rejected command
- [x] Apply bounded parameter commands on the audio side at block boundaries
  - `AudioBlockEngine` applies at most 32 commands per block, skips stale revisions, and counts rejected updates without logging or allocating
- [x] Separate control and real-time threads
  - `AudioThreadWorker` owns the prepared `AudioBlockEngine` on a dedicated OS thread, accepts nonblocking stop requests, and returns the stopped runtime to the control side after joining
- [x] Add an explicit initial WASAPI graph worker
  - Rust `WasapiGraphWorker` captures one selected microphone or loopback endpoint, processes the prepared graph, and renders to a distinct selected output; startup is explicit and shutdown joins the worker
  - Adapter requires 48 kHz mono/stereo 32-bit IEEE-float mix formats, maps mono/stereo endpoint layouts to graph layouts, and uses a bounded capture ring with occupancy-controlled linear interpolation. Atomic snapshots expose lifecycle and bounded packet/frame counters; `try_result` exposes completed stream errors without joining. Device invalidation requires explicit endpoint refresh/restart. Typed graph conversion and explicit Tauri/UI Start, Stop, status, and bounded per-node peak/RMS indicators are implemented. The user manually confirmed an audible Windows route; format/performance measurements and other-format conversion remain pending
- [x] Implement revision-based graph activation
  - Control prepares processors off-thread; audio side activates one newer revision at a block boundary and returns old/stale graphs through a bounded reclaim queue without destroying them in the audio path
  - Reclaim backpressure defers later swaps; parameter commands for a future revision remain queued until that revision activates
- [x] Handle underruns and overruns
  - `process_realtime_block` pads missing input frames with silence, discards excess input frames, caps processing at prepared capacity, and silence-fills the output tail; saturating counters record underrun, overrun, and rejected-block totals. The WASAPI worker passes capture underruns into this policy, counts silent/discontinuous packets, and stops explicitly on capture-ring overflow or endpoint invalidation; automatic device recovery remains pending
- [x] Implement parameter smoothing
  - Gain changes use a five-millisecond linear ramp with one shared gain value per interleaved frame, preserving stereo balance without allocating during processing
- [x] Add bounded aggregated telemetry
  - Fixed-size snapshots publish every 2,400 graph frames (20 Hz at 48 kHz) through a bounded SPSC queue; include cumulative engine counters, up to 8 Meter summaries, and measured output peak/RMS for at most 256 nodes. The Tauri status command returns the newest snapshot and the UI polls at 5 Hz; no PCM is exposed.
- [x] Stress-test graph replacement
  - Deterministic stress coverage runs 127 successive revisions under reclaim backpressure, verifies every retired revision is reclaimed once and every matching command is applied, and checks prepared-queue saturation/retry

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

## M5 — AuRou Virtual Audio Driver

- [x] Define paired Windows render/capture endpoints as AuRou's virtual cable contract
- [ ] Prototype a PortCls/WaveRT driver based on the SysVAD reference; validate the framework before production commitment
- [ ] Implement bounded render-to-capture stream transport for at least one named cable pair
- [ ] Define stable pair identity, supported formats, stream state, and multi-client behavior
- [ ] Package the driver with signed installation metadata and explicit administrator-approved install/update/remove actions
- [ ] Verify playback-to-capture with ordinary Windows applications
- [ ] Verify the AuRou engine can use cable capture endpoints as graph sources and cable render endpoints as graph destinations
- [ ] Test endpoint format negotiation, disconnection, underflow, overflow, and isolated multiple pairs

## M6 — Integrated MVP

- [ ] Integrate UI and Rust control plane
  - [x] Submit a typed graph snapshot and revision on explicit Start; expose Stop and lifecycle/error status in the editor
  - [ ] Add live graph replacement, telemetry display, and Windows hardware verification
- [ ] Test physical device routing
- [ ] Test routing through AuRou-owned virtual cable pairs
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
