# Working on `parallax-gui`

Read the root `AGENTS.md` first. This file adds the engineering rules for the
web GUI (`crates/parallax-gui/`, `crates/parallax-gui-web/`, and GUI assets
under `assets/`).

Ambitious visual design, typography, and motion are welcome here — build them
on clean, testable Rust/Dioxus, CSS, and WebGL primitives so the UI stays
reliable as the codebase grows.

## JavaScript and DOM boundaries

- **Default to Rust/Dioxus and Tailwind CSS** (`crates/parallax-gui/assets/input.css`).
  Only reach for JavaScript where Dioxus/WASM genuinely cannot do the job
  cleanly (e.g. WebGL rendering in `assets/source/bead.js` /
  `crates/parallax-gui/assets/js/bead-stage.js`, or the anti-FOWT theme boot
  script in `theme.js`).
- **No large JS strings inside `.rs` files.** Keep scripts in standalone `.js`
  files under `crates/parallax-gui/assets/js/`, embed them with `include_str!`,
  and check syntax with `node --check <file>`.
- **Never mutate DOM nodes owned by Dioxus.** Do not clone/re-insert nodes for
  exit animations, rewrite Dioxus-managed SVG `d` paths, or inject children
  into Dioxus containers. That fights virtual-DOM reconciliation and leaves
  stale nodes or crashes on re-render.
- **No document-wide `MutationObserver({ subtree: true })` sweeps for UI
  behavior.** Tooltips (`title` or Dioxus state), active-tab scrolling, sidebar
  transitions, and truncation belong in Dioxus or CSS, not global DOM observers
  that fire on every SSE update.
- **Never interpolate stored, URL, or server values into `innerHTML`.** Build
  elements with DOM APIs (`textContent`, element properties) or render them in
  Dioxus.
- **No dev-only overlays in production builds.** Remove tuning panels (`?tune`
  sliders), debug globals, and temporary experiments before committing.
- **Guard WebGL / canvas mounts against retry loops.** If WebGL creation or
  shader setup fails, keep the static fallback visible, release partial WebGL
  resources, record the failure, and do not mutate the observed host in a way
  that immediately re-triggers the mount.
- **Keep `assets/source/` honest.** If you change `assets/source/bead.js`,
  either keep `assets/source/index.html` in sync or document clearly in
  `assets/source/README.md` which APIs belong only to the GUI.

## Dioxus 0.7 WASM and Rust UI rules

- **Never bind a plain `bool` to `inert`.** Dioxus 0.7's web interpreter does
  not treat `inert` as a boolean attribute, so `inert: false` renders
  `inert="false"` in the DOM — and browsers treat *any* `inert` attribute as
  inert, freezing the entire subtree. Always emit `Option<&str>`:
  `inert: cond.then_some("")` (so `None` removes the attribute). Use the same
  pattern for conditional `tabindex` (`cond.then_some("-1")`).
- **Hooks only at the top of a component body.** `use_signal`, `use_effect`,
  `use_context`, and `try_use_context` must run unconditionally at the top of
  the component — never inside event handlers, `spawn` tasks, or after early
  `return` branches.
- **Never write to signals during render.** Do not reset UI state by calling
  `.set(...)` inline in a component body when a prop changes. Key local state
  by the entity ID (e.g. `Option<(String, String)>` for per-peer errors), use
  a keyed child component, or reset in an effect.
- **Scope effects to the exact slice that changed.** Do not trigger DOM side
  effects (such as `scrollIntoView`) on every write to a broad signal like
  `workspace`; compare the specific values that matter (e.g. active tab IDs)
  so clicking a peer or filter never jumps the page.
- **Every browser listener needs an RAII drop guard.** Keep `window`,
  `MediaQueryList`, and `EventSource` listeners in guard structs
  (`WindowEventGuard`, `MediaQueryGuard`, `SseGuard`) so closures are removed
  and dropped cleanly when scopes unmount.
- **Guard async requests against stale responses and session rotation.**
  Snapshots, per-filter log fetches, and `/api/auth/status` rechecks must
  carry monotonic sequence/generation checks both before and after `await` so
  an older response cannot overwrite newer data or tear down a newly rotated
  session.
