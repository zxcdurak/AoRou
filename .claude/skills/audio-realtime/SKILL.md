---
name: audio-realtime
description: Review and implement real-time audio processing, DSP, WASAPI integration, and thread-safe graph execution in AuRou.
---

# Audio Real-Time Engineering

Use this skill for audio engine, DSP, buffering, and WASAPI tasks.

## Checklist

- Keep the audio callback non-blocking.
- Preallocate reusable audio buffers.
- Avoid unbounded allocation and destruction.
- Avoid logging and filesystem I/O in callbacks.
- Avoid blocking mutexes in real-time paths.
- Handle device format negotiation explicitly.
- Handle independent endpoint clocks.
- Use bounded communication queues.
- Validate parameter ranges.
- Prevent NaN and infinity from reaching outputs.
- Test underrun and overrun behavior.
- Keep hardware and fake-endpoint results separate.

Do not implement custom audio drivers without explicit approval.

Read docs/ARCHITECTURE.md before making changes.
