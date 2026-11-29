# M2 synthetic SPA fixture

Tracks #4. A React 19.1.1 app built with Vite 7.1.12. It uses hash routing, a form, localStorage and a same-origin JSON fetch. Direct and transitive dependencies are pinned by the committed `package-lock.json`. No external assets or native IPC are used.

Requires Node.js 20.19+ or 22.12+. From this directory, run `npm ci --ignore-scripts`, then `npm run build`. The build goes to `dist/`, which is gitignored. `npm run preview` serves it on a loopback URL for a browser.

## On the Velarium host

The build uses Vite's default `base` of `/`, so asset URLs are absolute (`/assets/...`). That works when `dist/` is served at the root of an origin:

```sh
host/target/debug/velarium-host --serve https://velarium.localhost=fixtures/m2/dist
```

The page loads its bundle as a module script with `crossorigin`. The host serves it from the same origin, so no CORS headers are needed. To mount the app under a sub-path instead, build with `--base=./`.

## Acceptance

`scripts/servo-host-m2-smoke.sh` runs in the `Servo host experimental` workflow under Xvfb. It builds the fixture, starts the host, and drives it with real X11 input through xdotool. The results are read back from the page.

`velarium-hooks.js` runs before the app and observes it from outside React. It defines `window.velariumFixtureLayout()` (element centres for clicking) and `window.velariumFixtureReport()` (the recorded results). It keeps its progress in sessionStorage. On a fresh webview it clears the fixture's localStorage key, so every run starts empty.

| Item | How it is checked |
| --- | --- |
| Initial Home view | The heading reads Home and the hash is empty on first render. |
| Details navigation | A real mouse click on the Details link. Then the heading reads Details and the hash is `#/details`. |
| Back and forward | The hooks call `history.back()` and then `history.forward()`, and wait for each `hashchange`. The heading reads Home, then Details. The host has no back/forward keys or buttons, so this step is scripted. Servo 0.8.0 fires `hashchange` on same-document traversal (`components/script/dom/window/history.rs`). |
| Keyboard focus and input | A real click on the input, then typed text. When the form is submitted, `document.activeElement` is the input and its value is the typed text. |
| Form submit | A real Enter key. Servo's implicit submission submits the form. The `submit` event's default is prevented by React, and the Stored output and localStorage both hold the value. |
| localStorage across reload | After the submit, the hooks call `location.reload()` once. The reloaded app reads the value back from localStorage. In Servo 0.8.0, localStorage lives in the storage thread for the whole process. It is backed by in-memory SQLite when no config dir is set (`components/storage/webstorage`). sessionStorage is kept per webview and origin, so the hooks' progress also survives the reload. |
| Same-origin fetch | The Fetch output reads `ok` from `fixture.json`. |
| CSS grid and system font | `getComputedStyle` reports `main` as `display: grid` with a 16px row gap. The body font is `system-ui, sans-serif` at 18px, and the heading has a non-zero size. Which face rendered is only visible in the screenshot. |

The smoke test saves the report (`m2-report.json`), a screenshot (`m2-fixture.png`) and the host log in the per-architecture `servo-host-evidence-<arch>` artifact (`x86_64`, `aarch64`). History API routing (non-hash) and bundled font coverage are follow-ups.
