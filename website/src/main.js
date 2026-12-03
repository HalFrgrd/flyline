import "@xterm/xterm/css/xterm.css";
import "./style.css";

import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { checkSupport, createKernel } from "unkernel/web";

const INSTALL_CMD =
  "source <(curl -sSfL https://github.com/HalFrgrd/flyline/releases/latest/download/install.sh)";

const statusPill = document.getElementById("status-pill");
const statsText = document.getElementById("stats-text");
const btnTutorial = document.getElementById("btn-tutorial");
const btnReset = document.getElementById("btn-reset");
const btnCopyInstall = document.getElementById("btn-copy-install");
const unsupportedBanner = document.getElementById("unsupported-banner");
const unsupportedReason = document.getElementById("unsupported-reason");
const terminalEl = document.getElementById("terminal");

function setStatus(text, kind = "booting") {
  statusPill.textContent = text;
  statusPill.className = `status-pill ${kind}`;
}

const term = new Terminal({
  cursorBlink: true,
  fontFamily:
    '"JetBrains Mono", "Fira Code", "Cascadia Code", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
  fontSize: 14,
  lineHeight: 1.2,
  scrollback: 5000,
  theme: {
    background: "#0b0e14",
    foreground: "#e6edf3",
    cursor: "#38bdf8",
    selectionBackground: "rgba(56, 189, 248, 0.28)",
    black: "#151a23",
    red: "#f87171",
    green: "#34d399",
    yellow: "#fbbf24",
    blue: "#60a5fa",
    magenta: "#c084fc",
    cyan: "#38bdf8",
    white: "#e6edf3",
    brightBlack: "#4b5563",
    brightRed: "#fca5a5",
    brightGreen: "#6ee7b7",
    brightYellow: "#fde68a",
    brightBlue: "#93c5fd",
    brightMagenta: "#d8b4fe",
    brightCyan: "#7dd3fc",
    brightWhite: "#ffffff",
  },
});

const fitAddon = new FitAddon();
term.loadAddon(fitAddon);
term.loadAddon(new WebLinksAddon());
term.open(terminalEl);
fitAddon.fit();
term.focus();

let currentVm = null;
let currentShell = null;
let inputDisposable = null;
let resizeTimer = null;

function scheduleResize() {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    fitAddon.fit();
    if (currentShell) {
      currentShell.resize(term.cols, term.rows);
    }
  }, 60);
}

const resizeObserver = new ResizeObserver(() => scheduleResize());
resizeObserver.observe(terminalEl);
window.addEventListener("resize", scheduleResize);

async function spawnFlylineShell(vm) {
  if (inputDisposable) {
    inputDisposable.dispose();
    inputDisposable = null;
  }
  if (currentShell) {
    try {
      currentShell.close();
    } catch {}
    currentShell = null;
  }

  fitAddon.fit();
  const sh = await vm.spawn("/bin/bash", ["-l"], {
    cols: term.cols,
    rows: term.rows,
    cwd: "/home/user/demo",
    env: {
      TERM: "xterm-256color",
      COLORTERM: "truecolor",
    },
  });
  currentShell = sh;

  inputDisposable = term.onData((data) => {
    sh.write(data).catch(() => {});
  });

  sh.output
    .pipeTo(
      new WritableStream({
        write(chunk) {
          term.write(chunk);
        },
      }),
    )
    .catch(() => {});

  sh.ended.then((end) => {
    if (currentShell === sh) {
      term.writeln(
        `\r\n\x1b[90m[bash exited (${end.type}: ${end.code ?? end.signal ?? 0}) — click Reset Shell to restart]\x1b[0m`,
      );
    }
  });

  term.focus();
  return sh;
}

async function boot() {
  const t0 = performance.now();
  term.writeln("\x1b[36mflyline.sh\x1b[0m \x1b[90m— starting Linux 7.x in WebAssembly (unkernel)...\x1b[0m");

  const support = await checkSupport();
  if (!support.ok) {
    setStatus("Unsupported browser", "error");
    unsupportedReason.textContent = support.problems.join(" ");
    unsupportedBanner.classList.remove("hidden");
    return;
  }

  try {
    setStatus("Fetching assets & booting…", "booting");

    const overlayPromise = fetch("/assets/flyline-overlay.tar.gz").then(async (res) => {
      if (!res.ok) {
        throw new Error(`Failed to fetch flyline overlay (${res.status})`);
      }
      return new Uint8Array(await res.arrayBuffer());
    });

    const vm = await createKernel({
      distro: "/distros/alpine.erofs",
      worker: true,
      memoryMiB: 512,
      onProgress(p) {
        if (p?.stage) {
          setStatus(`Booting: ${p.stage}…`, "booting");
        }
      },
    });
    currentVm = vm;

    const bootMs = Math.round(performance.now() - t0);
    setStatus("Installing Bash + Flyline…", "booting");
    term.writeln(`\x1b[90mKernel booted in ${bootMs} ms. Mounting Flyline overlay...\x1b[0m`);

    let overlayBytes = await overlayPromise;
    let isGzip =
      overlayBytes.length >= 2 && overlayBytes[0] === 0x1f && overlayBytes[1] === 0x8b;
    if (isGzip && typeof DecompressionStream === "function") {
      const ds = new DecompressionStream("gzip");
      const decompressed = await new Response(
        new Blob([overlayBytes]).stream().pipeThrough(ds),
      ).arrayBuffer();
      overlayBytes = new Uint8Array(decompressed);
      isGzip = false;
    }

    const mount = await vm.mount(
      "/mnt/flyline",
      { "overlay.tar": overlayBytes },
      { readOnly: true },
    );

    const tarFlag = isGzip ? "-xzf" : "-xf";
    const extract = await vm.exec(
      "sh",
      [
        "-c",
        `tar ${tarFlag} /mnt/flyline/overlay.tar -C / && chown -R user:user /home/user && chmod 755 /bin/bash /usr/lib/bash/libflyline.so`,
      ],
      { user: "root" },
    );
    await mount.unmount();

    if (extract.exitCode !== 0) {
      throw new Error(`Overlay extract failed (${extract.exitCode}): ${extract.stderr}`);
    }

    const totalMs = Math.round(performance.now() - t0);
    setStatus(`Ready (${totalMs} ms)`, "ready");
    statsText.textContent = `Linux aarch64 in WebAssembly · booted in ${totalMs} ms · isolated=${String(window.crossOriginIsolated)}`;
    btnTutorial.disabled = false;
    btnReset.disabled = false;

    term.clear();
    await spawnFlylineShell(vm);

    window.__flylineDebug = {
      vm,
      get shell() {
        return currentShell;
      },
      term,
      totalMs,
    };
  } catch (err) {
    console.error("Boot failed:", err);
    setStatus("Boot failed", "error");
    term.writeln(`\r\n\x1b[31mError: ${err?.message ?? err}\x1b[0m`);
  }
}

btnTutorial.addEventListener("click", () => {
  if (!currentShell) return;
  term.focus();
  currentShell.write("flyline run-tutorial\r").catch(() => {});
});

btnReset.addEventListener("click", async () => {
  if (!currentVm) return;
  term.clear();
  await spawnFlylineShell(currentVm);
});

btnCopyInstall.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(INSTALL_CMD);
    const prev = btnCopyInstall.textContent;
    btnCopyInstall.textContent = "Copied!";
    setTimeout(() => {
      btnCopyInstall.textContent = prev;
    }, 1500);
  } catch {
    term.writeln(`\r\n\x1b[90mInstall command: ${INSTALL_CMD}\x1b[0m`);
  }
});

boot();
