#!/usr/bin/env node
/**
 * Lifecycle helper for real-browser component verification.
 *
 * Usage: node frontend/verify/check.mjs <script.mjs>
 *
 * Owns the entire verify-server lifecycle so the caller never manages it:
 *   1. Kill any stale server already listening on port 5199.
 *   2. Start `npm run verify` from the repo root in the background.
 *   3. Poll http://localhost:5199 until it returns 200 (bounded).
 *   4. Run the provided Playwright script with NODE_PATH set so
 *      `import { chromium } from "playwright"` resolves.
 *   5. Tear down the verify server (even if the script fails).
 *   6. Exit with the script's exit code.
 */

import { spawn, execSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";

const __dirname = dirname(fileURLToPath(import.meta.url));
// Script lives at frontend/verify/ → repo root is two levels up.
const repoRoot = resolve(__dirname, "../..");

const PORT = 5199;
const URL = `http://localhost:${PORT}`;
const READY_TIMEOUT_MS = 30_000;
const POLL_INTERVAL_MS = 500;

const scriptPath = process.argv[2];
if (!scriptPath) {
  console.error("Usage: node frontend/verify/check.mjs <script.mjs>");
  process.exit(1);
}

/** Kill any process listening on the given port. */
function killPort(port) {
  try {
    const out = execSync(`ss -ltnp | grep :${port} `, {
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
    });
    const pids = [...out.matchAll(/pid=(\d+)/g)].map((m) => m[1]);
    for (const pid of new Set(pids)) {
      try {
        process.kill(Number(pid), "SIGTERM");
      } catch {
        /* already dead */
      }
    }
    if (pids.length > 0) {
      // Give the kernel a moment to release the socket.
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300);
    }
  } catch {
    /* ss found nothing — port is free */
  }
}

/** Poll the URL until it returns HTTP 200, or throw on timeout. */
async function waitForReady(url, timeoutMs, intervalMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(url);
      if (res.status === 200) return;
    } catch {
      /* not up yet */
    }
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, intervalMs);
  }
  throw new Error(
    `Timed out after ${timeoutMs}ms waiting for ${url} to return 200`,
  );
}

// --- Main ---

// 1. Kill any stale server.
killPort(PORT);

// 2. Start the verify server.
const server = spawn("npm", ["run", "verify"], {
  cwd: repoRoot,
  stdio: ["ignore", "pipe", "pipe"],
  env: { ...process.env },
});

let serverOutput = "";
server.stdout.on("data", (d) => (serverOutput += d));
server.stderr.on("data", (d) => (serverOutput += d));

let exitCode = 1;

try {
  // 3. Wait for readiness.
  await waitForReady(URL, READY_TIMEOUT_MS, POLL_INTERVAL_MS);

  // 4. Run the Playwright script.
  const child = spawn("node", [scriptPath], {
    cwd: repoRoot,
    stdio: "inherit",
    env: {
      ...process.env,
      NODE_PATH: "/usr/lib/node_modules",
    },
  });
  exitCode = await new Promise((res) => child.on("close", res));
} catch (err) {
  console.error(err.message);
  exitCode = 1;
} finally {
  // 5. Tear down the verify server.
  killPort(PORT);
  server.kill("SIGTERM");
  // Give the process a moment to exit, then force-kill if needed.
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 500);
  try {
    server.kill("SIGKILL");
  } catch {
    /* already dead */
  }
}

// 6. Exit with the script's exit code.
process.exit(exitCode);
