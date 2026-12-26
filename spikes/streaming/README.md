# Streaming test (throwaway)

Phase 1 test: can the laptop screen be streamed and controlled well enough over one WebSocket?
Nothing here is product code. Delete this folder once Phase 6 and 7 have taken what they need.

- `src/main.rs`: captures an X display, encodes H.264 and sends it over a WebSocket. Applies input only with `--allow-input`.
- `src/bin/pattern.rs`: test picture with a machine-readable clock, used to measure delay. Prints the clicks and keys it receives.
- `src/client.html`: the test page. It decodes with WebCodecs and reports its measurements back to the server.

The server listens on 127.0.0.1 only and needs the token it prints at startup.

## Results (2026-12-22, 1920x1080, H.264 over one WebSocket)

| Viewer | Encoder | Frames/s | Delay | Tap to visible result |
| --- | --- | --- | --- | --- |
| Chrome on the laptop, clock strip only | AMD (`vah264enc`) | 59 | 35 ms | 41 ms |
| Chrome on the laptop, clock strip only | Software (`x264enc`) | 60 | 27 ms | 32 ms |
| Phone emulator through the SSH tunnel | AMD | 48-52 | 75-85 ms | 123-125 ms |

- Real desktop, view-only: 58-60 frames/s. AMD encoding uses about one processor thread, software about two.
- Delay runs from the picture being drawn on the laptop to the frame being drawn in the page. It leaves out the screen's own refresh time.
- The laptop figures come from one short run each.
- The tunnel's round trip is about 26 ms. A real phone on Wi-Fi was not tested.
- Letting frames queue up is what costs time: with a slow viewer and 3 frames in transit, delay rose to about 150 ms.
- `nvh264enc` did not start on this laptop.
- WebRTC was not measured. It needs the `gstreamer1.0-nice` package, and its UDP traffic can't go through SSH.
