import type { Dict } from "./dict";

export const en: Dict = {
  meta: {
    htmlLang: "en",
    title: "BLS-OPS | Windows Server Ops Workbench (SSH, SFTP, SQL & AI Ops)",
    description:
      "Open-source Windows desktop workbench for Linux servers: SSH terminal, directory-synced SFTP, live monitoring, MySQL / PostgreSQL / Redis client, and approval-gated AI ops.",
  },

  header: {
    navLabel: "Main navigation",
    nav: {
      extreme: "Extreme Mode",
      workbench: "Workbench",
      security: "Security",
      faq: "FAQ",
    },
    download: "GitHub Releases",
    downloadShort: "Download",
    languageLabel: "Language",
    languages: { zh: "中文", en: "English" },
  },

  hero: {
    kicker: "Windows Release · macOS Coming Soon · MIT Open Source",
    kickerMacReady: "Windows & macOS · MIT Open Source",
    title: "Desktop server ops workbench",
    subtitle:
      "Once connected to your Linux servers, the SSH terminal, synced SFTP files, resource monitoring, database client and Extreme Mode AI ops all live in one desktop window.",
    download: "Download for Windows",
    downloadMac: "Download for macOS (.dmg)",
    watchDemo: "Watch full walkthrough",
    note: "Windows 10 / 11 (x64) .exe & .msi installers ship with built-in auto-update. macOS Universal is adapted and CI-compiled; signed .dmg packaging is being finalized.",
    noteMacReady: "Available for Windows 10 / 11 (x64) and macOS (Apple Silicon & Intel Universal) via GitHub Releases with built-in auto-update.",
    platformWin: "Windows 10/11 (x64) · Ready",
    platformMacSoon: "macOS (Apple Silicon / Intel) · .dmg soon",
    platformMacReady: "macOS Universal · Ready",
    screenshotAlt: "BLS-OPS desktop workbench showing server groups on the left, an active SSH terminal in the center, and directory-synced SFTP files on the right.",
    screenshotCaption: "Desktop app (staging-web-01 sandbox): server groups · SSH terminal · directory-synced SFTP files",
    demoModalTitle: "BLS-OPS Full Walkthrough (with Complete Extreme Mode)",
    demoVideoAlt: "BLS-OPS product walkthrough covering SSH connect, terminal completion, monitoring, SFTP editing, database workbench and every Extreme Mode feature.",
    chaptersLabel: "Jump to chapter",
    demoAlt: "Complete Extreme Mode walkthrough: Nginx 502 diagnosis, diff approval, remote files, live logs, terminal, permissions, MCP, memory, settings and task history.",
  },

  extreme: {
    kicker: "Extreme Mode · AI Ops Assistant",
    title: "One real task end to end: inspect, review diff, confirm, verify",
    body: "Enter Extreme Mode on any connected server using the same SSH session. Under the default Ask-before-write mode, read-only probes run directly while edits show their blast radius and line diff first—paired with remote files, live logs, terminal, permissions, MCP, memory and task history.",
    moreAiOps: "How Extreme Mode works",
    moreSafety: "Read safety boundaries",
    stageCaption: "Full walkthrough (staging-web-01): inspect & plan → diff approval → remote files / live logs / terminal → permissions / MCP / memory / settings / task history",
    facts: [
      {
        title: "Read-only checks run directly",
        body: "Service status, recent logs and config reads run over the live SSH session, with every command and raw output kept inline.",
      },
      {
        title: "Plan and target path first",
        body: "After locating the upstream timeout and missing gzip rules, the exact target file (/etc/nginx/conf.d/api-gateway.conf) and steps are listed.",
      },
      {
        title: "Line-by-line diff + backup",
        body: "The right pane shows exact additions and removals, and the approval card notes the automatic .bls-bak- backup created before writing.",
      },
      {
        title: "Verify after reload",
        body: "Once approved, it runs nginx -t, reloads cleanly, checks service health and keeps the edit record in the File Changes pane.",
      },
    ],
  },

  features: {
    kicker: "Standard Workbench",
    title: "A complete daily ops client even without AI",
    body: "Switch tabs below to inspect the five standard workbench modules: SSH, terminal completion, monitoring, SFTP and databases.",
    tabsLabel: "Select workbench module",
    expandVideo: "Expand",
    closeVideo: "Close",
    learnMore: "Read module guide",
    items: {
      ssh: {
        short: "SSH Connect",
        tag: "Groups · ProxyJump",
        title: "Grouped server list & one-click SSH",
        body: "Supports passwords, private keys and ProxyJump bastions with auto-reconnect. Host keys are verified on first connect and credentials stay in Windows Credential Manager.",
        videoAlt: "SSH connection preview: opening staging-web-01 from the grouped server list.",
      },
      terminal: {
        short: "Terminal",
        tag: "xterm.js · 300+ Commands",
        title: "SSH terminal with inline completion",
        body: "Ships with 300+ Linux, Docker and systemd commands ranked by per-server history. Pick candidates from the bottom bar with Tab and press Enter.",
        videoAlt: "Terminal preview: completing docker ps and checking systemctl status nginx.",
      },
      monitor: {
        short: "Monitoring",
        tag: "Read-only exec channel",
        title: "CPU, memory, disk, network & processes",
        body: "Collects metrics over a dedicated read-only exec channel without touching your interactive shell. Inspect 30-minute trends, mounts, interfaces and running processes.",
        videoAlt: "Monitoring preview: CPU, memory, network charts and process table.",
      },
      sftp: {
        short: "SFTP Files",
        tag: "Follows cd · Editor",
        title: "Directory-synced SFTP & inline editor",
        body: "The file tree automatically follows cd in your terminal. Upload by drag-and-drop, compare history and edit configs with syntax highlighting and Ctrl+S.",
        videoAlt: "SFTP preview: syncing to /etc/nginx/conf.d and editing api-gateway.conf.",
      },
      database: {
        short: "Databases",
        tag: "MySQL · PG · Redis",
        title: "MySQL / PostgreSQL / Redis client",
        body: "Also supports MariaDB and SQLite. Engine-aware table/column completion, paged grids with in-place row edits and CSV / JSON / SQL export.",
        videoAlt: "Database workbench preview: browsing tables, running SQL and viewing editable rows.",
      },
      aiOps: {
        short: "Extreme Mode",
        tag: "AI Ops · Diff Gate",
        title: "Inspect in chat, confirm before edits",
        body: "Inspect logs, review plans and diffs over the active SSH connection, and approve changes before writing.",
        videoAlt: "Inspect services, diagnose a 504 timeout, approve the change and retest.",
      },
    },
  },

  capability: {
    title: "BLS-OPS core capabilities",
    body: "Covers SSH terminal, SFTP files, monitoring, database clients, Docker & systemd services and Extreme Mode.",
    items: [
      { title: "SSH terminal", body: "Tabs, splits, auto-reconnect and first-connect host-key checks." },
      { title: "SFTP remote files", body: "Follows terminal cd with transfers and inline editing." },
      { title: "Database client", body: "MySQL, MariaDB, PostgreSQL, SQLite and Redis." },
      { title: "Server monitoring", body: "Read-only exec collection for CPU, memory, disk, network and processes." },
      { title: "Docker & services", body: "Containers, images, systemd units and journald logs." },
      { title: "Extreme Mode", body: "Session-bound AI ops with Read-only, Ask-before-write and Full permission modes." },
    ],
  },

  about: {
    kicker: "Overview",
    title: "About BLS-OPS",
    lead: "An open-source Windows server ops workbench combining SSH terminal, SFTP files, resource monitoring, database clients and approval-gated Extreme Mode.",
  },

  security: {
    kicker: "Data & Permission Boundaries",
    title: "Where credentials live, what reaches a model, and when edits ask",
    body: "Rather than claiming everything stays local in all cases, here is how credentials, model requests and permission modes actually behave.",
    safetyGuide: "Full safety & data boundaries",
    link: "Inspect source on GitHub",
    pillars: [
      {
        title: "Credentials & Host Keys",
        body: "Secrets stay in the OS keyring and are managed by the Rust backend, never sent to models.",
        points: [
          "Server passwords, SSH key passphrases and model API keys are stored in Windows Credential Manager; the UI never reads plaintext secrets.",
          "Every new host and ProxyJump hop verifies its host-key fingerprint on first connect and alerts immediately on key mismatch.",
          "Monitoring, service and file actions are built from Rust-side command templates rather than arbitrary shell strings from the UI.",
        ],
      },
      {
        title: "What Is Sent to the Model",
        body: "AI endpoints are only called when you actively run a task in Extreme Mode.",
        points: [
          "Standard workbench modules (SSH, SFTP, monitoring, databases) connect directly from your PC and never contact any AI endpoint.",
          "When you start an Extreme Mode task, your prompt, attached files, and the command outputs or config snippets read during that task are sent to the model API you configured.",
          "Supports any OpenAI-compatible API, including self-hosted or internal endpoints when configs cannot leave your network.",
        ],
      },
      {
        title: "Permission Modes & Confirmation",
        body: "Confirmation behavior depends explicitly on the permission mode selected for the session.",
        points: [
          "Read-only: allows status, log and file reads only; blocks all writes, restarts and deletions.",
          "Ask before write (default): read-only checks run directly; writes, config edits, restarts and deletes show impact and line diffs for approval, save a .bls-bak- backup first, and keep sudo off by default.",
          "Full access (opt-in): skips per-step write prompts for isolated sandboxes while still logging every command output and file diff.",
        ],
      },
    ],
  },

  faq: {
    title: "FAQ",
    lead: "Direct answers on Windows installers, permission modes, database engines and tool scope.",
    items: [
      {
        q: "Where do I download it? Are Windows and macOS both supported?",
        a: "Windows 10 / 11 (x64) installers come in .exe and .msi formats and support in-app updates. Check the assets on GitHub Releases for macOS availability.",
      },
      {
        q: "Can I use it as a regular SSH / SFTP / database client without AI?",
        a: "Yes. Standard workbench features require no AI setup: grouped SSH sessions, terminal completion, synced SFTP, monitoring and databases all connect directly from your machine without calling any model API.",
      },
      {
        q: "Does Extreme Mode always ask before every change?",
        a: "Under the default Ask-before-write mode, read-only probes run directly while writes, config edits, restarts and deletes prompt with a diff and backup path. Switching manually to Full access skips write prompts (useful on test hosts), while Read-only blocks mutations completely.",
      },
      {
        q: "What data does Extreme Mode send to the model?",
        a: "Credentials stay in the OS keyring and are never sent. Only your prompt, manually attached files, and the command outputs or config snippets read for that task are sent to the OpenAI-compatible endpoint you configured (which can be self-hosted).",
      },
      {
        q: "Which databases are supported, and can it replace Navicat?",
        a: "MySQL, MariaDB, PostgreSQL, SQLite and Redis are supported for connecting, engine-aware SQL completion, paged results, in-place row edits and CSV / JSON / SQL export. Navicat's schema/data sync, scheduled backups and reporting are out of scope.",
      },
      {
        q: "How does it compare with Xshell, FinalShell or MobaXterm?",
        a: "BLS-OPS is MIT open source, combines SSH, SFTP, monitoring and databases in one Windows app, and integrates Extreme Mode directly onto the active SSH session. It does not cover MobaXterm's X11 forwarding or serial consoles.",
      },
      {
        q: "Does it require an account or paid license?",
        a: "No. It is MIT-licensed open source on GitHub—download the installer and point it at your own servers, databases and optional model endpoint.",
      },
    ],
  },

  download: {
    title: "Get the desktop installer",
    body: "Published on GitHub Releases under the MIT license with signed in-app auto-update. Direct macOS .dmg downloads activate automatically as soon as the notarized build ships.",
    cta: "Open GitHub Latest Release",
    releases: "Browse all releases and changelogs",
    windowsCard: {
      name: "Windows",
      arch: "Windows 10 / 11 · x64",
      badge: "Available",
      primary: "Download .exe installer",
      secondary: "Download .msi installer",
      note: "Built-in auto-update and Windows Credential Manager",
    },
    macCard: {
      name: "macOS",
      arch: "Apple Silicon & Intel · Universal",
      badgeSoon: ".dmg coming soon",
      badgeReady: "Available",
      primaryReady: "Download .dmg (Universal)",
      primarySoon: "Track macOS release on GitHub",
      secondarySoon: "Build from source",
      noteSoon: "Cross-platform code compiles in macOS CI; notarized .dmg release packaging is being finalized.",
      noteReady: "Universal binary for Apple Silicon & Intel with macOS Keychain storage.",
    },
    spec: {
      sourceHost: "Source",
      githubReleases: "GitHub Releases (.exe / .msi)",
      githubReleasesAll: "GitHub Releases (.exe / .msi / .dmg)",
      platform: "Platforms",
      windows: "Windows 10 / 11 (x64) · macOS soon",
      allPlatforms: "Windows 10 / 11 (x64) · macOS Universal",
      update: "Updates",
      autoUpdate: "Signed in-app auto-update",
      licence: "License & code",
      mit: "MIT Open Source (GitHub)",
    },
  },

  pages: {
    "ai-ops": {
      title: "Extreme Mode AI Ops: Inspect, Review Diff, Confirm | BLS-OPS",
      description:
        "How BLS-OPS Extreme Mode runs on your active SSH connection with Read-only, Ask-before-write (default) and Full permission modes.",
      h1: "Extreme Mode: inspect live servers, review diffs, approve edits",
      lead: "Extreme Mode attaches directly to an open SSH session. Describe what to check or change: it inspects live state first and gates mutations according to your chosen permission mode.",
      sections: [
        {
          heading: "Bound to the live SSH session",
          body: "Each conversation targets one connected server over its verified SSH connection. Status checks, log reads, config edits and compose.yaml steps keep their real commands and raw output inline.",
        },
        {
          heading: "Three permission modes & pre-write backups",
          body: "Default Ask-before-write runs read-only checks directly and requires approval with impact scope and line diffs for writes, restarts or deletes—saving a .bls-bak- copy before writing with sudo off by default. Switch to Read-only or opt-in Full access when needed.",
        },
        {
          heading: "Model endpoints & data flow",
          body: "Configure any OpenAI-compatible provider (including self-hosted or internal models) and test connectivity before saving. Credentials stay in the OS keyring; only task prompts, attachments and inspected outputs go to the model.",
        },
      ],
      faq: [
        {
          q: "What requires approval in the default mode?",
          a: "Read-only checks run immediately; file writes, config edits, service restarts and deletions show their impact and diff and wait for your click, with sudo disabled by default.",
        },
        {
          q: "Do I hand server passwords to the AI?",
          a: "No. Passwords, SSH keys and API keys stay in the OS keyring; commands execute locally via the Rust SSH session.",
        },
        {
          q: "Which models can I use?",
          a: "Any OpenAI-compatible API, including self-hosted or internal gateways, with connection testing in settings.",
        },
      ],
    },
    "ssh-client": {
      title: "Windows SSH Client: Terminal, SFTP, Monitoring & SQL | BLS-OPS",
      description:
        "Free MIT open-source Windows SSH client with grouped hosts, ProxyJump, terminal completion, synced SFTP, monitoring and database tools.",
      h1: "Windows SSH client with SFTP, monitoring and SQL in one window",
      lead: "Built for backend developers, ops engineers and small teams working on Linux servers daily: SSH, SFTP, monitoring, Docker and databases in one free Windows desktop app.",
      sections: [
        {
          heading: "Built for daily Linux server work",
          body: "Manage grouped servers with passwords, private keys and ProxyJump hops, first-connect host-key verification, tabs, splits and automatic reconnect.",
        },
        {
          heading: "Files, metrics and databases next to the shell",
          body: "Terminal completion ranks 300+ ops commands by per-server history; SFTP follows cd automatically with inline editing; monitoring runs read-only over a separate exec channel alongside MySQL / PostgreSQL / Redis tabs.",
        },
        {
          heading: "Comparing with Xshell, FinalShell and MobaXterm",
          body: "BLS-OPS is MIT open source and combines SSH, SFTP, monitoring, databases and session-bound AI ops. It does not cover MobaXterm's X11 forwarding or serial consoles—keep dedicated tools if you rely on those.",
        },
      ],
      faq: [
        {
          q: "Is it free?",
          a: "Yes—MIT open source. Download the Windows .exe or .msi installer from GitHub Releases with built-in auto-update.",
        },
        {
          q: "Can it replace PuTTY and WinSCP?",
          a: "For everyday SSH sessions, jump hosts, SFTP transfers and inline config edits, yes. Serial consoles still require a dedicated tool.",
        },
        {
          q: "Can I connect to multiple servers at once?",
          a: "Yes—saved groups in the sidebar with multi-tab and split terminal sessions, each verifying its own host key.",
        },
      ],
    },
    database: {
      title: "Database Client for MySQL, PostgreSQL & Redis | BLS-OPS",
      description:
        "Built-in MySQL, MariaDB, PostgreSQL, SQLite and Redis client with engine-aware SQL completion, editable result grids and multi-format export.",
      h1: "Database client for MySQL, PostgreSQL and Redis",
      lead: "Connect, write SQL, edit result rows and export in the same Windows window as your SSH terminal and SFTP files.",
      sections: [
        {
          heading: "Engine-aware completion & editable results",
          body: "Completes tables and columns for the connected database engine; edit cells directly in paged results and review the generated write-back statement before running.",
        },
        {
          heading: "Supported engines & exports",
          body: "Covers MySQL, MariaDB, PostgreSQL, SQLite and Redis with exports to CSV, TSV, JSON, JSONL, SQL, HTML and XML.",
        },
        {
          heading: "Scope compared with Navicat",
          body: "Covers everyday querying, inspection, light edits and exports for free under MIT. Data/schema sync, scheduled backups and reporting remain outside its scope.",
        },
      ],
      faq: [
        {
          q: "Which databases are supported?",
          a: "MySQL, MariaDB, PostgreSQL, SQLite and Redis. Engine-specific actions reflect what each backend supports.",
        },
        {
          q: "Can it replace Navicat?",
          a: "For daily queries, table browsing, quick edits and export, yes. Sync, scheduled backups and reports are not included.",
        },
        {
          q: "Does database traffic go through any cloud?",
          a: "No. Connections run directly from your desktop with credentials stored in Windows Credential Manager.",
        },
      ],
    },
    "ai-ops-safety": {
      title: "AI Ops Safety Boundaries: Credentials, Model Input & Permissions | BLS-OPS",
      description:
        "Exact boundaries for credential storage, what data is sent to model APIs, and how Read-only, Ask-before-write and Full permission modes work.",
      h1: "AI ops safety boundaries: data flow and permission modes",
      lead: "Before using AI on real servers, verify three concrete boundaries: where secrets live, what data reaches a model endpoint, and which permission mode gates changes.",
      sections: [
        {
          heading: "1. Credentials & host keys stay in the local Rust layer",
          body: "Passwords, SSH key passphrases and API keys live in Windows Credential Manager (OS keyring) and never enter model context. New hosts and ProxyJump hops verify fingerprints on first connect.",
        },
        {
          heading: "2. Direct workbench traffic vs. model requests",
          body: "Standard SSH, SFTP, monitoring and database modules connect directly with zero AI calls. Only active Extreme Mode tasks send your prompt, selected attachments and inspected outputs/snippets to your configured model API (including self-hosted endpoints).",
        },
        {
          heading: "3. Three permission modes: Read-only / Ask before write / Full",
          body: "Default Ask-before-write runs read-only checks directly and requires diff + impact approval for writes, restarts or deletes, creating .bls-bak- backups with sudo off by default. Read-only blocks mutations; opt-in Full access skips write prompts for sandboxes.",
        },
        {
          heading: "4. Auditable command outputs and file diffs",
          body: "Every executed command and its raw output remain under the conversation, and the File Changes pane tracks line diffs, paths and backup filenames for straightforward review or rollback.",
        },
      ],
      faq: [
        {
          q: "Do read-only checks pause for confirmation?",
          a: "No. Under the default Ask-before-write mode, status checks, logs and config reads run directly; confirmation applies to mutating actions.",
        },
        {
          q: "What if configs cannot be sent to a public model API?",
          a: "Point Extreme Mode at a self-hosted or internal OpenAI-compatible gateway—or stick to the standard workbench, which makes no AI requests.",
        },
        {
          q: "How do I roll back a config edit?",
          a: "Writes automatically save a .bls-bak- copy in the same directory and record the exact line diff in the File Changes pane.",
        },
      ],
    },
  },

  landing: {
    related: "Related pages",
    links: {
      "ai-ops": "Extreme Mode AI Ops",
      "ssh-client": "Windows SSH Client",
      database: "Database Workbench",
      "ai-ops-safety": "Data & Safety Boundaries",
    },
  },

  footer: {
    tagline: "An open-source desktop workbench for server operations.",
    latestRelease: "Latest Release",
    github: "GitHub Source",
    releases: "All Releases",
  },
};
