# ADR 0001 — Servo-first independent framework

Status: proposed

Velarium targets Servo directly instead of wrapping Electron or Tauri. This allows an independently reusable Rust host with a consistent rendering engine. The trade-offs are upstream API churn, web compatibility gaps, platform build complexity and security maintenance. Validate these through early executable vertical slices. Keep downstream OS and business integrations outside this repository. Revisit after M2 if evidence warrants it.
