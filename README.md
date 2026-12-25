# Flyline

<div align="center">

[![CI](https://github.com/HalFrgrd/flyline/actions/workflows/ci.yml/badge.svg)](https://github.com/HalFrgrd/flyline/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/HalFrgrd/flyline)](https://github.com/HalFrgrd/flyline/releases)
[![Built With Ratatui](https://ratatui.rs/built-with-ratatui/badge.svg)](https://ratatui.rs/)

**A Bash plugin for modern command line editing.**


[![Demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_overview.gif)](https://github.com/HalFrgrd/evp)

</div>

When Bash prompts you for a command, a library called [readline](https://www.gnu.org/software/bash/manual/html_node/Command-Line-Editing.html) handles your keystrokes. Readline lacks many features users have come to expect. Flyline is a readline replacement that provides an enhanced line editing experience with:
- [Intellisense style autosuggestions](#intellisense-style-auto-suggestions)
- Change directory using your prompt
- [Rich prompt customizations, (asynchronous widgets), and animations](#rich-prompts)
- [Fuzzy history searching](#command-history)
- [Mouse support (click to move cursor, select text)](#mouse-support)
- [Improvements to Bash's tab completion](#tab-completion-improvements)
- [Synthesize tab completion suggestions](#automatic-completion-synthesis-flycomp) with [flycomp](https://github.com/HalFrgrd/flycomp)
- [Agent assisted command writing](#agent-mode)
- Tooltips
- Text selection
- Auto close brackets and quotes
- Syntax highlighting
- Runs in the same process as Bash
- [Cursor animations and styles](#cursor-animations-and-styles)

Flyline is similar to [ble.sh](https://github.com/akinomyoga/ble.sh) but is written in Rust and uses [ratatui.rs](https://ratatui.rs/) to more easily draw complex user interfaces.

### Who is it for?
1. You want an out-of-the-box great shell experience without the hassle of setting up half a dozen plugins, plugin managers, keyboard shortcuts, and startup scripts (any one of which might phone home).
2. You're a terminal power user who wants to fine-tune their shell experience by writing in a modern language like Rust. Flyline can be the starting platform for you; [contributions welcome](https://github.com/HalFrgrd/flyline/discussions)!

# Installation

> [!IMPORTANT]
> After installing, run `flyline run-tutorial` and if you don't like the mouse capturing: `flyline mouse --mode disabled`

### Quick install: `install.sh`

> [!TIP]
> Run this command in bash to download flyline and update your `.bashrc` to load the latest version. No need for `sudo`!

```bash
source <(curl -sSfL https://flyline.sh/install)
```
On macOS you must first install a version of Bash that supports custom builtins: `brew install bash`


<details>
<summary><strong>Other installation options</strong></summary>

<a id="other-installation-options"></a>

### Homebrew

On macOS and Linux, you can install via [Homebrew](https://formulae.brew.sh/formula/flyline):

```bash
brew install bash # Needed if you only have default macOS bash installed
brew install flyline
```

### Arch Linux

Arch users can install the [AUR package](https://aur.archlinux.org/packages/flyline):

```bash
paru -S flyline
```

### Nix / NixOS

Flyline is available in [Nixpkgs (`nixos-unstable`)](https://search.nixos.org/packages?channel=unstable&query=flyline#show=flyline). Add `pkgs.flyline` to your NixOS configuration and load it in interactive Bash:

```nix
environment.systemPackages = [ pkgs.flyline ];
programs.bash.interactiveShellInit = ''
  enable -f ${pkgs.flyline}/lib/libflyline.so flyline
'';
```

Alternatively, this repository's flake provides a package, a development shell, and a NixOS module. The module installs Flyline through the system closure and loads that exact store path into interactive Bash; it does not modify `.bashrc` or run an installer.

Add the input to your system flake:

```nix
inputs.flyline.url = "github:HalFrgrd/flyline";
```

Import the module and enable it in the NixOS configuration:

```nix
modules = [
  inputs.flyline.nixosModules.default
];

programs.flyline.enable = true;
```

For local development, use `nix develop`. Build the package with
`nix build .#flyline`.

### Download from releases

Download the latest `libflyline.so` for your system from [the releases page](https://github.com/HalFrgrd/flyline/releases). If you are on Linux, you probably want the `gnu` variant unless you know you are on a `musl` based Linux distro (e.g. Alpine, Chimera).
Then, in your `.bashrc` (or in your current Bash session):
```bash
enable flyline 2>/dev/null || enable -f /path/to/libflyline.so flyline
flyline run-tutorial
```


### Build from source

Clone the repo and run:
```bash
cargo build
enable flyline 2>/dev/null || enable -f /path/to/flyline_checkout/target/debug/libflyline.so flyline
flyline run-tutorial
```

### Notes

Disable flyline with `enable -d flyline`.

#### BASH_LOADABLES_PATH

Taken from https://www.gnu.org/software/bash/manual/bash.html:

> The -f option means to load the new builtin command name from shared object filename, on systems that support dynamic loading. If filename does not contain a slash, Bash will use the value of the BASH_LOADABLES_PATH variable as a colon-separated list of directories in which to search for filename. The default for BASH_LOADABLES_PATH is system-dependent, and may include "." to force a search of the current directory.

Bash 4.4 introduced `BASH_LOADABLES_PATH`
Bash 5.2-alpha added a default value for `BASH_LOADABLES_PATH`.
Check your Bash version with: `bash --version`

So on Bash at least as recent as 5.2, if you install flyline to one of:
- /opt/local/lib/bash
- /opt/pkg/lib/bash
- /usr/lib/bash
- /usr/local/lib/bash
- /usr/pkg/lib/bash

Then you can simply run `enable flyline`.

</details>

# Configuration

Flyline sets up its own tab completion
so you can type `flyline <Tab>` in your shell to interactively browse and configure settings. Copy the commands into your `.bashrc` so they persist.

Explore this README and [examples](examples/) for what you can configure.

# Rich prompts

Flyline supports dynamic content in `PS1`, `RPS1` / `RPROMPT`, `PS1_FILL`, `PROMPT_RULER`, and `PS2`.

## PS1
The `PS1` environment variable sets the left prompt just like normal. See [Bash prompt documentation](https://www.gnu.org/software/bash/manual/html_node/Controlling-the-Prompt.html), [Arch Linux wiki](https://wiki.archlinux.org/title/Bash/Prompt_customization), or [Starship](https://starship.rs/) for more information.
[![PS1 demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_prompts_ps1.gif)](https://github.com/HalFrgrd/evp)
```bash
PS1='\u@\h:\w$ '
PS1='\u@\h:\w\n$ '
PS1='\e[01;32m\u@\h\e[00m:\e[01;34m\w\e[00m\n$ '
```

> [!TIP]
> Do git metrics slow down your prompt loading time? See [custom widget](#custom-command-widget) or [example widgets](examples/widgets.sh) for a solution.

## RPS1 / RPROMPT
The `RPS1` / `RPROMPT` variable sets the right prompt similarly to Zsh.
[![RPS1 demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_prompts_rps1.gif)](https://github.com/HalFrgrd/evp)
```bash
RPS1='\t'
RPS1='\t\n<'
RPS1='\e[01;33m\t\n<\e[00m'
```

## PS1_FILL
`PS1_FILL` fills the gap between the `PS1` and `RPS1` lines.
[![PS1_FILL demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_prompts_ps1_fill.gif)](https://github.com/HalFrgrd/evp)
```bash
PS1_FILL='-'
PS1_FILL='🯁🯂🯃🮲🮳' # finger pointing to running man
PS1_FILL='🯁🯂🯃🮲🮳 \D{%.3f}'
```

## PROMPT_RULER
`PROMPT_RULER` (or `PS1_RULER`) draws a horizontal separator above the prompt to cleanly separate previous command output from the new prompt.
[![PROMPT_RULER demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_prompts_prompt_ruler.gif)](https://github.com/HalFrgrd/evp)
```bash
# Draw a full-width line with a box-drawing character
PROMPT_RULER='─'

# Style the ruler with ANSI colours
PROMPT_RULER=$'\e[90m─\e[0m'

# Insert a blank line above the prompt
PROMPT_RULER='empty-line'
```

## PS2
The `PS2` environment variable configures the multi-line continuation prompt.
`FLYLINE_PROMPT_LINE_NUMBER` will be replaced by the line number:
[![PS2 demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_prompts_ps2.gif)](https://github.com/HalFrgrd/evp)
```bash
# Styled line numbers with ANSI color
PS2='\e[2mFLYLINE_PROMPT_LINE_NUMBER>\e[0m '

# Custom prompt prefix with line numbers
PS2='\e[2mline FLYLINE_PROMPT_LINE_NUMBER:\e[0m '

# If you do want the default '> ' prompt, then you want:
PS2='\e[0m> '
```


## Final (transient) prompts
`PS1_FINAL`, `RPS1_FINAL`, `PS1_FILL_FINAL`, and `PROMPT_RULER_FINAL` let you configure transient prompts. When a command is submitted, Flyline performs a final redraw using these environment variables instead of their standard counterparts. This keeps your terminal scrollback history clean by replacing complex, multi-line prompts with a minimal version.

[![Final prompts demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_prompts_final.gif)](https://github.com/HalFrgrd/evp)
```bash
PS1_FINAL='Ran at \D{%Y-%m-%d %H:%M:%S}> '
RPS1_FINAL=''
PS1_FILL_FINAL=''
PROMPT_RULER_FINAL=''
```

## Dynamic time in prompts

Flyline recognises the standard Bash time escape sequences and re-evaluates them on every prompt draw, so the time shown is always current:

| Sequence       | Output                          |
|----------------|---------------------------------|
| `\t`           | 24-hour time — `HH:MM:SS`       |
| `\T`           | 12-hour time — `HH:MM:SS`       |
| `\@`           | 12-hour time with am/pm         |
| `\A`           | 24-hour time — `HH:MM`          |
| `\D{format}`   | Custom format (see below)       |

These can be placed in any of the supported prompt variables:

```bash
# Right prompt showing 24-hour time in green
RPS1='\e[01;32m\t\e[0m'

# Right prompt showing 12-hour am/pm time
RPS1='\e[01;34m\@\e[0m'
```

### Custom time format with `\D{format}`

Use `\D{format}` with any [Chrono format string](https://docs.rs/chrono/latest/chrono/format/strftime/index.html) to display the time exactly how you want it. This is similar to `\D{format}` in the [Bash prompt documentation](https://www.gnu.org/software/bash/manual/html_node/Controlling-the-Prompt.html), but the format string is interpreted by Chrono rather than strftime.

```bash
# Show date and time
RPS1='\e[01;32m\D{%Y-%m-%d %H:%M:%S}\e[0m'

# Show only hours and minutes
RPS1='\D{%H:%M}'
```



## Custom prompt widgets

Create custom prompt widgets with `flyline create-prompt-widget`.
Flyline will replace strings in the prompt matching the widget name with the widget's output.
The available widget types are `animation`, `mouse-mode`, `copy-buffer`, `custom`, and `last-command-duration`.

### Animations

Create your own animations with `flyline create-prompt-widget animation --name [your animation name here] [FRAMES]...`.
Flyline will replace strings in the prompt matching the animation name with the animation:

[![Custom animation demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_custom_animation.gif)](https://github.com/HalFrgrd/evp)

More examples can be found in [examples/animations.sh](examples/animations.sh).

The block below is auto-generated from `flyline create-prompt-widget animation --help`:

<!-- FLYLINE_CREATE_PROMPT_WIDGET_ANIMATION_HELP_START -->
```
Create a custom prompt animation that cycles through frames.

Instances of NAME in prompt strings (PS1, RPS1, PS1_FILL, PROMPT_RULER, and their _FINAL counterparts) are replaced
with the current animation frame on every render.  Frames may include
ANSI colour sequences written as `\e` (e.g. `\e[33m`).

Examples:
  flyline create-prompt-widget animation --name "MY_ANIMATION" --fps 10  ⣾ ⣷ ⣯ ⣟ ⡿ ⢿ ⣻ ⣽
  flyline create-prompt-widget animation --name "john" --ping-pong --fps 5  '\e[33m\u' '\e[31m\u' '\e[35m\u' '\e[36m\u'

See https://github.com/HalFrgrd/flyline/blob/master/examples/animations.sh for more details and example usage.

Usage: flyline create-prompt-widget animation [OPTIONS] --name <NAME> [FRAMES]...

Arguments:
  [FRAMES]...
          One or more animation frames (positional).  Use `\e` for the ESC character

Options:
      --name <NAME>
          Name to embed in prompt strings as the animation placeholder

      --fps <FPS>
          Playback speed in frames per second (default: 10)
          
          [default: 10]

      --ping-pong
          Reverse direction at each end instead of wrapping (ping-pong / bounce mode)

  -h, --help
          Print help (see a summary with '-h')
```
<!-- FLYLINE_CREATE_PROMPT_WIDGET_ANIMATION_HELP_END -->

### Mouse-mode widget

The block below is auto-generated from `flyline create-prompt-widget mouse-mode --help`:

<!-- FLYLINE_CREATE_PROMPT_WIDGET_MOUSE_MODE_HELP_START -->
```
Show different text depending on whether mouse capture is enabled.

Instances of NAME in prompt strings (PS1, RPS1, PS1_FILL, PROMPT_RULER, and their _FINAL counterparts) are replaced
with ENABLED_TEXT when mouse capture is on, and DISABLED_TEXT when off.

Examples:
  flyline create-prompt-widget mouse-mode '🖱️' '🔴'
  # Now use FLYLINE_MOUSE_MODE in your prompt:
  PS1='\u@\h:\w [FLYLINE_MOUSE_MODE] $ '

  flyline create-prompt-widget mouse-mode --name MOUSE_MODE "on " "off"

Usage: flyline create-prompt-widget mouse-mode [OPTIONS] <ENABLED_TEXT> <DISABLED_TEXT>

Arguments:
  <ENABLED_TEXT>
          Text to display when mouse capture is enabled

  <DISABLED_TEXT>
          Text to display when mouse capture is disabled

Options:
      --name <NAME>
          Name to embed in prompt strings as the widget placeholder. Defaults to `FLYLINE_MOUSE_MODE`
          
          [default: FLYLINE_MOUSE_MODE]

  -h, --help
          Print help (see a summary with '-h')
```
<!-- FLYLINE_CREATE_PROMPT_WIDGET_MOUSE_MODE_HELP_END -->

### Copy-buffer widget

Render clickable text in your prompt that copies the current command buffer to the clipboard via OSC 52.

```bash
flyline create-prompt-widget copy-buffer '[copy]'
# Now use FLYLINE_COPY_BUFFER in your prompt:
RPS1=' FLYLINE_COPY_BUFFER'
```

### Custom command widget

The block below is auto-generated from `flyline create-prompt-widget custom --help`:

<!-- FLYLINE_CREATE_PROMPT_WIDGET_CUSTOM_HELP_START -->
```
Run a shell command and display its output in the prompt.

The output is passed through Bash's decode_prompt_string so Bash prompt
escape sequences (e.g. \u, \w, ANSI colour codes) are fully supported.

Examples:
  # Non-blocking (default): runs in the background; shows the previous output
  # while the command is running (empty on the first render).
  flyline create-prompt-widget custom --name CUSTOM_WIDGET1 --command 'run_slow_git_metrics.sh'
  # PS1 usage:
  PS1='\u@\h:\w [CUSTOM_WIDGET1] $ '

  # Non-blocking with previous output placeholder while the new output is being computed.
  flyline create-prompt-widget custom --name CUSTOM_WIDGET1 --command 'run_slow_git_metrics.sh' --placeholder prev

  # Blocking: waits for the command to finish before showing the prompt.
  flyline create-prompt-widget custom --name CUSTOM_WIDGET2 --command 'run_something.sh' --block

  # Blocking with a 500 ms timeout; falls back to placeholder if slower.
  flyline create-prompt-widget custom --name CUSTOM_WIDGET3 --command 'run_slow.sh --flag' --block 500 --placeholder prev

Usage: flyline create-prompt-widget custom [OPTIONS] --name <NAME> --command <COMMAND>

Options:
      --name <NAME>
          Name to embed in prompt strings as the widget placeholder

      --command <COMMAND>
          Command string to run; include any flags in the same string, e.g. --command './widget.sh --someflag'

      --block [<MS>]
          Block until the command finishes, optionally with a timeout in milliseconds. With no value, polls indefinitely (i32::MAX ms ≈ 24.8 days).  If the timeout expires the command continues running in the background and subsequent renders will pick up its output

      --placeholder <PLACEHOLDER>
          What to show while the command is running.  Either a number (spaces) or 'prev' (use the previous output of the command)

  -h, --help
          Print help (see a summary with '-h')
```
<!-- FLYLINE_CREATE_PROMPT_WIDGET_CUSTOM_HELP_END -->

### Last-command-duration widget

Show how long ago the flyline app last closed. The duration is displayed in a compact human-readable format, for example `9.2s`, `1m23s`, `1h02m03s`, `1d20h43m`.

```bash
flyline create-prompt-widget last-command-duration
# Now use FLYLINE_LAST_COMMAND_DURATION in your prompt:
RPS1=' FLYLINE_LAST_COMMAND_DURATION'
```


# Agent mode
Flyline can interact with your AI agent to suggest commands.
This allows you to write a command in plain English and your agent will convert it into a Bash command:

[![Agent mode demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_agent_mode.gif)](https://github.com/HalFrgrd/evp)

After setting up your agent with flyline, you can pass the buffer to your agent with Alt+Enter or simply Enter when your command starts with your trigger prefix (e.g. `ai: list files older than three days`).

[See the examples for how to set this up](examples/agent_mode.sh). If agent mode is not configured yet, pressing Alt+Enter will prompt flyline to help configure it.

Flyline will syntax highlight the suggested commands and render markdown output.

To fix a failed command, press Alt+Enter on an empty prompt. Flyline sends your previous command and its exit status to your agent.

Alt+Shift+Enter does the same on an empty prompt. On a non-empty buffer it asks the agent to fix what you typed (without an exit status), where Alt+Enter would send it as a regular question. Alt+Shift+Enter needs a terminal that supports extended key codes. If yours doesn't, bind the fix to a single key combination:

```bash
flyline key bind Alt+z always=fixLastCommand
```

# Mouse support

Click to move your cursor, select suggestions, and hover for tooltips.
Flyline must capture mouse events for the entire terminal, which isn't always desirable.
For instance, you might want to select text above the current prompt with your mouse.

Flyline offers three mouse modes:
- `disabled`: Never capture mouse events
- `simple`: Mouse capture is on by default; toggled when Escape is pressed
- `smart` (default): Mouse capture is on by default with automatic management: disabled on scroll or when the user clicks above the viewport, re-enabled on any keypress or when focus is regained. You can also toggle it manually with Escape

I'd recommend [setting up a mouse mode widget](#mouse-mode-widget) to know when mouse capture is enabled.

# Tab completion improvements
Flyline extends Bash's tab completion feature in many ways.
Note that you will need to have [set up completions in normal Bash first](https://github.com/scop/bash-completion).


### Completion previews

Selected completions appear in italics in the command line, with characters matching your input in bold.
Use Tab to browse, Enter to accept the completion, or Escape to dismiss the preview.

Previews are enabled by default:

```bash
flyline suggestions --inline-preview false  # disable
flyline suggestions --inline-preview        # enable
```

### Intellisense style auto suggestions
Flyline can automatically start tab completion suggestions as you type. This demo shows auto-started suggestions, confirming a suggestion, dismissing with Escape, and submitting the command.

[![Auto tab completion demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_auto_tab_completion.gif)](https://github.com/HalFrgrd/evp)

This is similar to [inshellisense](https://github.com/microsoft/inshellisense) but uses Bash's completion system and runs in the same process as Bash.

Completions can also preview as fish-style inline ghost text when there is no matching command in history. If you prefer ghost text only without the dropdown popup menu:
```bash
flyline suggestions --auto-suggest false --auto-suggest-inline true
```



### Fuzzy tab completion search
When you're presented with suggestions, you can type to fuzzily search through the list:

[![Fuzzy path suggestions demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_fuzzy_suggestions.gif)](https://github.com/HalFrgrd/evp)

You can customize the fuzzy matching behavior using the `flyline suggestions set-fuzzy-mode` command. It accepts three options:
- `all` (default): Fuzzy matching is enabled for all completion suggestions.
- `none`: Fuzzy matching is disabled entirely (falling back to case-insensitive prefix matching).
- `folder-prefixes`: Folders are matched using case-insensitive prefix matching while remaining enabled for regular files and other suggestions.

### Fuzzy path completion
The last path segments from the cursor to the end will be fuzzily matched on the directory contents:

[![Fuzzy path suggestions demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_fuzzy_path_suggestions.gif)](https://github.com/HalFrgrd/evp)

### Glob & extended glob (extglob) expansion
Flyline automatically previews and expands standard globs (`*`, `?`, `[...]`, `[[:digit:]]`, `{a,b}`) and Bash [`extglob`s](https://www.gnu.org/savannah-checkouts/gnu/bash/manual/bash.html#Pattern-Matching-1):

- `@(pat1|pat2)`: Matches exactly one of the given patterns (e.g. `ls @(Cargo.*|README*)`)
- `!(pat1|pat2)`: Matches anything except the given patterns (e.g. `ls !(*.rs)`)
- `?(pat1|pat2)`: Matches zero or one occurrence of the patterns
- `*(pat1|pat2)`: Matches zero or more occurrences of the patterns
- `+(pat1|pat2)`: Matches one or more occurrences of the patterns (e.g. `ls +([0-9]).txt`)
- Multi-segment directory extglobs: `ls src/@(app|grammar)/*.rs`

[![Glob & extglob auto completion demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_glob_expansion.gif)](https://github.com/HalFrgrd/evp)

> [!TIP]
> **Required Bash Settings**:
> ```bash
> shopt -s extglob     # Enable extglob patterns
> ```
> Optional pattern matching settings:
> ```bash
> shopt -s nocaseglob  # Match filenames case-insensitively
> shopt -s globstar    # Enable recursive ** matching
> shopt -s dotglob     # Match hidden files with * and ?
> ```

### Alias expansion
Aliases are expanded before attempting tab completion so that Bash calls the desired completion function.
For instance, if `gc` aliases to `git commit`, `gc --verbo<Tab>` will work as expected.

### Nested command contexts
Flyline supports tab completions inside subshell, command substitution, and process substitution expressions.
For instance, `ls $(grep --<Tab>)` calls `grep`'s tab completion logic if it's set up.

### Dynamic descriptions
If a suggestion contains a tab character, flyline displays the contents after the tab as a description. If there are multiple tab characters, flyline will animate each tab-delimited frame at 24fps. Try `flyline set-cursor --interpolate-easing <Tab>` for an example:

[![Tab completion easing demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_tab_completion_easing.gif)](https://github.com/HalFrgrd/evp)


ANSI styling is supported in descriptions: any ANSI colour/style escape codes embedded in the tab-separated description text will be rendered as ratatui styled spans.

Descriptions for files are the time since last modified.

### Git reference timestamps
Flyline displays relative last-modified timestamps for Git branches, tags, and stashes in tab completion suggestions.

This is enabled by default and can be toggled with:
```bash
flyline suggestions --git-ref-mtime [true|false]
```

### Automatic completion synthesis (flycomp)
If a command lacks a completion script, flyline can invoke [flycomp](https://github.com/HalFrgrd/flycomp) to dynamically synthesize one by parsing its `--help` outputs and man pages. You type the command name, press Tab, then flyline will prompt you to run flycomp to generate the completion spec:

[![Automatic completion synthesis demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_flycomp.gif)](https://github.com/HalFrgrd/evp)

Flycomp settings are configurable with `flyline suggestions flycomp ...`.

### Path highlighting
Words in the buffer that name an existing path are underlined and coloured as you type.

- Every existing directory in a path is coloured on its own, so in `ls /usr/bin/nonexistent` the `/usr/bin/` part is still highlighted as a directory. Directories are looked up at the `/` characters typed outside quotes, not at slashes inside quotes (`"a/b"`), escaped as `\/`, or coming from a variable's value.
- The file type decides the colour: directories, sticky directories, symlinks, broken symlinks, executables, setuid and setgid files, named pipes, sockets and character/block devices.
- Colours come from your `$LS_COLORS` (or the standard GNU defaults if it is unset). A file type without an `LS_COLORS` entry uses a built-in fallback colour, so regular files are underlined and broken symlinks are black on pink.
- `http://` and `https://` words are highlighted as URLs.
- Quoted paths (`cat "my dir/a b.txt"`), backslash-escaped spaces, and `~`, `~user`, `~+`, `~-` prefixes are supported. Plain `$NAME` and `${NAME}` references are expanded from the shell's variables (`$HOME/src/x`, `"$PWD/a b"`); an unset variable expands to nothing, as in the shell, while an unquoted one whose value the shell would split or glob is not looked up. Words containing globs, other expansions (`${X:-y}`, `$1`) or command substitutions are never looked up, nor are heredoc bodies, arithmetic, here-strings or file descriptor numbers. The value in `--opt=path` and `name=path` is coloured too.

```bash
flyline editor --highlight-paths false   # turn it off (default: true)

# Optionally override individual slots (this replaces the underline too).
# `ls-colors` restores the LS_COLORS-derived style
flyline set-style path-directory="bold blue" path-broken-symlink="bold red"
flyline set-style path-directory=ls-colors
```

The slots are `path-file`, `path-directory`, `path-sticky-directory`, `path-symlink`, `path-broken-symlink`, `path-executable`, `path-setuid`, `path-setgid`, `path-fifo`, `path-socket`, `path-char-device`, `path-block-device` and `path-url`.

### `LS_COLORS` styling
Flyline styles your filename tab completion results according to `$LS_COLORS`:

[![LS_COLORS demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_ls_colors.gif)](https://github.com/HalFrgrd/evp)

# Command history

**Fuzzy history search:**
Flyline offers a fuzzy history search similar to fzf or skim accessed with `Ctrl+R`:

[![Fuzzy history demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_fuzzy_history.gif)](https://github.com/HalFrgrd/evp)

You can access a list of commands in the current Bash session that you Ctrl+C'd while editing using `Alt+R`.
This is useful if you start writing a command, realise you want to run another command first, but you don't want to lose your first command.

**Inline suggestions:**
Inline suggestions show the most recent matching history entry as you type.
- Accept the whole suggestion with `Right`/`End` when the cursor is at the end of the line.
- Accept one word at a time with `Ctrl+Right` (whitespace words) or `Alt+Right` (word parts, stopping at punctuation and path segments).
- With the [JSONL history backend](#flyline-jsonl-history-backend), entries run in the current directory are preferred (`flyline editor --inline-history-prefer global|cwd`).

[![Inline history demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_inline_history.gif)](https://github.com/HalFrgrd/evp)

**Scroll through prefix matches:**
Pressing `Up` will scroll through history entries that are a prefix match with the current command.

**Zsh history entries:**
Optionally read Zsh history entries to make migrating to Bash easier.

## Flyline JSONL history backend

Flyline can use a structured JSONL history storage backend (`~/.local/share/flyline/history.jsonl`) that you can opt to use instead `~/.bash_history`.

The main improvements are:
- **Real-time syncing between sessions**: Synchronize command history instantly across open terminal windows and tabs.
- **Rich event metadata**: Store start/duration times, working directory (`cwd`), hostname, session UUID, command exit status (`$?` and `$PIPESTATUS`).
- **Directory-aware inline suggestions**: Prefer history entries run in the current directory.
Flyline reads from the JSONL file when you open fuzzy history search.
This means pressing `Up ` will show the last command from the current session until you open fuzzy history search.

Enable the JSONL history backend using:
```bash
flyline history --backend flyline

# As a one time thing, you can import history from other sources
flyline history import ~/.zsh_history
flyline history import ~/.local/share/atuin/history.db
```

It is similar to Atuin but local only and uses a JSONL file instead of a SQLite database.

# Cursor animations and styles

Flyline can configure the cursor styling, color, and interpolation/easing animations. When moving the cursor or deleting/inserting characters, the cursor dynamically slides and animates to its new position.

You can configure the style and animation effects using the `flyline set-cursor` command:

[![Cursor style demo](https://github.com/HalFrgrd/flyline/releases/download/assets/demo_cursor_style.gif)](https://github.com/HalFrgrd/evp)

For example, to configure a custom color with elastic interpolation and fade effects:
```bash
flyline set-cursor --backend flyline --style "#33ccff" --effect fade --effect-easing in-out-sine --interpolate-easing out-elastic --interpolate 2
```

To see all available options (such as terminal-native cursor backends or other easing equations):
```bash
flyline set-cursor --help
```

# Terminal emulator notes

Flyline makes use modern terminal features / escape codes.
I'd recommend a feature complete terminal emulator like Ghostty or Kitty.
You can check https://vtdn.dev/ to see what features your terminal emulator / multiplexer supports.

## Ghostty
I recommend setting `cursor-click-to-move = false`.
When this is `true`, incorrect mouse events are sent to flyline.

## Kitty:
When running inside Kitty, it is highly recommended to use the terminal cursor backend:
```bash
flyline set-cursor --backend terminal
```
By default, Flyline detects if it is running in Kitty and defaults to the `terminal` backend. Using the custom `flyline` cursor backend inside Kitty hides the terminal's native hardware cursor, which prevents Kitty from detecting shell prompts, causing it to ask for confirmation when closing the terminal window.

## VS Code:
Recommended settings
- [`terminal.integrated.minimumContrastRatio = 1`](vscode://settings/terminal.integrated.minimumContrastRatio) to prevent the cell's foreground colour changing when it's under the cursor.
- You may want to set [`terminal.integrated.macOptionIsMeta`](vscode://settings/terminal.integrated.macOptionIsMeta) so `Option+<KEY>` shortcuts are properly recognised.
- Enable [`terminal.integrated.enableKittyKeyboardProtocol`](vscode://settings/terminal.integrated.enableKittyKeyboardProtocol) so that the integrated terminal [correctly forwards keystrokes to flyline](https://code.visualstudio.com/updates/v1_109#_new-vt-features). You will need to set [`workbench.settings.alwaysShowAdvancedSettings = 1`](vscode://settings/workbench.settings.alwaysShowAdvancedSettings) to find this setting.
- Enable [`terminal.integrated.textBlinking`](vscode://terminal.integrated.textBlinking). Few terminal emulators support this neat text style option so enjoy it!
- If keybindings are not working properly, you can debug by [Toggling Keyboard Shortcuts Troubleshooting](https://code.visualstudio.com/docs/configure/keybindings#_troubleshooting-keyboard-shortcuts).

I find that Copilot can't interact with the terminal if flyline runs with certain settings. If you run into this problem, add this to the end of your `.bashrc`:
```bash
if [[ -n "${COPILOT_TERMINAL:-}" ]]; then
    RPS1=''
    flyline set-cursor --backend terminal --interpolate none
    flyline editor --show-inline-history false
    flyline suggestions --auto-suggest false
fi
```
and set this in your `settings.json`:
```json
  "chat.tools.terminal.terminalProfile.linux": {
    "env": {
      "COPILOT_TERMINAL": "1"
    },
    "path": "bash",
  }
```

## macOS

`Command+<KEY>` shortcuts are often captured by the terminal emulator and not forwarded to the shell.
Two possible fixes are:
- Map `Command+<KEY>` to `Control+<KEY>` in your terminal emulator settings.
- Use a terminal emulator that supports [Kitty's extended keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/). This allows flyline to receive `Command+<KEY>` events.

## GNU Screen

Support for 24-bit colour is only found in recent version of GNU Screen and needs to be enabled in `~/.screenrc`:
```
truecolor on
```
This is required for the flyline default cursor to work. Otherwise, you should use the terminal backend cursor:
```bash
flyline set-cursor --backend terminal
```

## Shell integration
Flyline prints [OSC 133](https://sw.kovidgoyal.net/kitty/shell-integration/#notes-for-shell-developers) and [OSC 633](https://code.visualstudio.com/docs/terminal/shell-integration#_supported-escape-sequences) escape codes to integrate the shell with the terminal. These are on by default and can be disabled with `flyline --send-shell-integration-codes none`.

# Settings

The block below is auto-generated from `flyline --help`:

<!-- FLYLINE_HELP_START -->
```
Usage: flyline [OPTIONS] [COMMAND]

Commands:
  version               Show version information
  time                  Print a timestamp.
  set-agent-mode        Configure AI agent mode.
  create-prompt-widget  Create a custom prompt widget.
  set-style             Configure the colour palette.
  set-cursor            Configure the cursor appearance and animation.
  key                   Manage keybindings.
  log                   Logging commands: dump, configure level, or stream logs.
  run-tutorial          Run the interactive tutorial for first-time users.
  editor                Configure the inline editor.
  history               Configure history backend and behavior.
  suggestions           Configure suggestion behavior.
  mouse                 Configure mouse options and debugging.
  perf                  Performance profiling commands: start, stop, or dump stats.
  changelog             Display the changelog of user-facing changes.
  upgrade               Display instructions to upgrade flyline.
  settings              View active session settings and inspect differences from defaults.
  help                  Print this message or the help of the given subcommand(s)

Options:
      --version
          Show version information

      --load-zsh-history [<PATH>]
          Load Zsh history in addition to Bash history. Optionally specify a PATH to the Zsh history file

      --show-animations [<SHOW_ANIMATIONS>]
          Show animations
          
          [possible values: true, false]

      --matrix-animation [<MATRIX_ANIMATION>]
          Run matrix animation in the terminal background. Use `on` to always show it, `off` to disable it, or an integer number of seconds to show it after that many seconds of inactivity (no keypress or mouse event). Defaults to `off`; passing the flag without a value is equivalent to `on`

      --set-frame-rate <FPS>
          Render frame rate in frames per second (1–120, default 24)

      --set-idle-frame-rate <FPS>
          Idle frame rate in frames per second when inactive (default 0.2)

      --send-shell-integration-codes [<SEND_SHELL_INTEGRATION_CODES>]
          Send shell integration escape codes (OSC 133 / OSC 633): none, only-prompt-pos, or full

          Possible values:
          - none:            Send no shell integration codes
          - only-prompt-pos: Only send the escape codes that report prompt start/end positions
          - full:            Send the full set of shell integration codes: prompt positions, execution start/end codes, and cursor-position reporting

      --enable-extended-key-codes [<ENABLE_EXTENDED_KEY_CODES>]
          Whether to request the use of extended (kitty-protocol) keyboard codes during startup. Enabled by default; pass `--enable-extended-key-codes false` to disable it on terminals that misbehave when the request is sent
          
          [possible values: true, false]

      --enable-easter-eggs [<ENABLE_EASTER_EGGS>]
          Whether easter eggs (such as animated command words like `python`) are enabled. Enabled by default; pass `--enable-easter-eggs false` to disable
          
          [possible values: true, false]

      --set-delayed-startup-ms <MS>
          Delay in milliseconds before performing delayed startup initialization (such as CPR and focus tracking)

      --set-newline-marker <TEXT>
          Marker shown when flyline inserts a newline because the previous output did not end with one. Supports ANSI styling (e.g. `$'\e[1;33m%'`). Plain text uses the terminal's default foreground. Pass an empty string (`""`) to disable the marker

  -h, --help
          Print help (see a summary with '-h')

Read more at https://github.com/HalFrgrd/flyline
```
<!-- FLYLINE_HELP_END -->


## Colour palette

Flyline ships with two built-in colour presets (dark and light) and lets you override individual colours.

### Presets

```bash
flyline set-style --default-theme dark   # original palette, optimised for dark terminals
flyline set-style --default-theme light  # preset optimised for light terminals
```

### Custom colours

Style strings follow the [rich](https://rich.readthedocs.io/en/stable/style.html) syntax: a
space-separated list of attributes and colours.

Supported attributes: `bold`, `dim`, `italic`, `underline`, `blink`, `reverse`, `strike`.

Colours can be specified by name (`red`, `green`, `blue`, `magenta`, `cyan`, `yellow`,
`white`, `black`, `bright_red`, …), as a 256-colour index (`color(196)`), or as an RGB
hex code (`#ff5500`) or `rgb(r,g,b)` form.

```bash
flyline set-style inline-suggestion="dim italic"
flyline set-style --default-theme light matching-char="bold blue"
flyline set-style recognised-command="green" unrecognised-command="bold red"
flyline set-style secondary-text="dim" tutorial-hint="bold italic"
flyline set-style bash-reserved="bold yellow"
```

## Keybindings

Flyline allows configurable keybindings with the `flyline key bind [KEY SEQUENCE] [CONTEXT_EXPR]=[ACTIONS]` subcommand:
- `CONTEXT_EXPR` is a `+`-separated chain of **context variables** (each optionally prefixed with `!` to negate).
- `ACTIONS` is a `+`-separated chain of **actions**.
- A binding only fires when its **context expression** evaluates to true.
- This allows the same key sequence to trigger different **actions** under different circumstances.

For instance:
```bash
flyline key bind Enter always=submitOrNewline
flyline key bind Enter tabCompletionAvailable=tabCompletionAcceptEntry  # defined last -> higher priority
```
When you press `Enter`, flyline will accept the tab completion entry if `tabCompletionAvailable` is true (i.e. you are currently browsing tab completion suggestions).
If `tabCompletionAvailable` is false, then it will try the next keybinding for `Enter` and run that action if its context expression evaluates to true.
The `always` context variable is always true.
For tab completion, `tabCompletionOneResult` is true when there is exactly one tab completion result.

Flyline provides useful tab completions to help you write keybindings.

#### List keybindings
List all keybindings with `flyline key list`.
List bindings for a single key event with: `flyline key list Ctrl+a`

#### Context expressions
A context expression may combine multiple variables with `+`:
```bash
flyline key bind Tab inlineSuggestionAvailable+cursorAtEnd=inlineSuggestionAccept
```
This will only trigger when *both* `inlineSuggestionAvailable` and `cursorAtEnd` are true.
Use `!` in front of a variable to negate it (e.g. `!textSelected`). Parentheses are not supported.

#### Multiple actions
Multiple actions can be dispatched from a single key event:
```bash
flyline key bind Ctrl+g always=clearBuffer+prevHistoryEntry+submitOrNewLine

# You can setup "macros":
flyline key bind Ctrl+g 'always=clearBuffer+insertString(yazi)+submitOrNewline'

# NB: Single quotes are needed here to avoid Bash syntax errors
flyline key bind Ctrl+g 'always=clearBuffer+insertString(git checkout -b )'
```

`clearBuffer+insertString(some command)+submitOrNewline` is a handy pattern of actions to quickly run `some command`.

> [!IMPORTANT]
> `submitOrNewline` will cause flyline to accept a well formed command.
> Any actions after flyline accepts the buffer are dropped.

#### Full key event remap

It is possible to remap individual keys and full key events entirely with:
```bash
# Individual key
flyline key remap Alt Ctrl       # Pressing Alt now acts like pressing Ctrl
flyline key remap Ctrl Alt       # With the above command, Alt and Ctrl are effectively swapped

# Full key event
flyline key remap Ctrl+P Up      # Pressing Ctrl+P will trigger any keybinding that Up would trigger
```

Q: Why would you use key event remapping?

A: Instead of manually duplicating multiple context-dependent bindings from `Up` to `Ctrl+P` , you can use key event remapping to redirect `Ctrl+p` to `Up`  globally.

#### Leader Keys

Flyline supports leader key sequences. A leader key sequence allows you to press a prefix key (like `Ctrl+x`), which activates a temporary leader key state (for up to 1000ms). While that state is active, you can press a subsequent key to trigger a specific binding.

To set up leader key bindings:
```bash
# Bind the prefix key to `setLeaderKey`**:
flyline key bind Ctrl+x always=setLeaderKey

# Ctrl+x then Ctrl+f clears the buffer, inserts "git status", and runs it
flyline key bind Ctrl+f 'leaderKeyActive=clearBuffer+insertString(git status)+submitOrNewline'

# Ctrl+x then g clears buffer, then inserts "git commit -m", and consumes the leader key
flyline key bind g 'leaderKeyActive=clearBuffer+insertString(git commit -m)+unsetLeaderKey'

# Or we could set the leader key again to chain leader key lead actions:
flyline key bind g 'leaderKeyActive=clearBuffer+insertString(git commit -m)+setLeaderKey'
```

To show a visual indicator in your prompt (e.g. `<leader>` or ` X `) when the leader key state is active, register a `leader-mode` prompt widget:
```bash
# This will show "LEADER" when active and nothing inactive
flyline create-prompt-widget leader-mode --name FLYLINE_LEADER_MODE 'LEADER' ''

# And include it in your `PS1`/`RPS1`/`PS1_FILL`/`PROMPT_RULER`:
export RPS1='FLYLINE_LEADER_MODE'
```

## Common settings

### Word part movement (`Alt+Left` / `Alt+Right`)

Where the cursor stops (`|`) moving right across `nvidia/cuda:13.4`:
- `moveRightOneWordPart` (default, slash-aware): `nvidia|/|cuda:13.4|`
- `moveRightOneWordPartStrict` (all punctuation, both sides): `nvidia|/|cuda|:|13|.|4|`
- `moveRightOneWordPartFarSide` (all punctuation, far edge): `nvidia|/cuda|:13|.4|`

```bash
# Strict:
flyline key bind Alt+Left always=moveLeftOneWordPartStrict
flyline key bind Alt+Right always=moveRightOneWordPartStrict
flyline key bind Alt+Shift+Left always=moveLeftOneWordPartStrictExtendSelection
flyline key bind Alt+Shift+Right always=moveRightOneWordPartStrictExtendSelection

# Or FarSide:
flyline key bind Alt+Left always=moveLeftOneWordPartFarSide
flyline key bind Alt+Right always=moveRightOneWordPartFarSide
flyline key bind Alt+Shift+Left always=moveLeftOneWordPartFarSideExtendSelection
flyline key bind Alt+Shift+Right always=moveRightOneWordPartFarSideExtendSelection
```

### Prompt directory navigation using home row

Start navigating the prompt's current working directory segments with `H` when the buffer is empty, and move the selection left or right with `h` and `l`:

```bash
flyline key bind Shift+h editingBufferMode+bufferIsEmpty=startPromptDirSelect
flyline key bind h promptDirSelection=promptDirMoveLeft
flyline key bind Shift+h promptDirSelection=promptDirMoveLeft
flyline key bind l promptDirSelection=promptDirMoveRight
flyline key bind Shift+l promptDirSelection=promptDirMoveRight
```


# Launching third party apps

Flyline completely replaces readline so other TUIs that help you write commands don't work immediately.

Flyline has a special action that will:
- pause flyline then
- run your program then
- wait for it to finish (keyboard / mouse are handled by your program) then
- flyline resumes and update the buffer based on `READLINE_LINE`, `READLINE_POINT`, and `READLINE_MARK`.

## Atuin
> [!TIP]
> If you like Atuin, you might be interested in the [flyline history backend](#flyline-jsonl-history-backend).

```bash
eval "$(atuin init bash)"
flyline key bind Ctrl+r 'always=runBashCommand(__atuin_widget_run)+submitOrNewline'
flyline key bind Up 'editingBufferMode+cursorOnFirstLine=runBashCommand("__atuin_history --shell-up-key-binding --keymap-mode=emacs")+submitOrNewline'
flyline key bind '?' 'editingBufferMode+bufferIsEmpty=runBashCommand(_atuin_ai_question_mark)'
```

## fzf
```bash
eval "$(fzf --bash)"

flyline_fzf_cd() {
    local cmd
    cmd=$(__fzf_cd__) && READLINE_LINE="$cmd" READLINE_POINT=${#cmd}
}

flyline key bind Ctrl+r 'always=runBashCommand(__fzf_history__)' # or runBashCommand(__fzf_history__)+submitOrNewline
flyline key bind Ctrl+t 'always=runBashCommand(fzf-file-widget)'
flyline key bind Alt+c  'always=runBashCommand(flyline_fzf_cd)+submitOrNewline'
```

## Custom

```bash
# 1. Define the function
my_custom_function() {
    local line="$READLINE_LINE"
    local point="${READLINE_POINT:-0}"
    local mark="${READLINE_MARK:-0}"

    local start=$(( point < mark ? point : mark ))
    local end=$(( point > mark ? point : mark ))
    local len=$(( end - start ))

    local selected="${line:start:len}"
    local prefix="this part was selected: "

    READLINE_LINE="${prefix}${selected}"
    READLINE_MARK=${#prefix}
    READLINE_POINT=$(( ${#prefix}  + ${#selected}  ))
}

# 2. Bind it to a key combination (e.g., Ctrl+b)
flyline key bind Ctrl+b 'always=runBashCommand(my_custom_function)'
```

# Licensing & Acknowledgements

This project is multi-licensed:
* **Source code**: The original source code in this repository is licensed under the [MIT License](LICENSE-MIT). You are free to modify and reuse the source logic under those terms.
* **Bash lexer:** The Bash lexer implementation in [`src/grammar/lexer.rs`](src/grammar/lexer.rs) is derived from [`flash`](https://github.com/raphamorim/flash) by [Raphael Amorim](https://github.com/raphamorim), licensed under GPL-3.0.
* **Precompiled binaries & combined works:** Because this built-in dynamically loads into and links with symbols from GNU Bash (which is licensed under the GPLv3), any distributed compiled binaries or combined works are governed by the [GNU General Public License v3](LICENSE-GPLv3).

