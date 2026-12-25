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

# Standard GNU dircolors palette (used by ls and flyline's path completion styling)
export LS_COLORS='rs=0:di=01;34:ln=01;36:mh=00:pi=40;33:so=01;35:do=01;35:bd=40;33;01:cd=40;33;01:or=40;31;01:mi=00:su=37;41:sg=30;43:ca=00:tw=30;42:ow=34;42:st=37;44:ex=01;32:*.tar=01;31:*.tgz=01;31:*.arc=01;31:*.arj=01;31:*.taz=01;31:*.lha=01;31:*.lz4=01;31:*.lzh=01;31:*.lzma=01;31:*.tlz=01;31:*.txz=01;31:*.tzo=01;31:*.t7z=01;31:*.zip=01;31:*.z=01;31:*.dz=01;31:*.gz=01;31:*.lrz=01;31:*.lz=01;31:*.lzo=01;31:*.xz=01;31:*.zst=01;31:*.tzst=01;31:*.bz2=01;31:*.bz=01;31:*.tbz=01;31:*.tbz2=01;31:*.tz=01;31:*.deb=01;31:*.rpm=01;31:*.jar=01;31:*.war=01;31:*.ear=01;31:*.sar=01;31:*.rar=01;31:*.alz=01;31:*.ace=01;31:*.zoo=01;31:*.cpio=01;31:*.7z=01;31:*.rz=01;31:*.cab=01;31:*.wim=01;31:*.swm=01;31:*.dwm=01;31:*.esd=01;31:*.avif=01;35:*.jpg=01;35:*.jpeg=01;35:*.mjpg=01;35:*.mjpeg=01;35:*.gif=01;35:*.bmp=01;35:*.pbm=01;35:*.pgm=01;35:*.ppm=01;35:*.tga=01;35:*.xbm=01;35:*.xpm=01;35:*.tif=01;35:*.tiff=01;35:*.png=01;35:*.svg=01;35:*.svgz=01;35:*.mng=01;35:*.pcx=01;35:*.mov=01;35:*.mpg=01;35:*.mpeg=01;35:*.m2v=01;35:*.mkv=01;35:*.webm=01;35:*.webp=01;35:*.ogm=01;35:*.mp4=01;35:*.m4v=01;35:*.mp4v=01;35:*.vob=01;35:*.qt=01;35:*.nuv=01;35:*.wmv=01;35:*.asf=01;35:*.rm=01;35:*.rmvb=01;35:*.flc=01;35:*.avi=01;35:*.fli=01;35:*.flv=01;35:*.gl=01;35:*.dl=01;35:*.xcf=01;35:*.xwd=01;35:*.yuv=01;35:*.cgm=01;35:*.emf=01;35:*.ogv=01;35:*.ogx=01;35:*.aac=00;36:*.au=00;36:*.flac=00;36:*.m4a=00;36:*.mid=00;36:*.midi=00;36:*.mka=00;36:*.mp3=00;36:*.mpc=00;36:*.ogg=00;36:*.ra=00;36:*.wav=00;36:*.oga=00;36:*.opus=00;36:*.spx=00;36:*.xspf=00;36:*~=00;90:*#=00;90:*.bak=00;90:*.crdownload=00;90:*.dpkg-dist=00;90:*.dpkg-new=00;90:*.dpkg-old=00;90:*.dpkg-tmp=00;90:*.old=00;90:*.orig=00;90:*.part=00;90:*.rej=00;90:*.rpmnew=00;90:*.rpmorig=00;90:*.rpmsave=00;90:*.swp=00;90:*.tmp=00;90:*.ucf-dist=00;90:*.ucf-new=00;90:*.ucf-old=00;90:'

# Load bash-completion (v2 lazy-loads command completions on Tab)
if [ -f /usr/share/bash-completion/bash_completion ]; then
  source /usr/share/bash-completion/bash_completion
fi

# Clean colorful prompt
export PS1='\[\e[1;36m\]\u@flyline.sh\[\e[0m\]:\[\e[1;34m\]\w\[\e[0m\]\$ '

alias ls='ls --color=auto'
alias ll='ls -la'

if [ -f /usr/lib/bash/libflyline.so ]; then
  enable -f /usr/lib/bash/libflyline.so flyline
  flyline --set-frame-rate 24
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
