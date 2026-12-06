# AuRou — Claude Code Project Rules

## Mission

Build AuRou: a Windows-first visual audio routing and processing
desktop application.

## Stack

- Rust
- Tauri 2
- Windows WASAPI
- React
- TypeScript
- React Flow

## Mandatory reading

Before architecture changes, read:

- docs/SPECIFICATION.md
- docs/ARCHITECTURE.md
- docs/UI_DESIGN.md
- TASKS.md

## Working process

1. Inspect the existing project.
2. Explain the planned changes.
3. Work on one milestone at a time.
4. Keep changes focused and reviewable.
5. Verify the result.
6. Report actual results and outstanding risks.
7. Do not silently begin the next milestone.

## Engineering rules

- Keep audio processing in Rust.
- Keep React independent from raw audio PCM.
- Never send PCM buffers over Tauri IPC.
- Keep real-time processing free from blocking operations.
- Do not allocate or log inside audio callbacks.
- Keep unsafe Rust code small and documented.
- Validate graph changes before activating them.
- Use explicit types and structured errors.
- Prefer existing project conventions.
- Add dependencies only with justification.
- Keep dependency lockfiles.
- Do not invent API functionality.
- Do not report tests as passing unless executed.

## Security and device rules

- Never install drivers without user approval.
- Never change Windows audio defaults without approval.
- Never disable Windows security protections.
- Never auto-start microphone capture.
- Never auto-enable audio monitoring.
- Never send user audio to external services.
- Do not delete user files or overwrite documentation.

## Claude Code and Magpie

Respect existing Magpie configuration and instructions.

Use available project skills when relevant.

Do not install third-party skills or plugins automatically.

## Output format after work

Provide:
- Summary
- Files changed
- Commands executed
- Tests and results
- Remaining issues
- Proposed next milestone
