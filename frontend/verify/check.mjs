#!/usr/bin/env node
// Verify a component in a real browser (see ../docs/component-verify.md).
//
// Usage: node frontend/verify/check.mjs <script.mjs>
//
// <script.mjs> is a Playwright script that connects to
// http://localhost:5199 and asserts computed styles / rendered output.
// The helper owns the whole verify-server lifecycle, so the caller never
// manages it:
//   1. Kill any stale server already on :5199 (a leftover from a prior
//      session serves stale code).
//   2. Start `npm run verify` from the repo root in the background.
//   3. Bounded poll of http://localhost:5199 until it returns 200.
//   4. Run the script with node, with the system-wide Playwright
//      (/usr/lib/node_modules) resolvable.
//   5. Tear down the server (kill the process on :5199) in a finally.
//   6. Exit with the script's exit code, so a failing assertion fails here.

import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, openSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

// The script lives at frontend/verify/, so the repo root is two levels up.
const ROOT = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
  "..",
);
const PORT = 5199;
const URL = `http://localhost:${PORT}`;
const PW_MODULES = "/usr/lib/node_modules";
const READY_TIMEOUT_MS = 90_000;

const script = process.argv[2];
if (!script) {
  console.error("usage: node frontend/verify/check.mjs <script.mjs>");
  process.exit(2);
}

function pidsOnPort(port) {
  const out = spawnSync("ss", ["-ltnp"], { encoding: "utf8" });
  if (out.status !== 0) return [];
  const re = new RegExp(`:${port}\\b`);
  const pids = new Set();
  for (const line of out.stdout.split("\n")) {
    if (!re.test(line)) continue;
    for (const m of line.matchAll(/pid=(\d+)/g)) pids.add(Number(m[1]));
  }
  return [...pids];
}

function killPort(port) {
  for (const pid of pidsOnPort(port)) spawnSync("kill", [String(pid)]);
  for (let i = 0; i < 50 && pidsOnPort(port).length > 0; i++) {
    spawnSync("sleep", ["0.1"]);
  }
}

function startServer() {
  const dir = path.join(os.tmpdir(), "verify-check");
  mkdirSync(dir, { recursive: true });
  const logPath = path.join(dir, `verify-${process.pid}.log`);
  const log = openSync(logPath, "w");
  const child = spawn("npm", ["run", "verify"], {
    cwd: ROOT,
    detached: true,
    stdio: ["ignore", log, log],
  });
  child.unref();
  return logPath;
}

async function waitReady() {
  const deadline = Date.now() + READY_TIMEOUT_MS;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(URL);
      if (res.status === 200) return true;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 500));
  }
  return false;
}

// NODE_PATH is ignored by ESM resolution, so `import "playwright"` in a
// .mjs script cannot see /usr/lib/node_modules through it. Instead run the
// script with a resolve hook (passed as a data: URL, so no symlink or other
// filesystem artifact) that resolves playwright from the system-wide
// install; NODE_PATH is set as well, so a CJS require() of playwright works
// too.
function playwrightImportArg() {
  const hook = [
    "export async function resolve(specifier, context, next) {",
    '  if (specifier === "playwright" || specifier.startsWith("playwright/")) {',
    `    return next(specifier, { ...context, parentURL: "file://${PW_MODULES}/." });`,
    "  }",
    "  return next(specifier, context);",
    "}",
  ].join("\n");
  const registerCode =
    'import { register } from "node:module";\n' +
    `register("data:text/javascript," + ${JSON.stringify(encodeURIComponent(hook))});`;
  return "data:text/javascript," + encodeURIComponent(registerCode);
}

// 1. A stale server on :5199 serves code from a prior session — kill it.
killPort(PORT);

// 2. Start the verify server in the background.
const logPath = startServer();

// 3–6. Wait for readiness, run the script, tear down, and exit with its code.
let code = 1;
try {
  if (await waitReady()) {
    const run = spawnSync(
      "node",
      ["--import", playwrightImportArg(), path.resolve(script)],
      {
        stdio: "inherit",
        env: { ...process.env, NODE_PATH: PW_MODULES },
      },
    );
    code = run.status ?? 1;
  } else {
    console.error(
      `check.mjs: ${URL} did not return 200 within ${READY_TIMEOUT_MS / 1000}s`,
    );
    console.error(`check.mjs: server log: ${logPath}`);
  }
} finally {
  // 5. Tear down even when the script failed.
  killPort(PORT);
}
process.exit(code);
