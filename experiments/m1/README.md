# Native Servo host experiment

Tracks #3. This is direct embedding, not a wrapper around servoshell.
The source is adapted from the pinned upstream winit_minimal example under MPL-2.0; the rest of Velarium retains its own licensing. The build script stages this source into the pinned Servo workspace to reuse its existing dependency lockfile. No changes to Velarium's main Cargo workspace.

On a disposable Linux x86-64 machine, run bash scripts/servo-host.sh --bootstrap from the repository root, then run the printed executable with the fixture file. The manual Servo host experimental workflow attempts the same build and a virtual-display lifecycle smoke test. It is not a production build or automated release.

Verify the visible fixture, click Increment, enter text, resize, and close the window. Record screenshot, logs, build duration and machine characteristics. The automated first-paint marker does not establish DOM correctness. Keyboard mapping is deliberately minimal; modifiers, IME, scroll and accessibility need follow-up. No IPC, remote entry URL or native capabilities are exposed. Local files must be trusted; this is not a sandbox or production kiosk.

The experiment must compile and pass interactive acceptance before M1 closes.
