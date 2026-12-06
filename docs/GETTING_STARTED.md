# AuRou — Getting Started

## Requirements

- Windows 11 x64
- Git
- Rust MSVC toolchain
- C++ Desktop Build Tools
- Windows SDK
- Node.js LTS
- npm
- WebView2
- VS Code
- Claude Code

## Project root

The project root is the directory containing:

- package.json
- src/
- src-tauri/
- CLAUDE.md

## Commands

Install dependencies:

    npm install

Start the desktop application:

    npm run tauri dev

Build frontend:

    npm run build

Check Rust formatting:

    cargo fmt --manifest-path src-tauri/Cargo.toml -- --check

Run Rust tests:

    cargo test --manifest-path src-tauri/Cargo.toml

Start Claude Code:

    claude

## Claude Code

Claude Code reads CLAUDE.md from this project.

Additional project rules are in docs/CLAUDE_RULES.md.

Project skills are located in .claude/skills/.

## Development order

Read TASKS.md and start with milestone M0.

Do not start a full WASAPI engine or virtual driver without first
checking the current milestone and architecture.

## Git

The repository is local until a remote is configured.

The initial commit does not publish the code to GitHub.
