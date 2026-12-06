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

FR-01: Enumerate available Windows audio input devices.

FR-02: Enumerate available Windows audio output devices.

FR-03: Capture audio from selected microphone endpoints.

FR-04: Capture system playback audio using supported WASAPI
loopback endpoints.

FR-05: Render processed audio to selected output endpoints.

FR-06: Support output to third-party virtual audio cable devices
already installed in Windows.

FR-07: Build and edit audio graphs with nodes and connections.

FR-08: Support one-to-many routing (fan-out).

FR-09: Combine multiple sources through an explicit Mixer node.

FR-10: Validate graph structure and port compatibility.

FR-11: Reject unsupported cycles and invalid connections.

FR-12: Provide essential DSP processing nodes.

FR-13: Display aggregated signal activity and audio meters.

FR-14: Support start, stop, and global output mute.

FR-15: Show unavailable devices without deleting graph nodes.

FR-16: Save and load versioned local project files.

FR-17: Support undo and redo for graph editing.

FR-18: Display operational errors and diagnostics.

FR-19: Support keyboard shortcuts and accessible controls.

FR-20: Separate editable graph state from the active engine graph.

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

Actual WASAPI endpoint formats must be negotiated.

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
