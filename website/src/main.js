import "@wterm/dom/css";
import "./style.css";

import hljs from "highlight.js/lib/core";
import bash from "highlight.js/lib/languages/bash";
import { WTerm } from "@wterm/dom";
import { checkSupport, createKernel } from "unkernel/web";

hljs.registerLanguage("bash", bash);

const INSTALL_CMD = "source <(curl -sSfL https://flyline.sh/install)";

const terminalEl = document.getElementById("terminal");
const unsupportedBanner = document.getElementById("unsupported-banner");
const unsupportedReason = document.getElementById("unsupported-reason");
const btnTutorial = document.getElementById("btn-tutorial");
const btnReset = document.getElementById("btn-reset");
const btnCopyCmd = document.getElementById("btn-copy-cmd");
const btnCopyScript = document.getElementById("btn-copy-script");
const installScriptEl = document.getElementById("install-script");

let installScriptText = "";
let currentVm = null;
let currentShell = null;
let resizeTimer = null;

function wireCopyButton(button, getText) {
  let resetTimer = null;
  const defaultTitle = button.title;
  button.addEventListener("click", async () => {
    const text = getText();
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      button.classList.add("copied");
      button.title = "Copied";
      clearTimeout(resetTimer);
      resetTimer = setTimeout(() => {
        button.classList.remove("copied");
        button.title = defaultTitle;
      }, 1500);
    } catch {
      // Clipboard API may be unavailable in non-secure contexts
    }
  });
}

wireCopyButton(btnCopyCmd, () => INSTALL_CMD);
wireCopyButton(btnCopyScript, () => installScriptText);

fetch("/install")
  .then((res) => {
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return res.text();
  })
  .then((text) => {
    installScriptText = text;
    installScriptEl.innerHTML = hljs.highlight(text, { language: "bash" }).value;
    btnCopyScript.disabled = false;
  })
  .catch(() => {
    installScriptEl.textContent = "Failed to load /install script.";
  });

function schedulePtyResize(cols, rows) {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    if (currentShell) {
      currentShell.resize(cols, rows);
    }
  }, 50);
}

terminalEl.addEventListener("contextmenu", (e) => {
  // Let Shift+Right-Click open the native browser context menu if needed
  if (!e.shiftKey) {
    e.preventDefault();
  }
});

const term = new WTerm(terminalEl, {
  autoResize: true,
  onData(data) {
    if (currentShell) {
      currentShell.write(data).catch(() => {});
    }
  },
  onBinary(data) {
    if (currentShell) {
      currentShell.write(data).catch(() => {});
    }
  },
  onResize(cols, rows) {
    schedulePtyResize(cols, rows);
  },
  onClipboardWrite(text) {
    navigator.clipboard?.writeText(text).catch(() => {});
  },
});

async function spawnShell(vm) {
  if (currentShell) {
    try {
      currentShell.close();
    } catch {}
    currentShell = null;
  }

  // Reset terminal private modes (focus/mouse/paste/kitty) and full RIS before spawning a fresh shell
  term.write("\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[<u\x1bc");

  term.fit();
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
      term.write(
        `\r\n\x1b[90m[bash exited (${end.type}: ${end.code ?? end.signal ?? 0}) — click reset to restart]\x1b[0m\r\n`,
      );
    }
  });

  term.focus();
  return sh;
}

btnTutorial.addEventListener("click", () => {
  if (!currentShell) return;
  term.focus();
  currentShell.write("flyline run-tutorial\r").catch(() => {});
});

btnReset.addEventListener("click", async () => {
  if (!currentVm) return;
  await spawnShell(currentVm);
});

async function boot() {
  await term.init();
  // Keep full-block (█) and eighth-block (▁-▇) scrollbar cells on the same DOM grid
  // so they align cleanly without the WebGL 4096x4096 canvas readback overhead.
  term.renderer?.setCanvasSuspended(true);
  term.focus();
  term.write("\x1b[90mbooting linux/wasm…\x1b[0m\r\n");

  const support = await checkSupport();
  if (!support.ok) {
    unsupportedReason.textContent = support.problems.join(" ");
    unsupportedBanner.classList.remove("hidden");
    return;
  }

  try {
    const overlayPromise = fetch("/distros/flyline-overlay.tar.gz").then(async (res) => {
      if (!res.ok) {
        throw new Error(`Failed to fetch flyline overlay (${res.status})`);
      }
      return new Uint8Array(await res.arrayBuffer());
    });

    const isFirefox = /Firefox\//.test(navigator.userAgent);
    const maxCpus = isFirefox ? 2 : 4;
    const cpus = window.crossOriginIsolated
      ? Math.min(maxCpus, Math.max(1, Math.floor((navigator.hardwareConcurrency || 2) / 2)))
      : 1;

    const vm = await createKernel({
      distro: "/distros/alpine.erofs",
      worker: true,
      cpus,
      jit: true,
      memoryMiB: 512,
    });
    currentVm = vm;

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

    btnTutorial.disabled = false;
    btnReset.disabled = false;

    const sh = await spawnShell(vm);
    window.__flylineDebug = { vm, sh, term };
    console.info("[flyline.sh] unkernel stats:", vm.stats());
  } catch (err) {
    console.error("Boot failed:", err);
    term.write(`\r\n\x1b[31mError: ${err?.message ?? err}\x1b[0m\r\n`);
  }
}

boot();
