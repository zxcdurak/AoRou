# AuRou — Technical Architecture

Status: Evolving architecture; M0 complete, M1 endpoint diagnostics verified, M2 graph compiler and core offline DSP in progress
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
- Rust user-mode control plane and real-time engine
- Windows WASAPI through windows-rs
- AuRou-owned Windows virtual audio driver; prototype target: WDK C++ with PortCls/WaveRT, subject to a feasibility prototype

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
Rust Real-Time Audio Engine
    |
    v
WASAPI clients -> Windows Audio Engine -> Physical endpoints
                         |
                         v
             AuRou Virtual Audio Driver
                         |
                         v
          Paired Windows render/capture endpoints

The AuRou driver is a separate kernel-mode component in the signed product package. The app streams through normal WASAPI endpoints; driver installation and servicing use an explicit, administrator-approved installer flow. Do not send raw PCM through Tauri IPC.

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
- Enumerate physical and AuRou-owned endpoints
- Negotiate endpoint formats against the graph format
- Capture and render audio, including loopback
- Handle device invalidation and endpoint-specific clocks

AuRou virtual audio driver:
- Publish one or more stable, named Windows endpoint pairs: a render/playback side and its paired capture/recording side
- Move stream data between each pair through bounded, preallocated driver buffers
- Report supported formats and stream/device state to the Windows audio stack
- Keep graph routing, DSP, conversion policy, and user-facing control in the Rust user-mode app
- Perform no filesystem work, logging, blocking waits, or unbounded allocation in real-time stream paths

Driver packaging and servicing:
- Keep the kernel driver and its signed INF/catalog package separate from the Tauri binary while shipping them together
- Require an explicit user action and administrator approval for install, repair, update, and removal
- Never change Windows default devices or lower system security settings automatically

## 4. Graph model (M2)

Current frontend model (`src/graph.ts`):

- Node descriptors define typed ports and channel constraints.
- Editor connection checks cover channel compatibility, occupied inputs, self-connections, and cycles; fan-out is allowed.
- Mixer inputs are explicit; Channel Mapper represents mono-to-stereo conversion.
- Frontend parameter controls remain local editor state and are not submitted to the Rust processors.

Current Rust M2 modules (`src-tauri/src/graph.rs`, `src-tauri/src/dsp.rs`):

- The graph model validates nonempty and unique node IDs, referenced nodes, named ports, occupied inputs, mono/stereo compatibility, explicit Mixer inputs, duplicate edges, and cycles.
- Graph compilation validates structure and returns a deterministic source-to-sink topological order. Executor construction validates DSP parameters and prepares processors and block buffers.
- `src-tauri/src/graph_executor.rs` prepares a bounded block executor with preallocated per-node buffers. Each block routes input buffers through Gain, Mute, three-band peaking EQ, linked-channel sample-peak Limiter, pass-through Meter, Channel Mapper, and Mixer nodes to a selected Output node without heap allocation in the processing loop.
- Runtime parameter update methods change Gain, Mute, EQ, and Limiter settings between block calls. EQ uses independent filter state per interleaved channel; updating a band resets that band's state.
- Meter records peak, RMS, dBFS, and clipping for the most recently processed block; callers query the reading from Rust. Frontend telemetry publication is not connected.
- Limiter applies immediate attenuation above its configured ceiling, then exponential release. It is not an oversampled true-peak limiter.
- Mixer sums aligned input slices without implicit normalization or clipping. Non-finite input and intermediate samples are replaced with silence.
- Deterministic tests cover compiler validation, integrated multi-node execution, block errors, runtime parameter changes, EQ response and bounds, Meter readings, Limiter behavior, Channel Mapper output, and standalone DSP primitives.

This is a Rust block-processing API, not a running WASAPI engine. The caller must provide source blocks and an output buffer. Graph construction and its allocations happen outside processing; the executor API does not perform Tauri graph transfer, device I/O, graph activation, queue draining, or real-time scheduling.

M3 block runtime (`src-tauri/src/control_queue.rs`, `src-tauri/src/graph_activation.rs`, `src-tauri/src/audio_engine.rs`): fixed-capacity `rtrb` SPSC queues carry parameter commands, prepared graphs, and reclaimed processors. Queue creation and destruction stay on the control side; queue reads/writes are lock-free and nonblocking. `AudioBlockEngine::prepare` validates the initial graph and allocates processors/buffers on the control side; the prepared runtime can then move to an audio callback or worker. At each block boundary it activates at most one newer graph revision, returns the old processor to the control side, and defers further swaps if the reclaim queue is full. Stale graph revisions are returned for control-side disposal. It drains at most 32 parameter commands per block, skips stale commands, holds future-revision commands until activation, and counts invalid updates without logging or allocating. Limiter updates preserve the current gain envelope. This block runtime is not yet wired to WASAPI or a production audio thread.

