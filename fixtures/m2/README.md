# M2 synthetic SPA fixture

Tracks #4; does not complete M2. Requires Node.js 22.12+ (22.x recommended).
From this directory, run npm install --ignore-scripts, npm run build, and npm run preview. Use the printed loopback URL. Direct dependencies are pinned; generate and review a package-lock.json before treating this as a reproducible baseline. No external assets or native IPC are used.

Acceptance on the actual Velarium host: initial Home view, Details navigation and browser back/forward, keyboard focus and input, form submit, localStorage persistence across reload, successful same-origin JSON fetch, CSS grid and system font rendering. Record engine revision, OS, viewport, observed results and screenshots. Clear fixture storage between runs. History API routing and bundled font coverage remain follow-ups. Do not claim React compatibility until executed on the native host.
