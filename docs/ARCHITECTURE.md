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

Current M1 implementation: Rust exposes a read-only Tauri command that enumerates Windows capture and render endpoints, returning endpoint ID, friendly name, direction, state, and availability. The Inspector filters by input/output direction, searches by name or endpoint ID, lists available endpoints first, and keeps unavailable endpoints behind an explicit disclosure. Repeated friendly names are distinguished by an endpoint ID suffix; endpoints without a readable friendly name receive a fallback label. Windows hardware verification found 56 endpoints, including three whose friendly names could not be read. The editor can assign an endpoint ID to a source/output node in its in-memory graph. Enumeration and assignment do not open endpoints or start capture/render.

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
