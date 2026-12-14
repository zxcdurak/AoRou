# AuRou — UI/UX Design Specification

Platform: Windows 11 desktop
Design tool: Figma
Implementation: React, TypeScript, React Flow
Visual language: Modern Technical Audio Workspace
UI language: English

## 1. Design goal

Make audio routing understandable at a glance.

A user should immediately understand:
- Where audio enters
- Which processing nodes are involved
- Where audio is routed
- Whether signal is active
- Which device or connection is failing

Prioritize clarity, precision, and performance.

## 2. Workspace

Main layout:

Top Toolbar
  Project / Undo / Redo / Engine / Master Mute / Settings

Left Panel
  Node Library / Search

Center
  Graph Canvas

Overlay
  Selected Node Settings / Inspector

Bottom Bar
  Engine Status / Warnings / Diagnostics

The Canvas must remain the dominant area. Node settings open in a centered modal over the canvas, with a dimmed backdrop. Close with Escape, the close control, or a click outside the dialog.

The node library side panel should be resizable and collapsible.

## 3. Canvas interactions

Support:
- Add node
- Move node
- Connect ports
- Remove connection
- Select node
- Multi-select
- Delete
- Duplicate
- Undo / Redo
- Pan / Zoom
- Fit View
- Context menu
- Keyboard navigation

Avoid conflicting gestures for panning and box selection.

## 4. Node anatomy

A node contains:
- Category icon
- Node type
- Device or custom name
- Input/output ports
- Main parameter
- Status
- Optional compact meter

Sizes:
- Compact
- Standard
- Wide

States:
- Default
- Hover
- Selected
- Focused
- Active
- Muted
- Bypassed
- Warning
- Error
- Missing
- Pending

## 5. Ports and edges

Input ports are on the left.
Output ports are on the right.

MVP audio types:
- Mono
- Stereo

Distinguish types by more than color.

Edge states:
- Idle
- Hover
- Selected
- Active
- Muted
- Warning
- Error
- Pending

Reject invalid connections and feedback cycles with explanation.

## 6. Signal visualization

Show:
- No Signal
- Active Signal
- High Level
- Clipping
- Muted
- Device Unavailable
- Engine Stopped

Prefer restrained stroke changes and compact meters. The current node meter uses measured output peak telemetry and exposes clipping as a separate state.

Do not require full PCM transfer to the frontend.

Avoid expensive particle effects on every edge.

## 7. Inspector

Support:
- Numeric input
- Slider
- Toggle
- Select
- Reset
- Bypass
- Tooltip
- Advanced sections
- Meters
- EQ response visualization

The EQ curve must represent configured filter response, not an
invented live spectrum.

## 8. Device UX

The device picker shows:
- Display name and input/output direction
- Available endpoints first; unavailable endpoints in a clearly labeled, collapsible section
- Text status for available, disabled, not present, unplugged, or missing devices; do not rely on color alone
- Selected state and a clear Unassigned action
- Search by display name or endpoint ID
- A short endpoint ID suffix when friendly names repeat; never merge distinct endpoint IDs
- A clear AuRou-owned virtual/physical label when endpoint ownership is known
- Paired AuRou cable endpoints with a shared cable name and clear Playback/Recording directions

Keep unavailable and missing assignments visible. Preserve the assigned endpoint ID until the user explicitly chooses a replacement or clears it. Allow explicit device replacement. Provide keyboard access, visible focus, and a bounded scroll area for long endpoint lists. A device name may be unavailable; show a readable fallback label while retaining the endpoint ID.

For microphone assignments, provide an explicit **Test microphone (3 sec)** action in the desktop app. Keep it disabled when no active input endpoint is assigned. Show progress, the endpoint's reported format (including valid precision when it differs from container depth), and packet/frame summary; explain that samples are discarded and never saved or sent to the UI. Never start capture when selecting a device or opening the app.

For output assignments, provide an explicit **Test output (3 sec)** action. Keep it disabled when no active render endpoint is assigned. Explain that it plays a low-level 440 Hz tone at −36 dBFS only after the user presses the button; show the endpoint's format (including valid precision when it differs from container depth) and submitted frame count. Never change Windows audio settings or play the tone automatically.

For System Audio assignments, provide an explicit **Test loopback (3 sec)** action. Keep it disabled when no active render endpoint is assigned. Explain that output audio must be playing for non-silent packets; show format (including valid precision when it differs from container depth) and packet/frame summary, and state that captured samples are discarded. Never start loopback automatically.

AuRou's MVP includes its own virtual audio driver and paired cable endpoints. Show each cable as a clearly named Windows Playback/Recording pair and label AuRou-owned endpoints in the device picker. Keep assignments visible when the driver is missing or unavailable. Show driver status and version in diagnostics, and require an explicit user action plus Windows administrator approval for install, repair, update, and removal. Never change Windows default devices or enable monitoring automatically.

## 9. Engine states

- Stopped
- Starting
- Running
- Stopping
- Error

Separate:
- Unsaved project edits
- Pending graph changes
- Active graph revision
- Master mute state

## 10. Recommended dark palette

Canvas: #14171D
Panel: #1C2027
Node: #262B34
Border: #454E5C
Text: #E3E7EE
Secondary Text: #A5ADBA
Source: #5AAEEB
Processing: #BBA0E6
Output: #65D6A4
Warning: #E8B35D
Error: #E36B72

These are starting colors, not immutable final tokens.

Use a 4px spacing scale and restrained shadows.

## 11. Accessibility

- Visible keyboard focus
- Accessible labels
- Sufficient contrast
- Do not communicate status with color alone
- Large enough port interaction targets
- Reduced-motion mode
- Windows DPI scaling support

Test 1280x720, 1920x1080 and 2560x1440 layouts.

## 12. Required Figma deliverables

- Foundations and design tokens
- Reusable UI components
- Node library components
- Port and edge variants
- Main Workspace
- Inspector
- Device Picker
- Diagnostics
- Settings
- Project dialogs
- Onboarding
- Error and missing-device states
- Interactive prototype
- Developer handoff

## 13. Design references

Study patterns from:
- Unreal Engine Blueprints
- TouchDesigner
- Ableton Live
- Windows Fluent

Do not copy entire existing interfaces.

## 14. Acceptance criteria

- Simple routes are understandable without instructions.
- Audio direction is unambiguous.
- Mono/stereo and fan-out are clear.
- Mixing uses an explicit Mixer.
- Invalid connections have understandable feedback.
- Signal activity is visible without visual noise.
- Engine and project states are distinct.
- Missing devices remain in the graph.
- Critical controls remain reachable.
- Components can be implemented with React/CSS/SVG.
