# AI48Code

A purely Rust-based AI CLI coding agent with a beautiful terminal UI for interactive "agentic engineering".

AI48Code is a fork of [ai48code](https://github.com/sofyan48/AI48Code) by Carlo Taleon, distributed under the same [MIT License](LICENSE). It keeps its configuration standalone (`~/.config/ai48code/ai48code.jsonc`) and never reads config from other tools.

## Features

- **Made with Rust** - Uses ratatui, crossterm and nucleo (fuzzy search), all fast tech.
- **Notifications** - Sounds, desktop notifications, and terminal alert signals are built in.
- **TPS, TTFT, Latency metrics** - Built in.
- **Opens instantly** - Very lightweight after build.
- **Terminal UI (TUI)** - Beautiful, responsive interface built with [ratatui](https://github.com/ratatui-org/ratatui)
- **OpenCode-compatible format** - Config, commands, and agents use the OpenCode file format, so existing files can be copied into `.ai48code/`.
  - **Agent System** - Switch between PLAN (read-only analysis) and BUILD (implementation) agents with Shift+Tab, and custom agents.
  - **Multiple Model Support** - Works w/ the same models.dev support, plus custom OpenAI-compatible providers via `/connect`.
  - **Command System** - Intuitive commands: `/sessions`, `/new`, `/connect`, `/models`, `/exit` + custom commands.
  - **Session Management** - Create and manage multiple chat sessions
  - **Streaming Responses** - Real-time streaming of AI responses + websockets using OpenAI.

## Installation

### Cargo (crates.io)

```sh
cargo install ai48code --locked
```

This installs the `ai48code` binary into `~/.cargo/bin`. Make sure that directory is on your `PATH`.

### npm

```sh
npm install -g ai48code
```

The package downloads the prebuilt binary for your platform from the GitHub release.

### Homebrew (macOS / Linux)

```sh
brew install sofyan48/tap/ai48code
```

### Shell installer (macOS / Linux)

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/sofyan48/AI48Code/releases/latest/download/ai48code-installer.sh | sh
```

Prebuilt binaries for macOS (Apple Silicon / Intel), Linux (x86_64 / arm64), and Windows (x86_64) are also attached to each [GitHub release](https://github.com/sofyan48/AI48Code/releases).

### From source

Requires [Rust](https://rustup.rs) and [Bun](https://bun.sh):

```sh
git clone https://github.com/sofyan48/AI48Code.git
cd AI48Code
cd remote-client && bun install && bun run build && cd ..
cargo install --path . --locked
```

Verify the install:

```sh
ai48code --version
```

### Migrating from ai48code

On first start, AI48Code moves `~/.config/ai48code`, `~/.local/state/ai48code` (credentials, sessions, preferences), and `~/.ai48code` to their `ai48code` names, and renames `ai48code.jsonc` to `ai48code.jsonc`. Nothing is moved if an `ai48code` directory already exists. Project `.ai48code/` folders are not touched; rename them to `.ai48code/` yourself.

## Quick Start

1. Run AI48Code:

   ```bash
   ai48code
   ```

2. Configure your AI model:

   ```
   /connect
   ```

3. Start coding! Type your questions or requests and press Enter.

## Usage

It works (almost) exactly like OpenCode. Just opens faster, with some intuitive changes, here are most of them:

- Opens instantly!
- Sounds out-of-the-box + clean Desktop notifications!
- Multiworkspace by default, can run like 3+ sessions in the same instance, just works like a webapp.
- Ollama Local CLI connections works out-of-the-box.
- My own remote implementation. Probably worse.
- **ACP editor integration** - Run `ai48code acp` from compatible editors. See the [ACP capability matrix](_docs/acp.mdx).
- My own UX preferences:
  - Can click on `[Image #1]` tags to open them.
  - Which-key-like shortcuts using ctrl-x (+ a lot more shortcuts than OpenCode).
  - Lots of toolcall-shapes inspired by the actual Codex harness.
  - When switching models, you can press `⇆` to change thinking efforts.
  - Copy on select is disabled by default. Copy is two-step in AI48Code. Gets annoying in OpenCode, especially w/ clipboard history.

### Shell Completion

```sh
ai48code completion zsh --install
```

Same for `bash`, `fish`, `elvish`, `powershell`. Restart the shell, then Tab.

`--install` writes the script to the shell autoload path (`$XDG_DATA_HOME` / `$XDG_CONFIG_HOME` when set) and a small marked block in your rc (zsh/bash/elvish/powershell). Zsh autoloads on first Tab (`fpath` + `compdef`, no `source` of the script at startup). Fish autoloads from `~/.config/fish/completions` with no rc edit. Bash uses `~/.bashrc` if present, otherwise `~/.bash_profile`. PowerShell dotsources `"$HOME/..."`. If `.zshrc` has `alias cc=ai48code` (or similar), that name is included in the zsh script.

Without `--install`, the script is printed to stdout. `ai48code completion` with no shell uses `$SHELL` (zsh/fish/elvish/pwsh, else bash).

If you previously ran `ai48code completion >> ~/.zshrc`, re-run `--install` so that dump is stripped and replaced by the autoload hook.

### Pull Requests

Fetch and checkout a GitHub pull request as `pr/<number>`, then start AI48Code in the checked-out worktree:

```sh
ai48code pr <number>
```

This command requires the authenticated [GitHub CLI](https://cli.github.com/). For pull requests from forks, AI48Code also adds the fork as a Git remote when needed and configures the local branch to track the contributor's branch.

### Agent Types

- **PLAN** - Read-only analysis and planning agent. Best for understanding codebases, architecture questions, and planning changes.
- **BUILD** - Full access implementation agent. Best for writing code, implementing features, and making changes.

## Configuration

Your credentials are stored in AI48Code's state directory:

- Default: `~/.local/state/ai48code/auth.json`
- With `XDG_STATE_HOME`: `$XDG_STATE_HOME/ai48code/auth.json`

Read the [configuration docs here](/_docs/config/index.mdx).

### Supported Providers

> Will be powered by mostly [aisdk](https://github.com/lazy-hq/aisdk) + [models.dev](https://models.dev)
> So **most of them** will work out of the box.

I tried AI48Code specifically for these providers:

- [x] **openai** (both API key and OAuth, thank you OpenAI for supporting OSS harnesses!)
- [x] **xAI / Grok** (API key and SuperGrok/X Premium OAuth, thank you xAI for openly supporting OSS harnesses: based on [OpenClaw](https://x.ai/news/grok-openclaw), [OpenCode](https://x.ai/news/grok-opencode), [KiloCode](https://x.ai/news/grok-kilocode), [Hermes](https://x.ai/news/grok-hermes))
- [x] **opencode-zen** and **opencode-go**
- [x] **nano-gpt**
- [x] **commandcode** (Pro)
- [x] **ollama** (Local CLI)
- [x] **ollama-cloud**
- [x] **zai**
- [x] **kimi**
- [x] **xiaomi-token-plan-sgp**
- [x] **minimax**
- [x] **fireworks**
- [x] **baseten**

> Feel free to create an issue / add to this list if you tried

### Known unsupported providers

> I might work harder to support these in the future.

- Gemini - It's OAuth + also very unsure. So currently no.
- Claude Code Subscription - Known to explicitly not like harnesses. So never will, sorry.


## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

## License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

## Inspiration

This project was inspired by [anomalyco/opencode](https://github.com/anomalyco/opencode). Also made this project w/ OpenCode btw, so thank you OpenCode! 🙏

## Scope and Limits

- [x] Chat, switch models, agents
- [x] Minimal configurations (I want it to just feel at least like vanilla opencode)
- [x] The cheapest model providers (GLM, etc.)
- [x] A ding sound, my only opencode plugin at the moment.
- [x] No reverse-engineering oauth from big AI (Claude Code, Gemini), at least for now (Don't wanna get in trouble).
- [x] Exceptions: ChatGPT OAuth and xAI Grok OAuth where supported by upstream harnesses.
- [x] Copy chat contents, copy the chat input
- [x] Image inputs
- [x] Personal remote usage + Browser client equivalent.
- [x] ACP integration for compatible editors; see the [capability matrix](_docs/acp.mdx).
- [x] No Claude Code oauth spoofing.
- [x] No plugin ecosystem (If I think it's worth building, just make it built-in and configurable i.e. sounds)
- [x] No desktop app

## Why?

I'm learning rust :D. Built a few TUIs as practice. Also been making AI chat apps on web, so I wanna work on this.
