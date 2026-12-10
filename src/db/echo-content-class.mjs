const INJECTION_PREFIXES = Object.freeze([
  'Current runtime context',
  'This is an automatically generated checkpoint',
  '[EAC',
  '<system-reminder>',
  'MNEMON RUNTIME MEMORY SNAPSHOT',
  'background job ',
  '<runtime_tail>',
  '[Plugin context',
  '[既视感]',
  '===== ECHO ',
])

export const ECHO_CONTENT_CLASSES = Object.freeze(['dialogue', 'injection', 'other'])
export const ECHO_INJECTION_PREFIXES = INJECTION_PREFIXES

export function classifyEchoWordContent({ text, role, truncated } = {}) {
  const body = typeof text === 'string' ? text : ''
  const trimmed = body.trimStart()
  const lowerHead = trimmed.slice(0, 64).toLowerCase()
  if (
    INJECTION_PREFIXES.some(prefix =>
      body.startsWith(prefix)
      || trimmed.startsWith(prefix)
      || lowerHead.startsWith(prefix.toLowerCase())
    )
  ) return 'injection'
  if (truncated === true || truncated === 1) return 'other'
  return role === 'user' || role === 'assistant' ? 'dialogue' : 'other'
}
