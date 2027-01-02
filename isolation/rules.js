/*
 * What the isolation frame lets through to Rust.
 *
 * Every message the page sends passes through here, in a sandboxed frame the
 * page's own scripts cannot reach, before Tauri encrypts it for the backend.
 * A message is refused unless it names a command Corelens has, carries only
 * that command's own arguments, and stays within sane size and depth. A refused
 * message is sent on as `ipc_refused`, which fails with the reason, so the
 * page's call rejects with an explanation instead of reaching the command.
 *
 * `rules.test.ts` checks the table below against every `#[tauri::command]` in
 * src-tauri and the list registered in main.rs, so it cannot fall behind.
 * Plain ES5 on purpose: nothing is built or bundled into this frame.
 */
(function (root) {
  'use strict';

  /** Each command, and the argument names the page may send it. */
  var COMMANDS = {
    app_info: [],
    licence_status: [],
    licence_load: [],
    licence_save_request: ["label"],
    close_dock_windows: [],
    leaving_note: ["unsaved"],
    leaving_answer: ["turn", "said"],
    window_full_screen: [],
    log_client_error: ["error"],
    log_page_note: ["note"],
    check_for_update: [],
    admin_policy: [],
    install_update: [],
    mcp_status: [],
    mcp_set_enabled: ["enabled"],
    mcp_allowed_notice_dismiss: [],
    mcp_activity: ["allProjects", "limit"],
    mcp_clear_activity: ["allProjects"],
    mcp_change_record: [],
    mcp_activity_export: ["format"],
    audit_verify: ["key", "scope", "id"],
    audit_sign: ["scope", "id"],
    audit_sign_from_here: ["scope", "id"],
    audit_export: ["projectId", "scope"],
    audit_export_workspace: ["workspaceId"],
    audit_records: ["scope", "id", "kind", "device", "fromMs", "toMs", "limit"],
    audit_records_csv: ["scope", "id", "kind", "device", "fromMs", "toMs"],
    forward_status: ["projectId"],
    forward_set: ["projectId", "enabled", "host", "port", "transport", "caPem"],
    app_log_info: [],
    ai_settings: [],
    ai_setting_set: ["key", "value"],
    ai_key_import: ["provider"],
    ai_key_forget: ["provider"],
    advisories_settings: [],
    advisories_setting_set: ["source", "on"],
    advisories_key_import: ["which"],
    advisories_key_forget: ["which"],
    advisories_plan: ["devices"],
    advisories_decline: ["approval"],
    advisories_check: ["devices", "approval"],
    ai_models: ["provider"],
    ai_test_connection: ["provider"],
    ai_context_check: ["provider", "read"],
    ai_context_load: [],
    ai_chat_history: ["limit"],
    ai_chat_clear: ["allProjects"],
    ai_chat_export: ["answer"],
    ai_chat_send: ["text", "context", "attachment", "drafted"],
    ai_chat_stop: [],
    ai_chat_resume: [],
    ai_last_request: ["provider"],
    library_status: [],
    library_folder_set: ["scope", "path"],
    library_attach: [],
    library_detach: ["name"],
    runbook_step_set: ["document", "part", "step", "status"],
    app_log_verbose: ["on"],
    diagnostic_bundle_preview: [],
    diagnostic_bundle_save: ["token", "id"],
    crash_report_pending: [],
    crash_report_preview: ["name", "mask", "names"],
    crash_report_delete: ["name"],
    crash_report_dismiss: ["name"],
    problem_report_preview: ["mask", "names"],
    text_report_save: ["token", "id"],
    open_log_folder: [],
    change_list: ["limit"],
    change_decide: ["id", "approve", "typed", "note", "request", "values", "irreversible"],
    change_plan_rollback: ["id", "seq"],
    change_read_back: ["id", "seq"],
    change_export: ["format", "id"],
    change_record_export: ["id", "format"],
    plan_list: ["limit"],
    plan_decide: ["id", "approve", "typed", "values", "pause", "note", "approver"],
    plan_continue: ["id", "note"],
    plan_stop: ["id"],
    plan_undo: ["id"],
    job_state_get: [],
    job_state_clear: [],
    api_change_list: ["limit"],
    api_change_decide: ["id", "approve", "typed", "note", "values", "approver"],
    api_change_rollback: ["id", "typed", "approver"],
    api_change_preflight: ["id"],
    proposal_download: ["id", "format"],
    diagnose_start: ["scope", "site", "targets", "src", "dst", "port", "depth", "symptom", "budget", "specialists", "client", "advisoryApproval"],
    diagnose_meraki_start: ["credentialId", "networkIds", "depth", "symptom"],
    diagnose_preview: ["depth", "specialists"],
    diagnose_specialists: [],
    investigation_list: [],
    investigation_decide: ["id", "approve", "note"],
    investigation_close: ["id"],
    live_session_start: ["devices", "minutes"],
    live_session_stop: [],
    diagnose_pattern_save: ["runId", "seq"],
    diagnose_patterns: [],
    diagnose_pattern_delete: ["id"],
    diagnose_cancel: ["runId"],
    diagnose_list: ["limit"],
    diagnose_get: ["runId"],
    diagnose_export_md: ["runId"],
    diagnose_export_pdf: ["runId", "mapSvg"],
    diagnose_propose: ["runId", "seq"],
    diagnose_clear: [],
    cancel_backup: [],
    cancel_crawl: [],
    job_list: [],
    job_cancel: ["id"],
    crawl_timeline: ["projectId", "device"],
    cancel_sweep: [],
    check_folder_writable: ["path"],
    clear_credential_use: ["workspace"],
    export_credential_use: ["format", "workspace"],
    clear_host_keys: [],
    compare_backup_runs: ["before", "after", "projectId", "masked"],
    crawl_run_result: ["id", "projectId"],
    list_sweep_runs: ["projectId"],
    sweep_run_hosts: ["id", "projectId"],
    create_vault: ["passphrase"],
    delete_credential: ["id"],
    credential_only_where_chosen: ["id", "only"],
    credentials_tried_in_turn: [],
    credentials_tried_in_turn_settle: ["only"],
    delete_project: ["id"],
    describe_subnet: ["subnet"],
    local_networks: [],
    diagram_pdf: ["svg"],
    diagram_pdf_pages: ["svgs"],
    diagram_vsdx: ["drawing"],
    diff_captures: ["device", "before", "after", "projectId"],
  compare_capture_live: ["input", "credentials", "stamp", "projectId"],
  keep_live_capture: ["id", "projectId"],
  discard_live_capture: ["id"],
    discard_vault: [],
    export_vault: ["ids"],
    forget_host_key: ["host", "port"],
    release_checks: [],
    release_check: ["asks"],
    api_certificates_waiting: [],
    api_certificate_decide: ["kind", "host", "port", "fingerprint", "approve"],
    forget_vault_key: [],
    get_settings: ["projectId"],
    import_drawio: ["path"],
    import_vault: ["vault", "passphrase", "checkOnly"],
    check_vault_passphrase: ["passphrase"],
    export_workspace_vault: ["vaultPassphrase", "passphrase", "token"],
    import_workspace_vault: ["contents", "passphrase"],
    import_visio: ["path"],
    ipc_refused: ["command", "reason"],
    list_backup_devices: ["projectId"],
    list_backup_runs: ["projectId"],
    list_bundled_icons: [],
    list_crawl_runs: ["projectId"],
    list_credential_use: ["credentialId", "limit", "workspace"],
    list_credentials: [],
    device_capture_history: ["device", "projectId"],
    list_events: ["projectId", "limit"],
    device_run_port: ["projectId", "address", "telnet", "nodeId"],
    list_host_keys: [],
    list_icon_library: ["dir"],
    list_projects: [],
    set_open_project: ["projectId"],
    get_open_project: [],
    delete_unowned_credentials: [],
    list_project_folders: [],
    create_project_folder: ["name", "parentId"],
    rename_project_folder: ["id", "name"],
    move_project_folder: ["id", "parentId"],
    delete_project_folder: ["id"],
    move_project_to_folder: ["id", "folderId"],
    list_workspaces: [],
    create_workspace: ["name"],
    rename_workspace: ["id", "name"],
    delete_workspace: ["id"],
    move_project_to_workspace: ["id", "workspaceId"],
    get_workspace_settings: ["workspaceId"],
    workspace_login_count: ["workspaceId"],
    set_workspace_setting: ["workspaceId", "key", "value"],
    meraki_backup: ["credentialId", "organizationId", "networkIds", "stamp", "projectId"],
    meraki_discover: ["credentialId", "organizationId", "networkIds"],
    meraki_app_key: [],
    meraki_app_key_save: ["label"],
    meraki_app_key_forget: [],
    meraki_health_check: ["credentialId", "organizationId", "networkId", "profile", "projectId"],
    meraki_networks: ["credentialId", "organizationId"],
    meraki_organizations: ["credentialId"],
    meraki_profiles: [],
    meraki_scope: ["projectId"],
    meraki_scope_set: ["projectId", "organizations"],
    meraki_scope_asked: ["projectId"],
    meraki_scope_allow: ["projectId", "organizationId"],
    meraki_scope_networks: ["projectId"],
    manager_connections: ["projectId"],
    manager_connections_before: ["projectId"],
    manager_connection_adopt: ["projectId", "id"],
    manager_connection_delete_before: ["projectId", "id"],
    manager_connection_save: ["projectId", "id", "kind", "label", "host", "username", "secret"],
    manager_connection_delete: ["projectId", "id"],
    manager_connection_forget_pin: ["projectId", "id"],
    manager_connection_test: ["projectId", "id", "trust"],
    list_sessions: ["projectId"],
    list_stencil_packs: [],
    load_project: ["id"],
    lock_vault: [],
    open_attachment: ["path", "reveal", "network"],
    open_external_url: ["url"],
    ping_from_device: ["device", "credentialId", "target", "count", "port"],
    get_device_info: ["device", "credentialId", "port"],
    get_device_links: ["device", "credentialId", "port"],
    device_neighbours: ["projectId", "address", "name"],
    device_neighbours_live: ["input"],
    traceroute_from_device: ["device", "credentialId", "target", "port"],
    ecmp_leg_from_device: ["device", "credentialId", "source", "destination", "protocol", "sourcePort", "destinationPort", "port"],
    probe_history: ["probeId", "projectId", "sinceMs", "limit"],
    read_capture: ["device", "filename", "projectId"],
    search_backups: ["pattern", "regex", "ignoreCase", "kind", "projectId"],
    list_baselines: ["projectId"],
    save_baseline: ["baseline", "projectId"],
    delete_baseline: ["id", "projectId"],
    baseline_from_capture: ["device", "filename", "projectId"],
    judge_baselines: ["devices", "projectId"],
    read_gateway_arp: ["gateway", "credentialId"],
    identify_sweep_hosts: ["hosts", "credentialId"],
    read_import: ["path"],
    read_nmap_xml: ["text"],
    read_snmp_walk: ["text", "address"],
    read_spreadsheet: ["path"],
    record_event: ["event"],
    remember_vault_key: [],
    remove_stencil_pack: ["name"],
    run_backup_checks: ["stamp", "checks", "projectId", "roles", "masked"],
    save_credential: ["credential"],
    save_export: ["token", "contentsB64"],
    pick_export_target: ["filename", "folder"],
    pick_export_folder: ["folder", "onlyPath"],
    save_project: ["package", "knownUpdatedAt", "workspaceId", "lean"],
    save_project_folder: ["token", "name", "json", "yaml"],
    save_projects: ["token", "projects"],
    list_shared_projects: [],
    link_project_folder: ["projectId", "name"],
    unlink_project_folder: ["projectId"],
    adopt_shared_project: ["folder", "workspaceId", "newName"],
    project_workspace_stamp: ["projectId"],
    place_imported_project: ["workspaceId", "newName", "fromLocalOnly", "fromAssistants"],
    kept_project_status: ["projectId"],
    note_kept_seen: ["projectId", "updatedAt"],
    read_kept_project: ["projectId"],
    keep_project: ["projectId", "json", "yaml", "knownUpdatedAt", "chosen"],
    keep_project_lock: ["projectId"],
    release_project_lock: ["projectId"],
    session_status: [],
    session_summary: ["sessionId"],
    set_project_archived: ["id", "archived"],
    set_setting: ["key", "value", "projectId"],
    console_break: ["id"],
    console_open: ["port", "baud", "dataBits", "parity", "stopBits", "flow", "deviceId", "keepaliveSeconds", "keepAwake"],
    console_ports: [],
    ssh_close: ["id"],
    ssh_close_all: [],
    ssh_external: ["address", "username", "port", "command"],
    ssh_keepalive: ["id", "seconds", "keepAwake"],
    ssh_log_start: ["id", "folder", "device", "address", "site", "pattern", "began"],
    ssh_log_stop: ["id"],
    ssh_open: ["address", "credentialId", "login", "port", "cols", "rows", "keepaliveSeconds", "via", "viaPort", "keepAwake", "deviceId", "anySaved", "markedToo"],
    ssh_resize: ["id", "cols", "rows"],
    ssh_send: ["id", "bytes"],
    terminal_clipboard_text: [],
    terminal_excerpt: ["id", "fromLine", "toLine"],
    ssh_test_credential: ["address", "credentialId", "port"],
    server_open: ["deviceId", "cols", "rows", "keepaliveSeconds", "keepAwake"],
    telnet_open: ["address", "credentialId", "login", "port", "cols", "rows", "keepaliveSeconds", "keepAwake", "deviceId"],
    start_backup: ["input", "credentials", "stamp", "projectId"],
    start_crawl: ["input", "credentials", "fallbackCredentials"],
    start_collection: ["input", "credentials", "backup"],
    cancel_collection: [],
    list_collection_runs: ["projectId"],
    collection_run: ["id"],
    collection_table: ["runId", "table", "deviceId"],
    collection_topology: ["runId", "options"],
    collection_path: ["runId", "request"],
    collection_live: ["input", "credentials"],
    collection_raw: ["runId", "rawRef"],
    import_captures: ["projectId", "folder"],
    cite_resolve: ["projectId", "handle"],
    run_diff: ["before", "after"],
    run_mark_set: ["runId", "knownGood", "pinned", "note"],
    run_timeline: ["projectId"],
    what_changed: ["projectId", "runId", "since"],
    whatif_failure: ["projectId", "runId", "downDevices", "downLinks", "flows"],
    whatif_change: ["projectId", "runId", "device", "lines", "flows"],
    migrate_sources: ["projectId", "runId"],
    migrate_translate: ["projectId", "runId", "device", "target", "map"],
    asbuilt_data: ["runId"],
    intent_evaluate: ["projectId", "runId", "assertions", "against"],
    intent_drafts: ["projectId"],
    intent_draft_discard: ["projectId", "id"],
    asbuilt_summary: ["runId"],
    incident_report: ["investigationId", "audience", "format", "summary", "read"],
    incident_summary: ["investigationId"],
    query_run: ["projectId", "runId", "query", "args"],
    endpoint_history: ["projectId", "runs", "filter", "text", "offset", "limit"],
    unused_ports: ["projectId", "runs", "atLeast", "offset", "limit"],
    connected_devices: ["projectId", "scope", "offset", "limit"],
    connected_devices_workbook: ["projectId", "scope", "includeUsernames"],
    connected_device_note_set: ["projectId", "mac", "note"],
    discovery_proposals: [],
    meraki_live_proposals: [],
    discovery_decide: ["id", "approve", "runId", "problem", "note"],
    diagram_requests: [],
    diagram_done: ["id", "ok", "text"],
    meraki_live_decide: ["id", "approve", "note"],
    start_sweep: ["subnets", "options"],
    start_validation: ["projectId", "operator", "probes"],
    stop_validation: [],
    test_probe_now: ["config"],
    traceroute_now: ["target"],
    unlock_vault: ["passphrase"],
    unlock_vault_from_keychain: [],
    update_validation: ["probes"],
    vault_status: []
  };

  /** The plugin calls the page makes: events, and the two file dialogs. The
   *  window's full screen is beside them, with its own check. */
  // `plugin:webview|print` is what `window.print` is on a Mac, where the
  // page has no print of its own; it takes no argument.
  var PLUGINS = ['plugin:event|listen', 'plugin:event|unlisten', 'plugin:dialog|open', 'plugin:dialog|save', 'plugin:webview|print'];

  /** The window in full screen, for a presentation: the main window
   *  and yes or no, nothing else. */
  function fullScreen(args) {
    var keys = args && typeof args === 'object' && !Array.isArray(args) ? Object.keys(args).sort().join(',') : '';
    if (keys !== 'label,value' || args.label !== 'main' || typeof args.value !== 'boolean') {
      return 'full screen is for the main window, on or off';
    }
    return null;
  }

  var MAX_DEPTH = 64;
  var MAX_NODES = 5000000;
  var MAX_TEXT = 256 * 1024 * 1024;
  var POISON = ['__proto__', 'constructor', 'prototype'];

  function has(object, key) {
    return Object.prototype.hasOwnProperty.call(object, key);
  }

  /** Why a value is too much, or null. */
  function measure(value) {
    var stack = [[value, 0]];
    var nodes = 0;
    var text = 0;
    while (stack.length) {
      var item = stack.pop();
      var v = item[0];
      var depth = item[1];
      nodes += 1;
      if (nodes > MAX_NODES) return 'it is too large';
      if (typeof v === 'string') {
        text += v.length;
        if (text > MAX_TEXT) return 'it carries too much text';
      } else if (v && typeof v === 'object') {
        if (depth >= MAX_DEPTH) return 'it is nested too deeply';
        if (ArrayBuffer.isView(v) || v instanceof ArrayBuffer) continue;
        var keys = Object.keys(v);
        for (var i = 0; i < keys.length; i += 1) {
          if (!Array.isArray(v) && POISON.indexOf(keys[i]) >= 0) return 'it names a field "' + keys[i] + '"';
          stack.push([v[keys[i]], depth + 1]);
        }
      }
    }
    return null;
  }

  /** Why a message is refused, or null to let it through. */
  function check(message) {
    if (!message || typeof message.cmd !== 'string') return 'it names no command';
    var cmd = message.cmd;
    var args = message.payload;
    if (PLUGINS.indexOf(cmd) >= 0) return measure(args);
    if (cmd === 'plugin:window|set_fullscreen') return fullScreen(args);
    if (cmd.indexOf('plugin:') === 0) return 'the page has no use for ' + cmd;
    if (!has(COMMANDS, cmd)) return 'Corelens has no command called ' + cmd;
    if (args === undefined || args === null) return null;
    if (typeof args !== 'object' || Array.isArray(args) || ArrayBuffer.isView(args) || args instanceof ArrayBuffer) {
      return 'its arguments are not named';
    }
    var allowed = COMMANDS[cmd];
    var keys = Object.keys(args);
    for (var i = 0; i < keys.length; i += 1) {
      if (allowed.indexOf(keys[i]) < 0) return 'it sends "' + keys[i] + '", which ' + cmd + ' does not take';
    }
    return measure(args);
  }

  /** The hook itself: the message, or a refusal in its place. */
  function guard(message) {
    var reason = check(message);
    if (reason === null) return message;
    return {
      cmd: 'ipc_refused',
      callback: message && message.callback,
      error: message && message.error,
      options: message && message.options,
      payload: { command: String(message && message.cmd).slice(0, 80), reason: reason },
    };
  }

  root.corelensIsolation = { COMMANDS: COMMANDS, PLUGINS: PLUGINS, check: check, guard: guard };
})(typeof window !== 'undefined' ? window : globalThis);
