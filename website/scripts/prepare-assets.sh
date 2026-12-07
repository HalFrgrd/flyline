#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WEBSITE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

ALPINE_MIRROR="https://dl-cdn.alpinelinux.org/alpine/v3.24/main/aarch64"
if [ -z "${UNKERNEL_TAG:-}" ] && [ -f "$WEBSITE_DIR/node_modules/unkernel/package.json" ]; then
  UNKERNEL_TAG="v$(node -p "require('$WEBSITE_DIR/node_modules/unkernel/package.json').version")"
else
  UNKERNEL_TAG="${UNKERNEL_TAG:-v0.3.0-261202-b033dc7}"
fi
FLYLINE_TAG="${FLYLINE_TAG:-v1.11.0}"

mkdir -p "$WEBSITE_DIR/public/distros" "$WEBSITE_DIR/.cache/apks" "$WORK_DIR/rootfs"

# 1. Fetch official unkernel Alpine EROFS image matching installed unkernel version
ALPINE_CACHE="$WEBSITE_DIR/.cache/alpine-${UNKERNEL_TAG}.erofs"
if [ ! -f "$ALPINE_CACHE" ]; then
  echo "Downloading unkernel alpine.erofs ($UNKERNEL_TAG)..."
  curl -sSfL -o "$ALPINE_CACHE" \
    "https://github.com/pithings/unkernel/releases/download/${UNKERNEL_TAG}/alpine.erofs"
fi
cp "$ALPINE_CACHE" "$WEBSITE_DIR/public/distros/alpine.erofs"

# 2. Fetch flyline aarch64-unknown-linux-musl release
FLYLINE_CACHE="$WEBSITE_DIR/.cache/libflyline-${FLYLINE_TAG}.so"
if [ ! -f "$FLYLINE_CACHE" ]; then
  echo "Downloading libflyline.so ($FLYLINE_TAG aarch64-unknown-linux-musl)..."
  curl -sSfL -o "$WORK_DIR/libflyline.tar.gz" \
    "https://github.com/HalFrgrd/flyline/releases/download/${FLYLINE_TAG}/libflyline-${FLYLINE_TAG}-aarch64-unknown-linux-musl.tar.gz"
  tar -xzf "$WORK_DIR/libflyline.tar.gz" -C "$WORK_DIR"
  cp "$WORK_DIR"/libflyline.so* "$FLYLINE_CACHE"
fi

# 3. Resolve & download minimal Alpine 3.24 aarch64 packages for GNU Bash + libflyline deps
echo "Resolving Alpine 3.24 aarch64 packages..."
curl -sSfL "$ALPINE_MIRROR/APKINDEX.tar.gz" | tar -xzO APKINDEX > "$WORK_DIR/APKINDEX"

PKGS=(
  bash
  readline
  libncursesw
  ncurses-terminfo-base
  libgcc
  bash-completion
  pcre2
  grep
  findutils
  sed
  acl-libs
  libattr
  skalibs-libs
  utmps-libs
  coreutils-env
  coreutils-fmt
  coreutils-sha512sum
  coreutils
  tar
)
for pkg in "${PKGS[@]}"; do
  ver=$(awk -v target="$pkg" 'BEGIN{RS="\n\n"; FS="\n"} {p=""; v=""; for(i=1;i<=NF;i++){if($i~/^P:/) p=substr($i,3); if($i~/^V:/) v=substr($i,3)} if(p==target){print v; exit}}' "$WORK_DIR/APKINDEX")
  if [ -z "$ver" ]; then
    echo "Failed to resolve package: $pkg" >&2
    exit 1
  fi
  apk_file="${pkg}-${ver}.apk"
  apk_cache="$WEBSITE_DIR/.cache/apks/$apk_file"
  if [ ! -f "$apk_cache" ]; then
    echo "  Fetching $apk_file..."
    curl -sSfL -o "$apk_cache" "$ALPINE_MIRROR/$apk_file"
  fi
  tar -xzf "$apk_cache" -C "$WORK_DIR/rootfs" --warning=no-unknown-keyword 2>/dev/null || \
    tar -xzf "$apk_cache" -C "$WORK_DIR/rootfs"
done

# Remove APK metadata files from rootfs overlay
rm -f "$WORK_DIR/rootfs"/.PKGINFO "$WORK_DIR/rootfs"/.SIGN.* "$WORK_DIR/rootfs"/.trigger \
      "$WORK_DIR/rootfs"/.pre-* "$WORK_DIR/rootfs"/.post-*

