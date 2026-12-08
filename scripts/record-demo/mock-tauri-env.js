/**
 * Safe isolated test-environment Tauri v2 IPC harness for recording the
 * real BLS-OPS desktop application UI in headless Chrome.
 *
 * - Injected ONLY at recording time via CDP `Page.addScriptToEvaluateOnNewDocument`.
 * - Zero production servers, zero real credentials/keys/IPs, zero network calls.
 * - Uses RFC 1918 synthetic test hosts (10.24.0.x) and synthetic test datasets.
 */
(() => {
  // Enforce dark mode + Simplified Chinese + clean initial state
  try {
    localStorage.setItem("ops.theme", "dark");
    localStorage.setItem("bls-ops.locale", "zh-CN");
    localStorage.setItem("ops.terminal.filesPanel", "0");
    localStorage.setItem(
      "bls-ops.extreme-settings.v1",
      JSON.stringify({
        version: 1,
        defaultContext: "session",
        defaultOutput: "auto",
        replyLanguage: "zh",
        defaultBudget: null,
        defaultEffort: "max",
        planCard: "expand",
        toolDetails: "collapsed",
        notifications: { enabled: false, approval: false, success: false, failed: false },
        followLatest: true,
        newTaskPane: "closed",
        motion: "system",
        memoryEnabled: true,
      }),
    );
  } catch {}

  const now = Math.floor(Date.now() / 1000);
  const nowMs = Date.now();

  // ---- Tauri v2 callback & event system ----
  let nextCbId = 1;
  const callbacks = new Map();
  let nextEventId = 1;
  const eventListeners = new Map(); // eventName -> Map<eventId, callbackId>

  function transformCallback(cb, once = false) {
    const id = nextCbId++;
    callbacks.set(id, { cb, once });
    return id;
  }

  function unregisterCallback(id) {
    callbacks.delete(id);
  }

  function runCallback(id, data) {
    const entry = callbacks.get(id);
    if (!entry) return;
    if (entry.once) callbacks.delete(id);
    try {
      entry.cb(data);
    } catch (err) {
      console.error("[mock-tauri] callback error", err);
    }
  }

  function emitEvent(eventName, payload) {
    const map = eventListeners.get(eventName);
    if (!map) return;
    for (const [eventId, cbId] of [...map.entries()]) {
      runCallback(cbId, { event: eventName, id: eventId, payload });
    }
  }

  // Expose helper for recorder control
  window.__DEMO_EMIT__ = emitEvent;

  // ---- Synthetic Test Environment Data (100% safe, zero sensitive info) ----
  const GROUPS = [
    { id: "grp-staging", name: "测试集群", sort_order: 1, created_at: now - 86400 * 30, updated_at: now },
    { id: "grp-db", name: "数据库节点", sort_order: 2, created_at: now - 86400 * 30, updated_at: now },
  ];

  const SERVERS = [
    {
      id: "srv-web-01",
      name: "staging-web-01",
      host: "10.24.0.12",
      port: 22,
      username: "ops",
      credential_id: "cred-demo-key",
      group_id: "grp-staging",
      tags: ["nginx", "docker", "ubuntu"],
      proxy_jump_id: null,
      favorite: true,
      last_connected_at: now - 180,
      status: "online",
      environment: "staging",
      created_at: now - 86400 * 20,
      updated_at: now - 180,
    },
    {
      id: "srv-api-02",
      name: "staging-api-02",
      host: "10.24.0.18",
      port: 22,
      username: "ops",
      credential_id: "cred-demo-key",
      group_id: "grp-staging",
      tags: ["go-api", "grpc"],
      proxy_jump_id: null,
      favorite: false,
      last_connected_at: now - 3600,
      status: "online",
      environment: "staging",
      created_at: now - 86400 * 18,
      updated_at: now - 3600,
    },
    {
      id: "srv-db-01",
      name: "dev-db-01",
      host: "10.24.0.25",
      port: 22,
      username: "ops",
      credential_id: "cred-demo-key",
      group_id: "grp-db",
      tags: ["mysql-8", "redis-7"],
      proxy_jump_id: null,
      favorite: false,
      last_connected_at: now - 7200,
      status: "online",
      environment: "development",
      created_at: now - 86400 * 15,
      updated_at: now - 7200,
    },
  ];

  const CREDENTIALS = [
    {
      id: "cred-demo-key",
      name: "staging-ed25519 (Keyring)",
      credential_type: "private_key",
      username: "ops",
      secret_ref: "keyring://demo/staging-ed25519",
      passphrase_ref: null,
      created_at: now - 86400 * 30,
      updated_at: now - 86400 * 30,
    },
  ];

  const KNOWN_HOSTS = SERVERS.map((s, i) => ({
    id: `kh-${i + 1}`,
    host: s.host,
    port: s.port,
    fingerprint: `SHA256:DemoTestHostFingerprint0000000000000000000${i + 1}`,
    fingerprint_type: "ssh-ed25519",
    status: "trusted",
    first_seen_at: now - 86400 * 20,
    last_seen_at: now - 120,
  }));

  const HISTORY_LIST = [
    { id: "h1", session_id: "s0", server_id: "srv-web-01", server_name: "staging-web-01", command: "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'", created_at: now - 600 },
    { id: "h2", session_id: "s0", server_id: "srv-web-01", server_name: "staging-web-01", command: "systemctl status nginx --no-pager", created_at: now - 480 },
    { id: "h3", session_id: "s0", server_id: "srv-web-01", server_name: "staging-web-01", command: "cd /etc/nginx/conf.d", created_at: now - 300 },
    { id: "h4", session_id: "s0", server_id: "srv-web-01", server_name: "staging-web-01", command: "docker compose ps", created_at: now - 240 },
    { id: "h5", session_id: "s0", server_id: "srv-web-01", server_name: "staging-web-01", command: "journalctl -u nginx -n 20 --no-pager", created_at: now - 180 },
  ];

  // ---- Virtual SFTP filesystem ----
  const VIRTUAL_FILES = {
    "/etc/nginx/conf.d/api-gateway.conf": {
      content: `upstream order_backend {
    server 10.24.0.18:8080 weight=3;
    server 10.24.0.19:8080 weight=2;
    keepalive 32;
}

server {
    listen 80;
    server_name staging.example.internal;

    access_log /var/log/nginx/api-gateway.access.log;
    error_log  /var/log/nginx/api-gateway.error.log warn;

    location /api/ {
        proxy_pass http://order_backend;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Connection "";
        proxy_read_timeout 15s;
    }

    location /healthz {
        return 200 "ok\\n";
    }
}
`,
      sha256: "demo-sha-v1",
      modified_at: now - 3600,
    },
    "/etc/nginx/conf.d/static-assets.conf": {
      content: `server {\n    listen 8081;\n    root /var/www/static;\n    expires 7d;\n}\n`,
      sha256: "demo-sha-static",
      modified_at: now - 7200,
    },
    "/etc/nginx/conf.d/upstream-pool.conf": {
      content: `# Staging upstream pool definitions\nupstream metrics_exporter {\n    server 10.24.0.12:9100;\n}\n`,
      sha256: "demo-sha-up",
      modified_at: now - 14400,
    },
    "/home/ops/compose.yaml": {
      content: `services:\n  api-gateway:\n    image: registry.internal/demo/api-gateway:v2.4.1\n    ports:\n      - "8080:8080"\n    restart: unless-stopped\n`,
      sha256: "demo-sha-compose",
      modified_at: now - 5400,
    },
  };

  const VIRTUAL_DIRS = {
    "/home/ops": [
      { name: "releases", path: "/home/ops/releases", kind: "directory", size: 4096, modified_at: now - 1200, permissions: "drwxr-xr-x", hidden: false },
      { name: "logs", path: "/home/ops/logs", kind: "directory", size: 4096, modified_at: now - 300, permissions: "drwxr-xr-x", hidden: false },
      { name: "scripts", path: "/home/ops/scripts", kind: "directory", size: 4096, modified_at: now - 86400, permissions: "drwxr-xr-x", hidden: false },
      { name: "compose.yaml", path: "/home/ops/compose.yaml", kind: "file", size: 1284, modified_at: now - 5400, permissions: "-rw-r--r--", hidden: false },
      { name: "deploy.sh", path: "/home/ops/deploy.sh", kind: "file", size: 2048, modified_at: now - 18000, permissions: "-rwxr-xr-x", hidden: false },
      { name: ".bashrc", path: "/home/ops/.bashrc", kind: "file", size: 3771, modified_at: now - 86400 * 30, permissions: "-rw-r--r--", hidden: true },
    ],
    "/etc/nginx/conf.d": [
      { name: "snippets", path: "/etc/nginx/conf.d/snippets", kind: "directory", size: 4096, modified_at: now - 86400 * 4, permissions: "drwxr-xr-x", hidden: false },
      { name: "api-gateway.conf", path: "/etc/nginx/conf.d/api-gateway.conf", kind: "file", size: 598, modified_at: now - 3600, permissions: "-rw-r--r--", hidden: false },
      { name: "static-assets.conf", path: "/etc/nginx/conf.d/static-assets.conf", kind: "file", size: 342, modified_at: now - 7200, permissions: "-rw-r--r--", hidden: false },
      { name: "upstream-pool.conf", path: "/etc/nginx/conf.d/upstream-pool.conf", kind: "file", size: 416, modified_at: now - 14400, permissions: "-rw-r--r--", hidden: false },
      { name: "ssl-params.inc", path: "/etc/nginx/conf.d/ssl-params.inc", kind: "file", size: 812, modified_at: now - 86400 * 12, permissions: "-rw-r--r--", hidden: false },
    ],
    "/etc/nginx/conf.d/snippets": [
      { name: "gzip-defaults.conf", path: "/etc/nginx/conf.d/snippets/gzip-defaults.conf", kind: "file", size: 294, modified_at: now - 86400 * 4, permissions: "-rw-r--r--", hidden: false },
      { name: "proxy-headers.conf", path: "/etc/nginx/conf.d/snippets/proxy-headers.conf", kind: "file", size: 418, modified_at: now - 86400 * 4, permissions: "-rw-r--r--", hidden: false },
    ],
  };

  // ---- Interactive SSH PTY simulation ----
  const sessionCwd = new Map(); // sessionId -> cwd
  const sessionInputBuf = new Map();

  function promptFor(sessionId) {
    const cwd = sessionCwd.get(sessionId) || "/home/ops";
    const short = cwd === "/home/ops" ? "~" : cwd;
    return `\x1b]7;file://staging-web-01${cwd}\x07\x1b[1;32mops@staging-web-01\x1b[0m:\x1b[1;34m${short}\x1b[0m$ `;
  }

  function handleShellCommand(sessionId, rawCmd) {
    const stripped = rawCmd.replace(/\r/g, "").trim();
    if (!stripped) return;
    // Silently ignore internal shell OSC7 / PS1 init hooks
    if (
      stripped.includes("PROMPT_COMMAND") ||
      stripped.includes("BASH_VERSION") ||
      stripped.includes("PS1=") ||
      stripped.includes("__BLS")
    ) {
      return;
    }

    const out = (text) => emitEvent(`ssh-output-${sessionId}`, text);

    if (stripped.includes("docker ps")) {
      out(`docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'`);
      setTimeout(() => {
        out(
          `\r\n\x1b[1;36mNAMES              STATUS                    PORTS\x1b[0m\r\n` +
            `nginx-edge         \x1b[32mUp 14 days (healthy)\x1b[0m      0.0.0.0:80->80/tcp, 443/tcp\r\n` +
            `api-gateway        \x1b[32mUp 14 days (healthy)\x1b[0m      10.24.0.12:8080->8080/tcp\r\n` +
            `order-service      \x1b[32mUp 6 days (healthy)\x1b[0m       10.24.0.12:8082->8082/tcp\r\n` +
            `redis-cache        \x1b[32mUp 14 days (healthy)\x1b[0m      10.24.0.25:6379->6379/tcp\r\n` +
            promptFor(sessionId),
        );
      }, 110);
      return;
    }

    if (stripped.includes("systemctl status nginx")) {
      out("systemctl status nginx --no-pager");
      setTimeout(() => {
        out(
          `\r\n\x1b[1;32m●\x1b[0m nginx.service - A high performance web server and a reverse proxy server\r\n` +
            `     Loaded: loaded (/usr/lib/systemd/system/nginx.service; \x1b[32menabled\x1b[0m)\r\n` +
            `     Active: \x1b[1;32mactive (running)\x1b[0m since Fri 2026-11-13 09:12:04 CST; 2 weeks 0 days ago\r\n` +
            `   Main PID: 1184 (nginx)  Tasks: 5 (limit: 18940)  Memory: 18.4M\r\n` +
            `     CGroup: /system.slice/nginx.service\r\n` +
            `             ├─1184 "nginx: master process /usr/sbin/nginx -g daemon on;"\r\n` +
            `             └─1186 "nginx: worker process"\r\n` +
            promptFor(sessionId),
        );
      }, 110);
      return;
    }

    const cdMatch = stripped.match(/(?:^|[;\s])cd\s+([^\s;'"]+)/);
    if (cdMatch) {
      const target = cdMatch[1];
      const next = target === "~" ? "/home/ops" : target.startsWith("/") ? target : `${sessionCwd.get(sessionId) || "/home/ops"}/${target}`;
      sessionCwd.set(sessionId, next);
      out(`cd ${target}`);
      setTimeout(() => out("\r\n" + promptFor(sessionId)), 80);
      return;
    }

    if (stripped.startsWith("ls")) {
      const cwd = sessionCwd.get(sessionId) || "/home/ops";
      const entries = (VIRTUAL_DIRS[cwd] || []).filter((e) => !e.hidden);
      const lines = entries.map((e) =>
        e.kind === "directory"
          ? `${e.permissions}  ops ops  ${String(e.size).padStart(6)}  \x1b[1;34m${e.name}/\x1b[0m`
          : `${e.permissions}  ops ops  ${String(e.size).padStart(6)}  ${e.name}`,
      );
      out("ls -la");
      setTimeout(() => out("\r\n" + lines.join("\r\n") + "\r\n" + promptFor(sessionId)), 80);
      return;
    }

    // Ignore any other internal command boundary wrapper
    if (stripped.includes("printf") || stripped.includes("\\033")) return;
    out(stripped);
    setTimeout(() => out("\r\n" + promptFor(sessionId)), 70);
  }

  // ---- Monitoring telemetry generator ----
  let monitorTick = 0;
  let rxTotal = 428_500_000_000;
  let txTotal = 319_200_000_000;

  function nextMonitorSnapshot(sessionId) {
    monitorTick += 1;
    const t = monitorTick * 0.55;
    const cpu = Number((33.5 + Math.sin(t) * 6.8 + Math.cos(t * 0.4) * 3.1).toFixed(1));
    const memPct = Number((57.4 + Math.sin(t * 0.3) * 1.9).toFixed(1));
    const memTotal = 16 * 1024 * 1024 * 1024;
    const memUsed = Math.round((memTotal * memPct) / 100);
    const rxSpeed = Math.round(14_200_000 + Math.sin(t * 1.1) * 4_600_000);
    const txSpeed = Math.round(9_800_000 + Math.cos(t * 0.9) * 3_200_000);
    rxTotal += rxSpeed;
    txTotal += txSpeed;

    return {
      session_id: sessionId,
      collected_at: Math.floor(Date.now() / 1000),
      supported: true,
      unsupported_reason: null,
      system: {
        hostname: "staging-web-01",
        os_name: "Ubuntu",
        os_version: "24.04.1 LTS",
        kernel: "6.8.0-48-generic",
        architecture: "x86_64",
        uptime_seconds: 14 * 86400 + 6 * 3600 + 1840 + monitorTick * 2,
      },
      cpu: {
        usage_percent: cpu,
        load_1: Number((1.42 + Math.sin(t) * 0.28).toFixed(2)),
        load_5: 1.38,
        load_15: 1.29,
        logical_cores: 8,
      },
      memory: {
        total: memTotal,
        used: memUsed,
        available: memTotal - memUsed,
        swap_total: 4 * 1024 * 1024 * 1024,
        swap_used: 312 * 1024 * 1024,
        usage_percent: memPct,
      },
      disks: [
        { device: "/dev/nvme0n1p2", mount_point: "/", filesystem: "ext4", total: 100 * 1024 ** 3, used: 38.4 * 1024 ** 3, available: 61.6 * 1024 ** 3, usage_percent: 38.4 },
        { device: "/dev/nvme1n1p1", mount_point: "/var/lib/docker", filesystem: "xfs", total: 200 * 1024 ** 3, used: 112.8 * 1024 ** 3, available: 87.2 * 1024 ** 3, usage_percent: 56.4 },
        { device: "/dev/nvme2n1p1", mount_point: "/data", filesystem: "ext4", total: 500 * 1024 ** 3, used: 184.5 * 1024 ** 3, available: 315.5 * 1024 ** 3, usage_percent: 36.9 },
      ],
      network: [
        { interface: "eth0", received_bytes: rxTotal, transmitted_bytes: txTotal, receive_speed: rxSpeed, transmit_speed: txSpeed },
        { interface: "docker0", received_bytes: 58_400_000_000, transmitted_bytes: 49_100_000_000, receive_speed: 2_840_000, transmit_speed: 2_310_000 },
      ],
      processes: [
        { pid: 2418, user: "ops", cpu_percent: Number((14.2 + Math.sin(t) * 2.1).toFixed(1)), memory_percent: 18.6, status: "S", started_at: "Nov13", command: "order-service" },
        { pid: 1892, user: "ops", cpu_percent: Number((9.6 + Math.cos(t) * 1.4).toFixed(1)), memory_percent: 12.4, status: "S", started_at: "Nov13", command: "api-gateway" },
        { pid: 1186, user: "www-data", cpu_percent: Number((4.8 + Math.sin(t * 0.7) * 0.8).toFixed(1)), memory_percent: 2.3, status: "S", started_at: "Nov13", command: "nginx" },
        { pid: 942, user: "root", cpu_percent: 3.1, memory_percent: 6.8, status: "S", started_at: "Nov13", command: "dockerd" },
        { pid: 2104, user: "redis", cpu_percent: 1.9, memory_percent: 5.2, status: "S", started_at: "Nov13", command: "redis-server" },
        { pid: 764, user: "root", cpu_percent: 0.7, memory_percent: 1.4, status: "S", started_at: "Nov13", command: "systemd-journald" },
      ],
      gpus: [],
    };
  }

  // ---- Database Workbench Test Engine ----
  const SUPP = { state: "supported" };
  const CAP_FULL = {
    query: SUPP,
    multiple_result_sets: SUPP,
    cancel: SUPP,
    transaction: SUPP,
    read_only_enforcement: SUPP,
    table_browse: SUPP,
    keyset_pagination: SUPP,
    table_edit: SUPP,
    schema_edit: SUPP,
    view_edit: SUPP,
    export: SUPP,
    export_sql: SUPP,
  };
  const DDL_FULL = {
    create_table: SUPP,
    rename_table: SUPP,
    copy_table: SUPP,
    truncate_table: SUPP,
    drop_table: SUPP,
    alter_columns: SUPP,
    create_view: SUPP,
    drop_view: SUPP,
  };

  const ENGINES_CATALOG = [
    {
      id: "mysql",
      product: "MySQL",
      family: "mysql",
      dialect: "mysql",
      transport: "network",
      implementation: "implemented",
      entry: { state: "listed" },
      default_port: 3306,
      default_username: "root",
      fields: { host: true, port: true, username: true, password: true, database: true, path: false, uri: false, ssh_tunnel: true, tls: true },
      requirements: { endpoint: "host_port", username: true, database: false },
      options: [],
      capabilities: CAP_FULL,
      ddl_operations: DDL_FULL,
      dialect_rules: { identifier_quote: "backtick", backslash_escapes: true, hash_line_comment: true, dollar_quoting: false, batch_terminator: null, statement_terminator: ";", qualified_by_schema: false, max_ident_bytes: 64 },
      verified: [{ versions: "8.0", level: "manage", notes: "test" }],
      note: "",
    },
    {
      id: "postgres",
      product: "PostgreSQL",
      family: "postgres",
      dialect: "postgres",
      transport: "network",
      implementation: "implemented",
      entry: { state: "listed" },
      default_port: 5432,
      default_username: "postgres",
      fields: { host: true, port: true, username: true, password: true, database: true, path: false, uri: false, ssh_tunnel: true, tls: true },
      requirements: { endpoint: "host_port", username: true, database: true },
      options: [],
      capabilities: CAP_FULL,
      ddl_operations: DDL_FULL,
      dialect_rules: { identifier_quote: "double_quote", backslash_escapes: false, hash_line_comment: false, dollar_quoting: true, batch_terminator: null, statement_terminator: ";", qualified_by_schema: true, max_ident_bytes: 63 },
      verified: [{ versions: "16", level: "manage", notes: "test" }],
      note: "",
    },
    {
      id: "redis",
      product: "Redis",
      family: "redis",
      dialect: "none",
      transport: "network",
      implementation: "implemented",
      entry: { state: "listed" },
      default_port: 6379,
      default_username: null,
      fields: { host: true, port: true, username: true, password: true, database: false, path: false, uri: false, ssh_tunnel: true, tls: true },
      requirements: { endpoint: "host_port", username: false, database: false },
      options: [],
      capabilities: CAP_FULL,
      ddl_operations: DDL_FULL,
      dialect_rules: { identifier_quote: "double_quote", backslash_escapes: false, hash_line_comment: false, dollar_quoting: false, batch_terminator: null, statement_terminator: ";", qualified_by_schema: false, max_ident_bytes: 64 },
      verified: [{ versions: "7.2", level: "manage", notes: "test" }],
      note: "",
    },
  ];

  const DB_PROFILES = [
    {
      id: "db-mysql-staging",
      name: "staging-mysql",
      engine: "mysql",
      host: "10.24.0.25",
      port: 3306,
      username: "demo_app",
      default_database: "demo_orders",
      has_password: true,
      ssh_server_id: "srv-db-01",
      tls_mode: "disabled",
      tls_ca_path: null,
      tls_server_name: null,
      read_only: false,
      redis_mode: null,
      sentinel_master: null,
      nodes_json: null,
      engine_options: {},
      connect_timeout_ms: 8000,
      query_timeout_ms: 30000,
      created_at: now - 86400 * 10,
      updated_at: now - 120,
    },
    {
      id: "db-pg-staging",
      name: "staging-postgres",
      engine: "postgres",
      host: "10.24.0.25",
      port: 5432,
      username: "demo_bi",
      default_database: "analytics",
      has_password: true,
      ssh_server_id: null,
      tls_mode: "disabled",
      tls_ca_path: null,
      tls_server_name: null,
      read_only: false,
      redis_mode: null,
      sentinel_master: null,
      nodes_json: null,
      engine_options: {},
      connect_timeout_ms: 8000,
      query_timeout_ms: 30000,
      created_at: now - 86400 * 9,
      updated_at: now - 3600,
    },
    {
      id: "db-redis-staging",
      name: "staging-redis",
      engine: "redis",
      host: "10.24.0.25",
      port: 6379,
      username: "",
      default_database: null,
      has_password: true,
      ssh_server_id: null,
      tls_mode: "disabled",
      tls_ca_path: null,
      tls_server_name: null,
      read_only: false,
      redis_mode: "standalone",
      sentinel_master: null,
      nodes_json: null,
      engine_options: {},
      connect_timeout_ms: 5000,
      query_timeout_ms: 15000,
      created_at: now - 86400 * 8,
      updated_at: now - 7200,
    },
  ];

  const ORDER_COLUMNS = [
    { origin_database: "demo_orders", index: 0, name: "id", org_name: "id", table: "orders", org_table: "orders", type_name: "BIGINT", type_code: 8, nullable: false, unsigned: true, binary: false, primary_key: true, auto_increment: true, decimals: 0, charset: 63 },
    { origin_database: "demo_orders", index: 1, name: "order_no", org_name: "order_no", table: "orders", org_table: "orders", type_name: "VARCHAR", type_code: 253, nullable: false, unsigned: false, binary: false, primary_key: false, auto_increment: false, decimals: 0, charset: 255 },
    { origin_database: "demo_orders", index: 2, name: "customer", org_name: "customer", table: "orders", org_table: "orders", type_name: "VARCHAR", type_code: 253, nullable: false, unsigned: false, binary: false, primary_key: false, auto_increment: false, decimals: 0, charset: 255 },
    { origin_database: "demo_orders", index: 3, name: "region", org_name: "region", table: "orders", org_table: "orders", type_name: "VARCHAR", type_code: 253, nullable: false, unsigned: false, binary: false, primary_key: false, auto_increment: false, decimals: 0, charset: 255 },
    { origin_database: "demo_orders", index: 4, name: "amount_cny", org_name: "amount_cny", table: "orders", org_table: "orders", type_name: "DECIMAL", type_code: 246, nullable: false, unsigned: false, binary: false, primary_key: false, auto_increment: false, decimals: 2, charset: 63 },
    { origin_database: "demo_orders", index: 5, name: "status", org_name: "status", table: "orders", org_table: "orders", type_name: "VARCHAR", type_code: 253, nullable: false, unsigned: false, binary: false, primary_key: false, auto_increment: false, decimals: 0, charset: 255 },
    { origin_database: "demo_orders", index: 6, name: "updated_at", org_name: "updated_at", table: "orders", org_table: "orders", type_name: "DATETIME", type_code: 12, nullable: false, unsigned: false, binary: false, primary_key: false, auto_increment: false, decimals: 0, charset: 63 },
  ];

  const textVal = (v) => ({ kind: "text", value: v, bytes: v.length, truncated: false });
  const intVal = (v) => ({ kind: "int", value: String(v), unsigned: true });
  const decVal = (v) => ({ kind: "decimal", value: v });
  const dtVal = (v) => ({ kind: "date_time", value: v, timezone: "+08:00" });

  const ORDER_ROWS = [
    [intVal(8801), textVal("ORD-2026-8801"), textVal("云启科技 Demo"), textVal("cn-east-1"), decVal("12800.00"), textVal("paid"), dtVal("2026-11-27 09:42:11")],
    [intVal(8802), textVal("ORD-2026-8802"), textVal("星河数据 Test"), textVal("cn-north-2"), decVal("4560.50"), textVal("pending"), dtVal("2026-11-27 09:48:03")],
    [intVal(8803), textVal("ORD-2026-8803"), textVal("极光智算 Lab"), textVal("cn-south-1"), decVal("29400.00"), textVal("shipped"), dtVal("2026-11-27 09:51:29")],
    [intVal(8804), textVal("ORD-2026-8804"), textVal("青松软件 Sample"), textVal("cn-east-1"), decVal("8900.00"), textVal("paid"), dtVal("2026-11-27 09:55:40")],
    [intVal(8805), textVal("ORD-2026-8805"), textVal("北辰工坊 Test"), textVal("cn-west-1"), decVal("16320.00"), textVal("pending"), dtVal("2026-11-27 10:01:12")],
    [intVal(8806), textVal("ORD-2026-8806"), textVal("明远互联 Demo"), textVal("cn-east-2"), decVal("7240.00"), textVal("paid"), dtVal("2026-11-27 10:06:55")],
    [intVal(8807), textVal("ORD-2026-8807"), textVal("天穹网络 Lab"), textVal("cn-north-1"), decVal("34100.00"), textVal("shipped"), dtVal("2026-11-27 10:12:18")],
    [intVal(8808), textVal("ORD-2026-8808"), textVal("晨曦数科 Test"), textVal("cn-south-1"), decVal("5180.00"), textVal("paid"), dtVal("2026-11-27 10:18:44")],
  ];

  const queryQueues = new Map();
  let querySeq = 1;

  // ---- AI Ops Assistant (Extreme Mode) Test Engine ----
  const AI_PROVIDERS = [
    {
      id: "prov-demo-ops",
      name: "Demo Ops AI",
      provider_kind: "openai_compatible",
      base_url: "https://demo-ai.example.internal/v1",
      model: "ops-assistant-max",
      has_api_key: true,
      enabled: true,
      is_default: true,
      allow_insecure_http: false,
      timeout_seconds: 60,
      max_output_tokens: 4096,
      context_window: 128000,
      context_budgets: [32768, 65536, 128000],
      reasoning_efforts: ["low", "high", "max"],
      capability_known: true,
      capability_overridden: false,
      created_at: now - 86400 * 5,
      updated_at: now - 100,
    },
  ];

  const agentRuns = new Map(); // taskId -> { snapshot, onApprove }
  const fileChangeStore = new Map();

  const NGINX_BEFORE = VIRTUAL_FILES["/etc/nginx/conf.d/api-gateway.conf"].content;
  const NGINX_AFTER = `upstream order_backend {
    server 10.24.0.18:8080 weight=3;
    server 10.24.0.19:8080 weight=2;
    keepalive 32;
}

server {
    listen 80;
    server_name staging.example.internal;

    gzip on;
    gzip_min_length 1024;
    gzip_types application/json text/plain text/css application/javascript;

    access_log /var/log/nginx/api-gateway.access.log;
    error_log  /var/log/nginx/api-gateway.error.log warn;

    location /api/ {
        proxy_pass http://order_backend;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Connection "";
        proxy_read_timeout 60s;
    }

    location /healthz {
        return 200 "ok\\n";
    }
}
`;

  function makeChangeSummary(taskId, workspaceId, status, stage) {
    return {
      id: "chg-nginx-gzip-01",
      taskId,
      callId: "call-write-nginx",
      stepIndex: 2,
      workspaceId: workspaceId ?? null,
      server: "staging-web-01",
      serverId: "srv-web-01",
      tool: "write_file",
      path: "/etc/nginx/conf.d/api-gateway.conf",
      status,
      stage,
      created: false,
      binary: false,
      tooLarge: false,
      additions: 4,
      deletions: 1,
      diffReady: true,
      backupPath: "/etc/nginx/conf.d/api-gateway.conf.bls-bak-20261127",
      backupVerified: status === "written",
      canOpen: true,
      uncollected: false,
      reason: null,
      note: "开启 gzip 压缩并将 proxy_read_timeout 从 15s 调整为 60s",
      createdAt: Date.now(),
      updatedAt: Date.now(),
    };
  }

  function makeChangeDetail(summary) {
    return {
      summary,
      before: { exists: true, path: summary.path, sha: "a1b2c3d4", size: NGINX_BEFORE.length, binary: false, tooLarge: false, note: null },
      after: { exists: true, path: summary.path, sha: "e5f6a7b8", size: NGINX_AFTER.length, binary: false, tooLarge: false, note: null },
      diff: {
        additions: 4,
        deletions: 1,
        unchanged: 18,
        tooLarge: false,
        note: null,
        hunks: [
          {
            oldStart: 8,
            oldLines: 14,
            newStart: 8,
            newLines: 17,
            lines: [
              { kind: "context", text: "    listen 80;", oldNo: 8, newNo: 8 },
              { kind: "context", text: "    server_name staging.example.internal;", oldNo: 9, newNo: 9 },
              { kind: "add", text: "    gzip on;", oldNo: null, newNo: 11 },
              { kind: "add", text: "    gzip_min_length 1024;", oldNo: null, newNo: 12 },
              { kind: "add", text: "    gzip_types application/json text/plain text/css application/javascript;", oldNo: null, newNo: 13 },
              { kind: "context", text: "    location /api/ {", oldNo: 14, newNo: 18 },
              { kind: "context", text: "        proxy_pass http://order_backend;", oldNo: 15, newNo: 19 },
              { kind: "del", text: "        proxy_read_timeout 15s;", oldNo: 19, newNo: null },
              { kind: "add", text: "        proxy_read_timeout 60s;", oldNo: null, newNo: 23 },
            ],
          },
        ],
      },
      beforeText: NGINX_BEFORE,
      afterText: NGINX_AFTER,
      limits: [],
      redacted: false,
    };
  }

  function startDemoAgent(request) {
    const taskId = request.taskId;
    const wsId = request.workspaceId ?? null;
    const makePlan = (s1, s2, s3) => ({
      understanding: "排查 staging-web-01 上游超时告警，并在站点配置开启 gzip 压缩与超时优化",
      summary: "先只读检查 Nginx 状态与配置，写入前等待人工确认并自动留存备份，最后执行 nginx -t 校验重载",
      prerequisites: ["只读检查自动执行", "写入配置文件前必须人工确认并备份"],
      steps: [
        { id: "p1", title: "检查 Nginx 状态与错误日志", action: "只读查询服务运行状态与最近日志", verify: "确认 502/超时来源", kind: "probe", state: s1, evidence: s1 === "done" ? "upstream timed out (15s)" : null },
        { id: "p2", title: "开启 gzip 并优化 upstream 超时", action: "修改 /etc/nginx/conf.d/api-gateway.conf（需确认）", verify: "生成 Diff 并自动留存 .bls-bak 备份", kind: "action", state: s2, evidence: s2 === "done" ? "已写入并校验回读一致" : null },
        { id: "p3", title: "校验语法并平滑重载 Nginx", action: "执行 nginx -t && nginx -s reload", verify: "syntax is ok 且 /healthz 返回 200", kind: "probe", state: s3, evidence: s3 === "done" ? "nginx: configuration file test is successful" : null },
      ],
      revision: 1,
      createdAt: Date.now(),
      updatedAt: Date.now(),
    });

    const snapshot = {
      taskId,
      status: "running",
      model: "ops-assistant-max",
      content: "",
      error: null,
      cwd: request.cwd || "/home/ops",
      server: request.server || "staging-web-01",
      sessionId: request.sessionId,
      steps: [],
      pendingApproval: null,
      pendingQuestion: null,
      context: {
        budget: 128000,
        used: 3420,
        report: { beforeTokens: 3420, afterTokens: 3420, slimmed: 0, folded: 0, droppedUnits: 0 },
        cumulative: { requests: 1, inputTokens: 3100, outputTokens: 320 },
        breakdown: { system: 1800, history: 620, tools: 1000 },
        goal: "排查 nginx 502 并开启 gzip 压缩",
        toolCalls: 0,
      },
      outcome: null,
      plan: makePlan("running", "pending", "pending"),
      planRequired: true,
      effort: "max",
      updatedAt: Date.now(),
    };

    const run = {
      snapshot,
      onApprove: (allow) => {
        if (!allow) return;
        const writtenSummary = makeChangeSummary(taskId, wsId, "written", "actual");
        fileChangeStore.set(writtenSummary.id, makeChangeDetail(writtenSummary));

        emitEvent("agent-event", {
          taskId,
          kind: "tool_finished",
          stepIndex: 2,
          callId: "call-write-nginx",
          tool: "write_file",
          path: "/etc/nginx/conf.d/api-gateway.conf",
          risk: "write",
          state: "success",
          command: "write_file /etc/nginx/conf.d/api-gateway.conf",
          summary: "写入 /etc/nginx/conf.d/api-gateway.conf（开启 gzip 并调整超时）",
          stdout: "Backup created: /etc/nginx/conf.d/api-gateway.conf.bls-bak-20261127\nWritten 684 bytes (verified)",
          stderr: "",
          exitCode: 0,
          cwd: "/etc/nginx/conf.d",
          backupPath: "/etc/nginx/conf.d/api-gateway.conf.bls-bak-20261127",
          changeId: writtenSummary.id,
          change: writtenSummary,
          elapsedMs: 142,
          planStepId: "p2",
          category: "executed",
        });

        emitEvent("agent-event", {
          taskId,
          kind: "file_change",
          changeId: writtenSummary.id,
          change: writtenSummary,
        });

        emitEvent("agent-event", {
          taskId,
          kind: "plan_updated",
          plan: makePlan("done", "done", "running"),
        });

        setTimeout(() => {
          emitEvent("agent-event", {
            taskId,
            kind: "tool_started",
            stepIndex: 3,
            callId: "call-nginx-test",
            tool: "run_shell",
            risk: "read",
            state: "running",
            command: "nginx -t && nginx -s reload",
            summary: "校验 Nginx 配置语法并平滑重载",
            cwd: "/etc/nginx/conf.d",
            planStepId: "p3",
            category: "executed",
          });
        }, 280);

        setTimeout(() => {
          emitEvent("agent-event", {
            taskId,
            kind: "tool_finished",
            stepIndex: 3,
            callId: "call-nginx-test",
            tool: "run_shell",
            risk: "read",
            state: "success",
            command: "nginx -t && nginx -s reload",
            summary: "校验 Nginx 配置语法并平滑重载",
            stdout: "nginx: the configuration file /etc/nginx/nginx.conf syntax is ok\nnginx: configuration file /etc/nginx/nginx.conf test is successful\nHTTP/1.1 200 OK (/healthz)",
            stderr: "",
            exitCode: 0,
            cwd: "/etc/nginx/conf.d",
            elapsedMs: 215,
            planStepId: "p3",
            category: "executed",
          });

          const finalPlan = makePlan("done", "done", "done");
          emitEvent("agent-event", { taskId, kind: "plan_updated", plan: finalPlan });

          const reply =
            "### 排查与优化已完成\n\n" +
            "- **根因定位**：`/var/log/nginx/api-gateway.error.log` 显示 `upstream timed out`（原 `proxy_read_timeout 15s` 偏短），且站点未启用 `gzip`。\n" +
            "- **已确认写入**：已更新 `/etc/nginx/conf.d/api-gateway.conf`，开启 `gzip on;` 并将上游超时调至 `60s`，写入前自动备份至 `.bls-bak-20261127`。\n" +
            "- **验证通过**：`nginx -t` 校验通过并完成平滑重载，`/healthz` 返回 `200 OK`。";

          emitEvent("agent-event", { taskId, kind: "text_delta", content: reply });
          snapshot.status = "success";
          snapshot.content = reply;
          snapshot.plan = finalPlan;
          snapshot.pendingApproval = null;
          snapshot.outcome = {
            level: "verified",
            reason: "配置语法校验通过且健康检查返回 200 OK",
            evidence: ["nginx -t (step 4)", "/etc/nginx/conf.d/api-gateway.conf (step 3)"],
          };
          emitEvent("agent-event", {
            taskId,
            kind: "finished",
            content: reply,
            model: "ops-assistant-max",
            plan: finalPlan,
            outcome: snapshot.outcome,
          });
        }, 780);
      },
    };
    agentRuns.set(taskId, run);

    // Step timeline before approval
    setTimeout(() => {
      emitEvent("agent-event", { taskId, kind: "plan_updated", plan: makePlan("running", "pending", "pending") });
      emitEvent("agent-event", {
        taskId,
        kind: "tool_started",
        stepIndex: 0,
        callId: "call-check-logs",
        tool: "run_shell",
        risk: "read",
        state: "running",
        command: "systemctl status nginx --no-pager && tail -n 5 /var/log/nginx/api-gateway.error.log",
        summary: "检查 Nginx 状态与最近错误日志",
        cwd: "/home/ops",
        planStepId: "p1",
        category: "executed",
      });
    }, 220);

    setTimeout(() => {
      emitEvent("agent-event", {
        taskId,
        kind: "tool_finished",
        stepIndex: 0,
        callId: "call-check-logs",
        tool: "run_shell",
        risk: "read",
        state: "success",
        command: "systemctl status nginx --no-pager && tail -n 5 /var/log/nginx/api-gateway.error.log",
        summary: "检查 Nginx 状态与最近错误日志",
        stdout: "● nginx.service - active (running)\n2026/11/27 10:14:02 [error] upstream timed out (110: Connection timed out) while reading response header from upstream",
        stderr: "",
        exitCode: 0,
        cwd: "/home/ops",
        elapsedMs: 186,
        planStepId: "p1",
        category: "executed",
      });
      emitEvent("agent-event", {
        taskId,
        kind: "tool_started",
        stepIndex: 1,
        callId: "call-read-conf",
        tool: "read_file",
        path: "/etc/nginx/conf.d/api-gateway.conf",
        risk: "read",
        state: "running",
        command: "read_file /etc/nginx/conf.d/api-gateway.conf",
        summary: "读取站点配置 api-gateway.conf",
        cwd: "/etc/nginx/conf.d",
        planStepId: "p1",
        category: "executed",
      });
    }, 820);

    setTimeout(() => {
      emitEvent("agent-event", {
        taskId,
        kind: "tool_finished",
        stepIndex: 1,
        callId: "call-read-conf",
        tool: "read_file",
        path: "/etc/nginx/conf.d/api-gateway.conf",
        risk: "read",
        state: "success",
        command: "read_file /etc/nginx/conf.d/api-gateway.conf",
        summary: "读取站点配置 api-gateway.conf",
        stdout: "Read 598 bytes: proxy_read_timeout 15s; gzip not enabled.",
        stderr: "",
        exitCode: 0,
        cwd: "/etc/nginx/conf.d",
        elapsedMs: 74,
        planStepId: "p1",
        category: "executed",
      });

      emitEvent("agent-event", { taskId, kind: "plan_updated", plan: makePlan("done", "waiting", "pending") });

      const proposed = makeChangeSummary(taskId, wsId, "proposed", "proposed");
      fileChangeStore.set(proposed.id, makeChangeDetail(proposed));
      emitEvent("agent-event", { taskId, kind: "file_change", changeId: proposed.id, change: proposed });

      const approvalEvent = {
        taskId,
        kind: "approval_required",
        stepIndex: 2,
        callId: "call-write-nginx",
        tool: "write_file",
        path: "/etc/nginx/conf.d/api-gateway.conf",
        risk: "write",
        state: "waiting",
        command: "write_file /etc/nginx/conf.d/api-gateway.conf",
        summary: "修改 /etc/nginx/conf.d/api-gateway.conf（开启 gzip 并将超时调至 60s）",
        impact: "影响测试环境 staging-web-01 站点配置；写入前自动留存同目录 .bls-bak 备份",
        backupPath: "/etc/nginx/conf.d/api-gateway.conf.bls-bak-20261127",
        rollback: "cp /etc/nginx/conf.d/api-gateway.conf.bls-bak-20261127 /etc/nginx/conf.d/api-gateway.conf",
        changeId: proposed.id,
        change: proposed,
        cwd: "/etc/nginx/conf.d",
        deadline: Date.now() + 5 * 60 * 1000,
        planStepId: "p2",
        category: "executed",
      };
      snapshot.status = "waiting";
      snapshot.pendingApproval = approvalEvent;
      emitEvent("agent-event", approvalEvent);
    }, 1500);

    return snapshot;
  }

  // ---- Main Tauri invoke dispatcher ----
  async function invoke(cmd, args = {}) {
    // Tauri built-in plugins
    if (cmd === "plugin:event|listen") {
      const eventId = nextEventId++;
      if (!eventListeners.has(args.event)) eventListeners.set(args.event, new Map());
      eventListeners.get(args.event).set(eventId, args.handler);
      return eventId;
    }
    if (cmd === "plugin:event|unlisten") {
      eventListeners.get(args.event)?.delete(args.eventId);
      return null;
    }
    if (cmd === "plugin:event|emit" || cmd === "plugin:event|emit_to") {
      emitEvent(args.event, args.payload);
      return null;
    }
    if (cmd.startsWith("plugin:window|") || cmd.startsWith("plugin:webview|")) {
      if (cmd.endsWith("is_maximized") || cmd.endsWith("is_fullscreen") || cmd.endsWith("is_minimized")) return false;
      if (cmd.endsWith("theme")) return "dark";
      return null;
    }
    if (cmd.startsWith("plugin:updater|")) return null;
    if (cmd.startsWith("plugin:clipboard-manager|")) return "";

    switch (cmd) {
      case "app_info":
        return { version: "0.1.41", name: "BLS-OPS", platform: "windows" };
      case "tray_set_labels":
      case "set_window_material":
        return { theme: "dark", material: "none" };
      case "server_list":
        return SERVERS;
      case "server_get":
        return SERVERS.find((s) => s.id === args.id) ?? null;
      case "group_list":
        return GROUPS;
      case "credential_list":
        return CREDENTIALS;
      case "known_host_list":
        return KNOWN_HOSTS;
      case "session_list":
        return [];
      case "session_stats":
        return { total: 12, active: 1 };
      case "history_list":
        return HISTORY_LIST;
      case "history_record":
        return null;
      case "audit_log_list":
        return [];
      case "project_list":
      case "confirmed_projects_list":
        return [];

      // SSH
      case "ssh_connect": {
        const srv = SERVERS.find((s) => s.id === args.serverId) || SERVERS[0];
        const sid = args.sessionId;
        sessionCwd.set(sid, "/home/ops");
        setTimeout(() => {
          emitEvent(
            `ssh-output-${sid}`,
            `\x1b[38;5;75mWelcome to Ubuntu 24.04.1 LTS (GNU/Linux 6.8.0-48-generic x86_64)\x1b[0m\r\n` +
              `\x1b[90m * Environment: staging-cluster · Host: 10.24.0.12 (Isolated Test Sandbox)\x1b[0m\r\n` +
              `\x1b[90m * System load: 1.42  Memory usage: 57%  IPv4: 10.24.0.12\x1b[0m\r\n\r\n` +
              promptFor(sid),
          );
        }, 120);
        return {
          status: "connected",
          session_id: sid,
          host: srv.host,
          port: srv.port,
          fingerprint: "SHA256:DemoTestHostFingerprint00000000000000000001",
          fingerprint_type: "ssh-ed25519",
        };
      }
      case "ssh_connect_monitor": {
        const srv = SERVERS.find((s) => s.id === args.serverId) || SERVERS[0];
        return {
          status: "connected",
          session_id: args.sessionId,
          host: srv.host,
          port: srv.port,
          fingerprint: "SHA256:DemoTestHostFingerprint00000000000000000001",
          fingerprint_type: "ssh-ed25519",
        };
      }
      case "ssh_input": {
        const sid = args.sessionId;
        const data = args.data || "";
        const prev = sessionInputBuf.get(sid) || "";
        if (data.includes("\r") || data.includes("\n")) {
          const line = (prev + data).replace(/[\r\n]+$/, "");
          sessionInputBuf.set(sid, "");
          handleShellCommand(sid, line);
        } else {
          sessionInputBuf.set(sid, prev + data);
        }
        return null;
      }
      case "ssh_cd": {
        sessionCwd.set(args.sessionId, args.path);
        const line = `cd ${args.path}`;
        emitEvent(`ssh-output-${args.sessionId}`, line + "\r\n" + promptFor(args.sessionId));
        return line;
      }
      case "ssh_exec":
        return { stdout: "ok\n", stderr: "", exit_code: 0, truncated: false };
      case "ssh_resize":
      case "ssh_keepalive":
      case "ssh_disconnect":
        return null;
      case "ssh_status":
        return true;
      case "ssh_get_encoding":
      case "ssh_set_encoding":
        return "utf8";

      // Command center / completion
      case "command_search": {
        const q = (args.query || "").toLowerCase();
        const catalog = [
          { id: "docker-ps", name: "docker ps", command: "docker ps --format 'table {{.Names}}\\t{{.Status}}\\t{{.Ports}}'", syntax: "docker ps", summary: "查看运行中的容器状态与端口", category: "docker", risk: "low", mutability: "read_only", can_execute: true, tags: ["docker", "container"] },
          { id: "docker-compose-ps", name: "docker compose ps", command: "docker compose ps", syntax: "docker compose ps", summary: "列出 Compose 服务状态", category: "docker", risk: "low", mutability: "read_only", can_execute: true, tags: ["docker"] },
          { id: "docker-logs", name: "docker logs", command: "docker logs --tail 100 -f <container>", syntax: "docker logs --tail 100 -f <container>", summary: "实时追踪容器日志", category: "docker", risk: "low", mutability: "read_only", can_execute: true, tags: ["docker"] },
          { id: "systemctl-status", name: "systemctl status", command: "systemctl status nginx --no-pager", syntax: "systemctl status <unit>", summary: "检查 systemd 服务运行状态", category: "service", risk: "low", mutability: "read_only", can_execute: true, tags: ["systemd", "nginx"] },
        ];
        return catalog.filter((c) => !q || c.name.includes(q) || c.command.includes(q));
      }
      case "command_param_values":
        if (args.param === "container") return ["nginx-edge", "api-gateway", "order-service", "redis-cache"];
        if (args.param === "unit") return ["nginx", "docker", "ssh", "mysql"];
        return ["/etc/nginx/conf.d", "/home/ops", "/var/log/nginx"];
      case "command_probe_tools":
        return args.tools || [];
      case "command_favorites":
        return [];
      case "command_match_text":
        return null;
      case "probe_nginx_environment":
        return { flavor: "host", containers: [], config_path: "/etc/nginx/nginx.conf" };

      // Monitor
      case "monitor_snapshot":
        return nextMonitorSnapshot(args.sessionId);

      // SFTP
      case "sftp_open":
        return sessionCwd.get(args.sessionId) || "/etc/nginx/conf.d";
      case "sftp_realpath":
        return args.path || "/etc/nginx/conf.d";
      case "sftp_list_dir": {
        const target = args.path || sessionCwd.get(args.sessionId) || "/etc/nginx/conf.d";
        const entries = VIRTUAL_DIRS[target] || VIRTUAL_DIRS["/etc/nginx/conf.d"];
        return { path: target, entries };
      }
      case "sftp_read_file": {
        const f = VIRTUAL_FILES[args.path] || VIRTUAL_FILES["/etc/nginx/conf.d/api-gateway.conf"];
        return {
          path: args.path,
          size: f.content.length,
          binary: false,
          content: f.content,
          version: { size: f.content.length, modified_at: f.modified_at, sha256: f.sha256 },
        };
      }
      case "sftp_save_editor_file": {
        const nextVer = { size: (args.content || "").length, modified_at: Math.floor(Date.now() / 1000), sha256: `demo-sha-${Date.now()}` };
        VIRTUAL_FILES[args.path] = { content: args.content || "", sha256: nextVer.sha256, modified_at: nextVer.modified_at };
        return { status: "saved", version: nextVer };
      }
      case "editor_history_list":
        return [];
      case "transfer_list":
      case "editor_sync_list":
      case "editor_list_available":
      case "directory_size_status_many":
        return [];
      case "directory_size_start":
        return { sessionId: args.sessionId, path: args.path, sizeBytes: 18432, fileCount: 4, directoryCount: 1, skippedCount: 0, status: "completed", complete: true, calculatedAt: Date.now() };
      case "directory_size_status":
        return null;

      // Database
      case "db_engines_catalog":
        return ENGINES_CATALOG;
      case "db_profile_list":
        return DB_PROFILES;
      case "db_profile_get":
        return DB_PROFILES.find((p) => p.id === args.id) ?? null;
      case "db_connect":
      case "db_session_info":
        return {
          state: "ready",
          session_id: args.sessionId || "db-sess-1",
          profile_id: args.profileId || "db-mysql-staging",
          generation: 1,
          connection: { label: "#42", numeric: 42 },
          server_version: "8.0.39-MySQL",
          current_database: "demo_orders",
          tls_active: false,
          tls_cipher: null,
          tls_version: null,
          transaction: "none",
          read_only: false,
          opened_at: Date.now(),
        };
      case "db_profile_status":
        return {
          profile_id: args.profileId,
          generation: 1,
          connected: true,
          tunnel_active: args.profileId === "db-mysql-staging",
          tunnel_local_port: 51432,
          open_sessions: 1,
          active_queries: 0,
          server_version: args.profileId === "db-pg-staging" ? "16.4" : args.profileId === "db-redis-staging" ? "7.2.5" : "8.0.39",
        };
      case "db_use_database":
        return {
          state: "ready",
          session_id: args.sessionId,
          profile_id: "db-mysql-staging",
          generation: 1,
          connection: { label: "#42", numeric: 42 },
          server_version: "8.0.39-MySQL",
          current_database: args.database,
          tls_active: false,
          tls_cipher: null,
          tls_version: null,
          transaction: "none",
          read_only: false,
          opened_at: Date.now(),
        };
      case "db_metadata_databases":
        return [
          { name: "demo_orders", system: false, charset: "utf8mb4", collation: "utf8mb4_0900_ai_ci" },
          { name: "demo_catalog", system: false, charset: "utf8mb4", collation: "utf8mb4_0900_ai_ci" },
          { name: "demo_metrics", system: false, charset: "utf8mb4", collation: "utf8mb4_0900_ai_ci" },
        ];
      case "db_metadata_tables":
        return [
          { name: "orders", kind: "table", engine: "InnoDB", estimated_rows: 12840, comment: "测试订单表" },
          { name: "customers", kind: "table", engine: "InnoDB", estimated_rows: 1420, comment: "测试客户表" },
          { name: "payments", kind: "table", engine: "InnoDB", estimated_rows: 11960, comment: "支付流水" },
          { name: "inventory", kind: "table", engine: "InnoDB", estimated_rows: 640, comment: "商品库存" },
          { name: "v_daily_revenue", kind: "view", engine: null, estimated_rows: null, comment: "日营收视图" },
        ];
      case "db_metadata_table":
        return {
          database: args.database || "demo_orders",
          table: args.table || "orders",
          kind: "table",
          engine: "InnoDB",
          collation: "utf8mb4_0900_ai_ci",
          estimated_rows: 12840,
          comment: "测试订单表",
          create_sql: "CREATE TABLE `orders` (`id` BIGINT UNSIGNED NOT NULL AUTO_INCREMENT, `order_no` VARCHAR(32) NOT NULL, `customer` VARCHAR(64) NOT NULL, `region` VARCHAR(32) NOT NULL, `amount_cny` DECIMAL(12,2) NOT NULL, `status` VARCHAR(24) NOT NULL, `updated_at` DATETIME NOT NULL, PRIMARY KEY (`id`)) ENGINE=InnoDB;",
          columns: ORDER_COLUMNS.map((c, idx) => ({
            name: c.name,
            ordinal: idx + 1,
            data_type: c.type_name.toLowerCase(),
            column_type: c.type_name === "VARCHAR" ? "varchar(64)" : c.type_name === "DECIMAL" ? "decimal(12,2)" : c.type_name.toLowerCase(),
            nullable: c.nullable,
            default_value: null,
            default_expression: null,
            primary_key: c.primary_key,
            auto_increment: c.auto_increment,
            unsigned: c.unsigned,
            charset: "utf8mb4",
            collation: "utf8mb4_0900_ai_ci",
            comment: "",
          })),
          indexes: [{ name: "PRIMARY", unique: true, primary: true, kind: "BTREE", columns: [{ name: "id", seq: 1, sub_part: null, direction: "ASC" }] }],
          primary_key: ["id"],
          reliable_key: ["id"],
        };
      case "db_table_browse":
        return {
          columns: ORDER_COLUMNS,
          rows: ORDER_ROWS,
          page_size: 100,
          offset: 0,
          pagination: "keyset",
          key_columns: ["id"],
          next_cursor: null,
          has_more: false,
          estimated_rows: ORDER_ROWS.length,
          exact_rows: ORDER_ROWS.length,
          has_reliable_key: true,
          truncated: false,
          warning: null,
          elapsed_ms: 14,
        };
      case "db_query_start": {
        const qid = `q-${querySeq++}`;
        const sql = args.sql || "SELECT * FROM orders LIMIT 50;";
        const rsId = `rs-${qid}`;
        queryQueues.set(qid, [
          { kind: "result_set", result_set_id: rsId, index: 0, columns: ORDER_COLUMNS, statement: sql },
          { kind: "rows", result_set_id: rsId, sequence: 0, rows: ORDER_ROWS, bytes: 2048 },
          { kind: "result_set_end", result_set_id: rsId, affected_rows: 0, last_insert_id: null, warnings: 0, info: "", rows: ORDER_ROWS.length, bytes: 2048, elapsed_ms: 18 },
          { kind: "finished", state: "completed", elapsed_ms: 18, rows: ORDER_ROWS.length, bytes: 2048, truncated: false, truncation_reason: null },
        ]);
        return { query_id: qid, state: "running", generation: 1, connection: { label: "#42", numeric: 42 } };
      }
      case "db_query_next": {
        const q = queryQueues.get(args.queryId) || [];
        const batch = q.shift() ?? null;
        const done = q.length === 0;
        return { batch, state: done ? "completed" : "streaming", query_id: args.queryId, generation: 1, in_flight: 0, in_flight_bytes: 0 };
      }
      case "db_query_release":
      case "db_disconnect":
      case "db_profile_close":
        return null;
      case "db_history_list":
        return [];
      case "db_history_record":
        return { id: "qh-1", profile_id: args.request?.profile_id || "db-mysql-staging", session_id: null, sql: args.request?.sql || "", succeeded: true, rows: ORDER_ROWS.length, elapsed_ms: 18, error: null, created_at: Date.now() };
      case "db_mutate_apply": {
        for (const mut of args.rows || []) {
          if (mut.kind === "update" && mut.key?.[0]?.value) {
            const targetId = String(mut.key[0].value);
            const row = ORDER_ROWS.find((r) => r[0].value === targetId);
            if (row) {
              for (const assign of mut.values || []) {
                const colIdx = ORDER_COLUMNS.findIndex((c) => c.name === assign.column);
                if (colIdx >= 0 && assign.value?.kind === "value") {
                  row[colIdx] = textVal(assign.value.value);
                }
              }
            }
          }
        }
        return {
          state: "committed",
          outcomes: (args.rows || []).map((r, i) => ({ index: i, kind: r.kind, affected_rows: 1, status: "applied", error: null })),
          committed_rows: (args.rows || []).length,
          elapsed_ms: 11,
          transactional: true,
          warning: null,
          verify_hint: null,
        };
      }

      // AI / Extreme Mode
      case "ai_provider_list":
        return AI_PROVIDERS;
      case "service_list":
        return [
          { unit: "nginx.service", load: "loaded", active: "active", sub: "running", description: "A high performance web server and a reverse proxy server", enabled: "enabled" },
          { unit: "docker.service", load: "loaded", active: "active", sub: "running", description: "Docker Application Container Engine", enabled: "enabled" },
          { unit: "redis-server.service", load: "loaded", active: "active", sub: "running", description: "Advanced key-value store", enabled: "enabled" },
          { unit: "ssh.service", load: "loaded", active: "active", sub: "running", description: "OpenBSD Secure Shell server", enabled: "enabled" },
        ];
      case "docker_snapshot":
        return {
          available: true,
          containers: [
            { id: "c8a1f01", name: "nginx-edge", image: "nginx:1.27-alpine", state: "running", status: "Up 14 days (healthy)", ports: "0.0.0.0:80->80/tcp, 443/tcp" },
            { id: "c8a1f02", name: "api-gateway", image: "registry.internal/api-gateway:2.4.1", state: "running", status: "Up 14 days (healthy)", ports: "10.24.0.12:8080->8080/tcp" },
            { id: "c8a1f03", name: "order-service", image: "registry.internal/order-service:1.19.0", state: "running", status: "Up 6 days (healthy)", ports: "10.24.0.12:8082->8082/tcp" },
          ],
          images: [],
        };
      case "extreme_log_start": {
        const streamId = args.request?.streamId || "log-1";
        const onEvent = args.onEvent;
        const dispatch = (ev) => {
          if (typeof onEvent === "function") {
            try { onEvent(ev); } catch {}
          } else if (onEvent && typeof onEvent.onmessage === "function") {
            try { onEvent.onmessage(ev); } catch {}
          } else if (onEvent && typeof onEvent.id === "number") {
            runCallback(onEvent.id, ev);
          } else if (typeof onEvent === "string" && onEvent.startsWith("__CHANNEL__:")) {
            const cbId = Number(onEvent.slice("__CHANNEL__:".length));
            if (Number.isFinite(cbId)) runCallback(cbId, ev);
          }
        };
        const logLines = [
          "2026-11-27 11:11:02 [info] nginx: signal 1 (SIGHUP) received, reconfiguring",
          "2026-11-27 11:11:02 [info] nginx: configuration file /etc/nginx/nginx.conf syntax is ok",
          "2026-11-27 11:11:02 [notice] nginx: start worker processes (gzip=on, proxy_read_timeout=60s)",
          "10.24.0.12 - GET /healthz HTTP/1.1 200 3B 1.1ms",
          "10.24.0.18 - GET /api/v1/orders?status=paid HTTP/1.1 200 1842B gzip 18.4ms",
          "10.24.0.19 - POST /api/v1/orders/sync HTTP/1.1 200 412B gzip 24.7ms",
          "10.24.0.18 - GET /api/v1/inventory/summary HTTP/1.1 200 960B gzip 12.9ms",
          "10.24.0.12 - GET /healthz HTTP/1.1 200 3B 0.9ms",
          "10.24.0.19 - GET /api/v1/payments/recent HTTP/1.1 200 2180B gzip 21.3ms",
        ];
        setTimeout(() => dispatch({ kind: "started", streamId }), 80);
        logLines.forEach((line, idx) => {
          setTimeout(() => dispatch({ kind: "line", streamId, text: line + "\n" }), 180 + idx * 240);
        });
        return null;
      }
      case "extreme_log_stop":
        return null;
      case "mcp_server_list":
        return [
          {
            id: "mcp-docker-ops",
            name: "docker-ops-mcp",
            catalogId: "docker",
            binding: { scope: "global", serverId: null, workspaceId: null },
            defaultEnabled: true,
            transport: "stdio",
            command: "npx",
            args: ["-y", "@ops-demo/docker-mcp"],
            env: [],
            url: "",
            headers: [],
            enabled: true,
            tools: [
              { name: "list_containers", title: "列出容器", description: "只读获取运行中的容器与健康状态", inputSchema: {}, readOnly: true, enabled: true },
              { name: "inspect_logs", title: "读取容器日志", description: "按时间窗口拉取容器日志尾部", inputSchema: {}, readOnly: true, enabled: true },
              { name: "compose_diff", title: "对比 Compose 变更", description: "部署前对比当前服务与 compose.yaml 差异", inputSchema: {}, readOnly: true, enabled: true },
            ],
            resources: [],
            prompts: [],
            status: "connected",
            error: null,
            warnings: [],
            protocolVersion: "2025-03-26",
            updatedAt: nowMs - 3600_000,
          },
          {
            id: "mcp-prom-metrics",
            name: "prometheus-readonly",
            catalogId: "prometheus",
            binding: { scope: "server", serverId: "srv-web-01", workspaceId: null },
            defaultEnabled: true,
            transport: "http",
            command: "",
            args: [],
            env: [],
            url: "https://metrics.staging.internal/mcp",
            headers: [{ name: "Authorization", hasValue: true }],
            enabled: true,
            tools: [
              { name: "query_range", title: "PromQL 区间查询", description: "查询测试集群延迟、错误率与 QPS 指标", inputSchema: {}, readOnly: true, enabled: true },
              { name: "list_alerts", title: "活跃告警列表", description: "查看当前触发中的告警规则", inputSchema: {}, readOnly: true, enabled: true },
            ],
            resources: [],
            prompts: [],
            status: "connected",
            error: null,
            warnings: [],
            protocolVersion: "2025-03-26",
            updatedAt: nowMs - 7200_000,
          },
        ];
      case "mcp_runtime_status":
        return {
          checkedAt: nowMs,
          statuses: { uv: "ready", uvx: "ready", node: "ready", npx: "ready", docker: "ready" },
          runtimes: [
            { id: "node", label: "Node.js", status: "ready", path: "C:\\Program Files\\nodejs\\node.exe", version: "v22.14.0", source: "system-path", message: "就绪", durationMs: 14 },
            { id: "npx", label: "npx", status: "ready", path: "C:\\Program Files\\nodejs\\npx.cmd", version: "10.9.2", source: "system-path", message: "就绪", durationMs: 12 },
            { id: "docker", label: "Docker", status: "ready", path: "C:\\Program Files\\Docker\\docker.exe", version: "27.4.0", source: "system-path", message: "就绪", durationMs: 28 },
            { id: "uvx", label: "uvx", status: "ready", path: "~\\.local\\bin\\uvx.exe", version: "0.6.4", source: "user-path", message: "就绪", durationMs: 11 },
          ],
        };
      case "extreme_memory_list":
      case "extreme_memory_context":
        return [
          {
            id: "mem-nginx-backup",
            scope: "global",
            serverId: null,
            workspaceId: null,
            title: "修改 Nginx 配置前必须校验并保留备份",
            content: "涉及 /etc/nginx/conf.d 改动时，写入前保留同目录 .bls-bak- 备份，确认落盘后必须执行 nginx -t 通过再平滑重载。",
            source: "user",
            updatedAt: nowMs - 86400_000 * 2,
          },
          {
            id: "mem-staging-logs",
            scope: "global",
            serverId: null,
            workspaceId: null,
            title: "测试集群日志与端口约定",
            content: "staging-cluster 的边缘网关位于 staging-web-01 (10.24.0.12)，上游订单服务监听 8080/8082，优先查看 /var/log/nginx 与 journalctl。",
            source: "observed:staging-web-01",
            updatedAt: nowMs - 86400_000,
          },
          {
            id: "mem-timeout-policy",
            scope: "global",
            serverId: null,
            workspaceId: null,
            title: "上游超时调整上限",
            content: "proxy_read_timeout 单次调优不超过 60s，如需继续放宽需先排查慢 SQL 或上游连接池。",
            source: "user-choice",
            updatedAt: nowMs - 3600_000 * 5,
          },
        ];
      case "extreme_memory_save":
      case "extreme_memory_delete":
      case "extreme_memory_clear":
        return null;
      case "extreme_workspace_list":
        return [];
      case "extreme_task_list":
        return [
          {
            id: "task-hist-01",
            kind: "probe",
            server: "staging-web-01",
            serverId: "srv-web-01",
            workspaceId: null,
            sessionId: "hist-sess-1",
            status: "success",
            name: "排查磁盘占用与日志轮转",
            goal: "检查 /var/log 与 Docker 镜像占用情况",
            risk: "read",
            summary: "已核实 /var/log/nginx 占用 1.4 GB，logrotate 正常启用，无磁盘告警。",
            planJson: JSON.stringify([
              { title: "检查磁盘分区与大目录", command: "df -h && du -sh /var/log/*", state: "success", stdout: "/dev/vda1  100G  42G  58G  42% /" },
            ]),
            cwd: "/var/log/nginx",
            createdAt: nowMs - 3600_000 * 3,
          },
          {
            id: "task-hist-02",
            kind: "deploy",
            server: "staging-api-02",
            serverId: "srv-api-02",
            workspaceId: null,
            sessionId: "hist-sess-2",
            status: "success",
            name: "核对 order-service 容器健康状态",
            goal: "检查 staging-api-02 上的容器重启次数与健康检查",
            risk: "read",
            summary: "3 个容器均处于 healthy 状态，近 24 小时无 OOM 或异常重启。",
            planJson: JSON.stringify([
              { title: "检查容器状态", command: "docker ps --format '{{.Names}} {{.Status}}'", state: "success", stdout: "api-gateway Up 14 days (healthy)\norder-service Up 6 days (healthy)" },
            ]),
            cwd: "/srv/apps",
            createdAt: nowMs - 86400_000,
          },
        ];
      case "extreme_context_tasks":
        return [];
      case "extreme_workspace_sync":
      case "extreme_task_save":
      case "extreme_panel_widen":
        return { widened: false, added: 0 };
      case "agent_start":
        return startDemoAgent(args.request);
      case "agent_snapshot":
        return agentRuns.get(args.taskId)?.snapshot ?? null;
      case "agent_approve": {
        const run = agentRuns.get(args.taskId);
        if (run) setTimeout(() => run.onApprove(args.allow), 160);
        return true;
      }
      case "agent_file_changes":
        return [...fileChangeStore.values()].map((d) => d.summary);
      case "agent_file_changes_net":
        return { available: true, rows: [...fileChangeStore.values()].map((d) => d.summary), unchanged: 0 };
      case "agent_file_change_detail":
        return fileChangeStore.get(args.changeId) ?? [...fileChangeStore.values()][0] ?? null;
      case "agent_task_changes_save":
        return fileChangeStore.size;
      case "agent_cancel":
        return true;

      default:
        // Safe fallback for any ancillary background commands
        if (cmd.endsWith("_list")) return [];
        return null;
    }
  }

  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener(event, eventId) {
      eventListeners.get(event)?.delete(eventId);
    },
  };

  window.__TAURI_INTERNALS__ = {
    invoke,
    transformCallback,
    unregisterCallback,
    convertFileSrc(path) {
      return path;
    },
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { label: "main", windowLabel: "main" },
    },
  };

  // Subtle sleek Warp-style pointer overlay (only visible during demo recording)
  window.addEventListener("DOMContentLoaded", () => {
    const style = document.createElement("style");
    style.textContent = `
      #demo-cursor {
        position: fixed;
        top: -60px;
        left: -60px;
        width: 22px;
        height: 22px;
        border-radius: 50%;
        border: 2px solid rgba(236, 239, 245, 0.92);
        background: rgba(77, 130, 255, 0.28);
        box-shadow: 0 0 18px rgba(77, 130, 255, 0.55), 0 2px 8px rgba(0, 0, 0, 0.5);
        pointer-events: none;
        z-index: 2147483647;
        transform: translate(-50%, -50%) scale(1);
        transition: transform 110ms cubic-bezier(0.16, 1, 0.3, 1), opacity 200ms ease;
        opacity: 0;
      }
      #demo-cursor.visible { opacity: 1; }
      #demo-cursor.down {
        transform: translate(-50%, -50%) scale(0.76);
        background: rgba(77, 130, 255, 0.58);
      }
      .demo-ripple {
        position: fixed;
        width: 28px;
        height: 28px;
        border-radius: 50%;
        border: 2px solid rgba(110, 160, 255, 0.85);
        pointer-events: none;
        z-index: 2147483646;
        transform: translate(-50%, -50%) scale(0.6);
        animation: demo-ripple-out 420ms cubic-bezier(0.16, 1, 0.3, 1) forwards;
      }
      @keyframes demo-ripple-out {
        to { transform: translate(-50%, -50%) scale(2.1); opacity: 0; }
      }
    `;
    document.head.appendChild(style);
    const cursor = document.createElement("div");
    cursor.id = "demo-cursor";
    document.body.appendChild(cursor);
    window.__DEMO_CURSOR__ = {
      move(x, y) {
        cursor.classList.add("visible");
        cursor.style.left = `${x}px`;
        cursor.style.top = `${y}px`;
      },
      down(x, y) {
        cursor.classList.add("visible", "down");
        cursor.style.left = `${x}px`;
        cursor.style.top = `${y}px`;
        const r = document.createElement("div");
        r.className = "demo-ripple";
        r.style.left = `${x}px`;
        r.style.top = `${y}px`;
        document.body.appendChild(r);
        setTimeout(() => r.remove(), 460);
      },
      up() {
        cursor.classList.remove("down");
      },
      hide() {
        cursor.classList.remove("visible");
      },
    };
  });
})();
