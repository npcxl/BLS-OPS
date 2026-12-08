# Project development guidance

## General-purpose operations agent

Design Extreme Mode as an adaptive, general-purpose operations agent. Users express goals in natural language. The agent should inspect the actual environment, choose appropriate tools, evaluate their results, and decide the next step. Do not make an agent's ability to investigate or manage a service depend on a hard-coded adapter for that product.

- Provide reusable tools for commands, file and directory access, changes with the configured backup policy, live output, networking, and task state. Preserve actual stdout, stderr, exit status, and execution outcomes for the model.
- Discover unfamiliar services from evidence such as processes, ports, service managers, containers, startup arguments, and configuration files. Continue investigating when information is missing. Clearly distinguish verified facts, inferences, and unknowns.
- Treat specialized Docker, Nginx, Kubernetes, and other adapters as optional enhancements for reliable structured data or specific APIs. Generic investigation and operations must remain available for services without an adapter. Avoid product-specific prompts or command lists as prerequisites for ordinary agent tasks.
- Render verified service discoveries through a shared structured service representation and a generic card. Include the server, service name, kind, observed state, confirmed target, relevant paths, and evidence when available. Do not fabricate fields, clickable paths, operation targets, or successful outcomes. Avoid duplicating the same service list in a separate Markdown table.
- Bind service actions to the correct server and a verified resource identity. When the execution method is unknown, let the agent investigate and use general tools before offering an action. Show execution and subsequent verification separately, including failures or unverified outcomes.
- Let the agent assess intent and choose actions, while the backend enforces the active permission and backup settings. Allow read-only inspection without repeated approvals. In ask mode, confirm changes according to the configured policy. In full-access mode, run ordinary operations directly and reserve confirmation for the configured severe-operation rules. When command impact is unclear, return a specific explanation so the agent can revise its approach; request user confirmation when the impact still cannot be resolved. Scope approval to the actual operation and target.
- Keep progress concise and truthful. Preserve task context, tool results, and real task state across the conversation. Let the agent adapt its plan to the evidence instead of forcing every request through a predetermined sequence.

When changing these features, preserve existing user data, task isolation, permission enforcement, and working specialized integrations. Validate changes through the normal conversation and service-card entry points, including an unfamiliar service that has no dedicated adapter.

## Cross-platform compatibility

All new and modified application features must support macOS as well as Windows. Check platform-specific behavior and existing abstractions before implementing changes, including filesystem paths and permissions, process execution, window and WebView behavior, keyboard shortcuts, scrolling, menus, and native integrations where relevant. Use platform-appropriate APIs and fallbacks rather than assuming Windows behavior. Preserve existing Windows functionality. Run relevant checks on the available platform, and clearly report when macOS behavior has not been verified on a Mac; do not claim cross-platform verification based only on Windows tests.

## Release notes

Before preparing or publishing a release, update the root `RELEASE_NOTES.md` with the changes actually included in that version. Write concise, user-facing Chinese and English descriptions with equivalent meaning; preserve the `## 中文` and `## English` section headings used by the application and release workflow. Verify the notes against the changes since the previous release, and do not describe unfinished or unverified work as released.

Keep GitHub Release notes and the updater manifest's `notes` field synchronized using the release workflow and `scripts/sync-release-notes.mjs`. Development displays this local file; production displays the published GitHub updater metadata. The update page displays only the relevant latest release and selects the language from the application's language setting. Preserve update signature verification and installation safeguards when changing this flow.

## File size and maintainability

New source code files must not exceed 1,000 physical lines, including blank lines and comments. Organize code into cohesive components and modules with clear responsibilities; split files before they become difficult to understand or maintain, even if they are below this limit. When extending an existing large file, prefer extracting related responsibilities into focused modules while preserving behavior and compatibility. Avoid splitting code arbitrarily or introducing unnecessary indirection solely to reduce line counts.