# 4. Install libflyline.so into /usr/lib/bash/
mkdir -p "$WORK_DIR/rootfs/usr/lib/bash"
cp "$FLYLINE_CACHE" "$WORK_DIR/rootfs/usr/lib/bash/libflyline.so"
chmod 755 "$WORK_DIR/rootfs/usr/lib/bash/libflyline.so"

# 5. Seed /home/user demo environment
mkdir -p "$WORK_DIR/rootfs/home/user/demo/src" "$WORK_DIR/rootfs/home/user/demo/docs"

cat > "$WORK_DIR/rootfs/home/user/demo/README.md" << 'EOF'
# Welcome to the Flyline Browser Playground!

Try these right here in Bash:
- Run `flyline run-tutorial` for the interactive walkthrough
- Start typing `echo` or `ls` to see inline history autosuggestions (press Right Arrow or Tab)
- Press `Ctrl+R` or `Up` to try fuzzy history search
- Click anywhere in the command line or on prompt path segments with your mouse
- Type `flyline ` and press `Tab` to explore live settings & completions
EOF

cat > "$WORK_DIR/rootfs/home/user/demo/src/hello.sh" << 'EOF'
#!/usr/bin/env bash
echo "Hello from Flyline running inside Linux-on-WebAssembly (unkernel)!"
EOF
chmod +x "$WORK_DIR/rootfs/home/user/demo/src/hello.sh"

cat > "$WORK_DIR/rootfs/home/user/demo/docs/notes.txt" << 'EOF'
Flyline is a Rust-based GNU Readline replacement loaded directly into Bash via `enable -f`.
Running natively inside a real Linux 7.x kernel compiled to WebAssembly (unkernel).
EOF

cat > "$WORK_DIR/rootfs/home/user/.bash_history" << 'EOF'
flyline run-tutorial
ls -la src/
cat README.md
./src/hello.sh
uname -a
flyline --help
flyline mouse --mode enabled
echo "Try typing 'echo' or pressing Ctrl+R for fuzzy search!"
grep -rn "Flyline" .
find . -maxdepth 2 -type f
EOF

cat > "$WORK_DIR/rootfs/home/user/.bashrc" << 'EOF'
export TERM="${TERM:-xterm-256color}"
export COLORTERM="${COLORTERM:-truecolor}"
export HISTSIZE=1000
export HISTFILESIZE=2000

# Load bash-completion (v2 lazy-loads command completions on Tab)
if [ -f /usr/share/bash-completion/bash_completion ]; then
  source /usr/share/bash-completion/bash_completion
fi

# Clean colorful prompt
export PS1='\[\e[1;36m\]\u@flyline.sh\[\e[0m\]:\[\e[1;34m\]\w\[\e[0m\]\$ '

alias ll='ls -la'

# Load Flyline with browser-friendly frame rate
if [ -f /usr/lib/bash/libflyline.so ]; then
  enable -f /usr/lib/bash/libflyline.so flyline
  flyline --set-frame-rate 8
fi

# Brief welcome line so the terminal isn't blank on load
if [[ $- == *i* ]]; then
  printf '\033[90mTry \033[0mflyline run-tutorial\033[90m, \033[0mCtrl+R\033[90m, \033[0mgrep --\033[90m, \033[0mhovering on prompt paths\033[90m, or \033[0mflyline <Tab>\033[0m\n\n'
fi
EOF

cat > "$WORK_DIR/rootfs/home/user/.bash_profile" << 'EOF'
[ -f ~/.bashrc ] && source ~/.bashrc
EOF

# Pack overlay tarball into /distros/ (non-immutable cache TTL on Cloudflare)
echo "Packing flyline-overlay.tar.gz..."
tar -czf "$WEBSITE_DIR/public/distros/flyline-overlay.tar.gz" -C "$WORK_DIR/rootfs" .
ls -lh "$WEBSITE_DIR/public/distros/flyline-overlay.tar.gz"

# Optional sanity-check that Alpine's bash exports dynamic symbols for loadable builtins
if command -v readelf >/dev/null 2>&1; then
  echo "Verifying dynamic symbol exports in Alpine aarch64 bash:"
  readelf --dyn-syms "$WORK_DIR/rootfs/bin/bash" | grep -E "rl_line_buffer|stream_list" | head -n 5
fi
