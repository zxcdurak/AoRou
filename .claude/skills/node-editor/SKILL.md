---
name: node-editor
description: Build and review the React Flow node editor, ports, edges, inspector, and audio signal visualization for AuRou.
---

# Node Editor Engineering

Use this skill for React Flow UI tasks.

## Checklist

- Use typed node and edge data.
- Keep source ports on the right.
- Keep target ports on the left.
- Validate connections before accepting them.
- Support fan-out.
- Require explicit Mixer nodes for mixing.
- Reject unsupported feedback cycles.
- Preserve missing device nodes.
- Separate active graph from editable graph.
- Separate project save status from engine activation.
- Avoid unnecessary full-graph renders.
- Aggregate audio meters rather than transferring PCM.
- Support keyboard navigation and visible focus.
- Keep signal visualization restrained.

Read docs/UI_DESIGN.md before changes.