- **Version and normalize `localStorage` data.** Wrap persisted client state
  in a versioned envelope (`v: 1`), do not treat an unknown newer version as
  legacy data (which would overwrite it on the next save), and repair IDs,
  bounds, and active pointers on load (`WorkspaceState::normalize`).
- **Keep UI files modular.** Split new cohesive areas (menus, dialogs, pane
  tree, drag/drop, stream sync) into focused sibling modules instead of
  piling thousands of lines and per-line `#[allow(unused_mut)]` attributes into
  `shell.rs`.

## Accessibility, motion, and contrast

- **Dialogs and drawers must trap/manage focus and `inert` the background.**
  When a modal or mobile drawer opens, mark the background subtree `inert`
  (`cond.then_some("")`), move focus into the dialog, and restore focus to its
  opener on close. Set `aria-modal="true"` only when actually modal (not when
  docked in a split pane).
- **Hidden UI must not be tabbable.** Closed mobile drawers, zoomed-away split
  panes, and hidden split handles must be `inert` or out of the tab order.
- **Respect `prefers-reduced-motion`.** Never wait on `animationend` when CSS
  disables animations under reduced motion.
- **Check WCAG AA contrast in both dark and light themes.** Bright brand
  accents that work on dark surfaces (such as Laser red `#FF3B26`) may need a
  darker companion token for small text and links on light surfaces (`#D62036`,
  see `assets/README.md`).
- **Browser history stays explicit.** Only deliberate navigation updates
  history (never pane hover), and `popstate` must restore both the active view
  and overlay/filter state cleanly.

## Icons, fonts, and third-party assets

- **Prefer original inline Dioxus SVGs** (`ui/icons.rs`, `ui/device_icons.rs`)
  over vendored JavaScript icon libraries or custom elements that require
  `dangerous_inner_html`.
- **Never copy third-party icon paths without attribution.** Draw original
  geometry or include the upstream license and attribution.
- **Every vendored third-party asset ships its license.** If you add a font,
  script, or icon pack under `assets/`:
  1. Document its source, version, and license in `assets/README.md`.
  2. Commit the license text alongside it.
  3. Include that license notice in release packages (`THIRD-PARTY-LICENSES`
     in `.github/workflows/ci.yml`) and Docker images (`docker/Dockerfile`).

## Server endpoints, auth, and migrations

- **Keep backend/schema work separate from visual redesigns when practical.**
  Every SQLite migration bumps the schema version (`TooNew` on older binaries)
  and cannot be edited once shipped.
- **Strict DTOs and input bounds.** Every JSON request type in `types.rs` must
  use `#[serde(deny_unknown_fields)]`. Validate lengths and formats *before*
  expensive work such as Argon2, while keeping verification caps compatible
  with previously accepted passwords.
- **No secret hashes as API identifiers.** Use opaque random IDs for sessions
  and resources, never raw tokens or token digests.
- **Check caller auth inside the write transaction.** Password rotation and
  session revocations must verify the caller's unexpired session inside
  `BEGIN IMMEDIATE` so a revoked or expired session cannot race an account
  change.
- **Relational integrity for GUI tables.** Key peer-scoped tables on
  `peer_id INTEGER REFERENCES peers(id) ON DELETE CASCADE` (not free-text peer
  names) and write with single-statement `ON CONFLICT DO UPDATE` upserts.
- **Test every new endpoint** in `crates/parallax-gui/src/server/mod.rs`:
  happy path, `400` invalid input, `400` unknown JSON fields, `401`
  unauthenticated, `403` cross-origin CSRF, and `404` missing target.

## Verification before opening a PR

```sh
./dev/build-gui-assets.sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p parallax-gui-web --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace
```

Run `node --check` on any edited `.js` file, and **always click through the
built WASM app in a real browser** (sign-in, desktop + phone width, dark +
light themes, modals/drawers, keyboard tabbing). SSR and unit tests alone do
not catch browser-only regressions.
