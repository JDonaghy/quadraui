// Black-box coverage for `QuiApp.startTui()` painting an `image` leaf with
// real pixels: the Kitty graphics protocol on a Kitty-capable terminal, the
// half-block mosaic on any other truecolor terminal, and `fallback_text`
// everywhere else. Mirrors `quadraui-py/tests/test_tui_images.py`.
//
// Each test runs a tiny standalone script under a pseudo-terminal, the way
// a user's terminal emulator hosts it, and reads back the raw bytes the live
// runner writes. Node has no pty in its standard library, so a short
// `python3` helper (stdlib `pty` only) hosts the child, answers its startup
// queries like a plain VT terminal, and reports the bytes it read as hex.
// Capability is chosen exactly the way the live runner resolves it at
// startup: `QUADRAUI_TUI_GRAPHICS=kitty`/`off` forces Kitty graphics on or
// off, the pty's `TIOCSWINSZ` pixel size supplies the cell pixel size Kitty
// placement needs, and `COLORTERM=truecolor` (or its absence) picks the
// colour depth.
//
// Run against a built addon, e.g.:
//
//     npm run build:debug
//     npm test
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const zlib = require("node:zlib");

// Start of a Kitty graphics protocol APC (`ESC _ G`).
const KITTY_APC = "\x1b_G";
// U+10EEEE, the Kitty Unicode placeholder the image's cells carry.
const KITTY_PLACEHOLDER = "\u{10EEEE}";
// U+2580 UPPER HALF BLOCK, the glyph every half-block mosaic cell carries.
const HALF_BLOCK = "▀";
const FALLBACK = "[img]";

const SCRUBBED_ENV = [
  "KITTY_WINDOW_ID",
  "KITTY_PID",
  "TERM_PROGRAM",
  "TERM_PROGRAM_VERSION",
  "GHOSTTY_RESOURCES_DIR",
  "GHOSTTY_BIN_DIR",
  "WEZTERM_EXECUTABLE",
  "WEZTERM_PANE",
  "KONSOLE_VERSION",
  "VTE_VERSION",
  "WT_SESSION",
  "TMUX",
  "STY",
  "COLORTERM",
  "QUADRAUI_TUI_GRAPHICS",
];

const python3 = process.platform === "win32" ? null : spawnSync("python3", ["--version"]).status === 0 ? "python3" : null;
const skip = python3 === null && "needs a POSIX pty and python3 to host it";

