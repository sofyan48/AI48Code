# Changelog

All notable changes to this project will be documented in this file.

## [0.1.0] - 2026-12-10

### Bug Fixes

- Preserve focus when opening server form by @sofyan48
- Create missing sessions from chat view by @sofyan48
- Keep sessions usable after provider failures (#72) by @yan-ad
- Trigger automatic compaction from provider context usage (#64) by @yan-ad
- Surface usable models and provider errors by @Blankeos
- Qualify Command in Termux image picker (#63) by @letwir
- Explain Figma OAuth registration denials (#73) by @yan-ad
- Cut highlighted text with x by @Blankeos
- Dim the backdrop behind title, copy, status, and remote dialogs by @Blankeos
- Open a copy menu for clicked urls by @Blankeos
- Recognize directory paths as file-action links by @Blankeos
- Tighten rename dialog to match other dialogs by @Blankeos
- Match options menu to dialog highlight and footer by @Blankeos
- Preserve line breaks and blank lines when copying selected text by @Blankeos
- Derive registry asset gate from tagged dist config by @Blankeos

### Chores

- Bump version to 0.1.0 by @sofyan48
- Finish the AI48Code rebrand by @sofyan48

### Features

- Add remote server setup form by @sofyan48
- Add Auto mode for workspace edits by @sofyan48
- Add /graphify index and query command by @sofyan48
- Expand Graphify workflows and config by @sofyan48
- Add Graphify code search by @sofyan48
- Expand project tree and Git controls by @sofyan48
- Add keyboard controls to the Git panel by @sofyan48
- Generate commit messages from staged diffs with ai by @sofyan48
- Add a Git changes panel by @sofyan48
- Add an interactive project tree by @sofyan48
- Rebrand crabcode as AI48Code by @sofyan48
- Support OpenCode v2 mcp.servers and reworked /mcp dialog by @Blankeos
- Persist last primary agent across launches by @Blankeos
- Preserve markdown when copying chat selections by @Blankeos
- Add `crabcode mcp add` command by @Blankeos
- Add skill info view, mention insertion, and path-free catalog (#68) by @Blankeos
- Switch primary agents with Shift+Tab (like ocv2) by @Blankeos
- Add configurable file action menu and opener routing by @Blankeos

### Performance

- Optimize session switching and message undo by @Blankeos
- Remove long-session chat submission stalls by @Blankeos

### Tests

- Log mock provider requests and timing by @sofyan48

### Style

- Format Graphify command and tool code by @sofyan48


### New Contributors

- @sofyan48 made their first contribution
- @letwir made their first contribution
## [0.0.14] - 2026-10-06

### Bug Fixes

- Theme task-list markers and Vercel list bullets by @sofyan48
- Preserve inline styling in rendered tables by @sofyan48
- Route tool-step commentary to stderr, keep stdout for final answer by @sofyan48
- Interruptions cause falling back to current model by @sofyan48
- Forbid direct console output in boundary check by @sofyan48
- Measure first-frame startup without batching delay by @sofyan48
- Harden lifecycle and prepare registry authentication by @sofyan48
- Sanitize unsupported schema regex by @yan-ad
- Remember permission grants per session by @yan-ad
- Keep transport open on session errors by @yan-ad
- Stream live context usage by @yan-ad
- Expose chat-only commands by @yan-ad
- Wire slash commands end to end by @yan-ad
- Align provider filter types by @yan-ad
- Report model context window by @yan-ad
- Preserve permission tool call IDs by @yan-ad
- Share compatible discovery metadata with runtime by @sofyan48
- Authenticate compatible model discovery by @yan-ad

### Documentation

- Improve quickstart installation and editor setup by @sofyan48
- Remove CROF provider references by @sofyan48

### Features

- Persist activation preferences and add dialog toggles by @sofyan48
- Expand copy actions and expose shortcut on home screen by @sofyan48
- Unify file opening with ordered filename overrides by @sofyan48
- Make dialog shortcut hints clickable by @sofyan48
- Add yolo permission parity for interactive mode by @sofyan48
- Exit on Ctrl+D when input is empty by @sofyan48
- Include workspace context and scoped skill guidance by @sofyan48
- Add skills to mention autocomplete by @sofyan48
- Respect gitignore by default in glob and grep with opt-out flag by @sofyan48
- Harden OAuth with auto-refresh, locking, and expiry-aware status by @sofyan48
- Require Enter to open browser for OAuth login by @sofyan48
- Apply OpenCode settings by @yan-ad
- Complete capability matrix by @yan-ad
- Preserve structured MCP results by @yan-ad
- Show permission edit metadata by @yan-ad
- Support audio prompts by @yan-ad
- Persist prompt attachments by @yan-ad
- Retain authoritative usage by @yan-ad
- Embed client terminals by @yan-ad
- Forward interactive questions by @yan-ad
- Add compact command by @yan-ad
- Preserve stable message IDs by @yan-ad
- Stream apply patch diffs by @yan-ad
- Preserve provider stop reasons by @yan-ad
- Stream structured tool content by @yan-ad
- Stream full tool output by @yan-ad
- Include discovered models alongside configured models by @yan-ad
- Discover OpenAI-compatible provider models by @yan-ad

### Tests

- Update model fixtures for integrated context metadata by @sofyan48
- Cover stdio subprocess lifecycle by @yan-ad

### Style

- Format merged imports by @yan-ad

## [0.0.13] - 2026-09-14

### Bug Fixes

- Reap detached children, refresh job state in background, and harden jobs overlay focus by @sofyan48
- Improve Termux compatibility (#53) by @yan-ad in [#53](https://github.com/sofyan48/AI48Code/pull/53)
- Make warning toasts copyable by @sofyan48
- Remove client-side OAuth model allowlist by @sofyan48
- Suppress fake block cursor to keep single caret on complex emoji by @sofyan48
- Use terminal hardware cursor for custom answer input by @sofyan48
- Support Alt+b/f word movement from Ghostty's Option+Arrow encoding by @sofyan48
- Apply theme colors to dialog list items and search textarea by @sofyan48
- Show correct removed message count in undo toast by @sofyan48
- Keep item menu open across background refreshes by @sofyan48
- Track hardware terminal cursor with focused text field by @sofyan48
- Stash in-progress edits when navigating prompt history by @sofyan48

### Features

- Collapse text selection on plain arrow keys by @sofyan48
- Apply edit keys to the input selection instead of dismissing it by @sofyan48
- Add pull request checkout command (#50) by @yan-ad in [#50](https://github.com/sofyan48/AI48Code/pull/50)
- Lazy version check with clickable upgrade toast (#54) by @sofyan48 in [#54](https://github.com/sofyan48/AI48Code/pull/54)
- Add click and hover actions for pending message header by @sofyan48
- Copy full error message by clicking error toasts by @sofyan48
- Attach OpenCode session routing headers to LLM requests by @sofyan48
- Support Ctrl+W to delete word backward in input by @sofyan48
- Add lazygit-style per-item options menu in sessions dialog by @sofyan48
- Add keyboard selection support with word/line/paragraph jumps by @sofyan48
- Add chat input copy option and which-key shortcut for copy dialog by @sofyan48
- Increase chat input to height to 9 by @sofyan48

### Performance

- Serve model catalogs from warm snapshot without subprocess spawns by @sofyan48

### Refactor

- Set default headers at build time and harden OpenCode session header merging by @sofyan48

### Doc

- Update herdr opening guide for helix and neovim by @sofyan48

## [0.0.12] - 2026-09-03

### Bug Fixes

- Keep tests from touching the production data dir by @sofyan48
- Persist precomputed t/s so reloaded sessions match live rate (#47) by @sofyan48 in [#47](https://github.com/sofyan48/AI48Code/pull/47)
- Opencode zen gateway compat for muse-spark via opencode-go sub (#46) by @sofyan48 in [#46](https://github.com/sofyan48/AI48Code/pull/46)
- Drop disabled server tools from requests and prune gating by @sofyan48
- Resample empty provider responses like Grok Build to prevent premature session completion (#42) by @sofyan48 in [#42](https://github.com/sofyan48/AI48Code/pull/42)
- Order of the new copy opt by @sofyan48
- Kill process group when bash task aborts (#41) by @yan-ad in [#41](https://github.com/sofyan48/AI48Code/pull/41)
- Questions when it overflows by @sofyan48
- Replay Responses encrypted reasoning across tool steps by @sofyan48
- Xai grok-4.6 silently downgraded to 4.5 by @sofyan48
- Double render of x_search by @sofyan48
- Defensive normalization for tool params by @sofyan48
- Anchor action bar to selection instead of viewport top by @sofyan48

### Chores

- Refuse tagging unless on main (#38) by @sofyan48 in [#38](https://github.com/sofyan48/AI48Code/pull/38)

### Features

- Add /btw side question command (#48) by @sofyan48 in [#48](https://github.com/sofyan48/AI48Code/pull/48)
- Add dimmed backdrop behind dialogs by @sofyan48
- Dim reasoning effort shown as model default by @sofyan48
- Persist billed compaction usage on summaries (#45) by @sofyan48 in [#45](https://github.com/sofyan48/AI48Code/pull/45)
- Add stats command (#40) by @yan-ad in [#40](https://github.com/sofyan48/AI48Code/pull/40)
- Surface real provider token usage instead of estimates by @sofyan48
- Grok-style clap completions with tiny rc hook (#37) by @sofyan48 in [#37](https://github.com/sofyan48/AI48Code/pull/37)
- Add provider/model id copy action and allow /copy outside chat by @sofyan48
- Add thinking effort, mcp status, and tab agent hints (#39) by @yan-ad in [#39](https://github.com/sofyan48/AI48Code/pull/39)
- Mcp works more like opencode by @sofyan48
- Add editor.open config for clicked file paths by @sofyan48
- Matching doomloop and pruning as grok (BEST FIX) by @sofyan48
- Add compaction hint headers for Grok 4.5/4.6 models by @sofyan48
- Monid and tinyfish added as websearch alternatives by @sofyan48
- Better bash for background execution and interactive (#35) by @sofyan48 in [#35](https://github.com/sofyan48/AI48Code/pull/35)
- Add provider-native hosted search tools and local search providers (#33) by @sofyan48 in [#33](https://github.com/sofyan48/AI48Code/pull/33)
- Add submenu support to which-key and scroll-to-top/bottom shortcuts by @sofyan48

### Refactor

- Never make the same mistake of mismatching models ever again by @sofyan48

### Doc

- Updated relation to opencode in docs by @sofyan48

## [0.0.11] - 2026-08-25

### Bug Fixes

- Stop home-screen animation loop after 3s of inactivity (#31) by @sofyan48 in [#31](https://github.com/sofyan48/AI48Code/pull/31)
- Compacting should be streaming not waiting by @sofyan48
- Up tls 1.2 for exa mcp to tls 1.3 by @sofyan48
- Resolve stick-to-bottom MAX before sticky user math by @sofyan48
- Detect and underline hyperlinks that wrap across multiple lines by @sofyan48
- Use MAX sentinel for stick-to-bottom scroll to survive content growth by @sofyan48
- Steer vision models away from calling view_image on already-attached images by @sofyan48
- Best shape, render compact sticky message as overlay over transcript by @sofyan48
- More fix attempts by @sofyan48
- @agent mention colors in sticky message by @sofyan48
- Align sticky user message rendering with full message formatting by @sofyan48
- Scroll region includes headers/stickymessage header by @sofyan48
- Pin custom answer row and add vertical scroll for overflowing question options by @sofyan48
- Allow chat interaction during permission/question dialogs by @sofyan48
- Margin bottom of headings in streamdown by @sofyan48
- Switch completion TPS calculation to OpenCode-style generation samples + live still (#26) by @sofyan48 in [#26](https://github.com/sofyan48/AI48Code/pull/26)
- Warm MCP connections in background with shared manager pool by @sofyan48
- Preserve state on mouse move after wheel scroll by @sofyan48
- Clean up background process groups by @yan-ad
- Inherit external directory permissions recursively (#22) by @yan-ad in [#22](https://github.com/sofyan48/AI48Code/pull/22)
- Clamp popup overlay to available space above anchor by @sofyan48
- Silence unavailable audio backends (#21) by @yan-ad in [#21](https://github.com/sofyan48/AI48Code/pull/21)
- Deepseek v4 flash has max for crof, but not in models.dev by @sofyan48
- Allow ctrl-t and ctrl-x while slash suggestions are open by @sofyan48
- Improve manual compacting and marker visibility by @sofyan48
- Token-budget tail selection and live marker scroll by @sofyan48
- Steer @explore agent to be less 'thorough' by @sofyan48

### Features

- Added a command for the compact-mode toggle by @sofyan48
- Rank slash commands by most-recently-used (#29) by @sofyan48 in [#29](https://github.com/sofyan48/AI48Code/pull/29)
- Parse Exa hosted MCP text blocks into formatted results by @sofyan48
- Added working firecrawl mcp no auth by @sofyan48
- Add `--agent` flag to override active agent at startup feat(cli): add `--agent` flag to override active agent at startup by @sofyan48
- Add compact-mode with sticky header and sticky user messages (#20) by @sofyan48 in [#20](https://github.com/sofyan48/AI48Code/pull/20)
- Persist compact mode and simplify sticky overlay rendering by @sofyan48
- Add configurable, persisted compact-mode preference by @sofyan48
- Make icon smaller by @sofyan48
- Add compact-mode with sticky header and sticky user messages by @sofyan48
- Better upgrade (i think it works) by @sofyan48
- Allow chat mouse-wheel scrolling while find bar is focused by @sofyan48
- Track and display assistant thought duration by @sofyan48
- Support custom model reasoning options by @sofyan48
- Prevent sending /compact when already compacting by @sofyan48
- Add bundled Grok mono themes and reorganize theme assets by @sofyan48
- Share and apply `@agent` mention styling in chat history by @sofyan48
- Support JSONC model catalog overrides + crof vision overrids by @sofyan48

### Refactor

- Decouple in-tree SDK from host logging and prep for extraction by @sofyan48

## [0.0.10] - 2026-08-08

### Bug Fixes

- Keep thread panel in sync during session switches by @sofyan48
- Don't auto-submit autocomplete command suggestions by @sofyan48
- Treat `@ai-sdk/gateway` as OpenAI-compatible provider by @sofyan48
- Group adjacent tool calls and outputs in API payload by @sofyan48
- Bad merge left uplicate enabled_providers/disabled_providers by @sofyan48
- Correct multibyte character handling in get_selected_text() (#14) by @visitorise in [#14](https://github.com/sofyan48/AI48Code/pull/14)
- Sanitize wrapped lines and honor hard line breaks by @sofyan48
- Add OpenAI Responses Lite contract for codex models by @sofyan48
- For kimi-k3 & possibly anthropic models, require explicit non-final stop to request phase-less follow-up by @sofyan48
- Vercel ai gateway endpoint by @sofyan48

### Chores

- Move vendored AI SDK in-tree and gate releases on published binaries (republishing 0.0.10 after) by @sofyan48
- Simplify chat hint typography and revise TODO grouping by @sofyan48
- Include grok-build in self-evals and better just bench-agents entrypoint by @sofyan48
- Added harness llm judge for constant evals by @sofyan48

### Features

- Add xAI Build affinity and smarter prompt-cache compaction (#18) by @sofyan48 in [#18](https://github.com/sofyan48/AI48Code/pull/18)
- Add message marker rail and stable scroll navigation by @sofyan48
- Add soft compaction with queued/cancellable /compact flow by @sofyan48
- Highlight configured agent mentions in chat input by @sofyan48
- Report session activity to herdr agent panel (#17) by @sofyan48 in [#17](https://github.com/sofyan48/AI48Code/pull/17)
- Add prompt-caching diagnostics for provider streams + docs by @sofyan48
- Add Anthropic prompt caching for gateway and direct requests by @sofyan48
- Apply top-level runtime settings (#12) by @yan-ad in [#12](https://github.com/sofyan48/AI48Code/pull/12)
- Add editor protocol server (#8) by @yan-ad in [#8](https://github.com/sofyan48/AI48Code/pull/8)
- Add continuation guidance for interrupted turns by @sofyan48
- Add shell completion command (#9) by @yan-ad in [#9](https://github.com/sofyan48/AI48Code/pull/9)
- Add upgrade command (#7) by @yan-ad in [#7](https://github.com/sofyan48/AI48Code/pull/7)

## [0.0.9] - 2026-07-28

### Bug Fixes

- Reserve chat scroll space for active question/permission dialogs by @sofyan48
- Stop child subagent (stuck loading) streams on parent queue interrupts by @sofyan48
- Prevent responsive layout race and stabilize popover focus by @sofyan48
- Disable response storage for subagent requests by @sofyan48

### Documentation

- More planning for v2-shape by @sofyan48

### Features

- Remove teh add+0 and del-0 when working tree is clean by @sofyan48
- Make file diffs collapsible and default to all-view by @sofyan48
- Add interactive git diff viewer with untracked file support by @sofyan48
- Add custom provider configuration support and mcp error screen broken fix (#5) by @visitorise in [#5](https://github.com/sofyan48/AI48Code/pull/5)
- Refining the remote ui by @sofyan48
- Add xAI Grok Build OAuth transport overrides and retry policy by @sofyan48


### New Contributors

- @visitorise made their first contribution in [#5](https://github.com/sofyan48/AI48Code/pull/5)
## [0.0.8] - 2026-07-23

### Bug Fixes

- Resolve workspace-aware file tool paths by @sofyan48
- Allow `.env.example` files without permission prompts by @sofyan48
- Tooltip for copy + input handling for it by @sofyan48
- Failed to publish refreshed model catalog by @sofyan48
- Skip doom-loop checks for safe read-like actions by @sofyan48
- Preserve selection during scroll and prioritize top search match by @sofyan48
- Prevent models dialog scroll from firing on reasoning control by @sofyan48
- Refine refresh popup layout, copy, and footer action hint by @sofyan48
- Preserve websocket delta continuation only on live OpenAI socket by @sofyan48
- Harden cancellation and subagent session isolation by @sofyan48

### Chores

- Needs a user agent by @sofyan48
- Automated trusted-publishing after just tag. by @sofyan48

### Features

- More lenient auth.json parsing by @sofyan48
- Add native effective catalog snapshot by @sofyan48
- Add stream rollback recovery and websocket fallback hardening by @sofyan48
- Add interactive terminal sessions with PTY and non-interactive bash hardening by @sofyan48
- Add assistant response markdown copy action by @sofyan48

### Performance

- Make subagent tab switching warm-cache and fix per-refresh usage walk by @sofyan48
- Move message parts during snapshot conversion by @sofyan48
- Trim per-frame buffer clones and subagent tab rebuilds by @sofyan48
- Cache streaming tool rows and stop deep-cloning viewport lines by @sofyan48
- Batch streaming snapshots in one transaction with WAL by @sofyan48
- Reopen /models from cache when providers unchanged by @sofyan48
- Optimize subagent streaming and rendering cadence by @sofyan48
- Run model discovery and refresh commands asynchronously by @sofyan48
- Cache discovered and runtime models in-process by @sofyan48
- Optimize streaming drain scheduling and sessions dialog refresh path by @sofyan48

### Refactor

- Remove redundant non-unix process-group killer by @sofyan48

### Ci

- Validate release refs originate from main before publishing by @sofyan48

## [0.0.7] - 2026-07-12

### Bug Fixes

- Classify SSE errors as retryable/permanent and enforce stream termination by @sofyan48

### Chores

- Add per-task model selection and hard-task defaults by @sofyan48

### Features

- Add watched file indexer for completion suggestions by @sofyan48
- Support mouse handling for permission/question dialogs by @sofyan48
- Play notification sounds for print-mode lifecycle events by @sofyan48
- Add configurable terminal title composition by @sofyan48
- Add dedicated subagent completion notification event by @sofyan48

### Performance

- Improve subagent-aware chunk coalescing and markdown render performance by @sofyan48

## [0.0.6] - 2026-07-09

### Bug Fixes

- Make active tool marker animation stateless by @sofyan48
- Infer apply_patch hunk line numbers from surrounding context by @sofyan48
- Preserve selection when restoring and updating search filters by @sofyan48
- Infer commandcode image support from capabilities by @sofyan48
- Surface websocket fallback warnings for stream disconnects by @sofyan48
- Add provider alias for connect autocomplete by @sofyan48
- Preserve chat input draft when running command palette commands by @sofyan48

### Features

- Prioritize current workspace sessions in search by @sofyan48
- Add expandable large paste placeholders with hover tooltip by @sofyan48
- Prioritize reasoning effort options from discovery metadata by @sofyan48
- Add editor-anchored opening for chat selections and file links by @sofyan48
- Scroll into view on load by @sofyan48
- Reuse Enter key for repeat navigation after search by @sofyan48

### Performance

- Optimize streaming rendering and token usage updates by @sofyan48

## [0.0.5] - 2026-06-30

### Bug Fixes

- Clear command input before processing command submissions by @sofyan48
- Derive fork titles from session name by @sofyan48
- Exclude non-decode waits from streaming TPS and duration metrics by @sofyan48
- Jump to latest child session for subagent navigation by @sofyan48
- Propagate cancellation between parent and subagent sessions by @sofyan48
- Inline streaming assistant indicator into message view by @sofyan48
- Use assistant tool parts to resolve file path hyperlinks by @sofyan48
- Avoid marking directories as clickable hyperlinks by @sofyan48
- Hide placeholder assistant entries from timeline list by @sofyan48
- Improve SSE error parsing and OAuth refresh error handling by @sofyan48
- Keep chat input cursor fixed during mouse scrolling by @sofyan48
- Fix Alt+Backspace word deletion for UTF-8 and boundary cases by @sofyan48
- Improve subagent footer layout at narrow widths by @sofyan48
- Restore input navigation in running subagent sessions by @sofyan48
- Add command/option shortcuts for custom text editing by @sofyan48

### Chores

- Fix release yml by @sofyan48

### Features

- Add configurable small model for automatic session titles by @sofyan48
- Lazily hydrate sessions and cache message counts by @sofyan48
- Add MCP server configuration, management, and tool execution by @sofyan48
- Add hierarchical subagent thread tabs and parent/child session navigation by @sofyan48
- Remote client ui add touch manipulation by @sofyan48
- Remember permission grants by pattern scope by @sofyan48
- Propagate OpenAI request options into subagent sessions by @sofyan48
- Include dialog item IDs in search matching by @sofyan48
- Add resume-session shortcut and active-project sidebar sync by @sofyan48
- Render write_files tool output with per-file diffs by @sofyan48
- Surface status-driven primary agents and improve streaming thread UX by @sofyan48
- Prioritize favorite models during search by @sofyan48
- Add primary-agent picker dialog and command-driven switching by @sofyan48
- Add interactive /move command to relocate current session by @sofyan48
- Format assistant reasoning and add thinking toggle controls by @sofyan48
- Add cancellable streaming retries with backoff and status UI by @sofyan48

### Doc

- Mcp docs up-to-date by @sofyan48

## [0.0.4] - 2026-06-14

### Bug Fixes

- Make file mutations atomic and context-safe by @sofyan48
- Preserve selected provider by id during refresh by @sofyan48

### Documentation

- Update install docs and TODOs for search migration by @sofyan48

### Features

- Add vision subagent fallback for non-vision image turns by @sofyan48
- Prevent new chat actions from wrapping by @sofyan48
- Add git status side panel and remote git API by @sofyan48
- Add configurable reasoning effort for subagent configs by @sofyan48
- Add persistent project expansion and expand-all sidebar control by @sofyan48
- Improve mobile chat layout and enable queued streaming prompts by @sofyan48
- Support unauthenticated free model browsing and requests by @sofyan48
- Add pluggable provider extension framework for models by @sofyan48
- Add xAI OAuth support and generalize provider OAuth flow by @sofyan48

### Ci

- Harden release pipeline and Homebrew publish flow by @sofyan48

## [0.0.3] - 2026-06-10

### Bug Fixes

- Treat assistant streaming as active before first token by @sofyan48
- Keep streaming status visible in compact terminal widths by @sofyan48
- Avoid accidental selection during cursor navigation by @sofyan48
- Normalize interleaved tool-call/result replay ordering by @sofyan48
- Improve markdown table wrapping and terminal error notifications by @sofyan48
- Improve compaction selection, token accounting, and stats messaging by @sofyan48
- Preserve draft media state when navigating prompt history by @sofyan48
- Fix chat selection shortcut ordering by @sofyan48
- Add active-tab scrolling and dynamic height sizing by @sofyan48

### Chores

- Add Homebrew publishing pipeline by @sofyan48

### Features

- Coalesce terminal mouse input and improve chat wheel scrolling by @sofyan48
- Add chat find bar and improve command-backspace line navigation by @sofyan48
- Optimize incremental streaming rendering and persistence by @sofyan48
- Add reasoning capability mappings for supported models by @sofyan48
- Add reusable action dialog for copy and message actions by @sofyan48

## [0.0.2] - 2026-06-07

### Bug Fixes

- Gate platform-specific notification and sound-path code by @sofyan48
- Isolate reasoning effort overrides per instance and show workspace in notifications by @sofyan48
- Handle kitty key events and add textarea line shortcuts by @sofyan48
- Stabilize terminal restoration and preserve dialog scroll focus by @sofyan48
- Focus first session item when opening workspace dialog by @sofyan48
- Fail on remote-client missing during build by @sofyan48
- Clarify Tailscale workflow docs and stabilize composer dock layout by @sofyan48
- Handle wrapped prompt lines in history navigation. by @sofyan48
- Keep selected `/models` item visible when it is the last row by @sofyan48
- Match hidden command tokens during search. by @sofyan48
- Hide registered "skills" from autocomplete suggestions (they're not commands). by @sofyan48
- Stdin pipe for -p mode. by @sofyan48
- Preserve table line breaks in rendered markdown tables. by @sofyan48
- Keep list markers inline with item text when wrapping. by @sofyan48
- Kimi k2.6 fixes. by @sofyan48
- More fixes on premature complete esp for other models, qwen 3.7 max. by @sofyan48
- Anthropic-style for qwen 3.7 max. by @sofyan48
- Outside input box not triggering tooltip for copy. by @sofyan48
- Add bounded retry for websocket stream disconnects. by @sofyan48
- Diff bleeding. by @sofyan48
- Hyperlink on hover only. by @sofyan48
- Avoid false positive hyperlinks for single-segment absolute paths. by @sofyan48
- Exclude diff gutters from selection copy and highlighting. by @sofyan48
- Apply background color at line level for inline code rows. by @sofyan48
- Handle stale websocket connections and normalize assistant message shapes. by @sofyan48
- Address premature completion recurrence through prompt parity and structured tool history. by @sofyan48
- Preserve explicit newlines in user messages. by @sofyan48
- Premature completion 2. by @sofyan48
- Defer finish when tool messages still running. by @sofyan48
- Chat input box wrapping fixes. by @sofyan48
- Premature stops. by @sofyan48
- Use connect timeout instead of request timeout for streaming SSE connections. by @sofyan48
- Allow scroll passthrough when permission dialog is open. by @sofyan48
- Keep chat pinned to bottom when new stream content arrives. by @sofyan48
- Style image placeholders with markdown_image color. by @sofyan48
- Add structured stream logging with request/summary diagnostics. by @sofyan48
- Remove compact tool panel spacing special case. by @sofyan48
- Issue w/ opencodego models, replace parse_tool_calls with streaming ToolCallAccumulator. by @sofyan48
- Add vertical padding and background styling to user message bubbles. by @sofyan48
- Defer session creation until first message with pending title support. by @sofyan48
- Proper table rendering. by @sofyan48
- Plan to build so it can call tools. by @sofyan48
- Layout shifts when focusing timeline dialog. by @sofyan48
- Horizontal centering of mascot. by @sofyan48
- Better spacing using a clever glyph (upper half block). by @sofyan48
- Cache chat rendering and adapt event loop poll rate to reduce idle CPU usage. by @sofyan48
- For sessions and themes dialogs. autofocus what is current. by @sofyan48
- Minor spacings in scrollbar stuff. by @sofyan48
- Border-l of my chat messages. by @sofyan48
- Popup padding commands. by @sofyan48
- Ctrl+a in /models and a few jank fixes. by @sofyan48
- 'qui' instead of 'quit' (cutoff). by @sofyan48
- Fixed the `esc` in the dialog to stick to the right. by @sofyan48
- Minor fix on popup paddings. + lots more polish. by @sofyan48
- BIG! PASTE WORKS!!!!! by @sofyan48
- Focus highlight width. by @sofyan48
- Dialog item styles (description). by @sofyan48
- Fix bugs with session sorting and display. by @sofyan48
- Highlight list content area dialog thing. by @sofyan48
- Added padding for dialogs. by @sofyan48
- Completely working api key persistence. by @sofyan48
- Api key dialog shows up after entering on a provider in connect. by @sofyan48
- Cursor visibility improvmenets. by @sofyan48
- Minor UI fixes. by @sofyan48
- Issues after refactoring. by @sofyan48
- Shift+enter controls on zed. by @sofyan48

### Chores

- Add git-cliff changelog generation to release pipeline by @sofyan48
- More readme details by @sofyan48
- Readme images. by @sofyan48
- Added a root favicon so ai48code/t3code picks it up. by @sofyan48
- Author by @sofyan48
- Remote usage plan. by @sofyan48
- Todo by @sofyan48
- Just progress mgmt stuff. by @sofyan48
- Remove aisdk_debug.log. by @sofyan48
- Todos by @sofyan48
- Add makeshift agent benchmarking script. by @sofyan48
- Added opencode ai plugin. by @sofyan48
- Remove ralphy. by @sofyan48
- Install script for linux/macos via curl. by @sofyan48
- Used the ai48code branch for my aisdk-rs fork. by @sofyan48
- Put plans in _plans. by @sofyan48
- Just local dev stuff. by @sofyan48
- Fmt. by @sofyan48
- Added more todos for myself. by @sofyan48
- Moved plans. by @sofyan48
- Other plans added. by @sofyan48
- Added old plans for implementing tool calls and system prompts. by @sofyan48
- Formatting. by @sofyan48
- Initial AGENTS.md by @sofyan48
- Added debug by @sofyan48
- Transferred all plan dcs in _plans. by @sofyan48
- Done on some features. by @sofyan48
- Added intiial justfile. by @sofyan48
- Added ratatui skill. by @sofyan48
- Deps. by @sofyan48
- Upgraded version lots of cleaning. by @sofyan48

### Documentation

- Remove outdated `?` command hint by @sofyan48
- Add WebSocket reset bug investigation to premature complete notes. by @sofyan48
- Add formatting reminder to AGENTS.md. by @sofyan48
- Fix config.mdx references, add remote-usage plan, enable theme and sounds. by @sofyan48
- Add `--dangerously-skip-permissions` to ai48code benchmark commands. by @sofyan48
- Added codex parity docs (but might not use). by @sofyan48
- Updated docs on multiworkspace. by @sofyan48
- More install options. by @sofyan48
- Added banner image. by @sofyan48
- Better docs. by @sofyan48
- Add bundled sound defaults and JSON schema for config by @sofyan48
- Initial docs w/ gittydocs. by @sofyan48
- Added some todos. by @sofyan48
- License and docs. by @sofyan48
- Chat experience plan. by @sofyan48
- Tracking progress. by @sofyan48
- Doc for first publish. by @sofyan48
- Mark git branch detection and CWD display as complete in PLAN.md by @sofyan48

### Features

- Inline LLM SDK and migrate imports to local module by @sofyan48
- Add CommandCode remote provider discovery by @sofyan48
- Add configurable websearch integration with provider adapters by @sofyan48
- Add configurable macOS desktop notification backend by @sofyan48
- Add syntax-highlighted apply_patch and edit diff previews by @sofyan48
- Render apply_patch tool output as diff previews by @sofyan48
- Show active dialog entries as markers instead of right-side labels by @sofyan48
- Add vertical permission action list and keyboard navigation by @sofyan48
- Add dedicated weak text theme token for placeholders by @sofyan48
- Add remote host launch flow and grouped tool output by @sofyan48
- Preserve assistant tool-call lifecycle as ordered message parts by @sofyan48
- Centralize model dialog description helper by @sofyan48
- Add print-mode prompt size preflight. by @sofyan48
- BIG add remote mode support with client UI and release plumbing by @sofyan48
- Add command palette toggle for assistant thinking visibility by @sofyan48
- Persist theme selection as state fallback by @sofyan48
- Queue and batch user messages during active compaction. by @sofyan48
- Add /fork command with /branch alias for session cloning. by @sofyan48
- Add reasoning-effort override and apply_patch tool support. by @sofyan48
- Add non-interactive print mode and batched file write support. by @sofyan48
- Add issue triage pipeline benchmark task. by @sofyan48
- Extract bench-agents into modular benchmarking package. by @sofyan48
- Restore undo attachments and update terminal title state. by @sofyan48
- Optimization. by @sofyan48
- Add OpenCode-compatible agent registry with @mentions and markdown agents by @sofyan48
- Add reasoning_content support to tool call messages. by @sofyan48
- Handle text-only models when images are attached. by @sofyan48
- Add edge scrolling for text selection drag. by @sofyan48
- Enforce at most one in_progress item in update_plan. by @sofyan48
- Proper context compaction. by @sofyan48
- Add "Skills" command palette entry to open skills dialog. by @sofyan48
- Emit terminal BEL on permission/question events, fix scroll-on-click. by @sofyan48
- Add local Ollama provider integration with optional API keys. by @sofyan48
- Add tool image output support and chat hyperlinks. by @sofyan48
- Add view_image tool for local image inspection. by @sofyan48
- Add codex-imagegen skill (exampleonly). by @sofyan48
- Queue messages sent while streaming and auto-submit after current turn. by @sofyan48
- Group assistant turn parts into logical message blocks for clipboard, fork, click, and highlight. by @sofyan48
- Add storage dialog, refactor permissions, improve syntax highlighting. by @sofyan48
- Add syntax-highlighted diffs via syntect by @sofyan48
- Add configurable image opening and improve stream interruption handling. by @sofyan48
- Add OpenAI Responses WebSocket transport with incremental delta. by @sofyan48
- Gate app.log logging behind `--emit-logs` flag. by @sofyan48
- Open message actions on direct chat message click. by @sofyan48
- Normalize plan status markers and add helper functions. by @sofyan48
- Add command palette overlay accessible via ctrl+p. by @sofyan48
- Add premature-completion diagnostics and relax read-tool permissions. by @sofyan48
- Add terminal notification signals (BEL) for completion events. by @sofyan48
- Add esc to cancel pending delete. by @sofyan48
- Add tool error diagnostics and non-fatal error recovery. by @sofyan48
- Add assistant message phase and response completed streaming support. by @sofyan48
- Emit ChunkType::End on [DONE] and finish_reason; enforce terminal stream events. by @sofyan48
- Compact large paste content into placeholders during input. by @sofyan48
- Normalize and expand GPT-5 model matching for OpenAI OAuth. by @sofyan48
- Preserve system message content in instructions when stripping system messages. by @sofyan48
- Implement custom slash commands. by @sofyan48
- Persist partial messages on streaming failure. by @sofyan48
- Add reasoning effort support with Ctrl+T cycling and models dialog controls. by @sofyan48
- Replace "♥︎ Favorite" tip with standalone "❤︎" and refactor timeline highlight. by @sofyan48
- Show sessions from all workspaces with group reordering. by @sofyan48
- Add workflow-planner-ts benchmark case with hidden test runner. by @sofyan48
- Add live reports, safe runner, static server, and 3 new tasks. by @sofyan48
- Add OpenAI Responses API function call support and --dangerously-skip-permissions flag. by @sofyan48
- Overhaul HTML conversion, add streaming, Cloudflare handling, and content validation. by @sofyan48
- Rename `todowrite` tool to `update_plan` and overhaul tool rendering UI. by @sofyan48
- Execute same-step tool calls concurrently and deduplicate repeated task calls. by @sofyan48
- (better) refactor subagent UI to footer with locked input in child sessions. by @sofyan48
- Made mouse in command and file popovers. by @sofyan48
- Add session compaction for reducing context token usage. by @sofyan48
- Handle SSE metadata lines and preserve sessions dialog on delete. by @sofyan48
- Add image attachment support with clipboard paste and @-file autocomplete. by @sofyan48
- Better "diff" more similar to codex when editing. by @sofyan48
- Group consecutive exploration tool messages and refactor list tool. by @sofyan48
- Bound tool output and compact read/list UI. by @sofyan48
- Remove vertical centering of content, render at top. by @sofyan48
- Implement multi-step subagent tool loops with child session navigation. by @sofyan48
- Add multi-session management with workspace-aware streaming, pin/archive, and status tracking. by @sofyan48
- Allow command submission during streaming; refactor dialog actions and better scrollbar drag. by @sofyan48
- Switch to session on dialog click and fix popup scroll. by @sofyan48
- Migrate data storage to XDG_STATE_HOME with private permissions. by @sofyan48
- Collapse consecutive assistant messages into one timeline item. by @sofyan48
- Make navigation mouse-driven and require explicit confirmation. by @sofyan48
- Auto-generate fallback options and detect skips; fix tool call streaming. by @sofyan48
- Better interactive question dialog + fixed toolcall rendering. by @sofyan48
- Replace eventsource-stream with custom SSE parser and add inline diff rendering. by @sofyan48
- Working ai sdk port. by @sofyan48
- Expand plan mode permissions and log skipped tools. by @sofyan48
- Opencode parity 1st run. Lots of tools added. by @sofyan48
- Better chat input box background theme. by @sofyan48
- PERFECT spacing using clever glyphs. by @sofyan48
- Better spacing + color for the chat input box. by @sofyan48
- Restore undone message content to input, make home screen layout responsive. by @sofyan48
- Improve highlight styling and scrollbar consistency. by @sofyan48
- Show token usage as percentage of model limit, fix UTF-8 truncation boundary. by @sofyan48
- Added /rename <opt:newname> command. by @sofyan48
- Add print mode, session cost tracking, mascot animation, and transcript copy. by @sofyan48
- Add message actions dialog with copy/fork/undo, chat-only commands, and emoji fixes. by @sofyan48
- Simplify timeline dialog and fix mouse selection behavior. by @sofyan48
- Add timeline dialog and text selection with copy-on-select. by @sofyan48
- Use cuid2 identifiers instead of sequential names for sessions. by @sofyan48
- Add session resume CLI flag, remove landing page, simplify model display. by @sofyan48
- Add hidden token support for command aliases. by @sofyan48
- Mascot done. by @sofyan48
- Include item tips in dialog search matching. by @sofyan48
- Implement skills system with file-system discovery and tool integration. by @sofyan48
- Add skills dialog and update OpenAI provider API. by @sofyan48
- Better permission dialog (not exactly a dialog anymore). by @sofyan48
- Infinite steps + more consistent timeout w/ opencode. by @sofyan48
- Openai codex oauth. by @sofyan48
- Better markdown color themes. by @sofyan48
- BIG completely revamped toasts. No more ratatui_toolkit. by @sofyan48
- A lot better theme for Plan and Build agents. by @sofyan48
- Added 'notify' feature along w/ the sounds. by @sofyan48
- Added npm release scripts by @sofyan48
- Add built-in sound effects for error and complete events by @sofyan48
- Hide modal when click outside. by @sofyan48
- Add accurate token counting during streaming responses by @sofyan48
- Lower scroll speed so it doesn't feel janky. by @sofyan48
- Perfect search UX by @sofyan48
- Proper status bar theme usage. (branch) by @sofyan48
- Complete work of art for the theme-token usage. It works. by @sofyan48
- Basic theme preview as selection goes. by @sofyan48
- Added initial configuration discovery + plan. by @sofyan48
- Made api key made optional. by @sofyan48
- Added proper metrics (tps, ttft, total latency). by @sofyan48
- Added /refreshmodels by @sofyan48
- Added AGENTS.md and CLAUDE.md discovery. by @sofyan48
- Prevent sending messages while streaming... by @sofyan48
- Added anthropic compat. by @sofyan48
- Working initial tool calls. by @sofyan48
- Added tools registry. 6 core tools. by @sofyan48
- Added scroll up/down whichkeys. by @sofyan48
- Added markdown response streaming. by @sofyan48
- Prompt history persistence, working with up key now! by @sofyan48
- Added wave spinner, smoother animation, throttled updates for non-ui stuff. by @sofyan48
- Polish chat experience 2. by @sofyan48
- Polish chat experience 1. by @sofyan48
- Added which-key (inspired from neovim) and mouse events in input. by @sofyan48
- Finally working chat w/ oai compatible providers. by @sofyan48
- Working aisdk integration + Streaming works w/ unbounded channels. by @sofyan48
- Made the active model's provider name be shown in the input. by @sofyan48
- Proper theme usage. by @sofyan48
- Added persisted 'active model' switching & Favorites and Recent. by @sofyan48
- Agent color switching, when tab. by @sofyan48
- Initial tab switching of the current 'Agent'. by @sofyan48
- Perfect commands suggestions popup UI polish. by @sofyan48
- Mouse events and switching between sessions works. by @sofyan48
- Amazing scrollbar. by @sofyan48
- Better scrollbar UI look. by @sofyan48
- 2-step gradient for logo. by @sofyan48
- Perfect scrolling UX. by @sofyan48
- Added working connect dialog. by @sofyan48
- Added persistence (rusqlite, cuid2). by @sofyan48
- Connected feature plan. by @sofyan48
- Massive polish to "Provider" + "Model Name" fuzzy search. by @sofyan48
- Added nucleo for fuzzy search matching. by @sofyan48
- Filter only text models. by @sofyan48
- Better scroll and mouse experience in the models dialog. by @sofyan48
- Added basic theming (vibe coded purely). by @sofyan48
- Added theme scraping script. by @sofyan48
- Better UX. by @sofyan48
- Added the models dialog. very good. by @sofyan48
- Better placeholder + cwd indicator. by @sofyan48
- Good padding between input area. by @sofyan48
- Good style changes + dynamic height for the input.rs by @sofyan48
- A lot better layout. by @sofyan48
- Good landing. by @sofyan48
- Implement Provider trait definition for AI model providers by @sofyan48
- Implement /sessions and /new commands with session management by @sofyan48
- Implement auto-suggestion popup with ratatui by @sofyan48
- Implement basic text input using tui-textarea by @sofyan48
- Implement landing page with logo display by @sofyan48
- Add project structure and module stubs by @sofyan48
- Initial rust project. by @sofyan48

### Refactor

- Remove stale exports and stabilize dialog/model discovery tests by @sofyan48
- Split index page into modular remote client implementation by @sofyan48
- (annoying) prevent opening message actions when clicking assistant messagesfix: prevent opening message actions when clicking assistant messages. by @sofyan48
- Group adjacent tool calls into single assistant message. by @sofyan48
- Extract SSE stream parsing into composable helpers. by @sofyan48
- Changed from 'annotate' to 'add to prompt'. by @sofyan48
- Unify sounds and notifications into single notifications config. by @sofyan48
- Simplify post-close logo styling with single-color lines. by @sofyan48
- Theme post-close logo and replace startup diagnostics with logging. by @sofyan48
- Extract content padding to deduplicate layout logic. by @sofyan48
- Suppress tool call/result output in print mode. by @sofyan48
- Centralize CWD resolution and embed themes at compile time. by @sofyan48
- Extract search area height into a named constant. by @sofyan48
- Performance optimizations in chat loading. by @sofyan48
- Render timeline highlight as full-width background. by @sofyan48
- Replace inline timeline highlight with overlay band. by @sofyan48
- Refactor LLM client into modular components by @sofyan48
- Cleaned up dead code. by @sofyan48
- Dialog.rs refactoring (Removed 'connected: bool'). by @sofyan48
- Refactored to my prefer structure. by @sofyan48

### Doc

- More clarity on merging. by @sofyan48
- Updated docs by @sofyan48


### New Contributors

- @sofyan48 made their first contribution