Example editor graph (demo only):
Microphone → Channel Mapper → Gain → Parametric EQ → Audio Output

Implemented project contract (`src-tauri/src/project.rs`):
- Version 1 JSON document with strict format/version checks and structured validation errors
- Typed node variants store DSP settings, bypass/mute state, channel layout, editor position, and optional stable device endpoint ID plus last-known display name
- Edges store stable IDs and named source/target ports; optional viewport state stores pan and zoom
- Unknown fields in v1 are rejected; unsupported schema versions are rejected rather than interpreted as v1
- The codec validates document structure and parameter ranges but does not replace full graph port/cycle validation before activation

Not implemented yet:
- Mapping/serialization of frontend graph revisions into the Rust project document or runtime graph, or a Tauri graph command
- Offline file rendering/export; the block API only writes to a caller-provided buffer
- Production WASAPI format negotiation across engine and virtual driver formats
- AuRou virtual audio driver, cable-pair management, and signed installer
- WASAPI-driven real-time graph activation, endpoint I/O buffers, and scheduling
- Local project file reads/writes, editor save/load actions, and frontend mapping to/from the v1 project document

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

Initial platform: WASAPI shared mode for physical and AuRou-owned virtual endpoints.

AuRou virtual cable contract:
- Each named cable is a Windows render/playback endpoint paired with a capture/recording endpoint.
- Audio written to the render side is available from its paired capture side through a bounded driver-managed stream buffer.
- In a graph, a cable capture endpoint can be a source and another cable's render endpoint can be a destination. Using the same cable pair as both source and destination must be rejected or warned about to prevent feedback.
- The Rust engine opens all cable streams through WASAPI; driver communication does not use Tauri IPC.
- The architecture supports multiple isolated named pairs; the first feasibility prototype may begin with one pair.

Driver implementation boundary:
- Evaluate Microsoft's SysVAD PortCls/WaveRT sample as the starting reference. It demonstrates virtual endpoints, but its simulated capture/loopback tone is not the stream transport AuRou needs.
- Prototype a real render-to-capture bridge with bounded buffers and verify format negotiation, multiple clients, stream start/stop, and device invalidation before committing to a production driver design.
- Keep audio graph and DSP processing in the Rust user-mode engine; the driver only publishes endpoints and transports streams.
- Do not assume physical endpoints, virtual endpoints, or the graph share one format or clock. Define bounded buffering, conversion placement, underflow/overflow behavior, and drift compensation before enabling cross-device graph execution.

Driver release and safety:
- Ship the driver package with AuRou, but make install, repair, update, and removal explicit user actions that require administrator approval.
- Development signing and release signing are separate release-engineering tasks. Validate on a dedicated test environment; never change boot security settings or Windows audio defaults automatically.

Microsoft references:
- [Virtual audio devices](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/virtual-audio-devices)
- [SysVAD virtual audio device driver sample](https://learn.microsoft.com/en-us/samples/microsoft/windows-driver-samples/sysvad-virtual-audio-device-driver-sample/)
- [Developing a WaveRT miniport driver](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/developing-a-wavert-miniport-driver)
- [Windows driver signing tutorial](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/windows-driver-signing-tutorial)
- [Driver signing for public release](https://learn.microsoft.com/en-us/windows-hardware/drivers/develop/signing-a-driver-for-public-release)

Do not assume all devices can use the internal graph format.

## 8. Project files

Use versioned JSON documents. The Rust v1 contract is `ProjectDocumentV1` in `src-tauri/src/project.rs`:

- Envelope: `format` (`aurou-project`), `schemaVersion` (`1`), stable opaque `projectId`, `graph`, and optional `viewport`
- Each node stores its stable ID, editor position, tagged node kind, channel layout, and kind-specific settings
- Microphone, System Audio, and Audio Output nodes may store a device reference with the stable Windows endpoint ID and last-known display name; keeping that ID preserves missing devices
- Edges store stable IDs and named source/target ports
- Viewport stores canvas pan and zoom; labels, port descriptors, and other derived UI decoration are rebuilt by the editor
- V1 rejects unknown fields and unsupported versions; later versions require an explicit migration path
- The codec validates IDs, references, finite positions, viewport values, and supported parameter bounds. Full graph port/cycle validation still runs before activation

The codec currently serializes/deserializes JSON strings only. Filesystem access, editor save/load actions, and mapping between React Flow and this DTO are separate M4/M6 work. Never store captured audio or PCM buffers in project files.

## 9. Frontend organization

Suggested structure:

driver/             # Windows WDK virtual audio driver, INF/package, signing metadata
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
M5: AuRou virtual audio driver and cable pairs
M6: Integrated Windows MVP

Do not build the complete editor before the critical audio
feasibility questions are understood.
