import "@wterm/dom/css";
import "./style.css";

import { WTerm } from "@wterm/dom";
import { checkSupport, createKernel } from "unkernel/web";

const terminalEl = document.getElementById("terminal");
const unsupportedBanner = document.getElementById("unsupported-banner");
const unsupportedReason = document.getElementById("unsupported-reason");

let currentShell = null;
let resizeTimer = null;

function schedulePtyResize(cols, rows) {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    if (currentShell) {
      currentShell.resize(cols, rows);
    }
  }, 50);
}

const term = new WTerm(terminalEl, {
  autoResize: true,
  renderer: "webgl",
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

async function boot() {
  await term.init();
  term.focus();
  term.write("\x1b[90mBooting Linux in WebAssembly…\x1b[0m\r\n");

  const support = await checkSupport();
  if (!support.ok) {
    unsupportedReason.textContent = support.problems.join(" ");
    unsupportedBanner.classList.remove("hidden");
    return;
  }

  try {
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
    });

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

    // Clear boot message before handing the screen to Bash + Flyline
    term.write("\x1b[2J\x1b[H");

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
      term.write(
        `\r\n\x1b[90m[bash exited (${end.type}: ${end.code ?? end.signal ?? 0}) — reload to restart]\x1b[0m\r\n`,
      );
    });

    term.focus();

    window.__flylineDebug = { vm, sh, term };
  } catch (err) {
    console.error("Boot failed:", err);
    term.write(`\r\n\x1b[31mError: ${err?.message ?? err}\x1b[0m\r\n`);
  }
}

boot();
