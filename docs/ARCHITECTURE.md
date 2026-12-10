# AuRou — Technical Architecture

Status: Initial architecture
Target: Windows 11 x64

## 1. Technology stack

Desktop shell:
- Tauri 2

Frontend:
- React
- TypeScript
- Vite
- React Flow (@xyflow/react)

Audio backend:
- Rust
- Windows WASAPI through windows-rs

Development:
- Cargo
- npm
- rustfmt
- Clippy
- Git

Use additional libraries only when a concrete requirement justifies
them. Pin dependency versions through lockfiles.

## 2. Core architecture

React UI
    |
    v
Tauri Commands / Events
    |
    v
Rust Control Plane
    |
    v
Graph Validator / Compiler
    |
    v
Real-Time Audio Engine
    |
    v
Windows WASAPI Adapter
    |
    v
Physical / Virtual Audio Endpoints

Do not send raw PCM through Tauri IPC.

## 3. Separation of responsibilities

React:
- Render node editor (React Flow)
- Manage interaction state
- Display device information
- Display aggregated telemetry
- Show parameter inspector
- Show errors and diagnostics

Rust control plane:
- Device discovery
- Graph validation
- Graph revisions
- Project serialization
- Engine lifecycle management
- Parameter update dispatch
- Error handling

Real-time engine:
- Execute compiled graph
- Apply DSP processing
- Manage audio buffers
- Read control messages without blocking
- Produce bounded telemetry

WASAPI adapter:
- Enumerate endpoints
- Negotiate formats
- Capture and render audio
- Handle loopback
- Handle device invalidation
- Manage endpoint-specific clocks

## 4. Graph model (M2)

Current frontend model (`src/graph.ts`):

- Node descriptors define typed ports and channel constraints.
- Editor connection checks cover channel compatibility, occupied inputs, self-connections, and cycles; fan-out is allowed.
- Mixer inputs are explicit; Channel Mapper represents mono-to-stereo conversion.
- Gain and EQ parameters are editable in frontend state. These controls do not process audio.

Example editor graph (demo only):
Microphone → Channel Mapper → Gain → Parametric EQ → Audio Output

Not implemented yet:
- Rust graph model, validator, or processing-order compiler
- WASAPI format negotiation and device invalidation handling
- Real-time graph compilation, activation, and buffer management
- Project file serialization with device references
- Audio DSP processing and graph execution

Node meter bars remain static presentation placeholders and do not represent measured signal. Default device assignments are placeholders; a selected Windows endpoint displays its discovered name and stable ID.

## 4. Real-time rules

Inside real-time callbacks:

- No filesystem I/O
- No networking
- No logging
- No blocking locks
- No unbounded allocations
- No unbounded work
- No direct React or IPC calls
- No expensive destruction of graph state

Use preallocated buffers and bounded queues.

If a graph update cannot be applied safely, defer or reject it.

## 5. Graph rules

Graph nodes have:
- Stable identifiers
- Type identifiers
- Versioned parameters
- Typed input/output ports

Graph edges connect a source output port to a target input port.

The MVP graph is a directed acyclic graph.

Fan-out is allowed.

Mixing must use explicit Mixer nodes.

Mono/stereo incompatibilities must be validated.

Graph compilation should produce a deterministic processing order.

## 6. Runtime graph updates

Editable graph and active graph are separate.

Recommended state flow:

Edit -> Validate -> Compile -> Submit -> Activate -> Acknowledge

Graph revisions are explicit.

Only report a revision as Live after engine activation.

The real-time thread must not destroy large graph structures.

## 7. Audio endpoint architecture

Current M1 implementation: Rust exposes a Tauri command that enumerates Windows capture and render endpoints, returning endpoint ID, friendly name, direction, state, and availability. The Inspector filters devices by input/output direction, searches by name or endpoint ID, lists available endpoints first, and keeps unavailable endpoints behind an explicit disclosure. Repeated friendly names are distinguished by an endpoint ID suffix; endpoints without a readable friendly name receive a fallback label. Windows hardware enumeration found 56 endpoints, including three whose friendly names could not be read. The editor can assign an endpoint ID to a source/output node in its in-memory graph. Enumeration and assignment do not open endpoints or start capture/render. Device lists refresh on demand. A Windows hardware check observed an endpoint disappear after physical disconnection and reappear after reconnection followed by Refresh. During an active microphone diagnostic, unplugging the endpoint caused `IAudioCaptureClient::GetNextPacketSize` to fail with `0x88890004` (`AUDCLNT_E_DEVICE_INVALIDATED`); after reconnection and Refresh, the endpoint was available and a new diagnostic succeeded at 48 kHz, stereo, 32-bit IEEE float, with 140,815 frames across 295 packets in 3,011 ms, zero silent packets, and four discontinuities. During an active output test, unplugging the endpoint caused the buffer-padding query to fail with `0x88890004` (`AUDCLNT_E_DEVICE_INVALIDATED`); the application remained responsive, and output testing worked again after reconnection. The output node remained assigned to the same CMF Buds Pro 2 endpoint (ID suffix `…60754ae`) while its status changed from Available to Not present and back to Available; the output test played after reconnection. This confirms assignment retention in the current app session; persistence across an app restart remains unverified.

