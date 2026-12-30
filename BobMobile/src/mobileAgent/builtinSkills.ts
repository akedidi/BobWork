import { builtinSkillData } from './builtinSkillData.ts'
import type { MobileExtension } from './extensions.ts'
import type { AgentTool, ToolCall } from './types.ts'

export const builtinSkills = builtinSkillData.skills
const byId = new Map(builtinSkills.map(skill => [skill.id, skill]))
export const retiredBuiltinSkillIds = builtinSkillData.retiredIds
const retired = new Set(retiredBuiltinSkillIds)
export const builtinSkill = (id: string) => byId.get(id)
export const isBuiltinSkillId = (id: string) => byId.has(id) || retired.has(id)

export function mergeBuiltinSkills(custom: MobileExtension[], disabled: string[] = []): MobileExtension[] {
  const off = new Set(disabled)
  return [...custom.filter(item => !isBuiltinSkillId(item.id)), ...builtinSkills.map(skill => ({
    id: skill.id, kind: 'skill' as const, name: skill.name, description: skill.description,
    instructions: skill.instructions, enabled: !off.has(skill.id),
  }))]
}

export function splitBuiltinSkills(items: MobileExtension[]) {
  return { custom: items.filter(item => !isBuiltinSkillId(item.id)), disabled: items.filter(item => byId.has(item.id) && !item.enabled).map(item => item.id) }
}

export function builtinResourceInstructions(items: MobileExtension[]): string {
  return items.flatMap(item => {
    const skill = byId.get(item.id)
    if (!skill) return []
    const files = Object.keys(builtinSkillData.families[skill.family]!)
    return [`Bundled skill ${skill.id}: its SKILL.md is already loaded above. Use read_skill_resource to read its references and related skills. Paths are relative to the selected skill directory (${skill.entry}). Available paths from the family root: ${files.join(', ')}. For a path from the family root, prefix it with / (a virtual skill path, never the device filesystem).`]
  }).join('\n')
}

export function builtinResourceTool(items: MobileExtension[]): AgentTool | null {
  const ids = items.filter(item => byId.has(item.id)).map(item => item.id)
  return ids.length ? { type: 'function', function: {
    name: 'read_skill_resource', description: 'Read a bundled reference or related SKILL.md for a skill selected in this message. Read-only, available offline. Not a workspace or Mac filesystem read.',
    parameters: { type: 'object', properties: {
      skill: { type: 'string', enum: ids }, path: { type: 'string', description: 'Relative to the selected SKILL.md directory; / starts at its virtual family root.' },
      offset: { type: 'integer', minimum: 0 }, limit: { type: 'integer', minimum: 1, maximum: 16000 },
    }, required: ['skill', 'path'], additionalProperties: false },
  } } : null
}

export function readBuiltinResource(call: ToolCall, selected: MobileExtension[], signal: AbortSignal): string {
  if (signal.aborted) return JSON.stringify({ error: 'cancelled' })
  try {
    const args = JSON.parse(call.function.arguments)
    if (!args || typeof args !== 'object' || Array.isArray(args)) throw new Error()
    const skill = typeof args.skill === 'string' ? byId.get(args.skill) : undefined
    if (!skill || !selected.some(item => item.id === skill.id && item.enabled)) return JSON.stringify({ error: 'skill-not-selected' })
    if (typeof args.path !== 'string' || !args.path || args.path.length > 500 || /[\\%\x00-\x1f:]/.test(args.path)) throw new Error()
    const parts = args.path.startsWith('/') ? [] : skill.entry.split('/').slice(0, -1)
    for (const part of args.path.split('/')) {
      if (part === '..') { if (!parts.length) throw new Error(); parts.pop() }
      else if (part && part !== '.') parts.push(part)
    }
    const path = parts.join('/')
    const files = builtinSkillData.families[skill.family]!
    if (!Object.hasOwn(files, path)) return JSON.stringify({ error: 'skill-resource-not-found' })
    const content = files[path]!
    const offset = args.offset ?? 0, limit = args.limit ?? 16000
    if (!Number.isSafeInteger(offset) || offset < 0 || !Number.isSafeInteger(limit) || limit < 1 || limit > 16000) throw new Error()
    const end = Math.min(offset + limit, content.length)
    return JSON.stringify({ skill: skill.id, path, content: content.slice(offset, end), total_characters: content.length, truncated: end < content.length, ...(end < content.length ? { next_offset: end } : {}) })
  } catch { return JSON.stringify({ error: 'invalid-skill-resource-arguments' }) }
}
