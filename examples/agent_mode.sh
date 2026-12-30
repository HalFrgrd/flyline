# This file is compiled into flyline to help with auto setup.

# I recommend using trigger prefixes.
# When you type `: how do I find files older than 3 days?`,
# flyline sees that the buffer starts with the trigger prefix `: ` and sends `how do I find files older than 3 days?` (without the prefix)
# to the agent command configured for that trigger prefix.

# Every example below uses this prompt. Flyline puts it into the setup command that it suggests.
FLYLINE_AGENT_PROMPT='You are the command palette of an interactive Bash prompt: the user picks exactly one of your suggestions to run. Output only a JSON array, with no code fence and no prose: [{"command": "...", "description": "..."}]. Each command is a complete alternative that finishes the whole job when run alone; chain a multi-step job with && or pipes inside that one line. A cautious alternative still finishes the job, with its guard built in: a confirmation prompt, a backup, --force-with-lease. Alternatives differ in approach: another tool, a safer or faster method, a wider or narrower scope. Give 1 to 3 items, best first; when only one approach is good, return one item. description: at most 8 words naming the trade-off that makes someone pick this one, e.g. "safest: asks before each delete" or "fastest, needs fd". When the input is itself a shell command, possibly broken or unfinished, the first item is that command fixed or completed. Ground commands in the <context> block when present; requests like "fix it" refer to its last command.'

# Claude has a --system-prompt flag so we could use that instead of making flyline prepend its system prompt, but for consistency with other agents we'll just prepend the system prompt in flyline.
# --tools "" stops Claude from running commands in your shell while it answers.
flyline set-agent-mode \
    --system-prompt "$FLYLINE_AGENT_PROMPT" \
    --trigger-prefix ': ' \
    --command 'claude --tools "" --effort low --print'

# Copilot
flyline set-agent-mode \
    --system-prompt "$FLYLINE_AGENT_PROMPT" \
    --trigger-prefix ': ' \
    --command 'copilot --reasoning-effort low --prompt'

# Codex:
flyline set-agent-mode \
    --system-prompt "$FLYLINE_AGENT_PROMPT" \
    --trigger-prefix ': ' \
    --command 'codex -a never exec -m GPT-5.1-Codex-Mini --skip-git-repo-check --ephemeral --color always'

# Antigravity:
flyline set-agent-mode \
    --system-prompt "$FLYLINE_AGENT_PROMPT" \
    --trigger-prefix ': ' \
    --command 'agy --model "Gemini 3.7 Flash (Low)" --prompt'


# Feel free to add more agent examples!