Capture, loopback, and render diagnostics use one `EndpointAudioFormat` model for sample rate, channel count, container and valid bit depth, block alignment, encoding, and optional WAVEFORMATEXTENSIBLE channel mask. An absent channel mask remains unknown; channel count does not imply a speaker layout. These are endpoint mix-format details from `GetMixFormat`, not the internal graph format. Runtime sample conversion, channel mapping, and resampling remain unimplemented.

The Inspector provides an explicit three-second microphone diagnostic for an assigned active input. Its Tauri command runs WASAPI on a blocking worker, queries `IAudioClient::GetMixFormat`, and initializes shared mode with that endpoint format. It drains and releases capture packets while counting frames, silence, and discontinuities; sample contents are discarded in Rust. IPC returns only format metadata and bounded summary counts. It never starts automatically, saves audio, or executes the graph. Hardware verification succeeded on the user's Windows endpoint: 48 kHz, two channels, 32-bit IEEE float; 143,520 frames across 299 packets in 3,000 ms; zero silent packets and one discontinuity reported. A follow-up input probe also reported 48 kHz, stereo, 32-bit IEEE float; 143,503 frames across 299 packets in 3,004 ms; zero silent packets and one discontinuity. The discontinuity remains an observation for later packet-handling work.

The Inspector also provides an explicit three-second output test for an assigned active render endpoint. A Tauri command runs on a blocking worker, queries the endpoint mix format, and renders a 440 Hz tone at −36 dBFS through WASAPI shared mode. The test reports format and submitted frame count only; it does not change Windows audio settings or execute the graph. Playback begins only after the user presses the test button. Hardware verification succeeded: 48 kHz, stereo, 32-bit IEEE float; 144,000 frames submitted in 2,988 ms. Three follow-up output probe runs reported the same format and 144,000 frames submitted in 2,975–2,991 ms.

For an assigned render endpoint, the System Audio Inspector provides a separate explicit three-second loopback diagnostic. It initializes shared mode with `AUDCLNT_STREAMFLAGS_LOOPBACK`, drains and releases capture packets, and reports only format and aggregate frame/packet/silence/discontinuity counts. Samples are discarded in Rust; the action does not start automatically. Hardware verification succeeded while audio was playing through the selected output: 48 kHz, stereo, 32-bit IEEE float; 143,520 frames across 299 packets in 3,001 ms; zero silent packets and one discontinuity reported.

Initial platform: WASAPI shared mode.

Investigate:
- Capture endpoints
- Render endpoints
- WASAPI loopback capture
- Format negotiation
- Packet discontinuities
- Device removal
- Independent device clocks
- Bounded resampling and drift compensation

Do not assume all devices can use the internal graph format.

A third-party signed virtual audio cable is sufficient for the MVP.

## 8. Project files

Use versioned JSON documents.

Store:
- Schema version
- Project identifier
- Nodes
- Edges
- Parameters
- Layout
- Device references
- Audio settings

Store stable device identifiers, not just display names.

Do not store raw captured audio in project files.

## 9. Frontend organization

Suggested structure:

src/
  features/
    graph/        # Graph model, typed ports, validation, descriptors (src/graph.ts)
    devices/      # Device discovery, WASAPI adapter
    inspector/    # Parameter inspector (src/Inspector.tsx)
    meters/       # Signal activity meters
  components/    # UI components: AudioNode, EQPlot, DevicePicker
  lib/
    graph/        # Graph utilities (src/graph.ts)
    ipc/          # Tauri commands for device control
  styles/        # CSS variables (src/App.css)

Do not reorganize a working starter application without a
specific implementation milestone.

## 10. Rust organization

Start simple with the existing Tauri crate.

Possible future workspace crates:

- graph-model
- graph-compiler
- audio-engine
- audio-dsp
- audio-platform
- audio-wasapi
- project-store

Extract crates only when useful boundaries become clear.

## 11. Design patterns

- Dataflow graph
- Directed acyclic graph
- Ports and Adapters
- Adapter for OS audio backends
- Registry for node descriptors
- Command for editor operations
- Snapshot / revision-based runtime state
- State Machine for devices and engine
- Bounded producer-consumer queues
- Composite for future nested graphs

## 12. Testing strategy

- Unit tests for graph validation
- Unit tests for DSP calculations
- Offline graph rendering tests
- Tests with fake audio endpoints
- Buffer underflow and overflow tests
- Graph revision tests
- Device disconnect tests
- UI interaction tests
- Manual Windows hardware tests

Real hardware results must be reported separately from mocks.

## 13. Development order

M0: Toolchain and project foundation
M1: WASAPI proof of concept
M2: Graph model and offline DSP
M3: Real-time processing engine
M4: React Flow editor
M5: Integrated Windows MVP

Do not build the complete editor before the critical audio
feasibility questions are understood.
