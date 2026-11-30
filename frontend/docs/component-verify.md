# Component-level verification

Recipe for verifying what a component renders — color, layout, computed
styles — without the full local stack: no database, no backend, no SvelteKit
layout, no auth. The harness is a committed standalone Vite app
(`verify/`) that mounts the app's real components with the app's real theme
(`src/app.css`) on a fixed port.

For what the harness does not cover — interaction (menu/popper open-close),
or a component that needs data from the app — use the full stack in
[`dev-stack.md`](dev-stack.md).

## Steps

1. **Drop in the component under test.** Edit `verify/Example.svelte` to
   mount the component(s) you are verifying, with a `data-testid` anchor on
   whatever you will assert. Import real app components across the boundary
   (`../src/…`), as the example does. `$app/*` imports resolve to the stubs
   in `verify/stubs/`; paraglide messages resolve to the compiled
   `paraglide/` (the script compiles it first). Extend a stub if the
   component reads more than it carries.

2. **Write a Playwright script.** A standalone `.mjs` file that imports
   `chromium` from `playwright`, navigates to `http://localhost:5199`, and
   asserts computed styles (`getComputedStyle`) on the `data-testid`
   anchors. For dark mode, add `dark` to `document.documentElement` first.
   A green jsdom suite does not cover rendered output — this is the render.

3. **Run it.** From the repo root:

   ```sh
   node frontend/verify/check.mjs /path/to/your-script.mjs
   ```

   The helper owns the entire server lifecycle: it kills any stale server
   on `:5199`, starts `npm run verify`, polls for readiness, runs your
   script with the system-wide Playwright resolvable, and tears the server
   down — even if the script fails. The helper exits with your script's
   exit code, so a failing assertion fails the command.

4. **Done when:** the command exits 0 and port `:5199` refuses connections
   (the helper guarantees both).

## Pitfalls

- **Focus assertions:** a mounted flowbite dialog or popover traps focus and
  swallows `:focus` on your anchor. Close any open dialog before asserting a
  `:focus` style — `page.focus()` on the target only wins if nothing else holds
  focus.
- **Confirming a rule was emitted:** the dev server inlines the theme as
  `<style>` tags in the DOM, not a linked stylesheet. To check what CSS a class
  generated, read those `<style>` tags and recurse into `@layer` — the compiled
  output is what the page actually uses.

## Keeping the harness honest

`src/test/verify-harness.test.ts` mounts the example in jsdom and checks the
tone classes, so a broken import, stub, or entry is caught by the test gate
when the stack moves. It is not a rendering check: the theme is verified in
a real browser, in step 3.

The entry imports `verify/theme.css`, which pulls in the app's real theme and
declares `src/` as a Tailwind candidate source: the harness's Vite root is
`verify/`, so Tailwind's auto-detection never scans `src/` on its own.
Without the `@source`, an app class renders only when the same name also
appears in the `@source`d flowbite dist — a silent drift that only the
rendered check in step 3 catches.
