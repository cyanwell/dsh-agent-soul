export const computerUseToolDefinitions = Object.freeze([
  Object.freeze({
    name: 'soul_cua_status',
    description: 'Read the Computer Use provider and safety-gate status in the owner primary control session.',
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  }),
  Object.freeze({
    name: 'soul_cua_list_windows',
    description: 'List visible desktop windows. Social, QQ, OneBot, and external sessions are always denied.',
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  }),
  Object.freeze({
    name: 'soul_cua_inspect_window',
    description: 'Read the UI Automation semantic tree of an explicitly granted window.',
    inputSchema: { type: 'object', properties: { hwnd: { type: 'string' }, maxDepth: { type: 'integer', minimum: 0, maximum: 12 } }, required: ['hwnd'], additionalProperties: false },
  }),
  Object.freeze({
    name: 'soul_cua_capture_window',
    description: 'Capture an explicitly granted window as PNG base64 and metadata.',
    inputSchema: { type: 'object', properties: { hwnd: { type: 'string' } }, required: ['hwnd'], additionalProperties: false },
  }),
  Object.freeze({
    name: 'soul_cua_action',
    description: 'Perform one rate-limited action in an explicitly granted window. Set dryRun true to simulate without desktop input.',
    inputSchema: {
      type: 'object',
      properties: {
        hwnd: { type: 'string' },
        type: { type: 'string', enum: ['focusWindow', 'clickPoint', 'typeText', 'pressHotkey', 'scroll'] },
        x: { type: 'integer' }, y: { type: 'integer' }, text: { type: 'string', maxLength: 20000 },
        keys: { type: 'array', minItems: 1, maxItems: 8, items: { type: 'string' } },
        delta: { type: 'integer' }, button: { type: 'string', enum: ['left', 'right', 'middle'] }, dryRun: { type: 'boolean' },
      },
      required: ['hwnd', 'type'], additionalProperties: false,
    },
  }),
  Object.freeze({
    name: 'soul_cua_grant_window',
    description: 'Request explicit human approval to add one observed window or its process to this owner session whitelist.',
    inputSchema: { type: 'object', properties: { hwnd: { type: 'string' }, scope: { type: 'string', enum: ['window', 'process'] } }, required: ['hwnd'], additionalProperties: false },
  }),
  Object.freeze({
    name: 'soul_cua_emergency_stop',
    description: 'Trip the global Computer Use kill switch and release held keys and mouse buttons.',
    inputSchema: { type: 'object', properties: { reason: { type: 'string', maxLength: 120 } }, additionalProperties: false },
  }),
]);

/** Convert the standalone runtime to MCP-compatible tool handlers. */
export function createComputerUseMcpTools(runtime) {
  if (!runtime) throw new TypeError('runtime is required');
  const handlers = {
    soul_cua_status: (_args, context) => runtime.status(context),
    soul_cua_list_windows: (_args, context) => runtime.listWindows(context),
    soul_cua_inspect_window: (args, context) => runtime.inspectWindow(context, args.hwnd, { maxDepth: args.maxDepth ?? 5 }),
    soul_cua_capture_window: (args, context) => runtime.captureWindow(context, args.hwnd),
    soul_cua_action: (args, context) => runtime.action(context, args),
    soul_cua_grant_window: (args, context) => runtime.grantWindow(context, args.hwnd, { scope: args.scope ?? 'window' }),
    soul_cua_emergency_stop: (args, context) => runtime.emergencyStop(context, args.reason),
  };
  return computerUseToolDefinitions.map((definition) => Object.freeze({
    ...definition,
    execute(args = {}, context = {}) {
      return handlers[definition.name](args, context);
    },
  }));
}

export function getComputerUseToolDefinitions() {
  return computerUseToolDefinitions;
}
