# AuRou — Product Specification

Status: Initial MVP specification; AuRou-owned virtual audio driver is part of the MVP target, implementation pending
Platform: Windows 11 x64
UI language: English
Architecture: Windows-first; native virtual cable endpoints are Windows-specific in the MVP

## 1. Product

AuRou is a desktop application for visual audio routing and
real-time audio processing.

Users create audio graphs by connecting nodes. A graph describes
where audio comes from, how it is processed, and where it goes.

Example:

Microphone -> Gain -> EQ -> Audio Output

More advanced:

Microphone -> EQ -> Virtual Cable Output
System Audio -> Mixer -> Headphones

## 2. Primary users

- Streamers and content creators
- Voice chat and conference users
- Musicians and audio enthusiasts
- Developers and advanced Windows users
- Beginners who need understandable audio routing

## 3. MVP features

Status: M0 completed; M2 graph editing and frontend validation are present. Rust compiles and executes bounded graph blocks using preallocated buffers for Gain, Mute, Mixer, EQ, Limiter, Meter, and Channel Mapper nodes, with deterministic DSP tests. UI graph transfer, WASAPI graph I/O, and the real-time engine are not implemented.

FR-01: Enumerate available Windows audio input devices. [Implemented and verified on Windows hardware]
FR-02: Enumerate available Windows audio output devices. [Implemented and verified on Windows hardware]
FR-03: Capture audio from selected microphone endpoints. [Three-second diagnostic probe implemented and hardware-verified. The initial result was 48 kHz, stereo, 32-bit IEEE float; 143,520 frames, 299 packets, zero silent packets, one discontinuity in 3,000 ms. A follow-up input probe reported the same format, 143,503 frames across 299 packets in 3,004 ms, zero silent packets, and one discontinuity. The probes report format and packet counts only; they are separate from Rust graph processing, which currently handles caller-supplied offline blocks and is not connected to WASAPI.]
FR-04: Capture system playback audio using supported WASAPI loopback endpoints. [An explicit three-second packet-summary diagnostic is implemented and verified on Windows hardware while audio was playing through the selected output: 48 kHz, stereo, 32-bit IEEE float; 143,520 frames across 299 packets in 3,001 ms; zero silent packets and one discontinuity. Sample contents are discarded and not sent through IPC.]
FR-05: Render processed audio to selected output endpoints. [A three-second output-only test tone probe is implemented and hardware-verified at 48 kHz, stereo, 32-bit IEEE float (144,000 frames submitted in 2,988 ms). Three follow-up output probe runs reported the same format and 144,000 frames submitted in 2,975–2,991 ms. Rendering processed graph audio remains unimplemented.]
FR-06: Provide AuRou-owned virtual audio cable pairs that appear as Windows playback and recording endpoints, with no third-party cable dependency. [Planned; driver and engine not implemented]
FR-07: Build and edit audio graphs with nodes and connections. [Completed]
FR-08: Support one-to-many routing (fan-out). [Completed]
FR-09: Combine multiple sources through an explicit Mixer node. [Completed]
FR-10: Validate graph structure and port compatibility. [Completed]
FR-11: Reject unsupported cycles and invalid connections. [Completed]
FR-12: Provide essential DSP processing nodes. [Rust block execution connects Gain, Mute, Mixer, three-band peaking EQ, linked-channel sample-peak Limiter, pass-through Meter, and mono-to-stereo Channel Mapper nodes with deterministic tests; transfer from frontend graph state and WASAPI graph I/O remain pending]
FR-13: Display aggregated signal activity and audio meters. [Rust Meter reports peak, RMS, dBFS, and clipping for the most recently processed block; frontend display and bounded engine telemetry are pending]
FR-14: Support start, stop, and global output mute. [Pending backend]
FR-15: Show unavailable devices without deleting graph nodes. [Implemented in the editor: unavailable and missing assignments remain visible; project persistence is pending]
FR-16: Save and load versioned local project files. [Version 1 JSON schema and Rust codec are defined; local file I/O, editor actions, and frontend/backend graph transfer are pending]
FR-17: Support undo and redo for graph editing. [Implemented in frontend]
FR-18: Display operational errors and diagnostics. [Pending backend]
FR-19: Support keyboard shortcuts and accessible controls. [Implemented in the frontend: undo/redo, Ctrl+A, Ctrl+D, Delete/Backspace, and Escape; accessible labeling is present on editor controls]
FR-20: Separate editable graph state from the active engine graph. [Pending engine integration]

