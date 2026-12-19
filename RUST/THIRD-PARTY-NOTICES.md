# Third-party components

This rewrite preserves the original Keyboard-Overlay MIT notice in LICENSE.

Keyloom links open-source Rust libraries. Cargo.lock records exact versions and package checksums. Principal components include:

| Component | License |
| --- | --- |
| egui, eframe, epaint, egui-glow, egui-winit | MIT OR Apache-2.0 |
| glow, glutin, glutin-winit | MIT OR Apache-2.0 |
| winit | Apache-2.0 |
| windows-sys, windows-targets | MIT OR Apache-2.0 |
| serde, serde_json | MIT OR Apache-2.0 |
| crossbeam-channel | MIT OR Apache-2.0 |
| image | MIT OR Apache-2.0 |
| rfd | MIT |
| tungstenite | MIT OR Apache-2.0 |
| sha2 | MIT OR Apache-2.0 |
| base64 | MIT OR Apache-2.0 |
| winresource (build only) | MIT |

egui embeds Ubuntu and Hack font resources under their accompanying licenses. Chinese glyphs use installed Windows fonts at runtime; no Microsoft font file is redistributed.

The distribution's licenses/ directory contains license/notice files for the Windows x64 dependency graph in Cargo.lock, including build dependencies and bundled font licenses. For crates that omit license texts from their published archive, assets/license-overrides/index.json records the upstream revision, source URL and SHA-256 of the included text. See licenses/index.json and the accompanying files for terms and attribution.