/** CRC-32 (IEEE), as a PNG chunk trailer needs. */
function crc32(buf: Buffer): number {
  let crc = 0xffffffff;
  for (const byte of buf) {
    crc ^= byte;
    for (let k = 0; k < 8; k++) {
      crc = crc & 1 ? (crc >>> 1) ^ 0xedb88320 : crc >>> 1;
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

/** A minimal RGB PNG of one solid colour, built from the stdlib alone. */
function solidPng(width: number, height: number, rgb: [number, number, number]): Buffer {
  const chunk = (kind: string, data: Buffer): Buffer => {
    const body = Buffer.concat([Buffer.from(kind, "ascii"), data]);
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([len, body, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  const row = Buffer.concat([Buffer.from([0]), ...Array(width).fill(Buffer.from(rgb))]);
  const raw = Buffer.concat(Array(height).fill(row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// The pty host. argv: stop-marker (hex), timeout seconds, then the command
// to run. Answers the cursor-position and DA1 queries the runner writes at
// startup (an unanswered cursor-position request is an error to crossterm),
// stops once the stop marker has been read or the timeout passes, kills the
// child, and prints everything it read as hex.
const PTY_HOST = String.raw`
import fcntl, os, pty, select, signal, struct, subprocess, sys, termios, time
until = bytes.fromhex(sys.argv[1])
deadline = time.monotonic() + float(sys.argv[2])
replies = ((b"\x1b[6n", b"\x1b[1;1R"), (b"\x1b[c", b"\x1b[?62;22c"))
longest = max(len(q) for q, _ in replies)
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 12, 40, 320, 192))
proc = subprocess.Popen(sys.argv[3:], stdin=slave, stdout=slave, stderr=slave,
    start_new_session=True, preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
os.close(slave)
out = b""
scanned = 0
try:
    while time.monotonic() < deadline and until not in out:
        ready, _, _ = select.select([master], [], [], 0.1)
        if not ready:
            if proc.poll() is not None:
                break
            continue
        try:
            chunk = os.read(master, 65536)
        except OSError:
            break
        if not chunk:
            break
        out += chunk
        hits = []
        last_end = scanned
        for q, r in replies:
            at = out.find(q, scanned)
            while at >= 0:
                hits.append((at, r))
                last_end = max(last_end, at + len(q))
                at = out.find(q, at + len(q))
        for _, r in sorted(hits):
            os.write(master, r)
        scanned = max(last_end, len(out) - (longest - 1))
finally:
    if proc.poll() is None:
        os.killpg(proc.pid, signal.SIGKILL)
    # A still-pending write to the pty (its buffer full, since the loop
    # above stopped draining it once it saw the stop marker) can leave a
    # killed child undead indefinitely: keep draining here too, so that
    # pending write unblocks and the kernel can finish tearing it down.
    drain_deadline = time.monotonic() + 10
    while proc.poll() is None and time.monotonic() < drain_deadline:
        ready, _, _ = select.select([master], [], [], 0.1)
        if ready:
            try:
                os.read(master, 65536)
            except OSError:
                break
    proc.wait(timeout=10)
    os.close(master)
sys.stdout.write(out.hex())
`;

/**
 * Run a `startTui` app showing a solid-blue PNG on a fresh 40x12 pty with
 * `envOverrides`, and return everything it wrote (decoded as UTF-8). Stops
 * reading once `until` appears, or after a bounded timeout: the app has no
 * quit binding, and the first painted frame is all these tests look at.
 */
function runStartTuiUnderPty(envOverrides: Record<string, string>, until: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "quadraui-node-tui-images-"));
  try {
    const script = path.join(dir, "show_image.js");
    const png = Array.from(solidPng(8, 8, [0, 0, 255]));
    fs.writeFileSync(
      script,
      `
      const { QuiApp } = require(${JSON.stringify(require.resolve("@quadraui/node"))});
      const app = new QuiApp(40, 12);
      app.setRender(() => ({
        image: {
          id: "photo",
          source: { Bytes: ${JSON.stringify(png)} },
          intrinsic_size: [8, 8],
          fit: "Fill",
          fallback_text: ${JSON.stringify(FALLBACK)},
        },
      }));
      app.startTui(false);
      setInterval(() => app.step(), 20);
      `,
    );
    const env: Record<string, string> = {};
    for (const [key, value] of Object.entries(process.env)) {
      if (value !== undefined && !SCRUBBED_ENV.includes(key)) env[key] = value;
    }
    Object.assign(env, envOverrides);
    const result = spawnSync(
      python3 as string,
      ["-c", PTY_HOST, Buffer.from(until, "utf8").toString("hex"), "15", process.execPath, script],
      { encoding: "utf8", env, timeout: 60_000 },
    );
    assert.equal(result.status, 0, `pty host failed: ${result.stderr}`);
    return Buffer.from(result.stdout, "hex").toString("utf8");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("a Kitty-capable terminal paints Kitty graphics, not fallback text", { skip }, () => {
  const output = runStartTuiUnderPty(
    { TERM: "xterm-kitty", COLORTERM: "truecolor", QUADRAUI_TUI_GRAPHICS: "kitty" },
    // The runner flushes the APC after the frame's placeholder cells.
    KITTY_APC,
  );
  assert.ok(output.includes(KITTY_APC), `no Kitty graphics APC in startTui output: ${JSON.stringify(output)}`);
  assert.ok(output.includes(KITTY_PLACEHOLDER), `no Unicode placeholder cells: ${JSON.stringify(output)}`);
  assert.ok(!output.includes(FALLBACK), JSON.stringify(output));
});

test("a truecolor terminal without Kitty graphics paints the half-block mosaic", { skip }, () => {
  const output = runStartTuiUnderPty(
    { TERM: "xterm-256color", COLORTERM: "truecolor", QUADRAUI_TUI_GRAPHICS: "off" },
    HALF_BLOCK,
  );
  assert.ok(output.includes(HALF_BLOCK), `no half-block mosaic cells: ${JSON.stringify(output)}`);
  // The mosaic carries the PNG's own colour as a 24-bit SGR.
  assert.match(output, /[34]8;2;0;0;255/);
  assert.ok(!output.includes(KITTY_APC), JSON.stringify(output));
  assert.ok(!output.includes(FALLBACK), JSON.stringify(output));
});

test("a terminal without truecolor paints the fallback text", { skip }, () => {
  const output = runStartTuiUnderPty({ TERM: "xterm-256color", QUADRAUI_TUI_GRAPHICS: "off" }, FALLBACK);
  assert.ok(output.includes(FALLBACK), `fallback text never painted: ${JSON.stringify(output)}`);
  assert.ok(!output.includes(HALF_BLOCK), JSON.stringify(output));
  assert.ok(!output.includes(KITTY_APC), JSON.stringify(output));
});