Frontend graph model: typed port descriptors and connection checks for channel compatibility, occupied inputs, and cycles. Rust validates and compiles a typed graph into deterministic order, then executes bounded blocks through preallocated node buffers. The frontend graph is not yet mapped to the versioned project document or submitted to Rust, and the block executor is not connected to WASAPI or real-time activation. Example editor graph:
Microphone → Channel Mapper → Gain → Parametric EQ → Audio Output

Signal bars in node cards are static demo decoration, not measured audio activity. The Tauri desktop app discovers Windows endpoint names and IDs. The Inspector filters devices by direction, supports search by name or endpoint ID, separates available from unavailable endpoints, and distinguishes repeated names with ID suffixes. On the verified Windows machine, enumeration returned 56 endpoints; three required fallback names because Windows did not provide a readable friendly name. Graph assignments remain in memory and do not open devices or start capture/render. Gain/EQ controls edit frontend state only; no Tauri graph command transfers those values into the Rust block executor.

## 4. MVP node types

Sources:
- Microphone
- System Audio
- Test Signal

Processing:
- Gain
- Mute
- 3-Band Parametric EQ
- Pan / Balance
- Safety Limiter

Routing:
- Mixer
- Channel Mapper

Monitoring:
- Meter

Outputs:
- Audio Output

Physical outputs and AuRou-owned virtual cable render endpoints use the Audio Output node. AuRou-owned virtual cable capture endpoints are valid audio sources. Third-party virtual devices may still be selected as ordinary Windows endpoints, but they are not required for AuRou cables.

## 5. Audio model

Initial technical assumptions:

- PCM f32 within the processing graph
- Preferred internal sample rate: 48000 Hz
- Initial processing block size target: 256 frames
- Mono and stereo layouts
- Explicit handling of format conversion
- Explicit handling of independent device clocks
- Bounded buffering between asynchronous endpoints

These are engineering starting points, not guaranteed device
capabilities or fixed performance promises.

Actual WASAPI endpoint formats must be negotiated. Keep each endpoint's shared-mode mix format separate from the preferred 48 kHz f32 graph format. Current diagnostics use `GetMixFormat` and preserve container depth, valid precision, and optional channel-mask metadata; they do not implement conversion, channel mapping, or resampling.

AuRou's MVP includes its own virtual audio driver and one or more named cable pairs. Each pair exposes a Windows playback/render endpoint for applications to send audio into the cable and a paired recording/capture endpoint for applications to receive that stream. The driver provides endpoint and bounded stream transport; the Rust user-mode engine owns graph routing, DSP, format conversion, and control. AuRou connects to these endpoints through WASAPI just as it does to physical endpoints. Graph source and output assignments may use different cable pairs; routing a pair back into itself must be detected or clearly warned about to prevent feedback.

The driver package is part of AuRou's distribution but is installed, repaired, updated, or removed only after an explicit user action and Windows administrator approval. It must not change Windows default devices. Driver development and release signing are separate from the Tauri app build; the SysVAD sample is a reference for feasibility, not a production-ready driver.

## 6. User safety

- Do not automatically start microphone capture.
- Do not automatically enable monitoring.
- Do not emit test signals without explicit user action.
- Do not change Windows default devices automatically.
- Never silently replace a disconnected device.
- Warn about potentially dangerous audio feedback routes.
- Do not send audio to remote services.
- Driver installation, repair, update, and removal require an explicit user action and Windows administrator approval; never install or change Windows audio defaults automatically.
- Never disable Windows security protections to install or run the AuRou driver.

## 7. MVP exclusions

Not part of initial MVP:

- Arbitrary per-process audio capture
- User-programmable DSP execution
- Third-party plugin hosting
- Nested reusable graphs
- Video processing
- MIDI processing
- Cloud collaboration
- Linux and macOS builds

## 8. Future extensions

- Nested graphs and reusable components
- Profiles and presets
- Compressor and noise gate
- Spectrum analyzer
- Per-application audio routing
- Sandboxed programmable DSP
- Linux PipeWire adapter
- macOS CoreAudio adapter
- Video routing graph

## 9. Non-functional requirements

- The audio engine must not depend on UI rendering.
- Audio processing must avoid blocking work.
- Device disconnection must not crash the application.
- Invalid graphs must not replace the currently active graph.
- Project files must preserve missing device references.
- Measurements must be real, not simulated UI values.

Performance targets such as latency, xrun rate, and CPU utilization
must be established and verified during WASAPI prototyping.
