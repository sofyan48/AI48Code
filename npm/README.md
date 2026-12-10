# 🦀 ai48code

A purely Rust-based AI CLI coding agent with a beautiful terminal UI for interactive "agentic engineering".

> In the words of the buildwithpi.ai creators, 'There are many coding agents, this one is mine'.
>
> It's OpenCode but in pure Rust 🦀 w/ my personal flavors.
>
> ~ Carlo (Author)

![ai48code banner](_docs/[images]/ai48code_banner.jpg)

## Features

- **Made with Rust** - Uses ratatui, crossterm and nucleo (fuzzy search), all fast tech.
- **Notifications** - Sounds, desktop notifications, and terminal alert signals are built in.
- **TPS, TTFT, Latency metrics** - Also wanted this in opencode, just made it built-in.
- **Opens instantly** - one of my main motivations why I made this! :D Very lightweight after build.
- **Terminal UI (TUI)** - Beautiful, responsive interface built with [ratatui](https://github.com/ratatui-org/ratatui)
- **Built for the OpenCode user** - works out of the box w/ opencode themes, every UX, and some existing configs so you don't need to force your team to use ai48code.
  - **Same UX** - carefully ported most of the good UX from OpenCode i.e. shortcuts, etc.
  - **Agent System** - Switch between PLAN (read-only analysis) and BUILD (implementation) agents with TAB, and custom agents.
  - **Multiple Model Support** - Works w/ the same models.dev support.
  - **Command System** - Intuitive commands: `/sessions`, `/new`, `/connect`, `/models`, `/exit` + custom commands.
  - **Session Management** - Create and manage multiple chat sessions
  - **Streaming Responses** - Real-time streaming of AI responses + websockets using OpenAI.

## Installation

```sh
brew install sofyan48/tap/ai48code # Homebrew (macOS/Linux)
npm install -g ai48code            # or npm
bun install -g ai48code            # or bun
cargo binstall ai48code            # or cargo-binstall (prebuilt binary, faster)
cargo install ai48code             # or cargo (build from source)
curl -sSL https://raw.githubusercontent.com/sofyan48/ai48code/main/install.sh | sh # or linux/macos (via curl)
```

### Upgrade

Detects how you installed (brew / npm / bun / cargo / install.sh) and upgrades in place:

```sh
ai48code upgrade          # latest
ai48code upgrade 0.0.12   # specific version
```

## Quick Start

1. Run ai48code:

   ```bash
   ai48code
   ```

2. Configure your AI model:

   ```
   /connect
   ```

3. Start coding! Type your questions or requests and press Enter.

## Usage

It works (almost) exactly like OpenCode. Just opens faster, with some intuitive changes I like, here are most of them:

- Opens instantly!
- Sounds out-of-the-box + clean Desktop notifications!
- Multiworkspace by default, can run like 3+ sessions in the same instance, just works like a webapp.
- Ollama Local CLI connections works out-of-the-box.
- My own remote implementation. Probably worse.
- **ACP editor integration** - Run `ai48code acp` from compatible editors. See the [ACP capability matrix](_docs/acp.mdx).
- My own UX preferences:
  - Can click on `[Image #1]` tags to open them.
  - Themes has no background, all tranluscent (don't really care right now).
  - Lots of toolcall-shapes inspired by the actual Codex harness.
  - When switching models, you can press `⇆` to change thinking efforts.
  - Copy on select is disabled by default. Copy is two-step in ai48code. Gets annoying in OpenCode, especially w/ clipboard history.

### Shell Completion

```sh
ai48code completion zsh --install
```

Same for `bash`, `fish`, `elvish`, `powershell`. Restart the shell, then Tab.

`--install` writes the script to the shell autoload path (`$XDG_DATA_HOME` / `$XDG_CONFIG_HOME` when set) and a small marked block in your rc (zsh/bash/elvish/powershell). Zsh autoloads on first Tab (`fpath` + `compdef`, no `source` of the script at startup). Fish autoloads from `~/.config/fish/completions` with no rc edit. Bash uses `~/.bashrc` if present, otherwise `~/.bash_profile`. PowerShell dotsources `"$HOME/..."`. If `.zshrc` has `alias cc=ai48code` (or similar), that name is included in the zsh script.

Without `--install`, the script is printed to stdout. `ai48code completion` with no shell uses `$SHELL` (zsh/fish/elvish/pwsh, else bash).

If you previously ran `ai48code completion >> ~/.zshrc`, re-run `--install` so that dump is stripped and replaced by the autoload hook.

### Pull Requests

Fetch and checkout a GitHub pull request as `pr/<number>`, then start ai48code in the checked-out worktree:

```sh
ai48code pr <number>
```

This command requires the authenticated [GitHub CLI](https://cli.github.com/). For pull requests from forks, ai48code also adds the fork as a Git remote when needed and configures the local branch to track the contributor's branch.

### Agent Types

- **PLAN** - Read-only analysis and planning agent. Best for understanding codebases, architecture questions, and planning changes.
- **BUILD** - Full access implementation agent. Best for writing code, implementing features, and making changes.

## Configuration

Your credentials are stored in ai48code's state directory:

- Default: `~/.local/state/ai48code/auth.json`
- With `XDG_STATE_HOME`: `$XDG_STATE_HOME/ai48code/auth.json`

Read the [configuration docs here](/_docs/config/index.mdx).

### Supported Providers

> Will be powered by mostly [aisdk](https://github.com/lazy-hq/aisdk) + [models.dev](https://models.dev)
> So **most of them** will work out of the box.

I tried ai48code specifically for these providers:

- [x] **openai** (both API key and OAuth, thank you OpenAI for supporting harnesses!)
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

## Performance

Like any benchmark, please take this with a grain of salt. I have a cherry-picked benchmark for 1 purpose only: "Is ai48code at least as reliable as codex/opencode?". It's a useful feedback loop for my ai48code trying to improve itself. We're honestly only chasing for at least: best parity if not better perf while having massively better TUI UX based on my personal preferences. Here is my most recent run (Jul 13, 2026):

| Agent       | Score | Checks | Avg time | Est. tokens | Est. cost |
| ----------- | ----: | -----: | -------: | ----------: | --------: |
| 🦀 ai48code |  100% |  19/19 |    29.8s |        2768 |   $0.0094 |
| 🔲 opencode |  100% |  19/19 |    34.9s |        4612 |   $0.0279 |
| ⚛️ codex    |  100% |  19/19 |    33.7s |       36888 |   $0.3506 |

CLI startup / first-frame / idle-CPU vs peers (hyperfine + PTY): see **[PERF.md](PERF.md)** (`just bench-perf`).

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
