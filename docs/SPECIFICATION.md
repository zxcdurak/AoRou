# AuRou — Product Specification

Status: Initial MVP specification
Platform: Windows 11 x64
UI language: English
Architecture: Windows-first, cross-platform-ready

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

Status: M0 completed; M2 graph editing model and validation are present in the frontend. User-triggered microphone capture and output-tone diagnostics are implemented; the audio engine and DSP are not implemented.

FR-01: Enumerate available Windows audio input devices. [Implemented and verified on Windows hardware]
FR-02: Enumerate available Windows audio output devices. [Implemented and verified on Windows hardware]
FR-03: Capture audio from selected microphone endpoints. [Three-second diagnostic probe implemented and hardware-verified. The initial result was 48 kHz, stereo, 32-bit IEEE float; 143,520 frames, 299 packets, zero silent packets, one discontinuity in 3,000 ms. A follow-up input probe reported the same format, 143,503 frames across 299 packets in 3,004 ms, zero silent packets, and one discontinuity. The probes report format and packet counts only; graph processing is not implemented.]
FR-04: Capture system playback audio using supported WASAPI loopback endpoints. [An explicit three-second packet-summary diagnostic is implemented and verified on Windows hardware while audio was playing through the selected output: 48 kHz, stereo, 32-bit IEEE float; 143,520 frames across 299 packets in 3,001 ms; zero silent packets and one discontinuity. Sample contents are discarded and not sent through IPC.]
FR-05: Render processed audio to selected output endpoints. [A three-second output-only test tone probe is implemented and hardware-verified at 48 kHz, stereo, 32-bit IEEE float (144,000 frames submitted in 2,988 ms). Three follow-up output probe runs reported the same format and 144,000 frames submitted in 2,975–2,991 ms. Rendering processed graph audio remains unimplemented.]
FR-06: Support output to third-party virtual audio cable devices already installed in Windows. [Planned]
FR-07: Build and edit audio graphs with nodes and connections. [Completed]
FR-08: Support one-to-many routing (fan-out). [Completed]
FR-09: Combine multiple sources through an explicit Mixer node. [Completed]
FR-10: Validate graph structure and port compatibility. [Completed]
FR-11: Reject unsupported cycles and invalid connections. [Completed]
FR-12: Provide essential DSP processing nodes. [Editor controls only; DSP pending]
FR-13: Display aggregated signal activity and audio meters. [Pending backend]
FR-14: Support start, stop, and global output mute. [Pending backend]
FR-15: Show unavailable devices without deleting graph nodes. [Implemented in the editor: unavailable and missing assignments remain visible; project persistence is pending]
FR-16: Save and load versioned local project files. [Pending]
FR-17: Support undo and redo for graph editing. [Implemented in frontend]
FR-18: Display operational errors and diagnostics. [Pending backend]
FR-19: Support keyboard shortcuts and accessible controls. [Implemented in the frontend: undo/redo, Ctrl+A, Ctrl+D, Delete/Backspace, and Escape; accessible labeling is present on editor controls]
FR-20: Separate editable graph state from the active engine graph. [Pending engine integration]

Frontend graph model: typed port descriptors and connection checks for channel compatibility, occupied inputs, and cycles. This is editor-side validation only; no Rust graph validator/compiler or audio runtime is present. Example editor graph:
Microphone → Channel Mapper → Gain → Parametric EQ → Audio Output

Signal bars in node cards are static demo decoration, not measured audio activity. The Tauri desktop app discovers Windows endpoint names and IDs. The Inspector filters devices by direction, supports search by name or endpoint ID, separates available from unavailable endpoints, and distinguishes repeated names with ID suffixes. On the verified Windows machine, enumeration returned 56 endpoints; three required fallback names because Windows did not provide a readable friendly name. Graph assignments remain in memory and do not open devices or start capture/render. Gain/EQ controls edit frontend state only.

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

Physical and third-party virtual devices use the Audio Output node.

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

## 6. User safety

- Do not automatically start microphone capture.
- Do not automatically enable monitoring.
- Do not emit test signals without explicit user action.
- Do not change Windows default devices automatically.
- Never silently replace a disconnected device.
- Warn about potentially dangerous audio feedback routes.
- Do not send audio to remote services.
- Do not install drivers without explicit approval.

## 7. MVP exclusions

Not part of initial MVP:

- Custom Windows virtual audio driver
- Creation of new OS-level virtual microphones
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
- Custom signed virtual audio driver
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
